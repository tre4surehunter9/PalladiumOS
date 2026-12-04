// Copyright (c) 2026 tre4surehunter9
//! Loadable kernel modules: code added to the running kernel, and taken
//! away again (`insmod`, `rmmod`, `lsmod`, `modprobe`).
//!
//! A module is a Rust crate built against this kernel's own library crate,
//! as one relocatable ELF object (`NAME.ko`), like Linux's modules: it uses
//! the kernel's types and functions directly (a filesystem module hands the
//! kernel a `Box<dyn FileSystem>`). As on Linux, there's no stable interface
//! between builds: a module only loads into the exact kernel it was built
//! for. The runner's "modpost" step (tools/runner) resolves its references
//! to the kernel by name, from that kernel's binary, and writes the kernel's
//! build ID into it; loading checks the ID (see `kernel_build_id`).
//!
//! Loading: the object's sections are placed in the module area (above the
//! kernel, in the top 2 GiB every address space shares, where the kernel's
//! code model reaches), its relocations applied, then code made read-only
//! and executable, data non-executable. Its `PALLADIUM_MODULE` (the
//! `module!` macro) names it and its init and exit functions.
//!
//! Modules come from the initramfs (the bootloader's ramdisk, made by the
//! runner), mounted at /lib/modules: /lib/modules/VERSION/NAME.ko.
//! `request` loads one by name when the kernel needs it (mounting an XFS
//! disk loads xfs.ko).

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use spin::Mutex;
use x86_64::structures::paging::{Mapper, Page, PageTableFlags, PhysFrame, Size4KiB, mapper::Translate};
use x86_64::VirtAddr;

use crate::syscall::{EBUSY, EEXIST, EFAULT, EINVAL, ENOENT, ENOMEM, EPERM};
#[allow(unused_imports)]
use alloc::boxed::Box;

pub const ENOEXEC: i64 = 8;

/// `PALLADIUM_MODULE.magic`: "PdModule".
pub const MODULE_MAGIC: u64 = u64::from_le_bytes(*b"PdModule");
/// What a module's build-ID section holds until modpost fills it in.
pub const BUILD_PLACEHOLDER: [u8; 20] = *b"PALLADIUM-BUILD-ID!!";

/// What a module tells the kernel about itself (the `module!` macro).
#[repr(C)]
pub struct ModuleInfo {
    pub magic: u64,
    pub name: &'static str,
    pub description: &'static str,
    pub license: &'static str,
    /// Called once loaded; an error (a positive errno) unloads it again.
    pub init: fn() -> Result<(), i64>,
    /// Called before it's unloaded: undo what init registered.
    pub exit: fn(),
}

/// The bytes of `s`, as an array (the `module!` macro's aliases).
pub const fn alias_bytes<const N: usize>(s: &str) -> [u8; N] {
    let b = s.as_bytes();
    let mut out = [0u8; N];
    let mut i = 0;
    while i < N && i < b.len() {
        out[i] = b[i];
        i += 1;
    }
    out
}

/// Declare a module: its name, a description, its license, its init and
/// exit functions, and (a driver) the devices it drives, as aliases:
/// "pci:vVVVVdDDDD" (a PCI vendor and device ID, hex), "pci:cCCSS" (a PCI
/// class and subclass) or "virtio:dTTTTTTTT" (a virtio device type). The kernel loads it at boot when it finds one
/// (`coldplug`: modules.alias, which the runner makes from these).
#[macro_export]
macro_rules! module {
    (name: $name:expr, description: $desc:expr, license: $license:expr, init: $init:path, exit: $exit:path,
     aliases: [$($alias:expr),* $(,)?] $(,)?) => {
        $crate::module! { name: $name, description: $desc, license: $license, init: $init, exit: $exit }
        const PALLADIUM_ALIASES: &str = concat!($($alias, "\0"),*);
        /// The devices this module drives (read by the runner: modules.alias).
        #[unsafe(no_mangle)]
        #[used]
        #[unsafe(link_section = ".palladium_alias")]
        pub static PALLADIUM_MODULE_ALIASES: [u8; PALLADIUM_ALIASES.len()] = $crate::module::alias_bytes(PALLADIUM_ALIASES);
    };
    (name: $name:expr, description: $desc:expr, license: $license:expr, init: $init:path, exit: $exit:path $(,)?) => {
        #[unsafe(no_mangle)]
        #[used]
        pub static PALLADIUM_MODULE: $crate::module::ModuleInfo = $crate::module::ModuleInfo {
            magic: $crate::module::MODULE_MAGIC,
            name: $name,
            description: $desc,
            license: $license,
            init: $init,
            exit: $exit,
        };
        /// The kernel build this module is for (filled in by modpost).
        #[unsafe(no_mangle)]
        #[used]
        #[unsafe(link_section = ".palladium_build")]
        pub static PALLADIUM_MODULE_BUILD: [u8; 20] = $crate::module::BUILD_PLACEHOLDER;
    };
}

