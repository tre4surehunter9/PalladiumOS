// Copyright (c) 2026 tre4surehunter9
//! The initramfs: files the bootloader loads into memory with the kernel
//! (its ramdisk), the firmware bundle (palladium-firmware), mounted
//! read-only: its modules/ at /lib/modules (the kernel's modules,
//! /lib/modules/VERSION/NAME.ko, modules.dep for modprobe, modules.alias
//! for loading drivers at boot), its firmware/ at /lib/firmware (files
//! drivers load: module::request_firmware). The runner makes it for each
//! kernel (tools/runner: its modules, built for it).
//!
//! The format is Linux's initramfs format: a cpio archive ("newc": a
//! "070701" header of hex fields, the name, then the data, each padded to 4
//! bytes; "TRAILER!!!" ends it).

use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::mounts::{FileSystem, FileType, FsResult, FsStats, Ino, Meta};
use crate::syscall::{ENOENT, ENOTDIR, EROFS};

const ROOT: Ino = 1;

struct Entry {
    /// Its path in the archive (no leading "/"; "" is the root).
    path: String,
    dir: bool,
    perm: u32,
    mtime: u64,
    data: &'static [u8],
}

pub struct Initramfs {
    /// Inode n is entries[n - 1] (the root is entries[0]).
    entries: Vec<Entry>,
}

fn hex(b: &[u8]) -> Option<u64> {
    u64::from_str_radix(core::str::from_utf8(b).ok()?, 16).ok()
}

impl Initramfs {
    /// Read the cpio archive in `data`: the part under `top`/ (or all of
    /// it, for "").
    pub fn parse(data: &'static [u8], top: &str) -> Option<Initramfs> {
        let mut entries = alloc::vec![Entry { path: String::new(), dir: true, perm: 0o755, mtime: 0, data: &[] }];
        let mut off = 0;
        while off + 110 <= data.len() {
            let h = &data[off..off + 110];
            if &h[0..6] != b"070701" && &h[0..6] != b"070702" {
                return None;
            }
            let field = |i: usize| hex(&h[6 + i * 8..14 + i * 8]);
            let (mode, mtime, size, namesize) = (field(1)?, field(5)?, field(6)? as usize, field(11)? as usize);
            let name_at = off + 110;
            let name = data.get(name_at..name_at + namesize.saturating_sub(1))?;
            let name = core::str::from_utf8(name).ok()?.trim_start_matches("./").trim_start_matches('/');
            let data_at = (name_at + namesize).next_multiple_of(4);
            let body = data.get(data_at..data_at + size)?;
            off = (data_at + size).next_multiple_of(4);
            if name == "TRAILER!!!" {
                break;
            }
            if name.is_empty() || name == "." {
                continue;
            }
            let name = if top.is_empty() {
                name
            } else {
                match name.strip_prefix(top).and_then(|n| n.strip_prefix('/')) {
                    Some(n) if !n.is_empty() => n,
                    _ => continue,
                }
            };
            let dir = mode & 0o170000 == 0o040000;
            // Folders the archive leaves out (a file listed alone).
            let mut at = 0;
            while let Some(i) = name[at..].find('/') {
                let parent = &name[..at + i];
                if !entries.iter().any(|e| e.path == parent) {
                    entries.push(Entry { path: parent.to_string(), dir: true, perm: 0o755, mtime, data: &[] });
                }
                at += i + 1;
            }
            if !entries.iter().any(|e| e.path == name) {
                entries.push(Entry { path: name.to_string(), dir, perm: (mode & 0o7777) as u32, mtime, data: body });
            }
        }
        Some(Initramfs { entries })
    }

    fn entry(&self, ino: Ino) -> FsResult<&Entry> {
        self.entries.get((ino as usize).wrapping_sub(1)).ok_or(ENOENT)
    }

    fn files(&self) -> usize {
        self.entries.iter().filter(|e| !e.dir).count()
    }
}

fn parent_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

