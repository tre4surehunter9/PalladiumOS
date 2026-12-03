// Copyright (c) 2026 tre4surehunter9
//! evdev: /dev/input/event0, event1, event2, Linux's input event interface,
//! which libinput (and so Wayland compositors), SDL, evtest and most
//! modern programs read instead of /dev/input/mice.
//!
//! Three devices, each fed by every driver of its kind:
//! * event0, the keyboard: PS/2, USB and virtio keyboards (always there)
//! * event1, the mouse: relative moves from PS/2, USB and virtio mice
//! * event2, the tablet: absolute positions from USB and virtio tablets
//!   (QEMU's pointer that follows yours), in screen pixels
//!
//! Reading gives struct input_event (24 bytes: a timeval, type, code,
//! value), groups of them ended by EV_SYN. Each open file has its own
//! queue, so every reader sees every event; one that falls behind gets
//! SYN_DROPPED and the newest events, as on Linux. The ioctls tell
//! programs what a device is and can send (EVIOCGNAME, EVIOCGBIT,
//! EVIOCGABS...), which keys are down (EVIOCGKEY), and let one take the
//! device for itself (EVIOCGRAB: a grabbed keyboard's keys don't reach
//! the console either) or pick its clock (EVIOCSCLOCKID).
//!
//! Events come from interrupt handlers and the timer, so nothing here
//! allocates or waits: the queues are fixed, and their readers turn
//! interrupts off while they hold one.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts::without_interrupts;

use crate::syscall::{user_slice, user_slice_mut, EAGAIN, EBUSY, EFAULT, EINTR, EINVAL, EMFILE, ENODEV, ENOENT};

pub const KEYBOARD: usize = 0;
pub const MOUSE: usize = 1;
pub const TABLET: usize = 2;
pub const DEVICES: usize = 3;

pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_REL: u16 = 0x02;
pub const EV_ABS: u16 = 0x03;
pub const EV_MSC: u16 = 0x04;
pub const EV_LED: u16 = 0x11;
pub const EV_REP: u16 = 0x14;
pub const SYN_REPORT: u16 = 0;
pub const SYN_DROPPED: u16 = 3;
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_WHEEL: u16 = 0x08;
pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;
const KEY_PAUSE: u16 = 119;
const LED_NUML: u16 = 0;
const LED_CAPSL: u16 = 1;
const LED_SCROLLL: u16 = 2;
const MSC_SCAN: u16 = 4;
/// Linux's KEY_MAX + 1: the key bitmaps' size in bits.
const KEY_BITS: usize = 0x300;
/// struct input_event on x86_64.
pub const EVENT_SIZE: usize = 24;

const BUS_I8042: u16 = 0x11;
const BUS_USB: u16 = 0x03;

/// Readers at once (open files on any of the devices).
const MAX_CLIENTS: usize = 16;
/// Events each one's queue holds.
const QUEUE: usize = 256;

#[derive(Clone, Copy)]
struct Event {
    /// When, in nanoseconds since boot (process::clock_ns).
    ns: u64,
    ty: u16,
    code: u16,
    value: i32,
}

const NO_EVENT: Event = Event { ns: 0, ty: 0, code: 0, value: 0 };

struct Queue {
    used: bool,
    dev: usize,
    /// EVIOCSCLOCKID: CLOCK_REALTIME (Linux's default) or the time since
    /// boot (CLOCK_MONOTONIC, CLOCK_BOOTTIME: what libinput asks for).
    realtime: bool,
    /// EVIOCREVOKE: reads fail from now on.
    revoked: bool,
    head: usize,
    len: usize,
    events: [Event; QUEUE],
}

impl Queue {
    const EMPTY: Queue = Queue { used: false, dev: 0, realtime: true, revoked: false, head: 0, len: 0, events: [NO_EVENT; QUEUE] };

    fn push(&mut self, e: Event) {
        let i = (self.head + self.len) % QUEUE;
        self.events[i] = e;
        self.len += 1;
    }

