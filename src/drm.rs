// Copyright (c) 2026 tre4surehunter9
//! DRM/KMS: /dev/dri/card0, the kernel modesetting interface Wayland
//! compositors (Weston) and libdrm programs use, over the screen the
//! console and /dev/fb0 draw on (a virtio GPU's, or the firmware's), as
//! Linux's simpledrm does.
//!
//! One CRTC (1), one encoder (2), one connector (3, "Virtual-1") and,
//! for programs that ask for universal planes (Weston does), a primary
//! plane (4) and, with a virtio GPU, a cursor plane (5) (their "type"
//! property the only one), with one mode: the screen's size at 60 Hz.
//!
//! The cursor (CURSOR, CURSOR2: a 64x64 ARGB dumb buffer, and where) is
//! the virtio GPU's hardware cursor, as X's pointer is: QEMU draws it, as
//! your own pointer over its window, and moving it redraws nothing. Programs draw into dumb buffers
//! (CREATE_DUMB, MAP_DUMB and mmap: ordinary memory, mapped cached), make
//! framebuffers of them (ADDFB, ADDFB2: XRGB8888 or ARGB8888), and show
//! one with SETCRTC, PAGE_FLIP or DIRTYFB. On a virtio GPU, a framebuffer
//! of the screen's size is shown as it is, without copying (it becomes a
//! resource of the device, and the screen points at it); otherwise it's
//! copied onto the screen the console uses. A page flip finishes at
//! once, paced to 60 a second, and its event (DRM_EVENT_FLIP_COMPLETE) is
//! read from the file, as are WAIT_VBLANK's.
//!
//! Atomic modesetting, planes beyond the primary one, other properties,
//! PRIME and GPU rendering aren't there: compositors use the legacy calls and
//! draw in software (Weston's pixman renderer).
//!
//! The first file to open the device is its master (SET_MASTER /
//! DROP_MASTER move that); only the master changes what's shown. While a
//! framebuffer is shown, the console stays out of the way (as in
//! KDSETMODE KD_GRAPHICS), until it's turned off, the master closes the
//! device, or its process exits.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use spin::Mutex;

use crate::syscall::{user_slice, user_slice_mut, EACCES, EAGAIN, EFAULT, EINTR, EINVAL, ENODEV, ENOENT, ENOMEM, ENOSPC, ENXIO};

const CRTC: u32 = 1;
const ENCODER: u32 = 2;
const CONNECTOR: u32 = 3;
const PLANE: u32 = 4;
const CURSOR_PLANE: u32 = 5;
const CURSOR_SIZE: u32 = 64;
/// The plane's "type" property (an enum: Overlay 0, Primary 1, Cursor 2).
const PROP_TYPE: u32 = 10;
/// The connector's "DPMS" (On, Standby, Suspend, Off): wlroots turns the
/// output on with it. Kept, but the screen has no power states to change.
const PROP_DPMS: u32 = 11;
const DRM_MODE_OBJECT_CONNECTOR: u32 = 0xc0c0_c0c0;
static DPMS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
const DRM_MODE_OBJECT_PLANE: u32 = 0xeeee_eeee;
const DRM_MODE_PROP_IMMUTABLE: u32 = 1 << 2;
const DRM_MODE_PROP_ENUM: u32 = 1 << 3;

const DRM_FORMAT_XRGB8888: u32 = 0x3432_5258; // 'XR24'
const DRM_FORMAT_ARGB8888: u32 = 0x3432_5241; // 'AR24'

const DRM_EVENT_VBLANK: u32 = 1;
const DRM_EVENT_FLIP_COMPLETE: u32 = 2;
const DRM_MODE_PAGE_FLIP_EVENT: u32 = 1;
/// A frame at 60 Hz, in nanoseconds.
const FRAME_NS: u64 = 16_666_667;

/// A dumb buffer: contiguous memory, kept for reuse when destroyed (it may
/// still be mapped by a program; its pages are never given to anything
/// else).
#[derive(Clone, Copy)]
struct Buffer {
    phys: u64,
    pages: usize,
    /// Its virtio GPU resource, once shown that way (0: none).
    resource: u32,
}

#[derive(Clone, Copy)]
struct Framebuffer {
    handle: u32,
    width: u32,
    height: u32,
    pitch: u32,
    offset: u32,
    owner: usize,
}

struct State {
    buffers: BTreeMap<u32, Buffer>,
    /// Destroyed buffers' memory, for new ones of the same size.
    spare: Vec<(u64, usize)>,
    next_handle: u32,
    framebuffers: BTreeMap<u32, Framebuffer>,
    next_fb: u32,
    /// The framebuffer the CRTC shows (0: none, the console's screen).
    shown: u32,
    /// The open file (its id) that's master, 0 if none.
    master: usize,
    next_client: usize,
    /// Frames shown so far (the vblank sequence), and when the last was.
    sequence: u32,
    last_frame_ns: u64,
    /// The cursor: where its image's top left corner is, its hot spot,
    /// and whether it's shown.
    cursor_at: (i32, i32),
    cursor_hot: (i32, i32),
    cursor_shown: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    buffers: BTreeMap::new(),
    spare: Vec::new(),
    next_handle: 1,
    framebuffers: BTreeMap::new(),
    next_fb: 100,
    shown: 0,
    master: 0,
    next_client: 1,
    sequence: 0,
    last_frame_ns: 0,
    cursor_at: (0, 0),
    cursor_hot: (0, 0),
    cursor_shown: false,
});

/// Where processes reading events wait.
const DRM_KEY: u64 = 0x7E7E_0000_4452_4D00;

/// The screen: (kernel address, width, height, pixels per line, BGR?)
/// when it's 32 bits a pixel (else there's no DRM device).
fn screen() -> Option<(u64, u32, u32, usize, bool)> {
    let (virt, _, w, h, stride, bpp, bgr) = crate::vga_buffer::framebuffer()?;
    (bpp == 4).then_some((virt, w as u32, h as u32, stride, bgr))
}

/// Is there a screen to drive?
pub fn present() -> bool {
    screen().is_some()
}

