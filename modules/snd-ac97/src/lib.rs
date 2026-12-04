// Copyright (c) 2026 tre4surehunter9
//! snd_ac97: a driver for the AC'97 audio controller (Intel's ICH audio,
//! QEMU's `-device AC97`), for the kernel's OSS interface (/dev/dsp,
//! /dev/mixer: sound.rs). A module in palladium-firmware, loaded at boot
//! for a multimedia audio controller (alias pci:c0401).
//!
//! The controller plays from a ring of 32 buffers by DMA, each described in
//! a buffer descriptor list (address, length). Buffer `tail` is filled,
//! then handed over by moving the "last valid index" to it, and the
//! controller plays up to there and stops (and goes on when given more).
//! The codec's variable rate plays any rate (else 48 kHz, which sound.rs
//! resamples to).
#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use palladiumos::sound::{BUFS, BUF_BYTES, SoundCard};
use palladiumos::syscall::{ENODEV, ENOMEM};
use palladiumos::x86_64::instructions::port::Port;

palladiumos::module! {
    name: "snd_ac97",
    description: "AC'97 audio controller (Intel ICH)",
    license: "MIT",
    init: init,
    exit: exit,
    aliases: ["pci:c0401"],
}

// The mixer (native audio mixer, BAR 0)
const NAM_RESET: u16 = 0x00;
const NAM_MASTER: u16 = 0x02;
const NAM_HEADPHONE: u16 = 0x04;
const NAM_PCM_OUT: u16 = 0x18;
const NAM_EXT_ID: u16 = 0x28;
const NAM_EXT_CTRL: u16 = 0x2A;
const NAM_FRONT_RATE: u16 = 0x2C;
// The bus master (native audio bus master, BAR 1): PCM out's box
const PO_BDBAR: u16 = 0x10;
const PO_CIV: u16 = 0x14;
const PO_LVI: u16 = 0x15;
const PO_SR: u16 = 0x16;
const PO_PICB: u16 = 0x18;
const PO_CR: u16 = 0x1B;
const GLOB_CNT: u16 = 0x2C;
const GLOB_STA: u16 = 0x30;

const CR_RUN: u8 = 0x01;
const CR_RESET: u8 = 0x02;
const SR_HALTED: u16 = 0x01;
/// Buffer descriptor flag, "buffer underrun policy": when the buffers run
/// out, Intel's card sends zeros, QEMU's repeats the last sample.
const BD_BUP: u16 = 1 << 14;

struct Ac97 {
    nam: u16,
    nabm: u16,
    bdl_phys: u64,
    buf_phys: [u64; BUFS],
    /// The codec plays any rate (variable rate audio); else always 48 kHz.
    vra: bool,
}

impl Ac97 {
    fn nam_read(&self, r: u16) -> u16 {
        unsafe { Port::<u16>::new(self.nam + r).read() }
    }
    fn nam_write(&self, r: u16, v: u16) {
        unsafe { Port::<u16>::new(self.nam + r).write(v) }
    }
    fn in8(&self, r: u16) -> u8 {
        unsafe { Port::<u8>::new(self.nabm + r).read() }
    }
    fn out8(&self, r: u16, v: u8) {
        unsafe { Port::<u8>::new(self.nabm + r).write(v) }
    }
    fn in16(&self, r: u16) -> u16 {
        unsafe { Port::<u16>::new(self.nabm + r).read() }
    }
    fn in32(&self, r: u16) -> u32 {
        unsafe { Port::<u32>::new(self.nabm + r).read() }
    }
    fn out32(&self, r: u16, v: u32) {
        unsafe { Port::<u32>::new(self.nabm + r).write(v) }
    }

    fn buffer(&self, i: usize) -> *mut u8 {
        palladiumos::memory::phys_ptr(palladiumos::x86_64::PhysAddr::new(self.buf_phys[i]))
    }

    /// Buffer descriptor `i`: its length in samples (16-bit units).
    fn set_bd(&self, i: usize, samples: u16) {
        let bd = palladiumos::memory::phys_ptr(palladiumos::x86_64::PhysAddr::new(self.bdl_phys + 8 * i as u64));
        unsafe {
            core::ptr::write_volatile(bd as *mut u32, self.buf_phys[i] as u32);
            core::ptr::write_volatile(bd.add(4) as *mut u16, samples);
            core::ptr::write_volatile(bd.add(6) as *mut u16, BD_BUP);
        }
    }

    /// Stop PCM out and reset its registers (the ring starts at 0 again).
    fn reset(&self) {
        self.out8(PO_CR, 0);
        self.out8(PO_CR, CR_RESET);
        for _ in 0..100_000 {
            if self.in8(PO_CR) & CR_RESET == 0 {
                break;
            }
        }
        self.out32(PO_BDBAR, self.bdl_phys as u32);
    }

    /// The codec's playback rate: what it took (it may round).
    fn codec_rate(&self, rate: u32) -> u32 {
        if !self.vra {
            return 48000;
        }
        self.nam_write(NAM_FRONT_RATE, rate as u16);
        match self.nam_read(NAM_FRONT_RATE) as u32 {
            0 => rate,
            r => r,
        }
    }
}