    fn pop(&mut self) -> Option<Event> {
        if self.len == 0 {
            return None;
        }
        let e = self.events[self.head];
        self.head = (self.head + 1) % QUEUE;
        self.len -= 1;
        Some(e)
    }
}

static QUEUES: [Mutex<Queue>; MAX_CLIENTS] = [const { Mutex::new(Queue::EMPTY) }; MAX_CLIENTS];

/// Which devices exist: the keyboard always (QEMU and PCs have a PS/2 one,
/// or USB keyboards appear as one), the others when a driver found one.
static PRESENT: [AtomicBool; DEVICES] = [AtomicBool::new(true), AtomicBool::new(false), AtomicBool::new(false)];
/// EVIOCGRAB: the queue (+ 1) that has each device to itself, or 0.
static GRAB: [AtomicUsize; DEVICES] = [const { AtomicUsize::new(0) }; DEVICES];

/// What the devices are doing now: keys and buttons down, where the
/// tablet's pointer is.
struct State {
    keys: [[u64; KEY_BITS / 64]; DEVICES],
    abs: (i32, i32),
}

static STATE: Mutex<State> = Mutex::new(State { keys: [[0; KEY_BITS / 64]; DEVICES], abs: (0, 0) });

/// A driver found a mouse or tablet (at boot, before programs look).
pub fn register(dev: usize) {
    PRESENT[dev].store(true, Ordering::SeqCst);
}

pub fn present(dev: usize) -> bool {
    dev < DEVICES && PRESENT[dev].load(Ordering::SeqCst)
}

fn bit(map: &[u64], n: usize) -> bool {
    map[n / 64] >> (n % 64) & 1 != 0
}

fn set_bit(map: &mut [u64], n: usize, on: bool) {
    if on {
        map[n / 64] |= 1 << (n % 64);
    } else {
        map[n / 64] &= !(1 << (n % 64));
    }
}

/// Give a group of events (an EV_SYN is added) to every reader of `dev`.
/// Called from interrupt handlers and the timer: no allocation.
fn send(dev: usize, events: &[(u16, u16, i32)]) {
    if events.is_empty() {
        return;
    }
    let ns = crate::process::clock_ns();
    let grab = GRAB[dev].load(Ordering::SeqCst);
    let mut any = false;
    for (i, q) in QUEUES.iter().enumerate() {
        let mut q = q.lock();
        if !q.used || q.dev != dev || q.revoked || (grab != 0 && grab != i + 1) {
            continue;
        }
        if q.len + events.len() + 1 > QUEUE {
            // Fallen behind: what's queued goes, and the reader is told
            // (it then asks for the state again, as libevdev does).
            q.head = 0;
            q.len = 0;
            q.push(Event { ns, ty: EV_SYN, code: SYN_DROPPED, value: 0 });
        }
        for &(ty, code, value) in events {
            q.push(Event { ns, ty, code, value });
        }
        q.push(Event { ns, ty: EV_SYN, code: SYN_REPORT, value: 0 });
        any = true;
    }
    if any {
        crate::task::keyboard::note_arrival(); // (wakes readers)
    }
}

/// A key (a Linux key code) pressed or released on any keyboard. Returns
/// whether a program has grabbed the keyboard (the console shouldn't get
/// the key then).
pub fn key(code: u16, press: bool) -> bool {
    if code == 0 || code as usize >= KEY_BITS {
        return grabbed(KEYBOARD);
    }
    // Pressed again while down is the key repeating (2), as on Linux.
    let value = {
        let mut s = STATE.lock();
        let was = bit(&s.keys[KEYBOARD], code as usize);
        set_bit(&mut s.keys[KEYBOARD], code as usize, press);
        match (press, was) {
            (true, true) => 2,
            (true, false) => 1,
            (false, _) => 0,
        }
    };
    send(KEYBOARD, &[(EV_KEY, code, value)]);
    grabbed(KEYBOARD)
}

fn grabbed(dev: usize) -> bool {
    GRAB[dev].load(Ordering::SeqCst) != 0
}