// ---- Exported functions ----------------------------------------------------

/// Kernel functions modules use that the kernel itself may never call (the
/// linker would drop those): Linux's EXPORT_SYMBOL. Modpost says when a
/// module needs one that isn't here.
struct Exports(#[allow(dead_code)] &'static [*const ()]);
unsafe impl Sync for Exports {}

macro_rules! exports {
    ($($f:path),* $(,)?) => {
        static EXPORTS: Exports = Exports(&[$($f as *const ()),*]);
    };
}

exports![
    // filesystems
    crate::mounts::register_filesystem,
    crate::mounts::unregister_filesystem,
    crate::mounts::mount,
    crate::mounts::set_device,
    crate::filesystem::make_dir,
    // memory
    palladium_rust_alloc_zeroed,
    crate::memory::phys_ptr,
    crate::memory::phys_to_virt,
    crate::memory::zero_frame,
    crate::memory::BootInfoFrameAllocator::allocate_contiguous,
    crate::memory::BootInfoFrameAllocator::release,
    // firmware, randomness, sound
    request_firmware,
    crate::random::register_source,
    crate::random::unregister_source,
    crate::sound::register_card,
    crate::sound::unregister_card,
    // PCI
    crate::net::pci::scan,
    crate::net::pci::PciDevice::bar,
    crate::net::pci::PciDevice::enable,
    // virtio, for driver modules: all of what they use (any kernel, test
    // kernels too, must keep it)
    crate::virtio::find,
    crate::virtio::dma_page,
    crate::virtio::free_dma_page,
    crate::virtio::Device::new,
    crate::virtio::Device::no_interrupts,
    crate::virtio::Device::queue,
    crate::virtio::Device::start,
    crate::virtio::Device::reset,
    crate::virtio::Device::config8,
    crate::virtio::Device::config32,
    crate::virtio::Queue::size,
    crate::virtio::Queue::submit,
    crate::virtio::Queue::submit_chain,
    crate::virtio::Queue::request_chain,
    crate::virtio::Queue::scratch,
    crate::virtio::Queue::kick,
    crate::virtio::Queue::take_used,
    crate::virtio::Queue::free_pages,
];


/// The allocator's zeroed allocation (vec![0; n]), under a name modpost
/// gives modules for it: the compiler's own entry point for it isn't kept
/// in the kernel (its calls are folded into the allocator).
#[unsafe(no_mangle)]
pub unsafe extern "Rust" fn palladium_rust_alloc_zeroed(size: usize, align: usize) -> *mut u8 {
    unsafe { alloc::alloc::alloc_zeroed(core::alloc::Layout::from_size_align_unchecked(size, align)) }
}

// ---- The kernel's build ID -------------------------------------------------

unsafe extern "C" {
    /// The kernel's ELF header, where the linker put it (the start of its
    /// first segment).
    static __ehdr_start: u8;
}

/// The kernel's GNU build ID (a SHA-1 of the linked kernel, from
/// `--build-id`), from the ELF note the bootloader loaded with it.
pub fn kernel_build_id() -> Option<&'static [u8]> {
    let base = (&raw const __ehdr_start) as *const u8;
    let hdr = unsafe { core::slice::from_raw_parts(base, 64) };
    if &hdr[0..4] != b"\x7fELF" {
        return None;
    }
    let phoff = u64::from_le_bytes(hdr[32..40].try_into().ok()?) as usize;
    let phentsize = u16::from_le_bytes(hdr[54..56].try_into().ok()?) as usize;
    let phnum = u16::from_le_bytes(hdr[56..58].try_into().ok()?) as usize;
    for i in 0..phnum {
        let ph = unsafe { core::slice::from_raw_parts(base.add(phoff + i * phentsize), 56) };
        if u32::from_le_bytes(ph[0..4].try_into().ok()?) != 4 {
            continue; // not PT_NOTE
        }
        let vaddr = u64::from_le_bytes(ph[16..24].try_into().ok()?);
        let size = u64::from_le_bytes(ph[32..40].try_into().ok()?) as usize;
        let notes = unsafe { core::slice::from_raw_parts(vaddr as *const u8, size) };
        let mut off = 0;
        while off + 12 <= notes.len() {
            let namesz = u32::from_le_bytes(notes[off..off + 4].try_into().ok()?) as usize;
            let descsz = u32::from_le_bytes(notes[off + 4..off + 8].try_into().ok()?) as usize;
            let kind = u32::from_le_bytes(notes[off + 8..off + 12].try_into().ok()?);
            let name_at = off + 12;
            let desc_at = name_at + namesz.div_ceil(4) * 4;
            if kind == 3 && notes.get(name_at..name_at + namesz) == Some(b"GNU\0") {
                return notes.get(desc_at..desc_at + descsz);
            }
            off = desc_at + descsz.div_ceil(4) * 4;
        }
    }
    None
}