impl SoundCard for Ac97 {
    fn name(&self) -> &'static str {
        "AC'97 audio"
    }
    fn any_rate(&self) -> bool {
        self.vra
    }
    fn buf(&self, i: usize) -> *mut u8 {
        self.buffer(i)
    }
    fn reset_output(&mut self) {
        self.reset();
    }
    fn set_rate(&mut self, rate: u32) -> u32 {
        self.codec_rate(rate)
    }
    fn submit(&mut self, i: usize, bytes: usize, running: bool) {
        self.set_bd(i, (bytes / 2) as u16);
        self.out8(PO_LVI, i as u8);
        if !running {
            self.out8(PO_CR, CR_RUN);
        }
    }
    fn queued(&self, tail: usize) -> usize {
        if self.in16(PO_SR) & SR_HALTED != 0 {
            return 0;
        }
        let civ = self.in8(PO_CIV) as usize % BUFS;
        (tail + BUFS - civ) % BUFS
    }
    fn left_in_current(&self) -> Option<usize> {
        Some(self.in16(PO_PICB) as usize * 2)
    }
    fn set_volume(&mut self, master: u32, pcm: u32) -> bool {
        let reg = ac97_volume(master, 0);
        self.nam_write(NAM_MASTER, reg);
        self.nam_write(NAM_HEADPHONE, reg);
        self.nam_write(NAM_PCM_OUT, ac97_volume(pcm, 8));
        true
    }
    fn describe(&self) -> alloc::string::String {
        alloc::format!(
            "card: civ {} lvi {} sr {:#06x} picb {} cr {:#04x}\n",
            self.in8(PO_CIV),
            self.in8(PO_LVI),
            self.in16(PO_SR),
            self.in16(PO_PICB),
            self.in8(PO_CR)
        )
    }
    fn shutdown(&mut self) {
        // Stopped (the bus master reset), then its memory goes.
        self.reset();
        self.out8(PO_CR, 0);
        free(self.bdl_phys, &self.buf_phys);
    }
}


/// An OSS volume (left | right << 8, 0-100) as an AC'97 attenuation:
/// `zero` is the register value for full volume (0 dB), 31 the quietest,
/// and 0 mutes.
fn ac97_volume(v: u32, zero: u16) -> u16 {
    let atten = |x: u32| -> u16 { zero + ((100 - x.min(100)) as u16 * (31 - zero)) / 100 };
    let (l, r) = (v & 0xff, (v >> 8) & 0xff);
    if l == 0 && r == 0 {
        return 0x8000; // mute
    }
    atten(l) << 8 | atten(r)
}

/// Give back the descriptor list's page and the buffers'.
fn free(bdl_phys: u64, buf_phys: &[u64; BUFS]) {
    use palladiumos::x86_64::{PhysAddr, structures::paging::PhysFrame};
    if let Some(frames) = palladiumos::memory::FRAME_ALLOCATOR.lock().as_mut() {
        for &p in core::iter::once(&bdl_phys).chain(buf_phys.iter()) {
            if p != 0 {
                frames.release(PhysFrame::containing_address(PhysAddr::new(p)));
            }
        }
    }
}

/// Find the AC'97 controller, start it, and give it to /dev/dsp.
fn init() -> Result<(), i64> {
    // A multimedia audio controller (class 4, subclass 1): AC'97.
    let pci = palladiumos::net::pci::scan().into_iter().find(|d| d.class == 0x04 && d.subclass == 0x01).ok_or(ENODEV)?;
    let (bar0, bar1) = (pci.bar(0), pci.bar(1));
    if bar0 & 1 == 0 || bar1 & 1 == 0 {
        return Err(ENODEV); // AC'97 uses I/O ports
    }
    pci.enable();
    let nam = (bar0 & !3) as u16;
    let nabm = (bar1 & !3) as u16;
    // DMA memory below 4 GiB: the descriptor list and the buffers.
    let mut alloc = palladiumos::memory::FRAME_ALLOCATOR.lock();
    let frames = alloc.as_mut().ok_or(ENOMEM)?;
    let bdl_phys = frames.allocate_contiguous(1).ok_or(ENOMEM)?.start_address().as_u64();
    let mut buf_phys = [0u64; BUFS];
    for b in buf_phys.iter_mut() {
        *b = frames.allocate_contiguous(1).ok_or(ENOMEM)?.start_address().as_u64();
    }
    drop(alloc);
    if bdl_phys >= 1 << 32 || buf_phys.iter().any(|&b| b >= 1 << 32) {
        free(bdl_phys, &buf_phys);
        return Err(ENOMEM);
    }
    let mut card = Ac97 { nam, nabm, bdl_phys, buf_phys, vra: false };
    unsafe { core::ptr::write_bytes(palladiumos::memory::phys_ptr(palladiumos::x86_64::PhysAddr::new(bdl_phys)), 0, 4096) };
    for i in 0..BUFS {
        unsafe { core::ptr::write_bytes(card.buffer(i), 0, BUF_BYTES) };
    }
    // Out of cold reset, then wait for the codec.
    card.out32(GLOB_CNT, 0x2);
    let mut ready = false;
    for _ in 0..1_000_000 {
        if card.in32(GLOB_STA) & (1 << 8) != 0 {
            ready = true;
            break;
        }
    }
    if !ready {
        free(bdl_phys, &buf_phys);
        return Err(ENODEV);
    }
    card.nam_write(NAM_RESET, 1);
    card.nam_write(NAM_MASTER, 0x0000); // full volume, not muted
    card.nam_write(NAM_HEADPHONE, 0x0000);
    card.nam_write(NAM_PCM_OUT, 0x0808); // 0 dB
    if card.nam_read(NAM_EXT_ID) & 1 != 0 {
        let ctrl = card.nam_read(NAM_EXT_CTRL);
        card.nam_write(NAM_EXT_CTRL, ctrl | 1);
        card.vra = card.nam_read(NAM_EXT_CTRL) & 1 != 0;
    }
    card.reset();
    palladiumos::sound::register_card(Box::new(card))
}


fn exit() {
    palladiumos::sound::unregister_card();
}