/// PS/2 set 1 scancode (0xE0xx: an extended key) -> Linux key code: the
/// codes 1..88 are the same numbers.
pub fn keycode(scancode: u16) -> u16 {
    match scancode {
        1..=88 => scancode,
        0xE01C => 96,  // keypad Enter
        0xE01D => 97,  // right Ctrl
        0xE020 => 113, // Mute
        0xE02E => 114, // Volume Down
        0xE030 => 115, // Volume Up
        0xE035 => 98,  // keypad /
        0xE037 => 99,  // Print Screen
        0xE038 => 100, // right Alt
        0xE047 => 102, // Home
        0xE048 => 103, // Up
        0xE049 => 104, // Page Up
        0xE04B => 105, // Left
        0xE04D => 106, // Right
        0xE04F => 107, // End
        0xE050 => 108, // Down
        0xE051 => 109, // Page Down
        0xE052 => 110, // Insert
        0xE053 => 111, // Delete
        0xE05B => 125, // left Windows key
        0xE05C => 126, // right Windows key
        0xE05D => 127, // Menu
        _ => 0,
    }
}

/// From the USB and virtio keyboards: a key as a set 1 scancode.
pub fn scancode(code: u16, press: bool) -> bool {
    key(keycode(code), press)
}

/// The PS/2 keyboard's bytes: 0xE0 starts an extended key, 0xE1 the Pause
/// key's six bytes (which have no release).
static PS2_STATE: AtomicU8 = AtomicU8::new(0);

/// From the keyboard interrupt: a byte from the PS/2 keyboard.
pub fn ps2_byte(b: u8) -> bool {
    let state = PS2_STATE.load(Ordering::Relaxed);
    if state >= 2 {
        // Inside Pause's sequence (E1 1D 45 E1 9D C5): 5 more bytes.
        PS2_STATE.store(if state == 6 { 0 } else { state + 1 }, Ordering::Relaxed);
        return grabbed(KEYBOARD);
    }
    match b {
        0xE0 => {
            PS2_STATE.store(1, Ordering::Relaxed);
            grabbed(KEYBOARD)
        }
        0xE1 => {
            PS2_STATE.store(2, Ordering::Relaxed);
            key(KEY_PAUSE, true);
            key(KEY_PAUSE, false)
        }
        // Acknowledgments, resend requests, echoes and errors, not keys.
        // (Not 0xAA, the self-test reply: it's also Left Shift's release.)
        0xFA | 0xFE | 0xEE | 0x00 | 0xFF => grabbed(KEYBOARD),
        _ => {
            PS2_STATE.store(0, Ordering::Relaxed);
            let code = u16::from(b & 0x7f);
            // 0xE0 0x2A / 0xE0 0x36: "fake shifts" around some extended
            // keys, not keys of their own.
            if state == 1 && (code == 0x2A || code == 0x36) {
                return grabbed(KEYBOARD);
            }
            let sc = if state == 1 { 0xE000 | code } else { code };
            key(keycode(sc), b & 0x80 == 0)
        }
    }
}

/// The buttons' changes (bit 0 left, 1 right, 2 middle) as EV_KEY events.
fn buttons(dev: usize, buttons: u8, out: &mut [(u16, u16, i32); 8], n: &mut usize) {
    let mut s = STATE.lock();
    for (bit_no, code) in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE].into_iter().enumerate() {
        let down = buttons >> bit_no & 1 != 0;
        if bit(&s.keys[dev], code as usize) != down {
            set_bit(&mut s.keys[dev], code as usize, down);
            out[*n] = (EV_KEY, code, down as i32);
            *n += 1;
        }
    }
}

/// A mouse moved: buttons (bit 0 left, 1 right, 2 middle), right and down,
/// and the wheel (up: positive).
pub fn rel(btns: u8, dx: i32, dy: i32, wheel: i32) {
    if !present(MOUSE) {
        return;
    }
    let mut ev = [(0, 0, 0); 8];
    let mut n = 0;
    if dx != 0 {
        ev[n] = (EV_REL, REL_X, dx);
        n += 1;
    }
    if dy != 0 {
        ev[n] = (EV_REL, REL_Y, dy);
        n += 1;
    }
    if wheel != 0 {
        ev[n] = (EV_REL, REL_WHEEL, wheel);
        n += 1;
    }
    buttons(MOUSE, btns, &mut ev, &mut n);
    send(MOUSE, &ev[..n]);
}