// ---- The module area -------------------------------------------------------

/// Where modules go: 512 MiB above the kernel image (as on Linux), in the
/// top-level page table entry the kernel lives in, which every address
/// space shares, so a module's pages are mapped in all of them.
const AREA_START: u64 = 0xffff_ffff_a000_0000;
const AREA_END: u64 = 0xffff_ffff_c000_0000;

/// Free ranges of the module area (start, pages), and the never-used rest.
static AREA: Mutex<(Vec<(u64, u64)>, u64)> = Mutex::new((Vec::new(), AREA_START));

fn area_alloc(pages: u64) -> Option<u64> {
    let mut area = AREA.lock();
    if let Some(i) = area.0.iter().position(|&(_, n)| n >= pages) {
        let (start, n) = area.0[i];
        if n == pages {
            area.0.remove(i);
        } else {
            area.0[i] = (start + pages * 4096, n - pages);
        }
        return Some(start);
    }
    let start = area.1;
    if start + pages * 4096 > AREA_END {
        return None;
    }
    area.1 = start + pages * 4096;
    Some(start)
}

fn area_free(start: u64, pages: u64) {
    AREA.lock().0.push((start, pages));
}

/// Map `pages` fresh zeroed pages at `start`, writable (not executable).
fn map_pages(start: u64, pages: u64) -> Result<(), i64> {
    let mut alloc = crate::memory::FRAME_ALLOCATOR.lock();
    let frames = alloc.as_mut().ok_or(ENOMEM)?;
    let mut mapper = crate::memory::mapper_for(crate::memory::kernel_p4());
    for i in 0..pages {
        let frame = x86_64::structures::paging::FrameAllocator::<Size4KiB>::allocate_frame(frames).ok_or(ENOMEM)?;
        crate::memory::zero_frame(frame);
        let page = Page::<Size4KiB>::containing_address(VirtAddr::new(start + i * 4096));
        let flags = PageTableFlags::PRESENT | PageTableFlags::WRITABLE | PageTableFlags::NO_EXECUTE;
        unsafe {
            mapper
                .map_to_with_table_flags(page, frame, flags, PageTableFlags::PRESENT | PageTableFlags::WRITABLE, frames)
                .map_err(|_| ENOMEM)?
                .flush();
        }
    }
    Ok(())
}

