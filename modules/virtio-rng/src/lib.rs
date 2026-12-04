// Copyright (c) 2026 tre4surehunter9
//! virtio-rng (QEMU's -device virtio-rng-pci): randomness from the host
//! (its /dev/urandom by default). One queue: hand the device a buffer,
//! and it fills (part of) it with random bytes and says how many.
//!
//! What it gives is mixed (XOR) into the kernel's own random numbers
//! (random.rs: RDRAND, or a generator seeded from the clock), for
//! getrandom(), /dev/random and /dev/urandom: never weaker than without it.
//!
//! A driver module (virtio_rng.ko, in the firmware bundle): loaded at boot
//! when there's a virtio-rng device (alias virtio:d00000004).
#![no_std]

use palladiumos::spin::Mutex;
use palladiumos::virtio::{self, Device, Queue};

/// How many random bytes one request asks for (the buffer: a page).
const BUFFER: usize = 4096;

struct Rng {
    dev: Device,
    queue: Queue,
    buf: (u64, *mut u8),
}

unsafe impl Send for Rng {}

static RNG: Mutex<Option<Rng>> = Mutex::new(None);

palladiumos::module! {
    name: "virtio_rng",
    description: "virtio random number device (the host's randomness)",
    license: "MIT",
    init: init,
    exit: exit,
    aliases: ["virtio:d00000004"],
}

/// Find the virtio-rng device, set it up, and add it as a source of
/// randomness. ENODEV if there isn't one.
fn init() -> Result<(), i64> {
    use palladiumos::syscall::ENODEV;
    let pci = virtio::find(4).into_iter().next().ok_or(ENODEV)?;
    let (dev, _) = Device::new(pci, 0).ok_or(ENODEV)?;
    dev.no_interrupts(); // (polled: each request is waited for)
    let queue = dev.queue(0, 4).ok_or(ENODEV)?;
    let buf = virtio::dma_page().ok_or(ENODEV)?;
    dev.start();
    *RNG.lock() = Some(Rng { dev, queue, buf });
    palladiumos::random::register_source(mix_into);
    Ok(())
}

/// Stop the device and give its memory back.
fn exit() {
    palladiumos::random::unregister_source(mix_into);
    if let Some(mut rng) = RNG.lock().take() {
        rng.dev.reset();
        // (The device stopped: its queue's pages and the buffer can go.)
        unsafe { rng.queue.free_pages() };
        virtio::free_dma_page(rng.buf);
    }
}

/// XOR random bytes from the device into `out` (as many as it gives in
/// time; none if there's no device, or it's busy on another core).
fn mix_into(out: &mut [u8]) {
    let Some(mut guard) = RNG.try_lock() else { return };
    let Some(rng) = guard.as_mut() else { return };
    let mut done = 0;
    while done < out.len() {
        let want = (out.len() - done).min(BUFFER);
        rng.queue.submit(0, rng.buf.0, want as u32, true);
        rng.queue.kick();
        let mut spins = 0u32;
        let got = loop {
            if let Some((_, len)) = rng.queue.take_used() {
                break len as usize;
            }
            spins += 1;
            if spins > 50_000_000 {
                return; // (no answer: the rest stays as it was)
            }
            core::hint::spin_loop();
        };
        if got == 0 {
            return;
        }
        let got = got.min(want);
        let bytes = unsafe { core::slice::from_raw_parts(rng.buf.1, got) };
        for (o, b) in out[done..done + got].iter_mut().zip(bytes) {
            *o ^= b;
        }
        done += got;
    }
}