/// An open /dev/dri/card0.
pub struct Client {
    id: usize,
    tgid: u64,
    events: Mutex<VecDeque<[u8; 32]>>,
    /// DRM_CLIENT_CAP_UNIVERSAL_PLANES: the primary plane is listed.
    universal_planes: core::sync::atomic::AtomicBool,
}

impl Drop for Client {
    fn drop(&mut self) {
        let mut s = STATE.lock();
        // Its framebuffers go; if one was shown, the console comes back.
        let mine: Vec<u32> = s.framebuffers.iter().filter(|(_, f)| f.owner == self.id).map(|(&id, _)| id).collect();
        let was_shown = mine.contains(&s.shown);
        for id in mine {
            s.framebuffers.remove(&id);
        }
        if s.master == self.id {
            s.master = 0;
        }
        if was_shown {
            s.shown = 0;
            drop(s);
            release_screen(self.tgid);
        }
    }
}

/// open("/dev/dri/card0"): the first opener is master.
pub fn open() -> Result<Arc<Client>, i64> {
    if !present() {
        return Err(ENODEV);
    }
    let mut s = STATE.lock();
    let id = s.next_client;
    s.next_client += 1;
    if s.master == 0 {
        s.master = id;
    }
    Ok(Arc::new(Client {
        id,
        tgid: crate::process::current_tgid(),
        events: Mutex::new(VecDeque::new()),
        universal_planes: core::sync::atomic::AtomicBool::new(false),
    }))
}

/// The console takes the screen back.
fn release_screen(owner: u64) {
    hide_cursor();
    crate::virtio_gpu::show_console();
    if crate::vga_buffer::is_graphics() && crate::vga_buffer::graphics_owner() == owner {
        crate::vga_buffer::set_graphics(false, 0);
    }
}

/// Show framebuffer `fb`: as it is (a virtio GPU resource) when it's the
/// screen's size with packed lines, else copied onto the console's screen.
fn show(s: &mut State, fb: &Framebuffer) {
    let Some((dst, sw, sh, stride, bgr)) = screen() else { return };
    let Some(&buf) = s.buffers.get(&fb.handle) else { return };
    if crate::virtio_gpu::screen_size() == Some((fb.width, fb.height)) && fb.offset == 0 && fb.pitch == fb.width * 4 {
        let mut resource = buf.resource;
        if resource == 0 {
            resource = crate::virtio_gpu::create_resource(buf.phys, buf.pages * 4096, fb.width, fb.height).unwrap_or(0);
            if let Some(b) = s.buffers.get_mut(&fb.handle) {
                b.resource = resource;
            }
        }
        if resource != 0 && crate::virtio_gpu::show_resource(resource) {
            return;
        }
    }
    crate::virtio_gpu::show_console(); // (the copy goes on the console's screen)
    let src = crate::memory::phys_to_virt(buf.phys) as *const u8;
    let (w, h) = (fb.width.min(sw) as usize, fb.height.min(sh) as usize);
    let size = (buf.pages * 4096) as u64;
    for y in 0..h {
        let from = fb.offset as u64 + y as u64 * fb.pitch as u64;
        if from + w as u64 * 4 > size {
            break;
        }
        unsafe {
            let s_row = src.add(from as usize);
            let d_row = (dst as *mut u8).add(y * stride * 4);
            if bgr {
                core::ptr::copy_nonoverlapping(s_row, d_row, w * 4);
            } else {
                // (An R G B x screen: swap red and blue.)
                for x in 0..w {
                    let p = s_row.add(x * 4);
                    let q = d_row.add(x * 4);
                    *q = *p.add(2);
                    *q.add(1) = *p.add(1);
                    *q.add(2) = *p;
                    *q.add(3) = 0;
                }
            }
        }
    }
    crate::vga_buffer::mark_dirty();
}

fn now_ns() -> u64 {
    crate::process::clock_ns()
}

/// struct drm_event_vblank: type, length, user data, time (seconds,
/// microseconds: CLOCK_MONOTONIC), sequence, CRTC.
fn vblank_event(kind: u32, user_data: u64, ns: u64, sequence: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..4].copy_from_slice(&kind.to_le_bytes());
    e[4..8].copy_from_slice(&32u32.to_le_bytes());
    e[8..16].copy_from_slice(&user_data.to_le_bytes());
    e[16..20].copy_from_slice(&((ns / 1_000_000_000) as u32).to_le_bytes());
    e[20..24].copy_from_slice(&((ns % 1_000_000_000 / 1000) as u32).to_le_bytes());
    e[24..28].copy_from_slice(&sequence.to_le_bytes());
    e[28..32].copy_from_slice(&CRTC.to_le_bytes());
    e
}

fn queue_event(c: &Client, e: [u8; 32]) {
    c.events.lock().push_back(e);
    crate::process::wake(DRM_KEY);
}

/// Whether events are waiting (poll).
pub fn readable(c: &Client) -> bool {
    !c.events.lock().is_empty()
}

/// read(): whole events.
pub fn read(c: &Client, buf: &mut [u8], nonblocking: bool) -> i64 {
    loop {
        {
            let mut q = c.events.lock();
            let mut n = 0;
            while let Some(e) = q.front() {
                if n + e.len() > buf.len() {
                    break;
                }
                buf[n..n + e.len()].copy_from_slice(e);
                n += e.len();
                q.pop_front();
            }
            if n > 0 {
                return n as i64;
            }
            if !q.is_empty() {
                return -EINVAL; // (the buffer can't hold one event)
            }
        }
        if nonblocking {
            return -EAGAIN;
        }
        if crate::process::signal_pending() {
            return -EINTR;
        }
        crate::process::block_on(DRM_KEY);
    }
}

/// mmap(): the dumb buffer that MAP_DUMB gave `offset` for (its handle in
/// the offset's high bits), as (physical address, length).
pub fn buffer_for_offset(offset: u64, len: u64) -> Option<(u64, u64)> {
    let handle = (offset >> 32) as u32;
    let s = STATE.lock();
    let b = s.buffers.get(&handle)?;
    let size = (b.pages * 4096) as u64;
    let within = offset & 0xffff_ffff;
    (within + len <= size).then_some((b.phys + within, size - within))
}