/// Set the permissions of `pages` pages at `start`.
fn protect(start: u64, pages: u64, flags: PageTableFlags) {
    let mut mapper = crate::memory::mapper_for(crate::memory::kernel_p4());
    for i in 0..pages {
        let page = Page::<Size4KiB>::containing_address(VirtAddr::new(start + i * 4096));
        if let Ok(f) = unsafe { mapper.update_flags(page, flags) } {
            f.flush();
        }
    }
}

/// Unmap and free `pages` pages at `start` (every core forgets them).
fn unmap_pages(start: u64, pages: u64) {
    {
        let mut alloc = crate::memory::FRAME_ALLOCATOR.lock();
        let Some(frames) = alloc.as_mut() else { return };
        let mut mapper = crate::memory::mapper_for(crate::memory::kernel_p4());
        for i in 0..pages {
            let page = Page::<Size4KiB>::containing_address(VirtAddr::new(start + i * 4096));
            if mapper.translate_addr(page.start_address()).is_none() {
                continue;
            }
            if let Ok((frame, flush)) = mapper.unmap(page) {
                flush.flush();
                frames.release(PhysFrame::containing_address(frame.start_address()));
            }
        }
    }
    crate::smp::shootdown_all();
    area_free(start, pages);
}

// ---- Loaded modules --------------------------------------------------------

struct Loaded {
    name: String,
    info: &'static ModuleInfo,
    /// Where it is: (start, pages).
    start: u64,
    pages: u64,
}

static MODULES: Mutex<Vec<Loaded>> = Mutex::new(Vec::new());

/// The module whose init is running (what it registers belongs to it).
static LOADING: Mutex<Option<String>> = Mutex::new(None);

/// The name of the module being initialized, if one is: filesystems and
/// the like it registers are marked as its, so it can't be unloaded while
/// they're in use.
pub fn loading() -> Option<String> {
    LOADING.lock().clone()
}

/// Whether a module named `name` is loaded.
pub fn is_loaded(name: &str) -> bool {
    MODULES.lock().iter().any(|m| m.name == name)
}

/// /proc/modules, as Linux's: "NAME SIZE USERS DEPS STATE ADDRESS".
pub fn proc_modules() -> String {
    let mut out = String::new();
    for m in MODULES.lock().iter() {
        let users = users(&m.name);
        out += &format!("{} {} {} - Live {:#x}\n", m.name, m.pages * 4096, users, m.start);
    }
    out
}

// ---- The ELF loader --------------------------------------------------------

fn u16_at(b: &[u8], off: usize) -> Result<u16, i64> {
    Ok(u16::from_le_bytes(b.get(off..off + 2).ok_or(ENOEXEC)?.try_into().unwrap()))
}
fn u32_at(b: &[u8], off: usize) -> Result<u32, i64> {
    Ok(u32::from_le_bytes(b.get(off..off + 4).ok_or(ENOEXEC)?.try_into().unwrap()))
}
fn u64_at(b: &[u8], off: usize) -> Result<u64, i64> {
    Ok(u64::from_le_bytes(b.get(off..off + 8).ok_or(ENOEXEC)?.try_into().unwrap()))
}

#[derive(Clone, Copy)]
struct Section {
    name: u32,
    kind: u32,
    flags: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    align: u64,
    entsize: u64,
}

const SHT_SYMTAB: u32 = 2;
const SHT_RELA: u32 = 4;
const SHT_NOBITS: u32 = 8;
const SHF_WRITE: u64 = 1;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
const SHN_UNDEF: u16 = 0;
const SHN_ABS: u16 = 0xfff1;
const SHN_COMMON: u16 = 0xfff2;

fn cstr(b: &[u8], off: usize) -> &str {
    let rest = b.get(off..).unwrap_or(&[]);
    let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
    core::str::from_utf8(&rest[..end]).unwrap_or("")
}