/// A tablet's pointer is at (x, y) on the screen, with buttons. (Its
/// wheel isn't sent: see capabilities. /dev/input/mice still has it.)
pub fn abs(x: i32, y: i32, btns: u8, wheel: i32) {
    if !present(TABLET) {
        return;
    }
    let mut ev = [(0, 0, 0); 8];
    let mut n = 0;
    {
        let mut s = STATE.lock();
        if s.abs.0 != x {
            ev[n] = (EV_ABS, ABS_X, x);
            n += 1;
        }
        if s.abs.1 != y {
            ev[n] = (EV_ABS, ABS_Y, y);
            n += 1;
        }
        s.abs = (x, y);
    }
    let _ = wheel;
    buttons(TABLET, btns, &mut ev, &mut n);
    send(TABLET, &ev[..n]);
}

/// The screen's size: the tablet's range.
fn screen() -> (i32, i32) {
    crate::vga_buffer::framebuffer().map_or((1280, 720), |f| (f.2 as i32, f.3 as i32))
}

// ---- What each device is ----

pub fn name(dev: usize) -> &'static str {
    match dev {
        KEYBOARD => "PalladiumOS Keyboard",
        MOUSE => "PalladiumOS Mouse",
        _ => "PalladiumOS Tablet",
    }
}

/// struct input_id: bus, vendor, product, version.
fn id(dev: usize) -> [u16; 4] {
    match dev {
        KEYBOARD => [BUS_I8042, 0x0001, 0x0001, 0xab41],
        MOUSE => [BUS_I8042, 0x0002, 0x0001, 0x0000],
        _ => [BUS_USB, 0x0627, 0x0001, 0x0001], // (QEMU's tablet's ids)
    }
}

/// Every key code the keyboard sends.
fn keyboard_keys() -> impl Iterator<Item = u16> {
    (1u16..=88).chain(96..=111).chain(113..=115).chain(core::iter::once(KEY_PAUSE)).chain(125..=127)
}

/// The bitmap of what `dev` sends of event type `ev` (0: the types
/// themselves), in Linux's byte order; returns its length in bytes.
fn capabilities(dev: usize, ev: u16, out: &mut [u8; KEY_BITS / 8]) -> usize {
    out.fill(0);
    let mut set = |n: u16| out[n as usize / 8] |= 1 << (n % 8);
    let pointer = [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE];
    match (dev, ev) {
        (KEYBOARD, 0) => [EV_SYN, EV_KEY, EV_MSC, EV_LED, EV_REP].into_iter().for_each(&mut set),
        (MOUSE, 0) => [EV_SYN, EV_KEY, EV_REL].into_iter().for_each(&mut set),
        // (No wheel on the tablet: with EV_REL, libudev-zero takes it for a
        // mouse without X and Y moves, and libinput leaves it out.)
        (TABLET, 0) => [EV_SYN, EV_KEY, EV_ABS].into_iter().for_each(&mut set),
        (KEYBOARD, EV_KEY) => keyboard_keys().for_each(&mut set),
        (KEYBOARD, EV_MSC) => set(MSC_SCAN),
        (KEYBOARD, EV_LED) => [LED_NUML, LED_CAPSL, LED_SCROLLL].into_iter().for_each(&mut set),
        (MOUSE | TABLET, EV_KEY) => pointer.into_iter().for_each(&mut set),
        (MOUSE, EV_REL) => [REL_X, REL_Y, REL_WHEEL].into_iter().for_each(&mut set),
        (TABLET, EV_ABS) => [ABS_X, ABS_Y].into_iter().for_each(&mut set),
        _ => {}
    }
    // Each type's bitmap is as long as Linux's (its _MAX + 1 bits, in
    // whole longs): programs pass buffers of that size.
    match ev {
        0 => 8,               // EV_MAX 0x1f
        EV_KEY => KEY_BITS / 8, // KEY_MAX 0x2ff
        EV_REL | EV_LED => 8, // REL_MAX, LED_MAX 0x0f
        EV_ABS => 8,          // ABS_MAX 0x3f
        EV_MSC => 8,          // MSC_MAX 0x07
        0x12 => 8,            // EV_SND
        0x15 => 16,           // EV_FF: FF_MAX 0x7f
        0x05 => 8,            // EV_SW: SW_MAX 0x10
        _ => 0,
    }
}