// ---- The cursor ----

fn hide_cursor() {
    let mut s = STATE.lock();
    if s.cursor_shown {
        s.cursor_shown = false;
        drop(s);
        crate::virtio_gpu::cursor_move(0, 0, false);
    }
}

/// Show the cursor at its place (the hot spot is where the pointer is).
fn place_cursor(s: &State) {
    if s.cursor_shown {
        crate::virtio_gpu::cursor_move(s.cursor_at.0 + s.cursor_hot.0, s.cursor_at.1 + s.cursor_hot.1, true);
    }
}

/// struct drm_mode_cursor (CURSOR) / drm_mode_cursor2 (CURSOR2: with the
/// hot spot): flags (BO 1: a new image, from a dumb buffer, 0 hides it;
/// MOVE 2: a new place), CRTC, x, y, width, height, handle[, hot x, y].
fn cursor(c: &Client, a: &[u8], with_hot: bool) -> Result<(), i64> {
    const BO: u32 = 1;
    const MOVE: u32 = 2;
    need(a, if with_hot { 36 } else { 28 })?;
    if u32_at(a, 4) != CRTC {
        return Err(ENOENT);
    }
    let flags = u32_at(a, 0);
    let mut s = STATE.lock();
    master(&s, c)?;
    if flags & MOVE != 0 {
        s.cursor_at = (u32_at(a, 8) as i32, u32_at(a, 12) as i32);
    }
    if flags & BO != 0 {
        let (w, h, handle) = (u32_at(a, 16), u32_at(a, 20), u32_at(a, 24));
        if handle == 0 {
            s.cursor_shown = false;
            drop(s);
            crate::virtio_gpu::cursor_move(0, 0, false);
            return Ok(());
        }
        if w == 0 || h == 0 || w > CURSOR_SIZE || h > CURSOR_SIZE {
            return Err(EINVAL);
        }
        let buf = *s.buffers.get(&handle).ok_or(ENOENT)?;
        if (buf.pages * 4096) < (w * h * 4) as usize {
            return Err(EINVAL);
        }
        // Its rows (w pixels, 4 bytes each, packed: a dumb buffer of a
        // cursor's width) into the 64x64 image.
        let src = crate::memory::phys_to_virt(buf.phys) as *const u8;
        let mut image = alloc::vec![0u8; (CURSOR_SIZE * CURSOR_SIZE * 4) as usize];
        let pitch = (w * 4).next_multiple_of(64) as usize;
        for y in 0..h as usize {
            let row = unsafe { core::slice::from_raw_parts(src.add(y * pitch), w as usize * 4) };
            image[y * CURSOR_SIZE as usize * 4..][..w as usize * 4].copy_from_slice(row);
        }
        s.cursor_hot = if with_hot { (u32_at(a, 28) as i32, u32_at(a, 32) as i32) } else { (0, 0) };
        let hot = (s.cursor_hot.0.max(0) as u32, s.cursor_hot.1.max(0) as u32);
        if !crate::virtio_gpu::cursor_image(hot.0, hot.1, &image) {
            return Err(ENXIO);
        }
        s.cursor_shown = true;
    }
    place_cursor(&s);
    Ok(())
}

/// The planes a program sees: with universal planes, the primary one and
/// (with a hardware cursor) the cursor's.
fn planes(c: &Client) -> Vec<u32> {
    let mut v = Vec::new();
    if c.universal_planes.load(core::sync::atomic::Ordering::SeqCst) {
        v.push(PLANE);
        if crate::virtio_gpu::has_cursor() {
            v.push(CURSOR_PLANE);
        }
    }
    v
}

// ---- The mode ----

/// struct drm_mode_modeinfo (68 bytes) for the screen's size at 60 Hz.
fn mode() -> [u8; 68] {
    let (w, h) = screen().map_or((1280, 720), |s| (s.1, s.2));
    let (hss, hse, ht) = (w + 16, w + 48, w + 160);
    let (vss, vse, vt) = (h + 3, h + 8, h + 30);
    let clock = ht as u64 * vt as u64 * 60 / 1000; // kHz
    let mut m = [0u8; 68];
    m[0..4].copy_from_slice(&(clock as u32).to_le_bytes());
    let put16 = |m: &mut [u8; 68], off: usize, v: u32| m[off..off + 2].copy_from_slice(&(v as u16).to_le_bytes());
    put16(&mut m, 4, w);
    put16(&mut m, 6, hss);
    put16(&mut m, 8, hse);
    put16(&mut m, 10, ht);
    put16(&mut m, 14, h);
    put16(&mut m, 16, vss);
    put16(&mut m, 18, vse);
    put16(&mut m, 20, vt);
    m[24..28].copy_from_slice(&60u32.to_le_bytes()); // vrefresh
    m[28..32].copy_from_slice(&(0x5u32).to_le_bytes()); // +hsync +vsync
    m[32..36].copy_from_slice(&((1u32 << 3) | (1 << 6)).to_le_bytes()); // preferred, driver
    let name = alloc::format!("{}x{}", w, h);
    m[36..36 + name.len().min(31)].copy_from_slice(&name.as_bytes()[..name.len().min(31)]);
    m
}

// ---- ioctls ----

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn put_u32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

/// Write `ids` to the program's array at `ptr` if it said there's room
/// (`room` entries); the count is reported either way.
fn give_ids(ptr: u64, room: u32, ids: &[u32]) -> Result<(), i64> {
    if ptr == 0 || (room as usize) < ids.len() || ids.is_empty() {
        return Ok(());
    }
    let out = unsafe { user_slice_mut(ptr, ids.len() as u64 * 4) }.ok_or(EFAULT)?;
    for (i, id) in ids.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&id.to_le_bytes());
    }
    Ok(())
}

