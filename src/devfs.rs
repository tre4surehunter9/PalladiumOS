// Copyright (c) 2026 tre4surehunter9
//! /dev: device files. Opening one gives a device instead of a file:
//! /dev/null (discards writes, reads are end-of-file), /dev/zero (reads
//! zeros), /dev/random and /dev/urandom (random bytes, as getrandom),
//! /dev/console (the screen and keyboard), /dev/tty (the opener's
//! controlling terminal), /dev/ptmx (a new pseudo-terminal) and /dev/pts/N
//! (the pseudo-terminals in use, see pty.rs), /dev/fb0, the mouse, and
//! /dev/input/eventN (evdev.rs), and /dev/dsp and /dev/mixer (sound, see
//! sound.rs).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::mounts::{Device, FileSystem, FileType, FsResult, Ino, Meta};
use crate::syscall::{EACCES, ENOENT, ENOTDIR, EPERM};

const ROOT: Ino = 1;
/// /dev/pts, and /dev/pts/N at PTS_BASE + N.
const PTS_DIR: Ino = 50;
/// /dev/shm: an empty directory, where the kernel (and `alpine`) mount an
/// in-memory filesystem for shared memory (shm_open, named semaphores).
const SHM_DIR: Ino = 51;
const PTS_BASE: Ino = 100;
const DEVICES: &[(&str, Device)] = &[
    ("console", Device::Console),
    ("dsp", Device::Dsp),
    ("fb0", Device::Fb),
    ("mixer", Device::Mixer),
    ("null", Device::Null),
    ("psaux", Device::Mouse),
    ("ptmx", Device::Ptmx),
    ("random", Device::Random),
    ("rtc", Device::Rtc),
    ("rtc0", Device::Rtc),
    ("tty", Device::Tty),
    // The console as virtual terminals 0 and 1 (an X server asks for them).
    ("tty0", Device::Console),
    ("tty1", Device::Console),
    ("urandom", Device::Random),
    ("zero", Device::Zero),
];
/// /dev/input, and /dev/input/mice in it, and eventN at EVENT_BASE + N.
const INPUT_DIR: Ino = 52;
const MICE: Ino = 53;
const EVENT_BASE: Ino = 54;
/// /dev/dri, and /dev/dri/card0 in it (DRM, when there's a screen for it).
const DRI_DIR: Ino = 60;
const CARD0: Ino = 61;

pub struct DevFs;

/// Sockets' names and named pipes made in /dev (syslogd's /dev/log), kept in
/// memory until the next boot: (name, inode, kind, mode, owner, group). One
/// list for every mount of /dev, as Linux's one devtmpfs.
struct Made {
    name: String,
    ino: Ino,
    kind: FileType,
    perm: u32,
    uid: u32,
    gid: u32,
}
static MADE: spin::Mutex<Vec<Made>> = spin::Mutex::new(Vec::new());
const MADE_BASE: Ino = 10_000;
static NEXT_MADE: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(MADE_BASE);

/// /dev/input/eventN's N, for devices that exist.
fn event_number(ino: Ino) -> Option<u8> {
    let n = ino.checked_sub(EVENT_BASE)? as usize;
    crate::evdev::present(n).then_some(n as u8)
}

fn pts_number(ino: Ino) -> Option<u32> {
    (PTS_BASE..PTS_BASE + crate::pty::MAX_PTYS as Ino).contains(&ino).then(|| (ino - PTS_BASE) as u32)
}