/// /proc/bus/input/devices: the devices, as Linux lists them.
pub fn proc_devices() -> alloc::string::String {
    use core::fmt::Write;
    let mut s = alloc::string::String::new();
    for dev in (0..DEVICES).filter(|&d| present(d)) {
        let [bus, vendor, product, version] = id(dev);
        let _ = writeln!(s, "I: Bus={bus:04x} Vendor={vendor:04x} Product={product:04x} Version={version:04x}");
        let _ = writeln!(s, "N: Name=\"{}\"", name(dev));
        let _ = writeln!(s, "P: Phys=palladium/input{dev}");
        let _ = writeln!(s, "S: Sysfs=/devices/virtual/input/input{dev}");
        let _ = writeln!(s, "U: Uniq=");
        let handlers = match dev {
            KEYBOARD => alloc::format!("sysrq kbd event{dev} "),
            _ => alloc::format!("mouse0 event{dev} "),
        };
        let _ = writeln!(s, "H: Handlers={handlers}");
        for (label, ev) in [("EV", 0), ("KEY", EV_KEY), ("REL", EV_REL), ("ABS", EV_ABS), ("MSC", EV_MSC), ("LED", EV_LED)] {
            if ev != 0 && !bit_set(&capabilities_types(dev), ev) {
                continue;
            }
            let _ = writeln!(s, "B: {label}={}", capability_string(dev, ev));
        }
        let _ = writeln!(s);
    }
    s
}

/// A capability bitmap as Linux prints it (/proc/bus/input/devices,
/// /sys/class/input/inputN/capabilities/*): longs in hex, highest first,
/// leading zero longs left out.
fn capability_string(dev: usize, ev: u16) -> alloc::string::String {
    use core::fmt::Write;
    let mut buf = [0u8; KEY_BITS / 8];
    let len = capabilities(dev, ev, &mut buf);
    let longs: alloc::vec::Vec<u64> =
        buf[..len.max(8)].chunks(8).map(|c| c.iter().rev().fold(0u64, |a, &b| a << 8 | u64::from(b))).collect();
    let top = longs.iter().rposition(|&l| l != 0).unwrap_or(0);
    let mut s = alloc::string::String::new();
    for (i, l) in longs[..=top].iter().rev().enumerate() {
        let _ = if i > 0 { write!(s, " {l:x}") } else { write!(s, "{l:x}") };
    }
    s
}