/// Load the module in `image` (a .ko file) and run its init.
pub fn load(image: &[u8]) -> Result<(), i64> {
    core::hint::black_box(&EXPORTS);
    if image.len() < 64 || &image[0..4] != b"\x7fELF" || image[4] != 2 || u16_at(image, 16)? != 1 || u16_at(image, 18)? != 62 {
        crate::boot_info!("module: not a relocatable x86-64 ELF object");
        return Err(ENOEXEC);
    }
    let shoff = u64_at(image, 40)? as usize;
    let shentsize = u16_at(image, 58)? as usize;
    let shnum = u16_at(image, 60)? as usize;
    let shstrndx = u16_at(image, 62)? as usize;
    let mut sections = Vec::with_capacity(shnum);
    for i in 0..shnum {
        let o = shoff + i * shentsize;
        sections.push(Section {
            name: u32_at(image, o)?,
            kind: u32_at(image, o + 4)?,
            flags: u64_at(image, o + 8)?,
            offset: u64_at(image, o + 24)?,
            size: u64_at(image, o + 32)?,
            link: u32_at(image, o + 40)?,
            info: u32_at(image, o + 44)?,
            align: u64_at(image, o + 48)?.max(1),
            entsize: u64_at(image, o + 56)?,
        });
    }
    let shstr = sections.get(shstrndx).ok_or(ENOEXEC)?;
    let shstr = image.get(shstr.offset as usize..(shstr.offset + shstr.size) as usize).ok_or(ENOEXEC)?;
    let name_of = |s: &Section| cstr(shstr, s.name as usize);

    // The build it's for.
    let build = sections.iter().find(|s| name_of(s) == ".palladium_build").ok_or_else(|| {
        crate::boot_info!("module: no .palladium_build section (not a PalladiumOS module?)");
        ENOEXEC
    })?;
    let build = image.get(build.offset as usize..(build.offset + build.size) as usize).ok_or(ENOEXEC)?;
    if Some(build) != kernel_build_id() {
        crate::boot_info!("module: built for another kernel (build ID mismatch)");
        return Err(ENOEXEC);
    }

    // Lay out what's loaded: code, read-only data, data; then the GOT.
    // (.eh_frame isn't needed: panics abort.)
    let loaded = |s: &Section| s.flags & SHF_ALLOC != 0 && s.size > 0 && !name_of(s).starts_with(".eh_frame");
    let class = |s: &Section| {
        if s.flags & SHF_EXECINSTR != 0 {
            0
        } else if s.flags & SHF_WRITE != 0 {
            2
        } else {
            1
        }
    };
    let mut place = vec![u64::MAX; shnum]; // offset within its class
    let mut class_size = [0u64; 3];
    for (i, s) in sections.iter().enumerate() {
        if loaded(s) {
            let c = class(s);
            let at = class_size[c].next_multiple_of(s.align);
            place[i] = at;
            class_size[c] = at + s.size;
        }
    }
    // GOT slots for GOT-relative relocations (one per symbol).
    let symtab_idx = sections.iter().position(|s| s.kind == SHT_SYMTAB).ok_or(ENOEXEC)?;
    let symtab = sections[symtab_idx];
    let strtab = sections.get(symtab.link as usize).ok_or(ENOEXEC)?;
    let strtab = image.get(strtab.offset as usize..(strtab.offset + strtab.size) as usize).ok_or(ENOEXEC)?;
    let nsyms = (symtab.size / symtab.entsize.max(24)) as usize;
    let mut got_slot = vec![u32::MAX; nsyms];
    let mut got_count = 0u32;
    for s in sections.iter().filter(|s| s.kind == SHT_RELA && loaded(&sections[s.info as usize])) {
        for r in 0..(s.size / 24) as usize {
            let info = u64_at(image, s.offset as usize + r * 24 + 8)?;
            let (sym, kind) = ((info >> 32) as usize, info as u32);
            if matches!(kind, 9 | 41 | 42) && got_slot.get(sym) == Some(&u32::MAX) {
                got_slot[sym] = got_count;
                got_count += 1;
            }
        }
    }
    let pages_of = |n: u64| n.div_ceil(4096);
    let (text_pages, ro_pages) = (pages_of(class_size[0]), pages_of(class_size[1]));
    let got_at = class_size[2].next_multiple_of(8);
    let data_pages = pages_of(got_at + got_count as u64 * 8);
    let pages = text_pages + ro_pages + data_pages;
    let start = area_alloc(pages.max(1)).ok_or(ENOMEM)?;
    if let Err(e) = map_pages(start, pages.max(1)) {
        unmap_pages(start, pages.max(1));
        return Err(e);
    }
    let class_base = [start, start + text_pages * 4096, start + (text_pages + ro_pages) * 4096];
    let got_base = class_base[2] + got_at;
    let addr_of = |i: usize| class_base[class(&sections[i])] + place[i];

    let result = (|| -> Result<&'static ModuleInfo, i64> {
        // The sections' contents (NOBITS ones are already zero).
        for (i, s) in sections.iter().enumerate() {
            if place[i] != u64::MAX && s.kind != SHT_NOBITS {
                let data = image.get(s.offset as usize..(s.offset + s.size) as usize).ok_or(ENOEXEC)?;
                unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), addr_of(i) as *mut u8, data.len()) };
            }
        }
        // Each symbol's address.
        let mut info_at = None;
        let sym_value = |n: usize| -> Result<u64, i64> {
            let o = symtab.offset as usize + n * 24;
            let shndx = u16_at(image, o + 6)?;
            let value = u64_at(image, o + 8)?;
            match shndx {
                SHN_ABS => Ok(value),
                SHN_UNDEF | SHN_COMMON => {
                    let name = cstr(strtab, u32_at(image, o)? as usize);
                    if name.is_empty() {
                        return Ok(0);
                    }
                    crate::boot_info!("module: unknown symbol {}", name);
                    Err(ENOENT)
                }
                i if place.get(i as usize).is_some_and(|&p| p != u64::MAX) => Ok(addr_of(i as usize) + value),
                _ => Ok(0), // (a section not loaded: debug information)
            }
        };
        for n in 0..nsyms {
            let o = symtab.offset as usize + n * 24;
            if cstr(strtab, u32_at(image, o)? as usize) == "PALLADIUM_MODULE" && u16_at(image, o + 6)? != SHN_UNDEF {
                info_at = Some(sym_value(n)?);
            }
            if let Some(&slot) = got_slot.get(n) {
                if slot != u32::MAX {
                    unsafe { *((got_base + slot as u64 * 8) as *mut u64) = sym_value(n)? };
                }
            }
        }
        // The relocations.
        for rs in sections.iter().filter(|s| s.kind == SHT_RELA) {
            let target = rs.info as usize;
            if place.get(target).is_none_or(|&p| p == u64::MAX) {
                continue;
            }
            for r in 0..(rs.size / 24) as usize {
                let o = rs.offset as usize + r * 24;
                let (offset, info, addend) = (u64_at(image, o)?, u64_at(image, o + 8)?, u64_at(image, o + 16)? as i64);
                let (sym, kind) = ((info >> 32) as usize, info as u32);
                if offset + 8 > sections[target].size + 4 && kind != 1 && kind != 24 {
                    return Err(ENOEXEC);
                }
                let p = addr_of(target) + offset;
                let s = sym_value(sym)?;
                let pc32 = |v: i64| -> Result<(), i64> {
                    let v = i32::try_from(v).map_err(|_| ENOEXEC)?;
                    unsafe { (p as *mut i32).write_unaligned(v) };
                    Ok(())
                };
                match kind {
                    0 => {}
                    1 => unsafe { (p as *mut u64).write_unaligned((s as i64).wrapping_add(addend) as u64) }, // R_X86_64_64
                    2 | 4 => pc32((s as i64).wrapping_add(addend).wrapping_sub(p as i64))?, // PC32, PLT32
                    11 => pc32((s as i64).wrapping_add(addend))?,                            // 32S
                    10 => {
                        // R_X86_64_32 (zero-extended): can't reach the top half.
                        let v = u32::try_from((s as i64).wrapping_add(addend)).map_err(|_| ENOEXEC)?;
                        unsafe { (p as *mut u32).write_unaligned(v) };
                    }
                    24 => unsafe { (p as *mut i64).write_unaligned((s as i64).wrapping_add(addend).wrapping_sub(p as i64)) }, // PC64
                    9 | 41 | 42 => {
                        // GOTPCREL, GOTPCRELX, REX_GOTPCRELX
                        let g = got_base + got_slot[sym] as u64 * 8;
                        pc32((g as i64).wrapping_add(addend).wrapping_sub(p as i64))?;
                    }
                    other => {
                        crate::boot_info!("module: unsupported relocation type {}", other);
                        return Err(ENOEXEC);
                    }
                }
            }
        }
        let info_at = info_at.ok_or_else(|| {
            crate::boot_info!("module: no PALLADIUM_MODULE (use the module! macro)");
            ENOEXEC
        })?;
        let info = unsafe { &*(info_at as *const ModuleInfo) };
        if info.magic != MODULE_MAGIC {
            return Err(ENOEXEC);
        }
        Ok(info)
    })();
    let info = match result {
        Ok(info) => info,
        Err(e) => {
            unmap_pages(start, pages.max(1));
            return Err(e);
        }
    };
    // Code: read-only and executable; read-only data; data: not executable.
    protect(class_base[0], text_pages, PageTableFlags::PRESENT);
    protect(class_base[1], ro_pages, PageTableFlags::PRESENT | PageTableFlags::NO_EXECUTE);
    let name = String::from(info.name);
    if is_loaded(&name) {
        unmap_pages(start, pages.max(1));
        return Err(EEXIST);
    }
    *LOADING.lock() = Some(name.clone());
    let ok = (info.init)();
    *LOADING.lock() = None;
    if let Err(e) = ok {
        forget(&name);
        unmap_pages(start, pages.max(1));
        return Err(e);
    }
    crate::boot_info!("module: loaded {} ({})", name, info.description);
    MODULES.lock().push(Loaded { name, info, start, pages: pages.max(1) });
    Ok(())
}

