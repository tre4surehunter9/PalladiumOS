// Copyright (c) 2026 tre4surehunter9
//! stat: show a file's details (type, size, permissions, inode, links, time).
//!   stat FILE...                  the details, as GNU stat shows them
//!   stat -c FORMAT FILE...        just what FORMAT asks for, one line each
//!   stat --printf=FORMAT FILE...  the same without the newline (\n, \t)
//!   stat -L ...                   follow symbolic links
//! FORMAT, as GNU stat's: %n name, %N name -> target, %s size, %b blocks,
//! %B block unit (512), %o I/O block size, %f mode in hex, %a permissions
//! in octal, %A as rwx, %F type, %u %U owner (id, name), %g %G group,
//! %i inode, %h links, %d %D device (decimal, hex), %t %T a device file's
//! major and minor (hex), %x %y %z access, change and modify times, %X %Y
//! %Z as seconds since 1970, %W %w birth (unknown: 0, -), %% a percent sign.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use userlib::users::{group_name, user_name};
use userlib::*;

userlib::entry!(main);

const S_IFBLK: u32 = 0o060000;

fn kind(st: &Stat) -> &'static str {
    match st.st_mode & S_IFMT {
        S_IFDIR => "directory",
        S_IFREG => if st.st_size == 0 { "regular empty file" } else { "regular file" },
        S_IFLNK => "symbolic link",
        S_IFCHR => "character special file",
        S_IFBLK => "block special file",
        S_IFIFO => "fifo",
        S_IFSOCK => "socket",
        _ => "unknown",
    }
}

/// "drwxr-xr-x" (s/S: setuid/setgid, t/T: sticky), as ls -l.
fn mode_string(mode: u32) -> String {
    let kind = match mode & S_IFMT {
        S_IFDIR => 'd',
        S_IFLNK => 'l',
        S_IFCHR => 'c',
        S_IFBLK => 'b',
        S_IFIFO => 'p',
        S_IFSOCK => 's',
        _ => '-',
    };
    let mut s = String::new();
    s.push(kind);
    for (shift, special, mark) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let bits = (mode >> shift) & 7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(match (mode & special != 0, bits & 1 != 0) {
            (true, true) => mark,
            (true, false) => mark.to_ascii_uppercase(),
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    s
}

fn time_string(secs: i64, nsec: i64) -> String {
    let (y, mo, d, h, mi, s) = civil_time(secs.max(0) as u64);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:09} +0000", y, mo, d, h, mi, s, nsec.max(0))
}

fn link_target(path: &str) -> Option<String> {
    let mut buf = [0u8; 4096];
    readlink(path, &mut buf).ok().map(String::from)
}

/// FORMAT for one file.
fn format(fmt: &str, path: &str, st: &Stat, escapes: bool) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if escapes && c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push('\\'),
            }
            continue;
        }
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(spec) = chars.next() else {
            out.push('%');
            break;
        };
        let major = (st.st_rdev >> 8) & 0xfff;
        let minor = (st.st_rdev & 0xff) | ((st.st_rdev >> 12) & 0xfff00);
        let piece = match spec {
            '%' => String::from("%"),
            'n' => String::from(path),
            'N' => match (st.st_mode & S_IFMT == S_IFLNK).then(|| link_target(path)).flatten() {
                Some(t) => format!("'{}' -> '{}'", path, t),
                None => format!("'{}'", path),
            },
            's' => format!("{}", st.st_size),
            'b' => format!("{}", st.st_blocks),
            'B' => String::from("512"),
            'o' => format!("{}", st.st_blksize),
            'f' => format!("{:x}", st.st_mode),
            'a' => format!("{:o}", st.st_mode & 0o7777),
            'A' => mode_string(st.st_mode),
            'F' => String::from(kind(st)),
            'u' => format!("{}", st.st_uid),
            'U' => user_name(st.st_uid),
            'g' => format!("{}", st.st_gid),
            'G' => group_name(st.st_gid),
            'i' => format!("{}", st.st_ino),
            'h' => format!("{}", st.st_nlink),
            'd' => format!("{}", st.st_dev),
            'D' => format!("{:x}", st.st_dev),
            't' => format!("{:x}", major),
            'T' => format!("{:x}", minor),
            'x' => time_string(st.st_atime, st.st_atime_nsec),
            'y' => time_string(st.st_mtime, st.st_mtime_nsec),
            'z' => time_string(st.st_ctime, st.st_ctime_nsec),
            'X' => format!("{}", st.st_atime),
            'Y' => format!("{}", st.st_mtime),
            'Z' => format!("{}", st.st_ctime),
            'W' => String::from("0"),
            'w' => String::from("-"),
            other => format!("?{}", other),
        };
        out.push_str(&piece);
    }
    out
}

fn show(path: &str, st: &Stat) {
    print!("  File: {}", path);
    if st.is_symlink() {
        if let Some(t) = link_target(path) {
            print!(" -> {}", t);
        }
    }
    println!();
    println!("  Size: {:<10} Blocks: {:<6} {}", st.st_size, st.st_blocks, kind(st));
    println!("Device: {:<9} Inode: {:<7} Links: {}", st.st_dev, st.st_ino, st.st_nlink);
    println!("Access: ({:04o})  Uid: {}  Gid: {}", st.st_mode & 0o7777, st.st_uid, st.st_gid);
    let (y, mo, d, h, mi, s) = civil_time(st.st_mtime.max(0) as u64);
    println!("Modify: {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", y, mo, d, h, mi, s);
}

fn main(args: Args) -> i32 {
    let mut fmt: Option<(String, bool)> = None; // (FORMAT, printf-style)
    let mut follow = false;
    let mut paths = alloc::vec::Vec::new();
    let mut i = 1;
    while i < args.count() {
        let a = args.get(i).unwrap_or("");
        if let Some(f) = a.strip_prefix("--format=") {
            fmt = Some((String::from(f), false));
        } else if let Some(f) = a.strip_prefix("--printf=") {
            fmt = Some((String::from(f), true));
        } else if a == "-c" || a == "--format" || a == "--printf" {
            i += 1;
            let Some(f) = args.get(i) else {
                eprintln!("stat: {} needs a format", a);
                return 1;
            };
            fmt = Some((String::from(f), a == "--printf"));
        } else if a == "-L" || a == "--dereference" {
            follow = true;
        } else if a == "--" {
            paths.extend((i + 1..args.count()).filter_map(|j| args.get(j)));
            break;
        } else if a.starts_with('-') && a.len() > 1 {
            eprintln!("stat: unknown option {}", a);
            return 1;
        } else {
            paths.push(a);
        }
        i += 1;
    }
    if paths.is_empty() {
        eprintln!("usage: stat [-L] [-c FORMAT | --printf=FORMAT] FILE...");
        return 1;
    }
    let mut status = 0;
    for path in paths {
        let st = match if follow { stat(path) } else { lstat(path) } {
            Ok(st) => st,
            Err(e) => {
                eprintln!("stat: cannot stat '{}': {}", path, strerror(-e));
                status = 1;
                continue;
            }
        };
        match &fmt {
            Some((f, true)) => print!("{}", format(f, path, &st, true)),
            Some((f, false)) => println!("{}", format(f, path, &st, false)),
            None => show(path, &st),
        }
    }
    status
}
