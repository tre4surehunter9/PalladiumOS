// Copyright (c) 2026 tre4surehunter9
//! poweroff: turn the machine off (works in QEMU).
#![no_std]
#![no_main]

extern crate alloc;

use userlib::{access, eprintln, execve, reboot, strerror, REBOOT_POWER_OFF};

userlib::entry!(main);

fn main(_args: userlib::Args) -> i32 {
    // With OpenRC as the init (it's running: /run/openrc/softlevel), ask it:
    // its shutdown runlevel stops the services first.
    if access("/run/openrc/softlevel", 0) == 0 && access("/usr/sbin/openrc-shutdown", 1) == 0 {
        let env: alloc::vec::Vec<&str> = userlib::environ().collect();
        let r = execve("/usr/sbin/openrc-shutdown", &["openrc-shutdown", "-p", "now"], &env);
        eprintln!("poweroff: openrc-shutdown: {}; doing it directly", strerror(-r));
    }
    let r = reboot(REBOOT_POWER_OFF);
    eprintln!("poweroff: {}", strerror(-r));
    1
}