/// /sys entries for the devices, as Linux's (what libudev and libinput
/// read): /sys/devices/virtual/input/inputN (name, phys, id/, capabilities/,
/// properties, uevent) with eventN in it (dev, uevent: MAJOR, MINOR,
/// DEVNAME), /sys/class/input/{inputN,eventN} and /sys/dev/char/13:6N
/// pointing at them.
pub fn populate_sysfs() {
    use crate::filesystem::{make_dir, write_file};
    use alloc::format;
    // (/sys/dev/block too, if empty: libudev-zero gives up without it.)
    for d in ["/sys/devices/virtual", "/sys/devices/virtual/input", "/sys/class", "/sys/class/input", "/sys/dev", "/sys/dev/char", "/sys/dev/block"] {
        let _ = make_dir(d);
    }
    for dev in (0..DEVICES).filter(|&d| present(d)) {
        let input = format!("/sys/devices/virtual/input/input{dev}");
        let event = format!("{input}/event{dev}");
        for d in [&input, &format!("{input}/id"), &format!("{input}/capabilities"), &event] {
            let _ = make_dir(d);
        }
        let [bus, vendor, product, version] = id(dev);
        let _ = write_file(&format!("{input}/name"), &format!("{}\n", name(dev)));
        let _ = write_file(&format!("{input}/phys"), &format!("palladium/input{dev}\n"));
        let _ = write_file(&format!("{input}/uniq"), "\n");
        let _ = write_file(&format!("{input}/properties"), "0\n");
        for (file, v) in [("bustype", bus), ("vendor", vendor), ("product", product), ("version", version)] {
            let _ = write_file(&format!("{input}/id/{file}"), &format!("{v:04x}\n"));
        }
        let mut uevent = format!(
            "PRODUCT={bus:x}/{vendor:x}/{product:x}/{version:x}\nNAME=\"{}\"\nPHYS=\"palladium/input{dev}\"\nPROP=0\n",
            name(dev)
        );
        for (file, label, ev) in [("ev", "EV", 0), ("key", "KEY", EV_KEY), ("rel", "REL", EV_REL), ("abs", "ABS", EV_ABS), ("msc", "MSC", EV_MSC), ("led", "LED", EV_LED), ("sw", "SW", 0x05), ("ff", "FF", 0x15), ("snd", "SND", 0x12)] {
            let caps = capability_string(dev, ev);
            let _ = write_file(&format!("{input}/capabilities/{file}"), &format!("{caps}\n"));
            if (ev == 0 || bit_set(&capabilities_types(dev), ev)) && caps != "0" {
                uevent.push_str(&format!("{label}={caps}\n"));
            }
        }
        let _ = write_file(&format!("{input}/uevent"), &uevent);
        let minor = 64 + dev;
        let _ = write_file(&format!("{event}/dev"), &format!("13:{minor}\n"));
        let _ = write_file(&format!("{event}/uevent"), &format!("MAJOR=13\nMINOR={minor}\nDEVNAME=input/event{dev}\n"));
        let _ = crate::mounts::symlink("../../../../class/input", &format!("{input}/subsystem"));
        let _ = crate::mounts::symlink("../../../../../class/input", &format!("{event}/subsystem"));
        let _ = crate::mounts::symlink("..", &format!("{event}/device"));
        let _ = crate::mounts::symlink(&format!("../../devices/virtual/input/input{dev}"), &format!("/sys/class/input/input{dev}"));
        let _ = crate::mounts::symlink(&format!("../../devices/virtual/input/input{dev}/event{dev}"), &format!("/sys/class/input/event{dev}"));
        let _ = crate::mounts::symlink(&format!("../../devices/virtual/input/input{dev}/event{dev}"), &format!("/sys/dev/char/13:{minor}"));
    }
}

fn capabilities_types(dev: usize) -> [u8; KEY_BITS / 8] {
    let mut b = [0u8; KEY_BITS / 8];
    capabilities(dev, 0, &mut b);
    b
}

fn bit_set(map: &[u8], n: u16) -> bool {
    map[n as usize / 8] >> (n % 8) & 1 != 0
}

// ---- Open files ----

/// An open /dev/input/eventN: its queue.
pub struct Client {
    queue: usize,
    dev: usize,
}

impl Client {
    pub fn device(&self) -> usize {
        self.dev
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = GRAB[self.dev].compare_exchange(self.queue + 1, 0, Ordering::SeqCst, Ordering::SeqCst);
        without_interrupts(|| {
            let mut q = QUEUES[self.queue].lock();
            *q = Queue::EMPTY;
        });
    }
}

/// open("/dev/input/eventN")
pub fn open(dev: usize) -> Result<Arc<Client>, i64> {
    if !present(dev) {
        return Err(ENODEV);
    }
    without_interrupts(|| {
        for (i, q) in QUEUES.iter().enumerate() {
            let mut q = q.lock();
            if !q.used {
                *q = Queue::EMPTY;
                q.used = true;
                q.dev = dev;
                return Ok(Arc::new(Client { queue: i, dev }));
            }
        }
        Err(EMFILE)
    })
}

/// Whether events are waiting (poll).
pub fn readable(c: &Client) -> bool {
    without_interrupts(|| {
        let q = QUEUES[c.queue].lock();
        q.len > 0 || q.revoked
    })
}

