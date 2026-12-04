// Copyright (c) 2026 tre4surehunter9
//! More than one CPU core (SMP): finding the cores and starting them.
//!
//! The firmware starts one core, the bootstrap processor (BSP), which runs
//! everything so far. The others, application processors (APs), wait in
//! real mode until the BSP sends them INIT and two "startup" IPIs (SIPI)
//! through its local APIC: then each starts at a page below 1 MiB, in
//! 16-bit real mode. There, a trampoline (below) takes it through 32-bit
//! protected mode into 64-bit long mode with the kernel's page tables, and
//! jumps to `ap_main` on a stack of its own.
//!
//! The cores are found in ACPI's MADT ("APIC") table, which the firmware
//! leaves in memory (the bootloader passes where its root, the RSDP, is).
//!
//! The BSP keeps taking interrupts from the 8259 PICs, as before: its local
//! APIC is switched on in "virtual wire" mode, which passes them through
//! (LINT0 as ExtINT). With only one core, nothing here changes anything.
//!
//! Programs run on every core at once; the kernel runs on one at a time.
//! A core takes the big kernel lock (BKL) on its way into the kernel (a
//! system call, an interrupt or a fault from a program, or waking from idle)
//! and lets it go on its way back to a program or into idle. So the
//! kernel's code, written for one CPU, stays as it was.
//!
//! Threads of one process run on several cores at once. When the kernel
//! takes a mapping away or changes it (munmap, mprotect, copy-on-write),
//! the other cores in that address space may still have the old one in
//! their TLB: `shootdown` sends them an interrupt (TLB_VECTOR) to flush it
//! and waits until they have, before the kernel goes on. A core waiting
//! for the kernel lock does its flush while it waits (it has interrupts
//! off), so the core asking, which holds the lock, never waits forever.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use x86_64::instructions::port::Port;

/// Cores running (the BSP and the APs that started).
static ONLINE: AtomicUsize = AtomicUsize::new(1);
/// Where the local APIC's registers are mapped (the same physical address
/// for every core; each core sees its own APIC there).
static LAPIC: AtomicU64 = AtomicU64::new(0);

/// How many CPU cores run.
pub fn cores() -> usize {
    ONLINE.load(Ordering::SeqCst)
}

/// Most cores the kernel uses.
pub const MAX_CPUS: usize = 16;

/// What each core keeps for itself. The `syscall` entry reaches it through
/// the GS base (swapgs: KERNEL_GS_BASE points here), so the first two
/// fields stay where they are.
#[repr(C)]
pub struct PerCpu {
    /// Top of the running process's kernel stack (gs:[0]).
    pub kernel_rsp: AtomicU64,
    /// The program's stack pointer, for a moment at `syscall` (gs:[8]).
    pub user_rsp: AtomicU64,
    /// The process (thread) running here, or process::IDLE.
    pub current: AtomicU64,
    /// Where the idle loop stopped (context_switch saves it).
    pub idle_rsp: AtomicU64,
    /// The address space in use (its level-4 table), 0 when idle.
    pub p4: AtomicU64,
    /// The last process picked here (round-robin from the next one).
    pub last: AtomicU64,
    /// This core's GDT (how a core knows which one it is: sgdt).
    pub gdt_base: AtomicU64,
    /// This core's TSS (its RSP0 is the kernel stack for interrupts).
    pub tss: AtomicU64,
    /// Its local APIC's ID (where IPIs for it go).
    pub apic_id: AtomicU64,
    /// The running thread's process (thread group) id: getpid without
    /// the process table (see syscall::fast_syscall).
    pub tgid: AtomicU64,
    /// TLB flushes asked of it, and done (shootdown).
    pub flush_req: AtomicU64,
    pub flush_done: AtomicU64,
}

impl PerCpu {
    const fn new() -> PerCpu {
        PerCpu {
            kernel_rsp: AtomicU64::new(0),
            user_rsp: AtomicU64::new(0),
            current: AtomicU64::new(0),
            idle_rsp: AtomicU64::new(0),
            p4: AtomicU64::new(0),
            last: AtomicU64::new(0),
            gdt_base: AtomicU64::new(0),
            tss: AtomicU64::new(0),
            apic_id: AtomicU64::new(0),
            tgid: AtomicU64::new(0),
            flush_req: AtomicU64::new(0),
            flush_done: AtomicU64::new(0),
        }
    }
}