/// Copy a string out (drm_version's name, date, description): its length
/// goes in `len_off`, and as much as fits to the pointer at `ptr_off`.
fn give_string(a: &mut [u8], len_off: usize, ptr_off: usize, s: &str) -> Result<(), i64> {
    let room = u64_at(a, len_off) as usize;
    let ptr = u64_at(a, ptr_off);
    if ptr != 0 && room > 0 {
        let n = room.min(s.len());
        let out = unsafe { user_slice_mut(ptr, n as u64) }.ok_or(EFAULT)?;
        out.copy_from_slice(&s.as_bytes()[..n]);
    }
    put_u64(a, len_off, s.len() as u64);
    Ok(())
}

/// The DRM ioctls ('d'). Others: None.
pub fn ioctl(c: &Client, request: u64, arg: u64) -> Option<i64> {
    if (request >> 8) & 0xff != u64::from(b'd') {
        return None;
    }
    let nr = request & 0xff;
    let size = ((request >> 16) & 0x3fff) as usize;
    // Every DRM ioctl passes a struct (read, then written back).
    let mut a = if size > 0 {
        match unsafe { user_slice(arg, size as u64) } {
            Some(b) => b.to_vec(),
            None => return Some(-EFAULT),
        }
    } else {
        Vec::new()
    };
    let r = match handle(c, nr, &mut a) {
        Ok(()) => {
            if size > 0 {
                match unsafe { user_slice_mut(arg, size as u64) } {
                    Some(out) => {
                        out.copy_from_slice(&a);
                        0
                    }
                    None => -EFAULT,
                }
            } else {
                0
            }
        }
        Err(e) => -e,
    };
    Some(r)
}

/// Is `c` the master (allowed to change what's shown)?
fn master(s: &State, c: &Client) -> Result<(), i64> {
    if s.master == c.id { Ok(()) } else { Err(EACCES) }
}

fn need(a: &[u8], n: usize) -> Result<(), i64> {
    if a.len() < n { Err(EINVAL) } else { Ok(()) }
}

