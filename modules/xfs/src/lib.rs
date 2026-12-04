// Copyright (c) 2026 tre4surehunter9
//! XFS, read-only: disks made by Linux's mkfs.xfs (v5, with CRCs: what
//! mkfs.xfs makes today; v4 too), mounted with `mount -t xfs /dev/vdX DIR`.
//!
//! What's read:
//! * the superblock (block size, allocation groups, the root inode);
//! * inodes (v1 to v3) by number: allocation group, block, and place in it
//!   (with big timestamps and 64-bit extent counts, mkfs.xfs's defaults);
//! * a file's data fork in each of its formats: in the inode itself
//!   ("local": small directories and symlinks), a list of extents, or a
//!   B+tree of extents (big, fragmented files and directories); unwritten
//!   extents and holes read as zeros;
//! * directories in each format: shortform (in the inode), single-block,
//!   leaf and node (their data blocks, which hold every entry; the hash
//!   indexes after them aren't needed to list or find names);
//! * symlinks, in the inode or in blocks of their own (v5: with a header).
//!
//! Writing isn't there: XFS changes go through its journal (the log), which
//! this doesn't implement. Everything that would write answers EROFS.
//! All numbers on the disk are big-endian.
//!
//! A loadable module (xfs.ko, in /lib/modules/VERSION): mounting an XFS
//! disk loads it, or `modprobe xfs`; `rmmod xfs` once nothing's mounted.
#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use palladiumos::block::BlockDevice;
use palladiumos::mounts::{FileSystem, FileType, FsResult, FsStats, Ino, Meta};
use palladiumos::syscall::{EINVAL, EIO, ENOENT, ENOTDIR, EROFS};

const XFS_SB_MAGIC: u32 = 0x5846_5342; // "XFSB"
const XFS_DINODE_MAGIC: u16 = 0x494e; // "IN"
const BMAP_MAGIC: u32 = 0x424d_4150; // "BMAP" (v4 B+tree block)
const BMAP3_MAGIC: u32 = 0x424d_4133; // "BMA3" (v5)
const DIR2_BLOCK_MAGIC: u32 = 0x5844_3242; // "XD2B"
const DIR2_DATA_MAGIC: u32 = 0x5844_3244; // "XD2D"
const DIR3_BLOCK_MAGIC: u32 = 0x5844_4233; // "XDB3"
const DIR3_DATA_MAGIC: u32 = 0x5844_4433; // "XDD3"
const SYMLINK_MAGIC: u32 = 0x5853_4c4d; // "XSLM"
/// Where a directory's leaf (index) blocks start: everything before is data.
const DIR2_LEAF_OFFSET: u64 = 1 << 35;
const INCOMPAT_FTYPE: u32 = 1;
const VERSION2_FTYPE: u32 = 0x200;
/// Inode flags2: timestamps as nanoseconds (64 bits), not seconds.
const DIFLAG2_BIGTIME: u64 = 1 << 3;
/// Inode flags2: 64-bit extent counts (mkfs.xfs's default since 6.5): the
/// data fork's count is at offset 24, not 76.
const DIFLAG2_NREXT64: u64 = 1 << 4;
/// Blocks kept in memory (the most recently read).
const CACHE_BLOCKS: usize = 256;

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}
fn be64(b: &[u8], o: usize) -> u64 {
    u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
}

struct Super {
    blocksize: u32,
    blocklog: u8,
    dblocks: u64,
    rootino: u64,
    agblocks: u32,
    agblklog: u8,
    inodesize: u16,
    inopblog: u8,
    dirblklog: u8,
    v5: bool,
    ftype: bool,
    icount: u64,
    ifree: u64,
    fdblocks: u64,
}

/// One mapping of a file's blocks: logical block `off` and the next `len`
/// are at filesystem block `start` (unwritten: allocated, reading zeros).
#[derive(Clone, Copy)]
struct Extent {
    off: u64,
    start: u64,
    len: u64,
    unwritten: bool,
}

struct Inode {
    mode: u16,
    format: u8,
    uid: u32,
    gid: u32,
    nlink: u32,
    size: u64,
    mtime: u64,
    /// The data fork: what follows the inode's core, up to the attribute
    /// fork (its contents depend on `format`).
    fork: Vec<u8>,
    nextents: u32,
}