pub static PERCPU: [PerCpu; MAX_CPUS] = [const { PerCpu::new() }; MAX_CPUS];
/// Set once other cores may run (before the first is started): until then
/// every caller is core 0.
static MULTI: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// Which core this is (0 is the first).
pub fn cpu_index() -> usize {
    if !MULTI.load(Ordering::Relaxed) {
        return 0;
    }
    let base = x86_64::instructions::tables::sgdt().base.as_u64();
    PERCPU.iter().position(|c| c.gdt_base.load(Ordering::Relaxed) == base).unwrap_or(0)
}

/// This core's PerCpu.
pub fn this() -> &'static PerCpu {
    &PERCPU[cpu_index()]
}

/// The big kernel lock's holder: core index + 1, or 0 when free. Core 0
/// holds it from boot.
static BKL: AtomicUsize = AtomicUsize::new(1);

/// Take the big kernel lock unless this core has it. Returns whether it
/// took it now.
pub fn lock_kernel() -> bool {
    let me = cpu_index() + 1;
    if BKL.load(Ordering::Acquire) == me {
        return false;
    }
    while BKL.compare_exchange_weak(0, me, Ordering::Acquire, Ordering::Relaxed).is_err() {
        // (The holder may be waiting for this core to flush its TLB.)
        flush_if_asked();
        core::hint::spin_loop();
    }
    true
}

/// The interrupt asking for a TLB flush.
pub const TLB_VECTOR: u8 = 0x42;
/// The interrupt waking an idle core whose timer is stopped (tickless):
/// there's work for it.
pub const KICK_VECTOR: u8 = 0x43;

/// Cores idle with their timer stopped (bit n: core n). Core 0 always
/// ticks (it keeps the time) and kicks one of these when a process is
/// ready to run.
static TICKLESS: AtomicU64 = AtomicU64::new(0);

/// From core 0's timer: if a process is waiting to run while a core sleeps
/// with its timer stopped, wake that core (at most a tick late).
pub fn kick_idle_core_if_needed() {
    let idle = TICKLESS.load(Ordering::Acquire);
    if idle == 0 {
        return;
    }
    // A sleeping core one of them may run on (a process pinned to core 2
    // needs core 2, not any idle one).
    let wanted = idle & crate::process::ready_waiting();
    if wanted == 0 {
        return;
    }
    let n = wanted.trailing_zeros() as usize;
    if let Some(cpu) = PERCPU.get(n) {
        send_ipi(cpu.apic_id.load(Ordering::Relaxed) as u8, 0x4000 | KICK_VECTOR as u32);
    }
}

/// This core's APIC timer on or off (an idle core's, while it sleeps).
fn ap_timer_running(on: bool) {
    let lvt = (1 << 17) | AP_TIMER_VECTOR as u32 | if on { 0 } else { 1 << 16 };
    lapic_write(LAPIC_LVT_TIMER, lvt);
    if on {
        lapic_write(LAPIC_TIMER_INIT, 62_500); // (a fresh period)
    }
}

/// Flush this core's TLB if another core asked (shootdown), and say so.
pub fn flush_if_asked() {
    let here = &PERCPU[cpu_index()];
    let asked = here.flush_req.load(Ordering::Acquire);
    if here.flush_done.load(Ordering::Relaxed) < asked {
        // (Reloading CR3 drops every non-global translation.)
        let (frame, flags) = x86_64::registers::control::Cr3::read();
        unsafe { x86_64::registers::control::Cr3::write(frame, flags) };
        here.flush_done.store(asked, Ordering::Release);
    }
}

/// TLB_VECTOR's handler (no kernel lock: the core asking holds it).
pub fn tlb_interrupt() {
    flush_if_asked();
    lapic_eoi();
}

/// Shootdowns done (for /proc/interrupts-style counting and tests).
static SHOOTDOWNS: AtomicU64 = AtomicU64::new(0);