fn handle(c: &Client, nr: u64, a: &mut [u8]) -> Result<(), i64> {
    match nr {
        0x00 => {
            // DRM_IOCTL_VERSION
            need(a, 64)?;
            put_u32(a, 0, 1);
            put_u32(a, 4, 0);
            put_u32(a, 8, 0);
            give_string(a, 16, 24, "palladium")?;
            give_string(a, 32, 40, "20261202")?;
            give_string(a, 48, 56, "PalladiumOS DRM on the screen's framebuffer")?;
            Ok(())
        }
        0x01 => {
            // DRM_IOCTL_GET_UNIQUE: none
            need(a, 16)?;
            put_u64(a, 0, 0);
            Ok(())
        }
        0x02 => {
            // DRM_IOCTL_GET_MAGIC
            need(a, 4)?;
            put_u32(a, 0, c.id as u32);
            Ok(())
        }
        0x11 => Ok(()), // DRM_IOCTL_AUTH_MAGIC: everyone's authenticated
        0x2d => {
            // DRM_IOCTL_PRIME_HANDLE_TO_FD: a dumb buffer as a dma-buf file
            // (wlroots hands its buffers to the display side this way).
            need(a, 12)?;
            let handle = u32::from_le_bytes(a[0..4].try_into().unwrap());
            let flags = u32::from_le_bytes(a[4..8].try_into().unwrap());
            if !STATE.lock().buffers.contains_key(&handle) {
                return Err(ENOENT);
            }
            let fd = crate::vfs::new_dmabuf_fd(handle, flags & 0x80000 != 0)?; // DRM_CLOEXEC
            a[8..12].copy_from_slice(&(fd as i32).to_le_bytes());
            Ok(())
        }
        0x2e => {
            // DRM_IOCTL_PRIME_FD_TO_HANDLE: the buffer a dma-buf file is
            // (the same handle: every buffer is the device's).
            need(a, 12)?;
            let fd = i32::from_le_bytes(a[8..12].try_into().unwrap());
            let handle = crate::vfs::dmabuf_handle(fd)?;
            if !STATE.lock().buffers.contains_key(&handle) {
                return Err(ENOENT);
            }
            put_u32(a, 0, handle);
            Ok(())
        }
        0x09 => Ok(()), // DRM_IOCTL_GEM_CLOSE (dumb buffers go with DESTROY_DUMB)
        0x0c => {
            // DRM_IOCTL_GET_CAP
            need(a, 16)?;
            let value = match u64_at(a, 0) {
                0x1 => 1,         // DRM_CAP_DUMB_BUFFER
                0x2 => 0,         // DRM_CAP_VBLANK_HIGH_CRTC
                0x3 => 32,        // DRM_CAP_DUMB_PREFERRED_DEPTH
                0x4 => 0,         // DRM_CAP_DUMB_PREFER_SHADOW
                0x5 => 3,         // DRM_CAP_PRIME: import and export (dumb buffers as dma-bufs)
                0x6 => 1,         // DRM_CAP_TIMESTAMP_MONOTONIC
                0x7 => 0,         // DRM_CAP_ASYNC_PAGE_FLIP
                0x8 | 0x9 => 64,  // DRM_CAP_CURSOR_WIDTH, _HEIGHT
                0x10 => 0,        // DRM_CAP_ADDFB2_MODIFIERS
                0x11 => 0,        // DRM_CAP_PAGE_FLIP_TARGET
                0x12 => 1,        // DRM_CAP_CRTC_IN_VBLANK_EVENT
                0x13 => 0,        // DRM_CAP_SYNCOBJ
                _ => return Err(EINVAL),
            };
            put_u64(a, 8, value);
            Ok(())
        }
        0x0d => {
            // DRM_IOCTL_SET_CLIENT_CAP: universal planes (the primary plane
            // shows up); not stereo, atomic, aspect ratios... (programs fall
            // back to the legacy calls).
            need(a, 16)?;
            match (u64_at(a, 0), u64_at(a, 8)) {
                (2, v) => {
                    c.universal_planes.store(v != 0, core::sync::atomic::Ordering::SeqCst);
                    Ok(())
                }
                _ => Err(EINVAL),
            }
        }
        0x1e => {
            // DRM_IOCTL_SET_MASTER
            let mut s = STATE.lock();
            if s.master != 0 && s.master != c.id {
                return Err(crate::syscall::EBUSY);
            }
            s.master = c.id;
            Ok(())
        }
        0x1f => {
            // DRM_IOCTL_DROP_MASTER
            let mut s = STATE.lock();
            master(&s, c)?;
            s.master = 0;
            Ok(())
        }
        0x3a => {
            // DRM_IOCTL_WAIT_VBLANK: union drm_wait_vblank. The answer is
            // the frame now; with _DRM_VBLANK_EVENT, an event instead.
            need(a, 24)?;
            const EVENT: u32 = 0x0400_0000;
            let kind = u32_at(a, 0);
            let user_data = u64_at(a, 8);
            let (seq, ns) = {
                let s = STATE.lock();
                (s.sequence, now_ns())
            };
            if kind & EVENT != 0 {
                queue_event(c, vblank_event(DRM_EVENT_VBLANK, user_data, ns, seq));
            }
            put_u32(a, 0, kind & !EVENT);
            put_u32(a, 4, seq);
            put_u64(a, 8, ns / 1_000_000_000);
            put_u64(a, 16, ns % 1_000_000_000 / 1000);
            Ok(())
        }
        0xA0 => {
            // DRM_IOCTL_MODE_GETRESOURCES
            need(a, 64)?;
            let s = STATE.lock();
            let fbs: Vec<u32> = s.framebuffers.iter().filter(|(_, f)| f.owner == c.id).map(|(&id, _)| id).collect();
            drop(s);
            give_ids(u64_at(a, 0), u32_at(a, 32), &fbs)?;
            give_ids(u64_at(a, 8), u32_at(a, 36), &[CRTC])?;
            give_ids(u64_at(a, 16), u32_at(a, 40), &[CONNECTOR])?;
            give_ids(u64_at(a, 24), u32_at(a, 44), &[ENCODER])?;
            put_u32(a, 32, fbs.len() as u32);
            put_u32(a, 36, 1);
            put_u32(a, 40, 1);
            put_u32(a, 44, 1);
            let (w, h) = screen().map_or((1280, 720), |s| (s.1, s.2));
            put_u32(a, 48, 1);
            put_u32(a, 52, w);
            put_u32(a, 56, 1);
            put_u32(a, 60, h);
            Ok(())
        }
        0xA1 => {
            // DRM_IOCTL_MODE_GETCRTC: struct drm_mode_crtc
            need(a, 104)?;
            if u32_at(a, 12) != CRTC {
                return Err(ENOENT);
            }
            let shown = STATE.lock().shown;
            put_u32(a, 8, 0);
            put_u32(a, 16, shown);
            put_u32(a, 20, 0);
            put_u32(a, 24, 0);
            put_u32(a, 28, 0); // no gamma
            put_u32(a, 32, 1);
            a[36..104].copy_from_slice(&mode());
            Ok(())
        }
        0xA2 => {
            // DRM_IOCTL_MODE_SETCRTC: fb 0 turns it off (the console's back)
            need(a, 104)?;
            if u32_at(a, 12) != CRTC {
                return Err(ENOENT);
            }
            let fb_id = u32_at(a, 16);
            let mut s = STATE.lock();
            master(&s, c)?;
            if fb_id == 0 || u32_at(a, 32) == 0 {
                s.shown = 0;
                drop(s);
                release_screen(c.tgid);
                return Ok(());
            }
            let fb = *s.framebuffers.get(&fb_id).ok_or(ENOENT)?;
            let m = mode();
            if a[40..42] != m[4..6] || a[50..52] != m[14..16] {
                return Err(EINVAL); // (only the screen's size)
            }
            s.shown = fb_id;
            crate::vga_buffer::set_graphics(true, c.tgid);
            show(&mut s, &fb);
            Ok(())
        }
        0xA3 => cursor(c, a, false), // DRM_IOCTL_MODE_CURSOR
        0xBB => cursor(c, a, true),  // DRM_IOCTL_MODE_CURSOR2
        0xA4 | 0xA5 => Err(EINVAL), // GETGAMMA, SETGAMMA: no gamma
        0xA6 => {
            // DRM_IOCTL_MODE_GETENCODER
            need(a, 20)?;
            if u32_at(a, 0) != ENCODER {
                return Err(ENOENT);
            }
            put_u32(a, 4, 5); // DRM_MODE_ENCODER_VIRTUAL
            put_u32(a, 8, CRTC);
            put_u32(a, 12, 1); // possible CRTCs: the first
            put_u32(a, 16, 0);
            Ok(())
        }
        0xA7 => {
            // DRM_IOCTL_MODE_GETCONNECTOR: struct drm_mode_get_connector
            need(a, 80)?;
            if u32_at(a, 48) != CONNECTOR {
                return Err(ENOENT);
            }
            give_ids(u64_at(a, 0), u32_at(a, 40), &[ENCODER])?;
            let (modes_ptr, room) = (u64_at(a, 8), u32_at(a, 32));
            if modes_ptr != 0 && room >= 1 {
                let out = unsafe { user_slice_mut(modes_ptr, 68) }.ok_or(EFAULT)?;
                out.copy_from_slice(&mode());
            }
            put_u32(a, 32, 1); // modes
            put_u32(a, 36, 0); // properties
            put_u32(a, 40, 1); // encoders
            put_u32(a, 44, ENCODER);
            put_u32(a, 52, 15); // DRM_MODE_CONNECTOR_VIRTUAL
            put_u32(a, 56, 1);
            put_u32(a, 60, 1); // connected
            let (w, h) = screen().map_or((1280, 720), |s| (s.1, s.2));
            put_u32(a, 64, w * 254 / 960); // (96 dots per inch)
            put_u32(a, 68, h * 254 / 960);
            put_u32(a, 72, 1); // DRM_MODE_SUBPIXEL_UNKNOWN
            Ok(())
        }
        0xAA => {
            // DRM_IOCTL_MODE_GETPROPERTY: struct drm_mode_get_property. The
            // properties: the planes' "type", an immutable enum, and the
            // connector's "DPMS".
            need(a, 64)?;
            let (name, flags, enums): (&str, u32, &[(u64, &str)]) = match u32_at(a, 16) {
                PROP_TYPE => ("type", DRM_MODE_PROP_ENUM | DRM_MODE_PROP_IMMUTABLE, &[(0, "Overlay"), (1, "Primary"), (2, "Cursor")]),
                PROP_DPMS => ("DPMS", DRM_MODE_PROP_ENUM, &[(0, "On"), (1, "Standby"), (2, "Suspend"), (3, "Off")]),
                _ => return Err(ENOENT),
            };
            put_u32(a, 20, flags);
            a[24..56].fill(0);
            a[24..24 + name.len()].copy_from_slice(name.as_bytes());
            let (values_ptr, blobs_ptr) = (u64_at(a, 0), u64_at(a, 8));
            let (room_values, room_blobs) = (u32_at(a, 56), u32_at(a, 60));
            if values_ptr != 0 && room_values as usize >= enums.len() {
                let out = unsafe { user_slice_mut(values_ptr, 8 * enums.len() as u64) }.ok_or(EFAULT)?;
                for (i, (v, _)) in enums.iter().enumerate() {
                    out[8 * i..8 * i + 8].copy_from_slice(&v.to_le_bytes());
                }
            }
            if blobs_ptr != 0 && room_blobs as usize >= enums.len() {
                // struct drm_mode_property_enum: value, name[32]
                let out = unsafe { user_slice_mut(blobs_ptr, 40 * enums.len() as u64) }.ok_or(EFAULT)?;
                out.fill(0);
                for (i, (v, name)) in enums.iter().enumerate() {
                    out[40 * i..40 * i + 8].copy_from_slice(&v.to_le_bytes());
                    out[40 * i + 8..40 * i + 8 + name.len()].copy_from_slice(name.as_bytes());
                }
            }
            put_u32(a, 56, enums.len() as u32);
            put_u32(a, 60, enums.len() as u32);
            Ok(())
        }
        0xAB => {
            // DRM_IOCTL_MODE_SETPROPERTY (a connector's): value, prop_id,
            // connector_id. Only DPMS.
            need(a, 16)?;
            let (value, prop, conn) = (u64_at(a, 0), u32_at(a, 8), u32_at(a, 12));
            master(&STATE.lock(), c)?;
            if prop != PROP_DPMS || conn != CONNECTOR || value > 3 {
                return Err(EINVAL);
            }
            DPMS.store(value, core::sync::atomic::Ordering::Relaxed);
            Ok(())
        }
        0xBA => {
            // DRM_IOCTL_MODE_OBJ_SETPROPERTY: value, prop_id, obj_id, obj_type.
            need(a, 20)?;
            let (value, prop, obj) = (u64_at(a, 0), u32_at(a, 8), u32_at(a, 12));
            master(&STATE.lock(), c)?;
            if prop != PROP_DPMS || obj != CONNECTOR || value > 3 {
                return Err(EINVAL);
            }
            DPMS.store(value, core::sync::atomic::Ordering::Relaxed);
            Ok(())
        }
        0xAC => Err(EINVAL), // GETPROPBLOB: no blobs
        0xAD => {
            // DRM_IOCTL_MODE_GETFB: struct drm_mode_fb_cmd
            need(a, 28)?;
            let s = STATE.lock();
            let fb = s.framebuffers.get(&u32_at(a, 0)).ok_or(ENOENT)?;
            put_u32(a, 4, fb.width);
            put_u32(a, 8, fb.height);
            put_u32(a, 12, fb.pitch);
            put_u32(a, 16, 32);
            put_u32(a, 20, 24);
            put_u32(a, 24, if fb.owner == c.id { fb.handle } else { 0 });
            Ok(())
        }
        0xAE => {
            // DRM_IOCTL_MODE_ADDFB: struct drm_mode_fb_cmd (32 bits, depth 24 or 32)
            need(a, 28)?;
            let (w, h, pitch, bpp, depth, handle) = (u32_at(a, 4), u32_at(a, 8), u32_at(a, 12), u32_at(a, 16), u32_at(a, 20), u32_at(a, 24));
            if bpp != 32 || !(depth == 24 || depth == 32) {
                return Err(EINVAL);
            }
            let id = add_fb(c, handle, w, h, pitch, 0)?;
            put_u32(a, 0, id);
            Ok(())
        }
        0xB8 => {
            // DRM_IOCTL_MODE_ADDFB2: struct drm_mode_fb_cmd2 (one plane, no modifiers)
            need(a, 104)?;
            let (w, h, format, flags) = (u32_at(a, 4), u32_at(a, 8), u32_at(a, 12), u32_at(a, 16));
            if !(format == DRM_FORMAT_XRGB8888 || format == DRM_FORMAT_ARGB8888) || flags != 0 {
                return Err(EINVAL);
            }
            let id = add_fb(c, u32_at(a, 20), w, h, u32_at(a, 36), u32_at(a, 52))?;
            put_u32(a, 0, id);
            Ok(())
        }
        0xAF => {
            // DRM_IOCTL_MODE_RMFB (the fb id itself)
            need(a, 4)?;
            let id = u32_at(a, 0);
            let mut s = STATE.lock();
            match s.framebuffers.get(&id) {
                Some(f) if f.owner == c.id => {}
                _ => return Err(ENOENT),
            }
            s.framebuffers.remove(&id);
            if s.shown == id {
                s.shown = 0;
                drop(s);
                release_screen(c.tgid);
            }
            Ok(())
        }
        0xB0 => {
            // DRM_IOCTL_MODE_PAGE_FLIP: struct drm_mode_crtc_page_flip
            need(a, 24)?;
            if u32_at(a, 0) != CRTC {
                return Err(ENOENT);
            }
            let (fb_id, flags, user_data) = (u32_at(a, 4), u32_at(a, 8), u64_at(a, 16));
            {
                let s = STATE.lock();
                master(&s, c)?;
                if s.shown == 0 {
                    return Err(EINVAL); // (the CRTC is off)
                }
                if !s.framebuffers.contains_key(&fb_id) {
                    return Err(ENOENT);
                }
            }
            // At most 60 frames a second: wait for the next "vblank".
            let last = STATE.lock().last_frame_ns;
            let wait = (last + FRAME_NS).saturating_sub(now_ns());
            if wait > 0 && !crate::process::sleep_for_ns(wait) {
                return Err(EINTR);
            }
            let (seq, ns) = {
                let mut s = STATE.lock();
                let fb = *s.framebuffers.get(&fb_id).ok_or(ENOENT)?;
                s.shown = fb_id;
                show(&mut s, &fb);
                s.sequence = s.sequence.wrapping_add(1);
                s.last_frame_ns = now_ns();
                (s.sequence, s.last_frame_ns)
            };
            if flags & DRM_MODE_PAGE_FLIP_EVENT != 0 {
                queue_event(c, vblank_event(DRM_EVENT_FLIP_COMPLETE, user_data, ns, seq));
            }
            Ok(())
        }
        0xB1 => {
            // DRM_IOCTL_MODE_DIRTYFB: the shown framebuffer changed (the
            // whole of it is copied again)
            need(a, 24)?;
            let mut s = STATE.lock();
            let id = u32_at(a, 0);
            let fb = *s.framebuffers.get(&id).ok_or(ENOENT)?;
            if s.shown == id {
                show(&mut s, &fb);
            }
            Ok(())
        }
        0xB2 => {
            // DRM_IOCTL_MODE_CREATE_DUMB: struct drm_mode_create_dumb
            need(a, 32)?;
            let (h, w, bpp) = (u32_at(a, 0), u32_at(a, 4), u32_at(a, 8));
            if w == 0 || h == 0 || w > 8192 || h > 8192 || !(bpp == 32 || bpp == 24 || bpp == 16 || bpp == 8) {
                return Err(EINVAL);
            }
            let pitch = (w * bpp.div_ceil(8)).next_multiple_of(64);
            let bytes = pitch as usize * h as usize;
            let pages = bytes.div_ceil(4096);
            let mut s = STATE.lock();
            let phys = match s.spare.iter().position(|&(_, p)| p == pages) {
                Some(i) => s.spare.swap_remove(i).0,
                None => {
                    let frame = crate::memory::FRAME_ALLOCATOR.lock().as_mut().and_then(|f| f.allocate_contiguous(pages)).ok_or(ENOMEM)?;
                    frame.start_address().as_u64()
                }
            };
            unsafe { core::ptr::write_bytes(crate::memory::phys_to_virt(phys) as *mut u8, 0, pages * 4096) };
            let handle = s.next_handle;
            s.next_handle += 1;
            s.buffers.insert(handle, Buffer { phys, pages, resource: 0 });
            put_u32(a, 16, handle);
            put_u32(a, 20, pitch);
            put_u64(a, 24, (pages * 4096) as u64);
            Ok(())
        }
        0xB3 => {
            // DRM_IOCTL_MODE_MAP_DUMB: the offset to mmap (the handle in
            // its high bits)
            need(a, 16)?;
            let handle = u32_at(a, 0);
            if !STATE.lock().buffers.contains_key(&handle) {
                return Err(ENOENT);
            }
            put_u64(a, 8, u64::from(handle) << 32);
            Ok(())
        }
        0xB4 => {
            // DRM_IOCTL_MODE_DESTROY_DUMB
            need(a, 4)?;
            let mut s = STATE.lock();
            let b = s.buffers.remove(&u32_at(a, 0)).ok_or(ENOENT)?;
            if b.resource != 0 {
                crate::virtio_gpu::destroy_resource(b.resource);
            }
            s.spare.push((b.phys, b.pages));
            Ok(())
        }
        0xB5 => {
            // DRM_IOCTL_MODE_GETPLANERESOURCES: the primary plane, for
            // programs that asked for universal planes (as on Linux)
            need(a, 16)?;
            let planes = planes(c);
            give_ids(u64_at(a, 0), u32_at(a, 8), &planes)?;
            put_u32(a, 8, planes.len() as u32);
            Ok(())
        }
        0xB6 => {
            // DRM_IOCTL_MODE_GETPLANE: struct drm_mode_get_plane
            need(a, 32)?;
            let id = u32_at(a, 0);
            if !planes(c).contains(&id) {
                return Err(ENOENT);
            }
            let (active, fb, formats): (bool, u32, &[u32]) = {
                let s = STATE.lock();
                if id == PLANE {
                    (s.shown != 0, s.shown, &[DRM_FORMAT_XRGB8888, DRM_FORMAT_ARGB8888])
                } else {
                    (s.cursor_shown, 0, &[DRM_FORMAT_ARGB8888])
                }
            };
            put_u32(a, 4, if active { CRTC } else { 0 });
            put_u32(a, 8, fb);
            put_u32(a, 12, 1); // possible CRTCs
            put_u32(a, 16, 0);
            give_ids(u64_at(a, 24), u32_at(a, 20), formats)?;
            put_u32(a, 20, formats.len() as u32);
            Ok(())
        }
        0xB9 => {
            // DRM_IOCTL_MODE_OBJ_GETPROPERTIES: struct
            // drm_mode_obj_get_properties. The plane has its type
            // (Primary); nothing else has any.
            need(a, 32)?;
            let (obj, kind) = (u32_at(a, 20), u32_at(a, 24));
            // (Type 0, DRM_MODE_OBJECT_ANY: whatever object the id is, as
            // Linux takes it; wlroots asks so.)
            if (kind == DRM_MODE_OBJECT_PLANE || kind == 0) && (obj == PLANE || obj == CURSOR_PLANE) {
                let (props_ptr, values_ptr, room) = (u64_at(a, 0), u64_at(a, 8), u32_at(a, 16));
                if room >= 1 && props_ptr != 0 && values_ptr != 0 {
                    give_ids(props_ptr, room, &[PROP_TYPE])?;
                    let out = unsafe { user_slice_mut(values_ptr, 8) }.ok_or(EFAULT)?;
                    let kind: u64 = if obj == PLANE { 1 } else { 2 }; // Primary, Cursor
                    out.copy_from_slice(&kind.to_le_bytes());
                }
                put_u32(a, 16, 1);
            } else if (kind == DRM_MODE_OBJECT_CONNECTOR || kind == 0) && obj == CONNECTOR {
                let (props_ptr, values_ptr, room) = (u64_at(a, 0), u64_at(a, 8), u32_at(a, 16));
                if room >= 1 && props_ptr != 0 && values_ptr != 0 {
                    give_ids(props_ptr, room, &[PROP_DPMS])?;
                    let out = unsafe { user_slice_mut(values_ptr, 8) }.ok_or(EFAULT)?;
                    out.copy_from_slice(&DPMS.load(core::sync::atomic::Ordering::Relaxed).to_le_bytes());
                }
                put_u32(a, 16, 1);
            } else {
                put_u32(a, 16, 0);
            }
            Ok(())
        }
        _ => Err(EINVAL),
    }
}