/// Unload the module `name` (it must not be in use).
pub fn unload(name: &str) -> Result<(), i64> {
    let i = MODULES.lock().iter().position(|m| m.name == name).ok_or(ENOENT)?;
    if users(name) > 0 {
        return Err(EBUSY);
    }
    let m = MODULES.lock().remove(i);
    (m.info.exit)();
    forget(name);
    unmap_pages(m.start, m.pages);
    crate::boot_info!("module: unloaded {}", name);
    Ok(())
}

/// Forget whatever module `name` registered (it's going away).
fn forget(name: &str) {
    crate::mounts::forget_module(name);
    crate::random::forget_module(name);
    crate::sound::forget_module(name);
}

/// How many things use module `name` (mounts of its filesystems, its
/// sound card open): it can't be unloaded while any do.
fn users(name: &str) -> usize {
    crate::mounts::module_users(name) + crate::sound::module_users(name)
}

/// Where module NAME's file is: /lib/modules/VERSION/NAME.ko.
pub fn path_of(name: &str) -> String {
    format!("/lib/modules/{}/{}.ko", crate::VERSION, name)
}

/// Load module `name` if it isn't loaded yet (the kernel needs it: an XFS
/// disk being mounted). Whether it's loaded now.
pub fn request(name: &str) -> bool {
    if is_loaded(name) {
        return true;
    }
    match crate::vfs::read_whole_file(&path_of(name)) {
        Ok(image) => match load(&image) {
            Ok(()) => true,
            Err(e) => {
                crate::boot_info!("module: {} didn't load (error {})", name, e);
                is_loaded(name)
            }
        },
        Err(e) => {
            crate::boot_info!("module: no {} (error {})", path_of(name), e);
            false
        }
    }
}