pub fn shootdowns() -> u64 {
    SHOOTDOWNS.load(Ordering::Relaxed)
}

/// After taking away or changing mappings of the address space `p4` (this
/// core has flushed its own TLB): make every other core running it flush
/// theirs, and wait until they have. Called with the kernel lock held.
pub fn shootdown(p4: u64) {
    if !MULTI.load(Ordering::Relaxed) || p4 == 0 {
        return;
    }
    let me = cpu_index();
    let mut asked = [0u64; MAX_CPUS];
    let mut any = false;
    x86_64::instructions::interrupts::without_interrupts(|| {
        for (c, cpu) in PERCPU.iter().enumerate() {
            if c != me && cpu.p4.load(Ordering::SeqCst) == p4 {
                asked[c] = cpu.flush_req.fetch_add(1, Ordering::AcqRel) + 1;
                send_ipi(cpu.apic_id.load(Ordering::Relaxed) as u8, 0x4000 | TLB_VECTOR as u32);
                any = true;
            }
        }
    });
    if !any {
        return;
    }
    SHOOTDOWNS.fetch_add(1, Ordering::Relaxed);
    for (c, cpu) in PERCPU.iter().enumerate() {
        if asked[c] == 0 {
            continue;
        }
        // Until it has flushed, or left the address space (loading another
        // one flushes too).
        while cpu.flush_done.load(Ordering::Acquire) < asked[c] && cpu.p4.load(Ordering::SeqCst) == p4 {
            core::hint::spin_loop();
        }
    }
}

/// After taking away kernel mappings (a module unloaded): make every other
/// running core flush its TLB, and wait until they have. Called with the
/// kernel lock held.
pub fn shootdown_all() {
    if !MULTI.load(Ordering::Relaxed) {
        return;
    }
    let me = cpu_index();
    let mut asked = [0u64; MAX_CPUS];
    x86_64::instructions::interrupts::without_interrupts(|| {
        for (c, cpu) in PERCPU.iter().enumerate() {
            if c != me && cpu.p4.load(Ordering::SeqCst) != 0 {
                asked[c] = cpu.flush_req.fetch_add(1, Ordering::AcqRel) + 1;
                send_ipi(cpu.apic_id.load(Ordering::Relaxed) as u8, 0x4000 | TLB_VECTOR as u32);
            }
        }
    });
    SHOOTDOWNS.fetch_add(1, Ordering::Relaxed);
    for (c, cpu) in PERCPU.iter().enumerate() {
        if asked[c] == 0 {
            continue;
        }
        // Until it has flushed, or switched address spaces (which flushes:
        // module pages aren't global).
        let p4 = cpu.p4.load(Ordering::SeqCst);
        while cpu.flush_done.load(Ordering::Acquire) < asked[c] && cpu.p4.load(Ordering::SeqCst) == p4 {
            core::hint::spin_loop();
        }
    }
}

/// Let the big kernel lock go (if this core has it).
pub fn unlock_kernel() {
    let me = cpu_index() + 1;
    let _ = BKL.compare_exchange(me, 0, Ordering::Release, Ordering::Relaxed);
}

/// Let the big kernel lock go if this core has it, for others to take
/// (the caller takes it back). Returns whether it was let go.
pub fn unlock_kernel_for_others() -> bool {
    let me = cpu_index() + 1;
    BKL.compare_exchange(me, 0, Ordering::Release, Ordering::Relaxed).is_ok()
}

/// Inside the kernel until dropped: for interrupt and fault handlers. It
/// takes the lock if this core didn't have it (it interrupted a program,
/// or idle), and gives it back when the handler returns.
pub struct InKernel(bool);

pub fn enter() -> InKernel {
    InKernel(lock_kernel())
}

impl Drop for InKernel {
    fn drop(&mut self) {
        if self.0 {
            unlock_kernel();
        }
    }
}

/// On the way back from the kernel (syscall_return, with the frame about
/// to be restored): going back to a program lets the lock go.
#[unsafe(no_mangle)]
extern "C" fn smp_leaving_kernel(frame: &crate::syscall::SyscallFrame) {
    if crate::usermode::from_user(frame.cs) {
        unlock_kernel();
    }
}