fn add_fb(c: &Client, handle: u32, w: u32, h: u32, pitch: u32, offset: u32) -> Result<u32, i64> {
    let mut s = STATE.lock();
    let b = *s.buffers.get(&handle).ok_or(ENOENT)?;
    if w == 0 || h == 0 || pitch < w * 4 || offset as u64 + pitch as u64 * h as u64 > (b.pages * 4096) as u64 {
        return Err(EINVAL);
    }
    if s.framebuffers.len() >= 256 {
        return Err(ENOSPC);
    }
    let id = s.next_fb;
    s.next_fb += 1;
    s.framebuffers.insert(id, Framebuffer { handle, width: w, height: h, pitch, offset, owner: c.id });
    Ok(id)
}

/// /sys entries, as Linux's (what libudev and Weston look for):
/// /sys/devices/virtual/drm/card0 (dev, uevent with DEVNAME=dri/card0 and
/// DEVTYPE=drm_minor) with its connector card0-Virtual-1 in it, and
/// /sys/class/drm/card0 and /sys/dev/char/226:0 pointing at it, and its
/// device, /sys/devices/platform/simple-framebuffer.0.
pub fn populate_sysfs() {
    use crate::filesystem::{make_dir, write_file};
    if !present() {
        return;
    }
    let card = "/sys/devices/virtual/drm/card0";
    let conn = "/sys/devices/virtual/drm/card0/card0-Virtual-1";
    for d in ["/sys/devices/virtual", "/sys/devices/virtual/drm", card, conn, "/sys/class", "/sys/class/drm", "/sys/dev", "/sys/dev/char"] {
        let _ = make_dir(d);
    }
    let _ = write_file(&alloc::format!("{card}/dev"), "226:0\n");
    let _ = write_file(&alloc::format!("{card}/uevent"), "MAJOR=226\nMINOR=0\nDEVNAME=dri/card0\nDEVTYPE=drm_minor\n");
    let _ = write_file(&alloc::format!("{conn}/status"), "connected\n");
    let _ = write_file(&alloc::format!("{conn}/enabled"), "enabled\n");
    let (w, h) = screen().map_or((1280, 720), |s| (s.1, s.2));
    let _ = write_file(&alloc::format!("{conn}/modes"), &alloc::format!("{w}x{h}\n"));
    let _ = write_file(&alloc::format!("{conn}/uevent"), "DEVTYPE=drm_connector\n");
    let _ = crate::mounts::symlink("../../../../class/drm", &alloc::format!("{card}/subsystem"));
    let _ = crate::mounts::symlink("../../../../../class/drm", &alloc::format!("{conn}/subsystem"));
    let _ = crate::mounts::symlink("../../devices/virtual/drm/card0", "/sys/class/drm/card0");
    let _ = crate::mounts::symlink("../../devices/virtual/drm/card0/card0-Virtual-1", "/sys/class/drm/card0-Virtual-1");
    let _ = crate::mounts::symlink("../../devices/virtual/drm/card0", "/sys/dev/char/226:0");
    // The device the card belongs to, as Linux's simpledrm shows it (a
    // platform device, simple-framebuffer.0, with drm/card0 in it): libdrm
    // finds a DRM file's node name there (drmGetDeviceNameFromFd2, which
    // wlroots calls), and the bus from its subsystem and uevent.
    let fb = "/sys/devices/platform/simple-framebuffer.0";
    for d in ["/sys/devices/platform", fb, "/sys/bus", "/sys/bus/platform", "/sys/bus/platform/devices"] {
        let _ = make_dir(d);
    }
    let _ = make_dir(&alloc::format!("{fb}/drm"));
    let _ = crate::mounts::symlink("../../../virtual/drm/card0", &alloc::format!("{fb}/drm/card0"));
    let _ = crate::mounts::symlink("../../../platform/simple-framebuffer.0", &alloc::format!("{card}/device"));
    let _ = crate::mounts::symlink("../../../bus/platform", &alloc::format!("{fb}/subsystem"));
    let _ = crate::mounts::symlink("../../../devices/platform/simple-framebuffer.0", "/sys/bus/platform/devices/simple-framebuffer.0");
    let _ = write_file(
        &alloc::format!("{fb}/uevent"),
        "DRIVER=simple-framebuffer\nOF_FULLNAME=/framebuffer\nOF_COMPATIBLE_0=simple-framebuffer\nOF_COMPATIBLE_N=1\nMODALIAS=platform:simple-framebuffer\n",
    );
}

/// Frames shown by page flips so far (the vblank sequence), for tests.
pub fn frames() -> u32 {
    STATE.lock().sequence
}

/// Is a framebuffer on the screen (a compositor has it)?
pub fn showing() -> bool {
    STATE.lock().shown != 0
}

/// Linux's device number of /dev/dri/card0: 226, 0.
pub fn rdev() -> u64 {
    226 << 8
}
