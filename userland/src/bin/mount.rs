// Copyright (c) 2026 tre4surehunter9
//! mount: show what's mounted where (from /proc/mounts), or mount something
//! (root only):
//!   mount                               what's mounted
//!   mount [-t TYPE] [-o ro] DEVICE DIR  a disk (xfs, ext2; without -t:
//!                                       XFS, then ext2)
//!   mount -t proc|devtmpfs|tmpfs X DIR  the kernel's own filesystems
//!   mount -a                            everything in /etc/fstab not
//!                                       mounted yet (not `noauto` lines)
#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use userlib::fs::{mount, mount_device, strerror};
use userlib::io::read_text;
use userlib::{eprintln, println};

userlib::entry!(main);

const MS_RDONLY: u64 = 1;
/// Filesystems that live in memory (no device).
const VIRTUAL: &[&str] = &["proc", "devtmpfs", "devfs", "tmpfs", "sysfs"];

/// Mount one thing; Err with the message.
fn mount_one(fstype: Option<&str>, options: &str, source: &str, dir: &str) -> Result<(), String> {
    let flags = if options.split(',').any(|o| o == "ro") { MS_RDONLY } else { 0 };
    let r = match fstype {
        Some(t) if VIRTUAL.contains(&t) => mount(t, dir),
        Some(t) => mount_device(source, dir, t, flags),
        // No type: the disk filesystems the kernel reads, in turn.
        None => {
            let mut r = mount_device(source, dir, "xfs", flags);
            if r < 0 {
                r = mount_device(source, dir, "ext2", flags);
            }
            r
        }
    };
    if r < 0 { Err(alloc::format!("{} on {}: {}", source, dir, strerror(r))) } else { Ok(()) }
}

fn mounted() -> Vec<String> {
    read_text("/proc/mounts")
        .map(|t| t.lines().filter_map(|l| l.split_whitespace().nth(1).map(String::from)).collect())
        .unwrap_or_default()
}

/// mount -a: /etc/fstab's lines (DEVICE DIR TYPE OPTIONS ...).
fn mount_all() -> i32 {
    let Some(text) = read_text("/etc/fstab") else {
        eprintln!("mount: can't read /etc/fstab");
        return 1;
    };
    let already = mounted();
    let mut status = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 3 || f[0].starts_with('#') {
            continue;
        }
        let options = f.get(3).copied().unwrap_or("defaults");
        if options.split(',').any(|o| o == "noauto") || f[1] == "/" || already.iter().any(|m| m == f[1]) {
            continue;
        }
        let fstype = if f[2] == "auto" { None } else { Some(f[2]) };
        if let Err(e) = mount_one(fstype, options, f[0], f[1]) {
            eprintln!("mount: {}", e);
            status = 1;
        }
    }
    status
}

fn usage() -> i32 {
    eprintln!("usage: mount [-a] [-t TYPE] [-o OPTIONS] [DEVICE DIR]");
    1
}

fn main(args: userlib::Args) -> i32 {
    let words: Vec<&str> = (1..args.count()).filter_map(|i| args.get(i)).collect();
    if words.is_empty() {
        let Some(text) = read_text("/proc/mounts") else {
            eprintln!("mount: can't read /proc/mounts");
            return 1;
        };
        for line in text.lines() {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() >= 4 {
                println!("{} on {} type {} ({})", f[0], f[1], f[2], f[3]);
            }
        }
        return 0;
    }
    let mut fstype = None;
    let mut options = "";
    let mut all = false;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < words.len() {
        match words[i] {
            "-a" => all = true,
            "-r" => options = "ro",
            "-t" | "-o" if i + 1 < words.len() => {
                if words[i] == "-t" { fstype = Some(words[i + 1]) } else { options = words[i + 1] }
                i += 1;
            }
            w if w.starts_with('-') => return usage(),
            w => rest.push(w),
        }
        i += 1;
    }
    if all {
        return mount_all();
    }
    // mount -t proc DIR (no source) as well as mount -t proc proc DIR.
    let (source, dir) = match rest.as_slice() {
        [source, dir] => (*source, *dir),
        [dir] if fstype.is_some_and(|t| VIRTUAL.contains(&t)) => (fstype.unwrap(), *dir),
        _ => return usage(),
    };
    match mount_one(fstype, options, source, dir) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mount: {}", e);
            1
        }
    }
}