impl FileSystem for Initramfs {
    fn name(&self) -> &'static str {
        "initramfs"
    }
    fn root(&self) -> Ino {
        ROOT
    }
    fn lookup(&mut self, dir: Ino, name: &str) -> FsResult<Ino> {
        let d = self.entry(dir)?;
        if !d.dir {
            return Err(ENOTDIR);
        }
        let want = if d.path.is_empty() { name.to_string() } else { alloc::format!("{}/{}", d.path, name) };
        self.entries.iter().position(|e| e.path == want).map(|i| i as Ino + 1).ok_or(ENOENT)
    }
    fn meta(&mut self, ino: Ino) -> FsResult<Meta> {
        let e = self.entry(ino)?;
        Ok(Meta {
            ino,
            kind: if e.dir { FileType::Dir } else { FileType::File },
            size: e.data.len() as u64,
            perm: e.perm,
            nlink: 1,
            mtime: e.mtime,
            uid: 0,
            gid: 0,
        })
    }
    fn read(&mut self, ino: Ino, offset: u64, buf: &mut [u8]) -> FsResult<usize> {
        let data = self.entry(ino)?.data;
        let start = (offset as usize).min(data.len());
        let n = buf.len().min(data.len() - start);
        buf[..n].copy_from_slice(&data[start..start + n]);
        Ok(n)
    }
    fn write(&mut self, _: Ino, _: u64, _: &[u8]) -> FsResult<usize> {
        Err(EROFS)
    }
    fn truncate(&mut self, _: Ino, _: u64) -> FsResult<()> {
        Err(EROFS)
    }
    fn readdir(&mut self, dir: Ino) -> FsResult<Vec<(String, Ino, FileType)>> {
        let d = self.entry(dir)?;
        if !d.dir {
            return Err(ENOTDIR);
        }
        let path = d.path.clone();
        Ok(self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.path.is_empty() && parent_of(&e.path) == path)
            .map(|(i, e)| {
                let name = e.path.rsplit('/').next().unwrap_or("").to_string();
                (name, i as Ino + 1, if e.dir { FileType::Dir } else { FileType::File })
            })
            .collect())
    }
    fn create(&mut self, _: Ino, _: &str, _: FileType, _: u32) -> FsResult<Ino> {
        Err(EROFS)
    }
    fn remove(&mut self, _: Ino, _: &str, _: bool) -> FsResult<()> {
        Err(EROFS)
    }
    fn statfs(&mut self) -> FsStats {
        let bytes: usize = self.entries.iter().map(|e| e.data.len()).sum();
        FsStats { block_size: 4096, blocks: bytes.div_ceil(4096) as u64, free_blocks: 0, files: self.entries.len() as u64, free_files: 0 }
    }
}

/// Mount the bootloader's ramdisk (`addr`, `len`: where it's mapped): its
/// modules/ at /lib/modules, its firmware/ at /lib/firmware. How many
/// files it has, or None if it isn't an initramfs.
pub fn init(addr: u64, len: u64) -> Option<usize> {
    let data: &'static [u8] = unsafe { core::slice::from_raw_parts(addr as *const u8, len as usize) };
    let modules = Initramfs::parse(data, "modules")?;
    let firmware = Initramfs::parse(data, "firmware")?;
    let files = modules.files() + firmware.files();
    // (Their folders, for paths to go through: /lib may not be there yet.)
    for dir in ["/lib", "/lib/modules", "/lib/firmware"] {
        let _ = crate::filesystem::make_dir(dir);
    }
    crate::mounts::mount("/lib/modules", Box::new(modules));
    crate::mounts::mount("/lib/firmware", Box::new(firmware));
    Some(files)
}

/// Mount the initramfs the bootloader loaded, if it did.
pub fn from_boot_info(info: &bootloader_api::BootInfo) -> Option<usize> {
    let addr = info.ramdisk_addr.into_option()?;
    if info.ramdisk_len == 0 {
        return None;
    }
    init(addr, info.ramdisk_len)
}