// ---- Drivers: loaded for the devices found (coldplug) ------------------------

/// The aliases a PCI device answers to: "pci:vVVVVdDDDD" (its IDs),
/// "pci:cCCSS" (its class and subclass), and a virtio device's
/// "virtio:dTTTTTTTT".
fn aliases_of(d: &crate::net::pci::PciDevice) -> Vec<String> {
    let mut out = vec![format!("pci:v{:04X}d{:04X}", d.vendor, d.device), format!("pci:c{:02X}{:02X}", d.class, d.subclass)];
    if let Some(kind) = crate::virtio::device_type(d) {
        out.push(format!("virtio:d{:08X}", kind));
    }
    out
}

/// Load the modules for the devices there are (modules.alias: "alias
/// ALIAS MODULE" lines), as udev does at boot on Linux. The modules loaded.
pub fn coldplug() -> Vec<String> {
    let path = format!("/lib/modules/{}/modules.alias", crate::VERSION);
    let table = match crate::vfs::read_whole_file(&path) {
        Ok(t) => t,
        Err(e) => {
            crate::boot_info!("module: no {} (error {}): no drivers loaded", path, e);
            return Vec::new();
        }
    };
    let table = String::from_utf8_lossy(&table);
    let mut loaded = Vec::new();
    for dev in crate::net::pci::scan() {
        for alias in aliases_of(&dev) {
            for line in table.lines() {
                let mut w = line.split_whitespace();
                if w.next() != Some("alias") || w.next() != Some(alias.as_str()) {
                    continue;
                }
                let Some(module) = w.next() else { continue };
                if !loaded.iter().any(|m| m == module) && !is_loaded(module) && request(module) {
                    loaded.push(String::from(module));
                }
            }
        }
    }
    loaded
}