/// read(): whole events, waiting for some unless non-blocking.
pub fn read(c: &Client, buf: &mut [u8], nonblocking: bool) -> i64 {
    if buf.len() < EVENT_SIZE {
        return -EINVAL;
    }
    loop {
        let (n, revoked) = without_interrupts(|| {
            let mut q = QUEUES[c.queue].lock();
            if q.revoked {
                return (0, true);
            }
            let realtime = q.realtime;
            let mut n = 0;
            while n + EVENT_SIZE <= buf.len() {
                let Some(e) = q.pop() else { break };
                buf[n..n + EVENT_SIZE].copy_from_slice(&encode(e, realtime));
                n += EVENT_SIZE;
            }
            (n, false)
        });
        if revoked {
            return -ENODEV;
        }
        if n > 0 {
            return n as i64;
        }
        if nonblocking {
            return -EAGAIN;
        }
        if crate::process::signal_pending() {
            return -EINTR;
        }
        crate::process::block_on(crate::process::CONSOLE_KEY);
    }
}

/// struct input_event: the time (seconds, microseconds), type, code, value.
fn encode(e: Event, realtime: bool) -> [u8; EVENT_SIZE] {
    let ns = if realtime {
        // (The date's offset from the time since boot.)
        e.ns + crate::rtc::now_ns().saturating_sub(crate::process::clock_ns())
    } else {
        e.ns
    };
    let mut out = [0u8; EVENT_SIZE];
    out[0..8].copy_from_slice(&((ns / 1_000_000_000) as i64).to_le_bytes());
    out[8..16].copy_from_slice(&((ns % 1_000_000_000 / 1000) as i64).to_le_bytes());
    out[16..18].copy_from_slice(&e.ty.to_le_bytes());
    out[18..20].copy_from_slice(&e.code.to_le_bytes());
    out[20..24].copy_from_slice(&e.value.to_le_bytes());
    out
}

/// write(): programs may send events to a device (to set its LEDs, say):
/// taken and ignored.
pub fn write(bytes: &[u8]) -> i64 {
    if bytes.len() < EVENT_SIZE {
        return -EINVAL;
    }
    (bytes.len() / EVENT_SIZE * EVENT_SIZE) as i64
}

/// Copy `data` (at most the caller's `size`) out: ioctls that return
/// variable-length data (names, bitmaps) give the length copied.
fn give(arg: u64, size: usize, data: &[u8]) -> i64 {
    let n = size.min(data.len());
    let Some(out) = (unsafe { user_slice_mut(arg, n as u64) }) else { return -EFAULT };
    out.copy_from_slice(&data[..n]);
    n as i64
}

/// Copy a fixed-size struct out: those ioctls return 0.
fn give_fixed(arg: u64, data: &[u8]) -> i64 {
    let r = give(arg, data.len(), data);
    if r < 0 { r } else { 0 }
}