impl FileSystem for DevFs {
    fn name(&self) -> &'static str {
        "devfs"
    }

    fn root(&self) -> Ino {
        ROOT
    }

    fn lookup(&mut self, dir: Ino, name: &str) -> FsResult<Ino> {
        match dir {
            ROOT if name == "pts" => Ok(PTS_DIR),
            ROOT if name == "shm" => Ok(SHM_DIR),
            ROOT if name == "input" => Ok(INPUT_DIR),
            ROOT if name == "dri" && crate::drm::present() => Ok(DRI_DIR),
            DRI_DIR if name == "card0" => Ok(CARD0),
            DRI_DIR => Err(ENOENT),
            INPUT_DIR if name == "mice" => Ok(MICE),
            INPUT_DIR => {
                let n: u8 = name.strip_prefix("event").and_then(|n| n.parse().ok()).ok_or(ENOENT)?;
                event_number(EVENT_BASE + n as Ino).map(|n| EVENT_BASE + n as Ino).ok_or(ENOENT)
            }
            ROOT => DEVICES
                .iter()
                .position(|(n, _)| *n == name)
                .map(|i| i as Ino + 2)
                .or_else(|| MADE.lock().iter().find(|m| m.name == name).map(|m| m.ino))
                .ok_or(ENOENT),
            PTS_DIR => {
                let n: u32 = name.parse().map_err(|_| ENOENT)?;
                crate::pty::get(n).map(|_| PTS_BASE + n as Ino).ok_or(ENOENT)
            }
            _ => Err(ENOTDIR),
        }
    }

    fn meta(&mut self, ino: Ino) -> FsResult<Meta> {
        if ino >= MADE_BASE {
            let made = MADE.lock();
            let m = made.iter().find(|m| m.ino == ino).ok_or(ENOENT)?;
            return Ok(Meta { ino, kind: m.kind, size: 0, perm: m.perm, nlink: 1, mtime: 0, uid: m.uid, gid: m.gid });
        }
        let (kind, perm, uid, gid) = if ino == ROOT || ino == PTS_DIR {
            (FileType::Dir, 0o755, 0, 0)
        } else if ino == SHM_DIR {
            (FileType::Dir, 0o1777, 0, 0)
        } else if ino == INPUT_DIR || ino == DRI_DIR {
            (FileType::Dir, 0o755, 0, 0)
        } else if ino == CARD0 {
            (FileType::CharDevice(Device::Drm), 0o666, 0, 0)
        } else if ino == MICE {
            (FileType::CharDevice(Device::Mouse), 0o660, 0, 0)
        } else if let Some(n) = event_number(ino) {
            (FileType::CharDevice(Device::Event(n)), 0o660, 0, 0)
        } else if let Some(n) = pts_number(ino) {
            let (uid, gid, mode) = crate::pty::owner(n).ok_or(ENOENT)?;
            (FileType::CharDevice(Device::Pts(n)), mode, uid, gid)
        } else {
            let (_, dev) = DEVICES.get((ino as usize).wrapping_sub(2)).ok_or(ENOENT)?;
            let perm = if *dev == Device::Console { 0o600 } else { 0o666 };
            (FileType::CharDevice(*dev), perm, 0, 0)
        };
        Ok(Meta { ino, kind, size: 0, perm, nlink: 1, mtime: 0, uid, gid })
    }

    // Device data never goes through the filesystem (see vfs.rs).
    fn read(&mut self, _ino: Ino, _offset: u64, _buf: &mut [u8]) -> FsResult<usize> {
        Err(EACCES)
    }

    fn write(&mut self, _ino: Ino, _offset: u64, _data: &[u8]) -> FsResult<usize> {
        Err(EACCES)
    }

    fn truncate(&mut self, _ino: Ino, _len: u64) -> FsResult<()> {
        Ok(()) // `> /dev/null` truncates: nothing to do
    }

    fn readdir(&mut self, dir: Ino) -> FsResult<Vec<(String, Ino, FileType)>> {
        match dir {
            ROOT => {
                let mut v: Vec<_> = DEVICES
                    .iter()
                    .enumerate()
                    .map(|(i, (n, d))| (n.to_string(), i as Ino + 2, FileType::CharDevice(*d)))
                    .collect();
                v.extend(MADE.lock().iter().map(|m| (m.name.clone(), m.ino, m.kind)));
                v.push(("pts".to_string(), PTS_DIR, FileType::Dir));
                v.push(("shm".to_string(), SHM_DIR, FileType::Dir));
                v.push(("input".to_string(), INPUT_DIR, FileType::Dir));
                if crate::drm::present() {
                    v.push(("dri".to_string(), DRI_DIR, FileType::Dir));
                }
                Ok(v)
            }
            SHM_DIR => Ok(Vec::new()),
            DRI_DIR => Ok(alloc::vec![("card0".to_string(), CARD0, FileType::CharDevice(Device::Drm))]),
            INPUT_DIR => {
                let mut v = alloc::vec![("mice".to_string(), MICE, FileType::CharDevice(Device::Mouse))];
                for n in (0..crate::evdev::DEVICES).filter(|&n| crate::evdev::present(n)) {
                    v.push((format!("event{}", n), EVENT_BASE + n as Ino, FileType::CharDevice(Device::Event(n as u8))));
                }
                Ok(v)
            }
            PTS_DIR => Ok(crate::pty::list()
                .into_iter()
                .map(|n| (format!("{}", n), PTS_BASE + n as Ino, FileType::CharDevice(Device::Pts(n))))
                .collect()),
            _ => Err(ENOTDIR),
        }
    }

    /// Sockets' names (bind: /dev/log) and named pipes can be made in /dev
    /// itself (by root: it's mode 755); devices can't (they're all here).
    fn create(&mut self, dir: Ino, name: &str, kind: FileType, perm: u32) -> FsResult<Ino> {
        if dir != ROOT || !matches!(kind, FileType::Socket | FileType::Fifo) {
            return Err(EPERM);
        }
        if self.lookup(ROOT, name).is_ok() || ["pts", "shm", "input", "dri"].contains(&name) {
            return Err(crate::syscall::EEXIST);
        }
        let cred = crate::process::current_cred();
        let ino = NEXT_MADE.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
        MADE.lock().push(Made { name: name.to_string(), ino, kind, perm, uid: cred.euid, gid: cred.egid });
        Ok(ino)
    }

    fn remove(&mut self, dir: Ino, name: &str, _is_dir: bool) -> FsResult<()> {
        let mut made = MADE.lock();
        match made.iter().position(|m| m.name == name) {
            Some(i) if dir == ROOT => {
                made.remove(i);
                Ok(())
            }
            _ => Err(EPERM),
        }
    }

    /// A pseudo-terminal's owner and mode can change (grantpt, and servers
    /// giving a user their terminal).
    fn chmod(&mut self, ino: Ino, perm: u32) -> FsResult<()> {
        let n = pts_number(ino).ok_or(EPERM)?;
        crate::pty::set_owner(n, None, None, Some(perm)).then_some(()).ok_or(ENOENT)
    }

    fn chown(&mut self, ino: Ino, uid: u32, gid: u32) -> FsResult<()> {
        let n = pts_number(ino).ok_or(EPERM)?;
        let keep = u32::MAX; // chown(-1) leaves it
        let ok = crate::pty::set_owner(n, (uid != keep).then_some(uid), (gid != keep).then_some(gid), None);
        ok.then_some(()).ok_or(ENOENT)
    }
}