/// Wait for an interrupt without holding the kernel (others may use it
/// meanwhile). Interrupts are off again afterwards.
pub fn halt() {
    let had = BKL.load(Ordering::Acquire) == cpu_index() + 1;
    if had {
        unlock_kernel();
    }
    x86_64::instructions::interrupts::enable_and_hlt();
    x86_64::instructions::interrupts::disable();
    if had {
        lock_kernel();
    }
}

/// A core with nothing to run: look for a process, else wait for an
/// interrupt. Every core has one of these (process::schedule switches to
/// it), so no core ever waits on a process's kernel stack.
pub fn idle_loop() -> ! {
    loop {
        x86_64::instructions::interrupts::disable();
        lock_kernel();
        if cpu_index() == 0 {
            crate::net::poll_if_due();
            crate::virtio_gpu::tick(); // (not from interrupts: see the timer)
            crate::virtio_console::pump();
        }
        crate::process::schedule();
        unlock_kernel();
        // Nothing to run: the other cores stop their timer while they
        // sleep (tickless: an idle machine wakes 1000 times a second, not
        // 1000 per core); core 0 kicks one when there's work, and any
        // interrupt (a TLB flush too) wakes it.
        let me = cpu_index();
        if me != 0 {
            ap_timer_running(false);
            TICKLESS.fetch_or(1 << me, Ordering::AcqRel);
        }
        x86_64::instructions::interrupts::enable_and_hlt();
        if me != 0 {
            x86_64::instructions::interrupts::disable();
            TICKLESS.fetch_and(!(1 << me), Ordering::AcqRel);
            ap_timer_running(true);
        }
    }
}

/// KICK_VECTOR's handler: only waking the core (its idle loop goes on).
pub fn kick_interrupt() {
    lapic_eoi();
}

/// Where core 0's idle context starts (the first switch to it returns
/// here).
pub extern "C" fn idle_entry() -> ! {
    idle_loop()
}

/// The vector of the other cores' APIC timer (core 0 keeps the PIT).
pub const AP_TIMER_VECTOR: u8 = 0x41;
const LAPIC_EOI: usize = 0xB0;
const LAPIC_TIMER_INIT: usize = 0x380;
const LAPIC_TIMER_DIV: usize = 0x3E0;

/// An interrupt from this core's local APIC is handled.
pub fn lapic_eoi() {
    lapic_write(LAPIC_EOI, 0);
}

/// This core's APIC timer, periodic, about as often as core 0's PIT
/// (QEMU's APIC timer counts at 1 GHz: / 16, 62500: 1 ms).
fn start_ap_timer() {
    lapic_write(LAPIC_TIMER_DIV, 0x3); // divide by 16
    lapic_write(LAPIC_LVT_TIMER, (1 << 17) | AP_TIMER_VECTOR as u32); // periodic
    lapic_write(LAPIC_TIMER_INIT, 62_500);
}

// Local APIC registers (offsets).
const LAPIC_ID: usize = 0x20;
const LAPIC_TPR: usize = 0x80;
const LAPIC_SVR: usize = 0xF0;
const LAPIC_ICR_LOW: usize = 0x300;
const LAPIC_ICR_HIGH: usize = 0x310;
const LAPIC_LVT_TIMER: usize = 0x320;
const LAPIC_LINT0: usize = 0x350;
const LAPIC_LINT1: usize = 0x360;
const LAPIC_LVT_ERROR: usize = 0x370;
/// The spurious-interrupt vector (an IDT entry that does nothing).
pub const SPURIOUS_VECTOR: u8 = 0xFF;

fn lapic_read(reg: usize) -> u32 {
    unsafe { core::ptr::read_volatile((LAPIC.load(Ordering::Relaxed) as usize + reg) as *const u32) }
}

fn lapic_write(reg: usize, value: u32) {
    unsafe { core::ptr::write_volatile((LAPIC.load(Ordering::Relaxed) as usize + reg) as *mut u32, value) }
}

