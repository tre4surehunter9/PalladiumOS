// Copyright (c) 2026 tre4surehunter9
//! reboot: restart the machine.
#![no_std]
#![no_main]

extern crate alloc;

use userlib::{access, eprintln, execve, reboot, strerror, REBOOT_RESTART};

userlib::entry!(main);

fn main(_args: userlib::Args) -> i32 {
    // With OpenRC as the init (it's running: /run/openrc/softlevel), ask it:
    // its shutdown runlevel stops the services first.
    if access("/run/openrc/softlevel", 0) == 0 && access("/usr/sbin/openrc-shutdown", 1) == 0 {
        let env: alloc::vec::Vec<&str> = userlib::environ().collect();
        let r = execve("/usr/sbin/openrc-shutdown", &["openrc-shutdown", "-r", "now"], &env);
        eprintln!("reboot: openrc-shutdown: {}; doing it directly", strerror(-r));
    }
    let r = reboot(REBOOT_RESTART);
    eprintln!("reboot: {}", strerror(-r));
    1
}