// ---- Firmware ----------------------------------------------------------------

/// A firmware file a driver needs (a device's microcode, say), from the
/// firmware bundle: /lib/firmware/NAME (the initramfs's firmware/; its
/// WHENCE file says where each came from and its license). Linux's
/// request_firmware.
pub fn request_firmware(name: &str) -> Result<Vec<u8>, i64> {
    if name.is_empty() || name.starts_with('/') || name.split('/').any(|p| p == "..") {
        return Err(EINVAL);
    }
    crate::vfs::read_whole_file(&format!("/lib/firmware/{}", name))
}

// ---- System calls ----------------------------------------------------------

fn root_only() -> Result<(), i64> {
    if crate::process::current_cred().euid != 0 {
        return Err(EPERM);
    }
    Ok(())
}

/// init_module(image, len, params): load a module from memory.
pub fn sys_init_module(image: u64, len: u64, _params: u64) -> i64 {
    if let Err(e) = root_only() {
        return -e;
    }
    if len == 0 || len > 64 << 20 || !crate::memory::is_user_range(image, len, false) {
        return -EFAULT;
    }
    let Some(data) = (unsafe { crate::syscall::user_slice(image, len) }) else { return -EFAULT };
    let data = data.to_vec();
    match load(&data) {
        Ok(()) => 0,
        Err(e) => -e,
    }
}

/// finit_module(fd, params, flags): load a module from an open file.
pub fn sys_finit_module(fd: u64, _params: u64, flags: u64) -> i64 {
    if let Err(e) = root_only() {
        return -e;
    }
    if flags & !0x7 != 0 {
        return -EINVAL;
    }
    let data = match crate::vfs::read_whole_fd(fd) {
        Ok(d) => d,
        Err(e) => return -e,
    };
    match load(&data) {
        Ok(()) => 0,
        Err(e) => -e,
    }
}

/// delete_module(name, flags): unload a module.
pub fn sys_delete_module(name: u64, _flags: u64) -> i64 {
    if let Err(e) = root_only() {
        return -e;
    }
    let name = match crate::vfs::user_string(name) {
        Ok(n) => n,
        Err(e) => return -e,
    };
    match unload(&name) {
        Ok(()) => 0,
        Err(e) => -e,
    }
}