/// This core's local APIC on: software-enabled, nothing masked by priority,
/// its own timer and error interrupts off.
fn lapic_enable_here() {
    lapic_write(LAPIC_TPR, 0);
    lapic_write(LAPIC_LVT_TIMER, 1 << 16);
    lapic_write(LAPIC_LVT_ERROR, 1 << 16);
    lapic_write(LAPIC_SVR, 0x100 | SPURIOUS_VECTOR as u32);
}

/// About `us` microseconds (port 0x80 writes take about one each).
fn udelay(us: u32) {
    let mut port = Port::<u8>::new(0x80);
    for _ in 0..us {
        unsafe { port.write(0) };
    }
}

/// Send an inter-processor interrupt (ICR low word `low`) to the core with
/// local APIC ID `apic`, and wait until it's delivered.
fn send_ipi(apic: u8, low: u32) {
    lapic_write(LAPIC_ICR_HIGH, (apic as u32) << 24);
    lapic_write(LAPIC_ICR_LOW, low);
    for _ in 0..100_000 {
        if lapic_read(LAPIC_ICR_LOW) & (1 << 12) == 0 {
            break;
        }
        core::hint::spin_loop();
    }
}

/// `len` bytes of physical memory (ACPI tables), mapped if they aren't.
fn phys(addr: u64, len: usize) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(crate::memory::map_mmio(addr, len), len) }
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

/// The MADT: the local APIC's physical address and each usable core's APIC
/// ID (the BSP's among them).
fn read_madt(rsdp: u64) -> Option<(u64, Vec<u8>)> {
    let r = phys(rsdp, 36);
    if &r[0..8] != b"RSD PTR " {
        return None;
    }
    // ACPI 2+: the XSDT (64-bit pointers); ACPI 1: the RSDT (32-bit).
    let (root, wide) = if r[15] >= 2 && u64_at(r, 24) != 0 { (u64_at(r, 24), true) } else { (u32_at(r, 16) as u64, false) };
    let len = u32_at(phys(root, 36), 4) as usize;
    let root_table = phys(root, len);
    let step = if wide { 8 } else { 4 };
    let madt = (36..len).step_by(step).find_map(|i| {
        let addr = if wide { u64_at(root_table, i) } else { u32_at(root_table, i) as u64 };
        (&phys(addr, 4)[..] == b"APIC").then_some(addr)
    })?;
    let len = u32_at(phys(madt, 36), 4) as usize;
    let t = phys(madt, len);
    let mut lapic = u32_at(t, 36) as u64;
    let mut ids = Vec::new();
    let mut i = 44;
    while i + 2 <= len {
        let (kind, entry_len) = (t[i], t[i + 1] as usize);
        if entry_len < 2 || i + entry_len > len {
            break;
        }
        match kind {
            // A processor's local APIC: enabled, or able to be.
            0 if entry_len >= 8 && u32_at(t, i + 4) & 3 != 0 => ids.push(t[i + 3]),
            // A 64-bit local APIC address.
            5 if entry_len >= 12 => lapic = u64_at(t, i + 4),
            _ => {}
        }
        i += entry_len;
    }
    Some((lapic, ids))
}

