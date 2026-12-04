// Copyright (c) 2026 tre4surehunter9
//! The real-time clock (CMOS): the date and time, read once at boot. After
//! that, the time is kept by adding the timer ticks since boot.

use core::sync::atomic::{AtomicU64, Ordering};
use x86_64::instructions::port::Port;

/// Unix time (seconds since 1970-01-01 UTC) when the kernel booted.
static BOOT_TIME: AtomicU64 = AtomicU64::new(0);
/// What the date was set by (settimeofday, clock_settime, adjtimex: ntpd,
/// `date -s`), in nanoseconds, on top of the CMOS clock's at boot.
static OFFSET_NS: core::sync::atomic::AtomicI64 = core::sync::atomic::AtomicI64::new(0);

fn cmos(reg: u8) -> u8 {
    unsafe {
        Port::<u8>::new(0x70).write(reg | 0x80); // 0x80: keep NMIs disabled
        Port::<u8>::new(0x71).read()
    }
}

fn updating() -> bool {
    cmos(0x0A) & 0x80 != 0
}

/// Days from 1970-01-01 to the given date (proleptic Gregorian calendar).
pub(crate) fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp as i64 + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The CMOS clock now, as Unix time (it's assumed to be UTC, which is
/// what QEMU provides).
pub fn cmos_unix() -> i64 {
    // Read twice until two reads agree, so we don't catch it mid-update.
    let read = || {
        while updating() {}
        [cmos(0x00), cmos(0x02), cmos(0x04), cmos(0x07), cmos(0x08), cmos(0x09), cmos(0x32)]
    };
    let mut values = read();
    loop {
        let again = read();
        if again == values {
            break;
        }
        values = again;
    }
    let status_b = cmos(0x0B);
    let bcd = |v: u8| if status_b & 0x04 == 0 { (v & 0x0F) + (v >> 4) * 10 } else { v };
    let [sec, min, hour, day, month, year, century] = values;
    let (sec, min, day, month, year) = (bcd(sec), bcd(min), bcd(day), bcd(month), bcd(year));
    // 12-hour mode has the PM flag in bit 7.
    let pm = status_b & 0x02 == 0 && hour & 0x80 != 0;
    let mut hour = bcd(hour & 0x7F);
    if pm {
        hour = (hour % 12) + 12;
    }
    let century = if century != 0 { bcd(century) as i64 } else { 20 };
    let full_year = century * 100 + year as i64;
    let days = days_from_civil(full_year, month as u32, day as u32);
    days * 86400 + hour as i64 * 3600 + min as i64 * 60 + sec as i64
}

/// Read the CMOS clock at boot.
pub fn init() {
    BOOT_TIME.store(cmos_unix().max(0) as u64, Ordering::Relaxed);
}

/// The date (year, month 1-12, day) of a day counted from 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

fn cmos_write(reg: u8, value: u8) {
    unsafe {
        Port::<u8>::new(0x70).write(reg | 0x80);
        Port::<u8>::new(0x71).write(value);
    }
}

/// Set the CMOS clock to `unix` (UTC), in the format it keeps (BCD or
/// binary, 12 or 24 hours): hwclock -w, so the time survives a reboot.
pub fn write_cmos(unix: i64) {
    let unix = unix.max(0);
    let (y, mo, d) = civil_from_days(unix / 86400);
    let secs = unix % 86400;
    let (h, mi, s) = ((secs / 3600) as u8, (secs / 60 % 60) as u8, (secs % 60) as u8);
    let status_b = cmos(0x0B);
    let bcd = |v: u8| if status_b & 0x04 == 0 { (v / 10) << 4 | (v % 10) } else { v };
    let hour = if status_b & 0x02 != 0 {
        bcd(h)
    } else {
        // 12-hour mode: 12, 1..11, with the PM flag.
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        bcd(h12) | if h >= 12 { 0x80 } else { 0 }
    };
    let weekday = ((unix / 86400 + 4) % 7 + 1) as u8; // 1: Sunday
    x86_64::instructions::interrupts::without_interrupts(|| {
        cmos_write(0x0B, status_b | 0x80); // stop updates while writing
        cmos_write(0x00, bcd(s));
        cmos_write(0x02, bcd(mi));
        cmos_write(0x04, hour);
        cmos_write(0x06, bcd(weekday));
        cmos_write(0x07, bcd(d as u8));
        cmos_write(0x08, bcd(mo as u8));
        cmos_write(0x09, bcd((y % 100) as u8));
        cmos_write(0x32, bcd((y / 100) as u8));
        cmos_write(0x0B, status_b & !0x80);
    });
}

/// /dev/rtc0's ioctls (Linux's, as hwclock uses them): RTC_RD_TIME reads
/// the CMOS clock, RTC_SET_TIME sets it (root only). A struct rtc_time:
/// nine ints (sec, min, hour, mday, mon 0-11, year - 1900, wday, yday,
/// isdst).
pub fn ioctl(request: u64, arg: u64) -> i64 {
    const RTC_RD_TIME: u64 = 0x8024_7009;
    const RTC_SET_TIME: u64 = 0x4024_700a;
    use crate::syscall::{user_slice, user_slice_mut, EFAULT, EINVAL, ENOTTY, EPERM};
    match request {
        RTC_RD_TIME => {
            let unix = cmos_unix();
            let days = unix.div_euclid(86400);
            let (y, mo, d) = civil_from_days(days);
            let secs = unix.rem_euclid(86400);
            let yday = days - crate::rtc::days_from_civil(y, 1, 1);
            let fields = [secs % 60, secs / 60 % 60, secs / 3600, d as i64, mo as i64 - 1, y - 1900, (days + 4).rem_euclid(7), yday, 0];
            let Some(out) = (unsafe { user_slice_mut(arg, 36) }) else { return -EFAULT };
            for (i, v) in fields.iter().enumerate() {
                out[i * 4..i * 4 + 4].copy_from_slice(&(*v as i32).to_le_bytes());
            }
            0
        }
        RTC_SET_TIME => {
            if crate::process::current_cred().euid != 0 {
                return -EPERM;
            }
            let Some(b) = (unsafe { user_slice(arg, 36) }) else { return -EFAULT };
            let f = |i: usize| i32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap()) as i64;
            let (s, mi, h, d, mo, y) = (f(0), f(1), f(2), f(3), f(4) + 1, f(5) + 1900);
            if !(0..60).contains(&s) || !(0..60).contains(&mi) || !(0..24).contains(&h) || !(1..=31).contains(&d) || !(1..=12).contains(&mo) || y < 1970 {
                return -EINVAL;
            }
            write_cmos(days_from_civil(y, mo as u32, d as u32) * 86400 + h * 3600 + mi * 60 + s);
            0
        }
        _ => -ENOTTY,
    }
}

/// Current Unix time in nanoseconds.
pub fn now_ns() -> u64 {
    let base = BOOT_TIME.load(Ordering::Relaxed) * 1_000_000_000 + crate::process::clock_ns();
    (base as i64).saturating_add(OFFSET_NS.load(Ordering::Relaxed)).max(0) as u64
}

/// Set the date (Unix time in nanoseconds). Until the next boot: the CMOS
/// clock stays as it is.
pub fn set_ns(ns: u64) {
    let base = BOOT_TIME.load(Ordering::Relaxed) * 1_000_000_000 + crate::process::clock_ns();
    OFFSET_NS.store(ns as i64 - base as i64, Ordering::Relaxed);
}

/// Move the date by `delta` nanoseconds (adjtimex's offsets: stepped at
/// once, not slewed).
pub fn adjust_ns(delta: i64) {
    OFFSET_NS.fetch_add(delta, Ordering::Relaxed);
}

/// Current Unix time in seconds.
pub fn now() -> u64 {
    now_ns() / 1_000_000_000
}
