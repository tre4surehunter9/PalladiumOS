// Copyright (c) 2026 tre4surehunter9
//! umount: unmount filesystems (root only).
//!   umount DIR...
#![no_std]
#![no_main]

use userlib::fs::{strerror, umount};
use userlib::eprintln;

userlib::entry!(main);

fn main(args: userlib::Args) -> i32 {
    if args.count() < 2 {
        eprintln!("usage: umount DIR...");
        return 1;
    }
    let mut status = 0;
    for i in 1..args.count() {
        let Some(dir) = args.get(i) else { continue };
        let r = umount(dir);
        if r < 0 {
            eprintln!("umount: {}: {}", dir, strerror(r));
            status = 1;
        }
    }
    status
}