// The trampoline: copied to a page below 1 MiB, where a starting core runs
// it. Its addresses are relative to its start (the page isn't known until
// boot): what's needed absolute is patched in (gdtr, farjmp), and EBX holds
// the page's address from 32-bit mode on. The data at the end (the kernel's
// page table, the core's stack, the entry point and its argument) is
// written by start_cores for each core in turn.
core::arch::global_asm!(
    ".global ap_tramp_start",
    ".global ap_tramp_end",
    ".global ap_gdtr",
    ".global ap_farjmp",
    ".global ap_pm32",
    ".global ap_gdt",
    ".global ap_cr3",
    ".global ap_stack",
    ".global ap_entry",
    ".global ap_arg",
    ".code16",
    "ap_tramp_start:",
    "    cli",
    "    cld",
    "    movw %cs, %ax",
    "    movw %ax, %ds",
    "    xorl %ebx, %ebx",
    "    movw %ax, %bx",
    "    shll $4, %ebx",
    "    lgdtl (ap_gdtr - ap_tramp_start)",
    "    movl %cr0, %eax",
    "    orl $1, %eax",
    "    movl %eax, %cr0",
    "    ljmpl *(ap_farjmp - ap_tramp_start)",
    ".code32",
    "ap_pm32:",
    "    movw $0x10, %ax",
    "    movw %ax, %ds",
    "    movw %ax, %es",
    "    movw %ax, %ss",
    "    leal 4080(%ebx), %esp", // a stack (the page's end) for the far return below
    "    movl %cr4, %eax",
    "    orl $0x20, %eax", // PAE
    "    movl %eax, %cr4",
    "    movl (ap_cr3 - ap_tramp_start)(%ebx), %eax",
    "    movl %eax, %cr3",
    "    movl $0xC0000080, %ecx", // EFER
    "    rdmsr",
    "    orl $0x901, %eax", // SCE, LME, NXE (the kernel's pages use NX)
    "    wrmsr",
    "    movl %cr0, %eax",
    "    orl $0x80010000, %eax", // paging, write-protect
    "    movl %eax, %cr0",
    "    leal (ap_lm64 - ap_tramp_start)(%ebx), %eax",
    "    pushl $0x18",
    "    pushl %eax",
    "    lret",
    ".code64",
    "ap_lm64:",
    "    movl %ebx, %ebx",
    "    movq (ap_stack - ap_tramp_start)(%rbx), %rsp",
    "    movq (ap_arg - ap_tramp_start)(%rbx), %rdi",
    "    movq (ap_entry - ap_tramp_start)(%rbx), %rax",
    "    jmp *%rax",
    ".balign 8",
    "ap_gdt:",
    "    .quad 0",
    "    .quad 0x00CF9A000000FFFF", // 0x08: 32-bit code
    "    .quad 0x00CF92000000FFFF", // 0x10: data
    "    .quad 0x00AF9A000000FFFF", // 0x18: 64-bit code
    "ap_gdtr:",
    "    .word 31",
    "    .long 0",
    "ap_farjmp:",
    "    .long 0",
    "    .word 0x08",
    ".balign 8",
    "ap_cr3: .quad 0",
    "ap_stack: .quad 0",
    "ap_entry: .quad 0",
    "ap_arg: .quad 0",
    "ap_tramp_end:",
    options(att_syntax)
);

unsafe extern "C" {
    static ap_tramp_start: u8;
    static ap_tramp_end: u8;
    static ap_gdtr: u8;
    static ap_farjmp: u8;
    static ap_pm32: u8;
    static ap_gdt: u8;
    static ap_cr3: u8;
    static ap_stack: u8;
    static ap_entry: u8;
    static ap_arg: u8;
}

/// Where `sym` is in the trampoline (bytes from its start).
fn offset(sym: *const u8) -> usize {
    sym as usize - (&raw const ap_tramp_start) as usize
}

/// Each core's kernel stack.
const AP_STACK: usize = 64 * 1024;