impl Inode {
    fn kind(&self) -> FileType {
        match self.mode & 0o170000 {
            0o040000 => FileType::Dir,
            0o120000 => FileType::Symlink,
            0o140000 => FileType::Socket,
            0o010000 => FileType::Fifo,
            _ => FileType::File,
        }
    }
}

pub struct Xfs {
    dev: Box<dyn BlockDevice>,
    sb: Super,
    /// Blocks read lately, by filesystem-relative byte address.
    cache: BTreeMap<u64, Vec<u8>>,
    order: Vec<u64>,
}

impl Xfs {
    /// Read the superblock of the XFS filesystem on `dev`.
    pub fn mount(mut dev: Box<dyn BlockDevice>) -> Result<Xfs, &'static str> {
        let mut b = vec![0u8; 512];
        dev.read(0, &mut b)?;
        if be32(&b, 0) != XFS_SB_MAGIC {
            return Err("not an XFS filesystem");
        }
        let version = be16(&b, 100) & 0xf;
        let v5 = version == 5;
        let sb = Super {
            blocksize: be32(&b, 4),
            blocklog: b[120],
            dblocks: be64(&b, 8),
            rootino: be64(&b, 56),
            agblocks: be32(&b, 84),
            agblklog: b[124],
            inodesize: be16(&b, 104),
            inopblog: b[123],
            dirblklog: b[192],
            v5,
            ftype: if v5 { be32(&b, 216) & INCOMPAT_FTYPE != 0 } else { be32(&b, 200) & VERSION2_FTYPE != 0 },
            icount: be64(&b, 128),
            ifree: be64(&b, 136),
            fdblocks: be64(&b, 144),
        };
        if !(512..=65536).contains(&sb.blocksize) || 1u32 << sb.blocklog != sb.blocksize || sb.inodesize < 256 {
            return Err("unsupported XFS geometry");
        }
        Ok(Xfs { dev, sb, cache: BTreeMap::new(), order: Vec::new() })
    }

    /// Filesystem block `fsb` (allocation group and block in it) as a byte
    /// address on the disk.
    fn fsb_addr(&self, fsb: u64) -> u64 {
        let agno = fsb >> self.sb.agblklog;
        let agbno = fsb & ((1u64 << self.sb.agblklog) - 1);
        (agno * self.sb.agblocks as u64 + agbno) * self.sb.blocksize as u64
    }

    /// The block at byte address `addr` (a multiple of the block size).
    fn block(&mut self, addr: u64) -> FsResult<&Vec<u8>> {
        if !self.cache.contains_key(&addr) {
            let mut b = vec![0u8; self.sb.blocksize as usize];
            self.dev.read(addr / 512, &mut b).map_err(|_| EIO)?;
            if self.order.len() >= CACHE_BLOCKS {
                let old = self.order.remove(0);
                self.cache.remove(&old);
            }
            self.cache.insert(addr, b);
            self.order.push(addr);
        }
        Ok(self.cache.get(&addr).unwrap())
    }

    /// `len` bytes at byte address `addr`.
    fn bytes(&mut self, addr: u64, len: usize) -> FsResult<Vec<u8>> {
        let bs = self.sb.blocksize as u64;
        let mut out = Vec::with_capacity(len);
        let mut at = addr;
        while out.len() < len {
            let base = at - at % bs;
            let within = (at - base) as usize;
            let n = (bs as usize - within).min(len - out.len());
            let b = self.block(base)?;
            out.extend_from_slice(&b[within..within + n]);
            at += n as u64;
        }
        Ok(out)
    }

    fn inode(&mut self, ino: u64) -> FsResult<Inode> {
        let sb = &self.sb;
        let agno = ino >> (sb.agblklog as u32 + sb.inopblog as u32);
        let agbno = (ino >> sb.inopblog) & ((1u64 << sb.agblklog) - 1);
        let index = ino & ((1u64 << sb.inopblog) - 1);
        if agbno >= sb.agblocks as u64 {
            return Err(ENOENT);
        }
        let addr = (agno * sb.agblocks as u64 + agbno) * sb.blocksize as u64 + index * sb.inodesize as u64;
        let isize = sb.inodesize as usize;
        let raw = self.bytes(addr, isize)?;
        if be16(&raw, 0) != XFS_DINODE_MAGIC {
            return Err(EIO);
        }
        let version = raw[4];
        let core = if version >= 3 { 176 } else { 100 };
        let forkoff = raw[82] as usize * 8;
        let fork_end = if forkoff != 0 { (core + forkoff).min(isize) } else { isize };
        let nlink = if version == 1 { be16(&raw, 6) as u32 } else { be32(&raw, 16) };
        let flags2 = if version >= 3 { be64(&raw, 120) } else { 0 };
        let bigtime = flags2 & DIFLAG2_BIGTIME != 0;
        let nextents = if flags2 & DIFLAG2_NREXT64 != 0 { be64(&raw, 24).min(u32::MAX as u64) as u32 } else { be32(&raw, 76) };
        let mtime = if bigtime {
            // Nanoseconds since 1901-12-13 (signed 32-bit time's start).
            (be64(&raw, 40) / 1_000_000_000).saturating_sub(1 << 31)
        } else {
            be32(&raw, 40) as i32 as i64 as u64
        };
        Ok(Inode {
            mode: be16(&raw, 2),
            format: raw[5],
            uid: be32(&raw, 8),
            gid: be32(&raw, 12),
            nlink,
            size: be64(&raw, 56),
            mtime,
            fork: raw[core..fork_end].to_vec(),
            nextents,
        })
    }

    /// An extent record: 128 bits, flag, start offset (54), start block
    /// (52), count (21).
    fn extent(rec: &[u8]) -> Extent {
        let l0 = be64(rec, 0);
        let l1 = be64(rec, 8);
        Extent {
            unwritten: l0 >> 63 != 0,
            off: (l0 >> 9) & ((1u64 << 54) - 1),
            start: ((l0 & 0x1ff) << 43) | (l1 >> 21),
            len: l1 & ((1u64 << 21) - 1),
        }
    }

    /// Every extent of the inode's data fork (in a list, or a B+tree).
    fn extents(&mut self, inode: &Inode) -> FsResult<Vec<Extent>> {
        match inode.format {
            2 => Ok((0..inode.nextents as usize)
                .filter(|i| (i + 1) * 16 <= inode.fork.len())
                .map(|i| Self::extent(&inode.fork[i * 16..i * 16 + 16]))
                .collect()),
            3 => {
                // The root, in the inode: level, records; keys, then pointers.
                let f = &inode.fork;
                let level = be16(f, 0);
                let n = be16(f, 2) as usize;
                let maxrecs = (f.len() - 4) / 16;
                let ptrs: Vec<u64> = (0..n).map(|i| be64(f, 4 + maxrecs * 8 + i * 8)).collect();
                let mut out = Vec::new();
                for p in ptrs {
                    self.bmap_block(p, level.saturating_sub(1), &mut out, 0)?;
                }
                Ok(out)
            }
            _ => Ok(Vec::new()),
        }
    }

    /// A B+tree block of extents (and the blocks under it).
    fn bmap_block(&mut self, fsb: u64, _level: u16, out: &mut Vec<Extent>, depth: u32) -> FsResult<()> {
        if depth > 8 {
            return Err(EIO);
        }
        let addr = self.fsb_addr(fsb);
        let b = self.block(addr)?.clone();
        let hdr = match be32(&b, 0) {
            BMAP3_MAGIC => 72,
            BMAP_MAGIC => 24,
            _ => return Err(EIO),
        };
        let level = be16(&b, 4);
        let n = be16(&b, 6) as usize;
        if level == 0 {
            for i in 0..n {
                let o = hdr + i * 16;
                if o + 16 <= b.len() {
                    out.push(Self::extent(&b[o..o + 16]));
                }
            }
        } else {
            let maxrecs = (b.len() - hdr) / 16;
            for i in 0..n {
                let p = be64(&b, hdr + maxrecs * 8 + i * 8);
                self.bmap_block(p, level - 1, out, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Read the inode's data at `offset` (extents or B+tree formats).
    fn read_data(&mut self, inode: &Inode, offset: u64, buf: &mut [u8]) -> FsResult<usize> {
        if offset >= inode.size {
            return Ok(0);
        }
        let n = buf.len().min((inode.size - offset) as usize);
        buf[..n].fill(0); // (holes and unwritten extents: zeros)
        if inode.format == 1 {
            let end = (offset as usize + n).min(inode.fork.len());
            if (offset as usize) < end {
                buf[..end - offset as usize].copy_from_slice(&inode.fork[offset as usize..end]);
            }
            return Ok(n);
        }
        let bs = self.sb.blocksize as u64;
        let (first, last) = (offset / bs, (offset + n as u64 - 1) / bs);
        for e in self.extents(inode)? {
            if e.unwritten || e.off + e.len <= first || e.off > last {
                continue;
            }
            for lb in e.off.max(first)..(e.off + e.len).min(last + 1) {
                let addr = self.fsb_addr(e.start + (lb - e.off));
                let block = self.block(addr)?;
                let block_start = lb * bs;
                let from = offset.max(block_start);
                let to = (offset + n as u64).min(block_start + bs);
                buf[(from - offset) as usize..(to - offset) as usize]
                    .copy_from_slice(&block[(from - block_start) as usize..(to - block_start) as usize]);
            }
        }
        Ok(n)
    }

    /// A directory's entries: (name, inode, type from the entry if kept).
    fn entries(&mut self, inode: &Inode) -> FsResult<Vec<(String, u64, u8)>> {
        if inode.kind() != FileType::Dir {
            return Err(ENOTDIR);
        }
        let mut out = Vec::new();
        if inode.format == 1 {
            // Shortform: count, count of 8-byte numbers, the parent; then
            // namelen, offset (2), name, [type], inode (4 or 8).
            let f = &inode.fork;
            let count = f[0] as usize;
            let i8 = f[1] != 0;
            let width = if i8 { 8 } else { 4 };
            let mut p = 2 + width;
            for _ in 0..count {
                if p + 3 > f.len() {
                    break;
                }
                let len = f[p] as usize;
                let name = String::from_utf8_lossy(&f[p + 3..p + 3 + len]).into_owned();
                let mut q = p + 3 + len;
                let ft = if self.sb.ftype {
                    q += 1;
                    f[q - 1]
                } else {
                    0
                };
                let ino = if i8 { be64(f, q) } else { be32(f, q) as u64 };
                out.push((name, ino, ft));
                p = q + width;
            }
            return Ok(out);
        }
        let bs = self.sb.blocksize as u64;
        let dirblk = (bs << self.sb.dirblklog) as usize;
        let leaf_start = DIR2_LEAF_OFFSET / bs;
        let extents = self.extents(inode)?;
        for e in extents {
            if e.off >= leaf_start || e.unwritten {
                continue;
            }
            let blocks_per = dirblk as u64 / bs;
            let mut lb = 0;
            while lb + blocks_per <= e.len.min(leaf_start - e.off) {
                let addr = self.fsb_addr(e.start + lb);
                let b = self.bytes(addr, dirblk)?;
                self.data_block_entries(&b, &mut out);
                lb += blocks_per;
            }
        }
        Ok(out.into_iter().filter(|(n, _, _)| n != "." && n != "..").collect())
    }

    /// The entries of one directory data block.
    fn data_block_entries(&self, b: &[u8], out: &mut Vec<(String, u64, u8)>) {
        let magic = be32(b, 0);
        let (hdr, block_format) = match magic {
            DIR3_BLOCK_MAGIC => (64, true),
            DIR3_DATA_MAGIC => (64, false),
            DIR2_BLOCK_MAGIC => (16, true),
            DIR2_DATA_MAGIC => (16, false),
            _ => return,
        };
        // A single-block directory ends with its index: count entries of 8
        // bytes, then the tail (count, stale).
        let end = if block_format {
            let count = be32(b, b.len() - 8) as usize;
            b.len().saturating_sub(8 + count * 8)
        } else {
            b.len()
        };
        let mut p = hdr;
        while p + 8 <= end {
            if be16(b, p) == 0xffff {
                let len = be16(b, p + 2) as usize; // (unused space)
                if len == 0 {
                    break;
                }
                p += len;
                continue;
            }
            let ino = be64(b, p);
            let len = b[p + 8] as usize;
            if p + 9 + len > end {
                break;
            }
            let name = String::from_utf8_lossy(&b[p + 9..p + 9 + len]).into_owned();
            let ft = if self.sb.ftype { b[p + 9 + len] } else { 0 };
            out.push((name, ino, ft));
            let size = 8 + 1 + len + self.sb.ftype as usize + 2;
            p += size.next_multiple_of(8);
        }
    }

    fn ftype_kind(&mut self, ft: u8, ino: u64) -> FileType {
        match ft {
            1 => FileType::File,
            2 => FileType::Dir,
            5 => FileType::Fifo,
            6 => FileType::Socket,
            7 => FileType::Symlink,
            _ => self.inode(ino).map(|i| i.kind()).unwrap_or(FileType::File),
        }
    }
}

impl FileSystem for Xfs {
    fn name(&self) -> &'static str {
        "xfs"
    }

    fn root(&self) -> Ino {
        self.sb.rootino
    }

    fn lookup(&mut self, dir: Ino, name: &str) -> FsResult<Ino> {
        let inode = self.inode(dir)?;
        self.entries(&inode)?.into_iter().find(|(n, _, _)| n == name).map(|(_, i, _)| i).ok_or(ENOENT)
    }

    fn meta(&mut self, ino: Ino) -> FsResult<Meta> {
        let i = self.inode(ino)?;
        Ok(Meta { ino, kind: i.kind(), size: i.size, perm: (i.mode & 0o7777) as u32, nlink: i.nlink, mtime: i.mtime, uid: i.uid, gid: i.gid })
    }

    fn read(&mut self, ino: Ino, offset: u64, buf: &mut [u8]) -> FsResult<usize> {
        let inode = self.inode(ino)?;
        if inode.kind() == FileType::Dir {
            return Err(palladiumos::syscall::EISDIR);
        }
        self.read_data(&inode, offset, buf)
    }

    fn write(&mut self, _ino: Ino, _offset: u64, _data: &[u8]) -> FsResult<usize> {
        Err(EROFS)
    }

    fn truncate(&mut self, _ino: Ino, _len: u64) -> FsResult<()> {
        Err(EROFS)
    }

    fn readdir(&mut self, dir: Ino) -> FsResult<Vec<(String, Ino, FileType)>> {
        let inode = self.inode(dir)?;
        let entries = self.entries(&inode)?;
        Ok(entries.into_iter().map(|(n, i, ft)| { let k = self.ftype_kind(ft, i); (n, i, k) }).collect())
    }

    fn create(&mut self, _dir: Ino, _name: &str, _kind: FileType, _perm: u32) -> FsResult<Ino> {
        Err(EROFS)
    }

    fn remove(&mut self, _dir: Ino, _name: &str, _is_dir: bool) -> FsResult<()> {
        Err(EROFS)
    }

    fn readlink(&mut self, ino: Ino) -> FsResult<String> {
        let inode = self.inode(ino)?;
        if inode.kind() != FileType::Symlink {
            return Err(EINVAL);
        }
        let size = inode.size as usize;
        if inode.format == 1 {
            return Ok(String::from_utf8_lossy(&inode.fork[..size.min(inode.fork.len())]).into_owned());
        }
        // In blocks of its own (v5: each with a 56-byte header first).
        let mut target = Vec::with_capacity(size);
        let bs = self.sb.blocksize as u64;
        let hdr = if self.sb.v5 { 56 } else { 0 };
        let mut extents = self.extents(&inode)?;
        extents.sort_by_key(|e| e.off);
        'all: for e in extents {
            for k in 0..e.len {
                let addr = self.fsb_addr(e.start + k);
                let b = self.block(addr)?;
                if hdr != 0 && be32(b, 0) != SYMLINK_MAGIC {
                    return Err(EIO);
                }
                let room = bs as usize - hdr;
                let n = room.min(size - target.len());
                target.extend_from_slice(&b[hdr..hdr + n]);
                if target.len() >= size {
                    break 'all;
                }
            }
        }
        Ok(String::from_utf8_lossy(&target).into_owned())
    }

    fn statfs(&mut self) -> FsStats {
        FsStats {
            block_size: self.sb.blocksize as u64,
            blocks: self.sb.dblocks,
            free_blocks: self.sb.fdblocks,
            files: self.sb.icount,
            free_files: self.sb.ifree,
        }
    }
}

// ---- The module ------------------------------------------------------------

palladiumos::module! {
    name: "xfs",
    description: "XFS filesystem (read-only)",
    license: "MIT",
    init: init,
    exit: exit,
}

fn mount(dev: Box<dyn BlockDevice>, _read_only: bool) -> FsResult<Box<dyn FileSystem>> {
    match Xfs::mount(dev) {
        Ok(x) => Ok(Box::new(x)),
        Err(_) => Err(EINVAL),
    }
}

fn init() -> Result<(), i64> {
    palladiumos::mounts::register_filesystem("xfs", mount)
}

fn exit() {
    palladiumos::mounts::unregister_filesystem("xfs");
}