/// The EVIOC* ioctls ('E'). Others: None.
pub fn ioctl(c: &Client, request: u64, arg: u64) -> Option<i64> {
    if (request >> 8) & 0xff != u64::from(b'E') {
        return None;
    }
    let nr = request & 0xff;
    let size = ((request >> 16) & 0x3fff) as usize;
    let write_dir = request >> 30 == 1; // _IOW: the program gives data
    let dev = c.dev;
    let r = match nr {
        0x01 => give_fixed(arg, &0x0001_0001i32.to_le_bytes()), // EVIOCGVERSION
        0x02 => {
            // EVIOCGID
            let mut b = [0u8; 8];
            for (i, v) in id(dev).iter().enumerate() {
                b[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
            }
            give_fixed(arg, &b)
        }
        // EVIOCGREP / EVIOCSREP: the keyboard's repeat delay and rate (ms).
        0x03 if dev != KEYBOARD => -EINVAL,
        0x03 if write_dir => 0,
        0x03 => {
            let mut b = [0u8; 8];
            b[0..4].copy_from_slice(&250u32.to_le_bytes());
            b[4..8].copy_from_slice(&33u32.to_le_bytes());
            give_fixed(arg, &b)
        }
        0x06 | 0x07 => {
            // EVIOCGNAME, EVIOCGPHYS (with the terminating NUL)
            let mut s = alloc::vec::Vec::new();
            if nr == 0x06 {
                s.extend_from_slice(name(dev).as_bytes());
            } else {
                s.extend_from_slice(alloc::format!("palladium/input{dev}").as_bytes());
            }
            s.push(0);
            give(arg, size, &s)
        }
        0x08 => -ENOENT, // EVIOCGUNIQ: none
        0x09 => give(arg, size, &[0u8; 4]), // EVIOCGPROP: no properties
        0x18 => {
            // EVIOCGKEY: the keys and buttons down
            let keys = without_interrupts(|| STATE.lock().keys[dev]);
            let mut b = [0u8; KEY_BITS / 8];
            for (i, l) in keys.iter().enumerate() {
                b[8 * i..8 * i + 8].copy_from_slice(&l.to_le_bytes());
            }
            give(arg, size, &b)
        }
        // EVIOCGLED, EVIOCGSND, EVIOCGSW: all off.
        0x19 | 0x1a | 0x1b => give(arg, size, &[0u8; 16]),
        0x20..=0x3f => {
            // EVIOCGBIT(type)
            let mut b = [0u8; KEY_BITS / 8];
            let len = capabilities(dev, (nr - 0x20) as u16, &mut b);
            if len == 0 {
                -EINVAL
            } else {
                give(arg, size, &b[..len])
            }
        }
        0x40..=0x7f if !write_dir => {
            // EVIOCGABS(axis): struct input_absinfo (value, min, max, fuzz,
            // flat, resolution)
            let axis = (nr - 0x40) as u16;
            if dev != TABLET || axis > ABS_Y {
                return Some(-EINVAL);
            }
            let (w, h) = screen();
            let pos = without_interrupts(|| STATE.lock().abs);
            let (value, max) = if axis == ABS_X { (pos.0, w - 1) } else { (pos.1, h - 1) };
            let mut b = [0u8; 24];
            for (i, v) in [value, 0, max, 0, 0, 0].iter().enumerate() {
                b[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
            }
            give_fixed(arg, &b)
        }
        0x84 => give_fixed(arg, &0i32.to_le_bytes()), // EVIOCGEFFECTS: no force feedback
        0x90 => {
            // EVIOCGRAB (the argument itself, not a pointer)
            let me = c.queue + 1;
            if arg != 0 {
                match GRAB[dev].compare_exchange(0, me, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => 0,
                    Err(_) => -EBUSY,
                }
            } else {
                match GRAB[dev].compare_exchange(me, 0, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => 0,
                    Err(_) => -EINVAL,
                }
            }
        }
        0x91 => {
            // EVIOCREVOKE: this open file reads nothing more
            let _ = GRAB[dev].compare_exchange(c.queue + 1, 0, Ordering::SeqCst, Ordering::SeqCst);
            without_interrupts(|| QUEUES[c.queue].lock().revoked = true);
            crate::task::keyboard::note_arrival();
            0
        }
        0xa0 => {
            // EVIOCSCLOCKID: CLOCK_REALTIME 0, MONOTONIC 1, BOOTTIME 7
            let Some(b) = (unsafe { user_slice(arg, 4) }) else { return Some(-EFAULT) };
            let clock = i32::from_le_bytes(b.try_into().unwrap());
            if !matches!(clock, 0 | 1 | 7) {
                return Some(-EINVAL);
            }
            without_interrupts(|| {
                let mut q = QUEUES[c.queue].lock();
                q.realtime = clock == 0;
                // (Queued events keep their time; Linux drops them.)
                q.head = 0;
                q.len = 0;
            });
            0
        }
        _ => -EINVAL,
    };
    Some(r)
}

/// Linux's device number of /dev/input/eventN: 13, 64 + N.
pub fn rdev(dev: usize) -> u64 {
    13 << 8 | (64 + dev as u64)
}