/// Find the CPU cores and start the others. Returns how many run.
pub fn init(rsdp: Option<u64>) -> usize {
    let Some((lapic_phys, ids)) = rsdp.and_then(read_madt) else { return 1 };
    if ids.len() <= 1 {
        return 1;
    }
    let Some(page) = crate::memory::FRAME_ALLOCATOR.lock().as_ref().and_then(|a| a.low_page()) else { return 1 };
    let cr3 = crate::memory::kernel_p4().start_address().as_u64();
    if cr3 >= 1 << 32 {
        return 1; // 32-bit code loads it
    }
    LAPIC.store(crate::memory::map_mmio(lapic_phys, 4096) as u64, Ordering::SeqCst);

    // The BSP's APIC on, passing the PICs' interrupts through.
    let bsp = x86_64::instructions::interrupts::without_interrupts(|| {
        use x86_64::registers::model_specific::Msr;
        let mut base = Msr::new(0x1B);
        unsafe {
            let v = base.read();
            base.write((v & !(1 << 10)) | (1 << 11)); // xAPIC mode, enabled
        }
        lapic_enable_here();
        lapic_write(LAPIC_LINT0, 0x700); // ExtINT: the 8259s
        lapic_write(LAPIC_LINT1, 0x400); // NMI
        (lapic_read(LAPIC_ID) >> 24) as u8
    });

    // The trampoline in place, patched for its page.
    unsafe {
        let start = &raw const ap_tramp_start;
        let len = (&raw const ap_tramp_end) as usize - start as usize;
        let dst = crate::memory::phys_to_virt(page) as *mut u8;
        core::ptr::copy_nonoverlapping(start, dst, len);
        let at = |sym: *const u8| dst.add(offset(sym));
        (at(&raw const ap_gdtr).add(2) as *mut u32).write_unaligned((page as usize + offset(&raw const ap_gdt)) as u32);
        (at(&raw const ap_farjmp) as *mut u32).write_unaligned((page as usize + offset(&raw const ap_pm32)) as u32);
        (at(&raw const ap_cr3) as *mut u64).write_unaligned(cr3);
        (at(&raw const ap_entry) as *mut u64).write_unaligned(ap_main as *const () as u64);
    }
    crate::memory::identity_map(page, true);

    let dst = crate::memory::phys_to_virt(page) as *mut u8;
    PERCPU[0].gdt_base.store(x86_64::instructions::tables::sgdt().base.as_u64(), Ordering::SeqCst);
    PERCPU[0].apic_id.store(bsp as u64, Ordering::SeqCst);
    MULTI.store(true, Ordering::SeqCst);
    for (cpu, &id) in ids.iter().filter(|&&id| id != bsp).enumerate().take(MAX_CPUS - 1) {
        let cpu = cpu + 1;
        PERCPU[cpu].apic_id.store(id as u64, Ordering::SeqCst);
        let stack = alloc::boxed::Box::leak(alloc::vec![0u8; AP_STACK].into_boxed_slice());
        let top = (stack.as_ptr() as u64 + AP_STACK as u64) & !0xF;
        unsafe {
            (dst.add(offset(&raw const ap_stack)) as *mut u64).write_volatile(top);
            (dst.add(offset(&raw const ap_arg)) as *mut u64).write_volatile(cpu as u64);
        }
        let before = ONLINE.load(Ordering::SeqCst);
        // INIT, then the startup IPI (the page's number is the vector);
        // a second one if the first didn't take, as Intel recommends.
        send_ipi(id, 0x4500);
        udelay(10_000);
        for _ in 0..2 {
            send_ipi(id, 0x4600 | (page >> 12) as u32);
            udelay(200);
            if ONLINE.load(Ordering::SeqCst) != before {
                break;
            }
        }
        // It reads the stack and argument before saying it's up.
        for _ in 0..200 {
            if ONLINE.load(Ordering::SeqCst) != before {
                break;
            }
            udelay(1000);
        }
    }
    crate::memory::identity_map(page, false);
    cores()
}

/// Where a started core comes, in 64-bit mode on its own stack, with the
/// trampoline's temporary GDT.
extern "C" fn ap_main(cpu: u64) -> ! {
    let cpu = cpu as usize;
    crate::gdt::init_ap(cpu);
    crate::interrupts::load_idt();
    crate::fpu::init();
    crate::syscall::init_fast_syscalls();
    PERCPU[cpu].current.store(crate::process::IDLE, Ordering::SeqCst);
    lapic_enable_here();
    start_ap_timer();
    ONLINE.fetch_add(1, Ordering::SeqCst);
    // Its idle loop: it takes processes as they're ready.
    idle_loop()
}

/// Take `m` from a path without the kernel lock and with interrupts off
/// (the lock-free system calls): answering TLB flushes while it waits (the
/// holder may be waiting for this core's), and giving up after a while
/// (None: the caller takes the usual way).
pub fn try_lock_spinning<T>(m: &spin::Mutex<T>) -> Option<spin::MutexGuard<'_, T>> {
    for _ in 0..100_000 {
        if let Some(g) = m.try_lock() {
            return Some(g);
        }
        flush_if_asked();
        core::hint::spin_loop();
    }
    None
}
