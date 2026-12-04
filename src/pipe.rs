// Copyright (c) 2026 tre4surehunter9
//! Pipes: a byte buffer with a read end and a write end.
//!
//! - read() blocks while the pipe is empty, and returns 0 (end-of-file)
//!   once every write end has been closed.
//! - write() blocks while the pipe is full. Writes of up to PIPE_BUF bytes
//!   are atomic (never interleaved with other writers). Writing when every
//!   read end is closed raises SIGPIPE and fails with EPIPE.
//!
//! The ends are counted: each `PipeReader`/`PipeWriter` is one open end, and
//! dropping it (closing the last fd that refers to it) updates the count and
//! wakes anyone blocked on the pipe.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicUsize, Ordering};
use spin::Mutex;

use crate::process;
use crate::syscall::{EINTR, EPIPE};

/// How many bytes a pipe holds.
pub const PIPE_CAPACITY: usize = 16 * 1024;
/// Writes up to this size are atomic (POSIX PIPE_BUF).
pub const PIPE_BUF: usize = 4096;

pub struct Pipe {
    buf: Mutex<VecDeque<u8>>,
    readers: AtomicUsize,
    writers: AtomicUsize,
    /// Write ends ever opened (a FIFO's reader sees a hang-up only once one
    /// has come since it opened: see PipeReader::read_status).
    writer_opens: AtomicUsize,
    /// How many read ends ever opened (a FIFO's writer waits for this to
    /// change, not for a reader still open: it may have come and gone).
    reader_opens: AtomicUsize,
}

impl Pipe {
    /// Key processes block on while waiting for this pipe.
    pub fn key(self: &Arc<Self>) -> u64 {
        Arc::as_ptr(self) as u64
    }
}

/// A number identifying a pipe (shown as pipe:[N] in /proc/PID/fd).
pub fn id(pipe: &Arc<Pipe>) -> u64 {
    // Heap addresses are unique while the pipe exists; make them short.
    (Arc::as_ptr(pipe) as u64 >> 4) & 0xFFFFF
}

/// Create a pipe, returning its read and write ends.
pub fn new_pipe() -> (PipeReader, PipeWriter) {
    let pipe = Arc::new(Pipe {
        buf: Mutex::new(VecDeque::new()),
        readers: AtomicUsize::new(1),
        writers: AtomicUsize::new(1),
        writer_opens: AtomicUsize::new(1),
        reader_opens: AtomicUsize::new(1),
    });
    (PipeReader(pipe.clone(), None, 0), PipeWriter(pipe))
}

/// Named pipes (FIFOs): each FIFO file's pipe while it's open, by (mount,
/// inode). Data in it goes when the last end closes, as on Linux.
static FIFOS: Mutex<alloc::vec::Vec<((usize, u64), alloc::sync::Weak<Pipe>)>> = Mutex::new(alloc::vec::Vec::new());

fn fifo_pipe(key: (usize, u64)) -> Arc<Pipe> {
    let mut fifos = FIFOS.lock();
    fifos.retain(|(_, w)| w.strong_count() > 0);
    if let Some(p) = fifos.iter().find(|(k, _)| *k == key).and_then(|(_, w)| w.upgrade()) {
        return p;
    }
    let p = Arc::new(Pipe {
        buf: Mutex::new(VecDeque::new()),
        readers: AtomicUsize::new(0),
        writers: AtomicUsize::new(0),
        writer_opens: AtomicUsize::new(0),
        reader_opens: AtomicUsize::new(0),
    });
    fifos.push((key, Arc::downgrade(&p)));
    p
}

/// Open a FIFO (its file `key`) for reading, writing or both. As on Linux:
/// for reading, wait for a writer (not with `nonblocking`); for writing,
/// wait for a reader (`nonblocking`: ENXIO if there's none); both: at once.
pub fn open_fifo(key: (usize, u64), read: bool, write: bool, nonblocking: bool) -> Result<(Option<PipeReader>, Option<PipeWriter>), i64> {
    let pipe = fifo_pipe(key);
    let reader = |p: &Arc<Pipe>| {
        p.readers.fetch_add(1, Ordering::SeqCst);
        p.reader_opens.fetch_add(1, Ordering::SeqCst);
        PipeReader(p.clone(), None, p.writer_opens.load(Ordering::SeqCst))
    };
    let writer = |p: &Arc<Pipe>| {
        p.writers.fetch_add(1, Ordering::SeqCst);
        p.writer_opens.fetch_add(1, Ordering::SeqCst);
        PipeWriter(p.clone())
    };
    // (Each end that opens wakes the other side's waiting opens.) An open
    // waits for the other side's opens to change, as Linux does: a writer
    // may open, write and close before the waiting reader runs again (and
    // its count is back to 0 then).
    let wait_for = |opens: &AtomicUsize, before: usize| -> Result<(), i64> {
        while opens.load(Ordering::SeqCst) == before {
            if process::signal_pending() {
                return Err(EINTR);
            }
            process::block_on(pipe.key());
        }
        Ok(())
    };
    match (read, write) {
        (true, true) => {
            let w = writer(&pipe);
            let mut r = reader(&pipe);
            r.1 = Some(w);
            process::wake(pipe.key());
            Ok((Some(r), None))
        }
        (true, false) => {
            let before = if pipe.writers.load(Ordering::SeqCst) > 0 { usize::MAX } else { pipe.writer_opens.load(Ordering::SeqCst) };
            let r = reader(&pipe);
            process::wake(pipe.key());
            if !nonblocking {
                if before != usize::MAX {
                    wait_for(&pipe.writer_opens, before)?;
                }
            }
            Ok((Some(r), None))
        }
        (false, true) => {
            if nonblocking && pipe.readers.load(Ordering::SeqCst) == 0 {
                return Err(crate::syscall::ENXIO);
            }
            let before = if pipe.readers.load(Ordering::SeqCst) > 0 { usize::MAX } else { pipe.reader_opens.load(Ordering::SeqCst) };
            let w = writer(&pipe);
            process::wake(pipe.key());
            if !nonblocking && before != usize::MAX {
                wait_for(&pipe.reader_opens, before)?;
            }
            Ok((None, Some(w)))
        }
        (false, false) => Err(crate::syscall::EINVAL),
    }
}

/// A read end (and, for a FIFO opened for reading and writing, the write
/// end it keeps: its reads then never see end-of-file, as on Linux), and
/// how many write ends had opened when it did.
pub struct PipeReader(Arc<Pipe>, Option<PipeWriter>, usize);
pub struct PipeWriter(Arc<Pipe>);

impl Drop for PipeReader {
    fn drop(&mut self) {
        self.0.readers.fetch_sub(1, Ordering::SeqCst);
        process::wake(self.0.key()); // blocked writers get EPIPE now
    }
}

impl Drop for PipeWriter {
    fn drop(&mut self) {
        self.0.writers.fetch_sub(1, Ordering::SeqCst);
        process::wake(self.0.key()); // blocked readers see end-of-file now
    }
}

impl PipeReader {
    pub fn pipe(&self) -> Arc<Pipe> {
        self.0.clone()
    }

    /// For poll: (has data, hung up). As on Linux, a FIFO opened before any
    /// writer isn't hung up until a writer has come (and gone): openrc-init
    /// polls its control FIFO, and would otherwise never wait.
    pub fn read_status(&self) -> (bool, bool) {
        let (has, gone) = read_status(&self.0);
        (has, gone && self.0.writer_opens.load(Ordering::SeqCst) != self.2)
    }

    /// read_status without the kernel lock (lock-free poll); None if busy.
    pub fn fast_read_status(&self) -> Option<(bool, bool)> {
        let (has, gone) = fast_read_status(&self.0)?;
        Some((has, gone && self.0.writer_opens.load(Ordering::SeqCst) != self.2))
    }
}

impl PipeWriter {
    pub fn pipe(&self) -> Arc<Pipe> {
        self.0.clone()
    }
}

/// Read from a pipe: blocks until there's data or no writers are left.
pub fn read(pipe: &Arc<Pipe>, out: &mut [u8]) -> i64 {
    if out.is_empty() {
        return 0;
    }
    loop {
        {
            let mut buf = pipe.buf.lock();
            if !buf.is_empty() {
                let n = out.len().min(buf.len());
                for (dst, src) in out.iter_mut().zip(buf.drain(..n)) {
                    *dst = src;
                }
                drop(buf);
                process::wake(pipe.key()); // room for blocked writers
                return n as i64;
            }
        }
        if pipe.writers.load(Ordering::SeqCst) == 0 {
            return 0; // end-of-file
        }
        if process::signal_pending() {
            return -EINTR;
        }
        process::block_on(pipe.key());
    }
}

/// Wait (without reading) until there's data or no writer is left. Err:
/// a signal came (EINTR).
pub fn wait_readable(pipe: &Arc<Pipe>) -> Result<(), i64> {
    loop {
        if !pipe.buf.lock().is_empty() || pipe.writers.load(Ordering::SeqCst) == 0 {
            return Ok(());
        }
        if process::signal_pending() {
            return Err(EINTR);
        }
        process::block_on(pipe.key());
    }
}

/// Write to a pipe: blocks while it's full.
pub fn write(pipe: &Arc<Pipe>, data: &[u8]) -> i64 {
    let atomic = data.len() <= PIPE_BUF;
    let mut written = 0usize;
    loop {
        if pipe.readers.load(Ordering::SeqCst) == 0 {
            if written > 0 {
                return written as i64;
            }
            process::raise(process::SIGPIPE);
            return -EPIPE;
        }
        {
            let mut buf = pipe.buf.lock();
            let space = PIPE_CAPACITY - buf.len();
            let remaining = data.len() - written;
            // A small write goes in all at once or waits for room.
            if space > 0 && (!atomic || space >= remaining) {
                let n = space.min(remaining);
                buf.extend(&data[written..written + n]);
                written += n;
            }
        }
        if written > 0 {
            process::wake(pipe.key()); // data for blocked readers
        }
        if written == data.len() {
            return written as i64;
        }
        if process::signal_pending() {
            return if written > 0 { written as i64 } else { -EINTR };
        }
        process::block_on(pipe.key());
    }
}

/// A non-blocking write: what fits now, or -EAGAIN (a write of up to
/// PIPE_BUF bytes goes in whole or not at all). No readers: SIGPIPE/EPIPE.
pub fn try_write(pipe: &Arc<Pipe>, data: &[u8]) -> i64 {
    if pipe.readers.load(Ordering::SeqCst) == 0 {
        process::raise(process::SIGPIPE);
        return -EPIPE;
    }
    let n = {
        let mut buf = pipe.buf.lock();
        let space = PIPE_CAPACITY - buf.len();
        let n = if data.len() <= PIPE_BUF && space < data.len() { 0 } else { space.min(data.len()) };
        buf.extend(&data[..n]);
        n
    };
    if n == 0 && !data.is_empty() {
        return -crate::syscall::EAGAIN;
    }
    process::wake(pipe.key());
    n as i64
}

/// A non-blocking write for a stream socket: whatever fits (no PIPE_BUF
/// all-or-nothing rule: poll's "writable" means some room, and any room
/// takes some bytes), -EAGAIN when full, -EPIPE without readers (the
/// socket decides about SIGPIPE).
pub fn try_write_stream(pipe: &Arc<Pipe>, data: &[u8]) -> i64 {
    if pipe.readers.load(Ordering::SeqCst) == 0 {
        return -EPIPE;
    }
    let n = {
        let mut buf = pipe.buf.lock();
        let n = (PIPE_CAPACITY - buf.len()).min(data.len());
        buf.extend(&data[..n]);
        n
    };
    if n == 0 && !data.is_empty() {
        return -crate::syscall::EAGAIN;
    }
    process::wake(pipe.key());
    n as i64
}

/// A non-blocking read: what's there, 0 at end-of-file, else -EAGAIN.
pub fn try_read(pipe: &Arc<Pipe>, out: &mut [u8]) -> i64 {
    if out.is_empty() {
        return 0;
    }
    let n = {
        let mut buf = pipe.buf.lock();
        let n = out.len().min(buf.len());
        for (dst, src) in out.iter_mut().zip(buf.drain(..n)) {
            *dst = src;
        }
        n
    };
    if n > 0 {
        process::wake(pipe.key()); // room for blocked writers
        return n as i64;
    }
    if pipe.writers.load(Ordering::SeqCst) == 0 { 0 } else { -crate::syscall::EAGAIN }
}

/// For poll: (has data, every write end closed).
pub fn read_status(pipe: &Arc<Pipe>) -> (bool, bool) {
    (!pipe.buf.lock().is_empty(), pipe.writers.load(Ordering::SeqCst) == 0)
}

/// For poll: (has room, every read end closed).
pub fn write_status(pipe: &Arc<Pipe>) -> (bool, bool) {
    (pipe.buf.lock().len() < PIPE_CAPACITY, pipe.readers.load(Ordering::SeqCst) == 0)
}

/// For FIONREAD: bytes waiting in the pipe.
pub fn buffered(pipe: &Arc<Pipe>) -> usize {
    pipe.buf.lock().len()
}

/// A read without the kernel lock (the lock-free system calls): what's
/// there now. None: nothing to read yet (the usual way blocks), or the
/// pipe was busy.
pub fn fast_read(pipe: &Arc<Pipe>, out: &mut [u8]) -> Option<i64> {
    let n = {
        let mut buf = crate::smp::try_lock_spinning(&pipe.buf)?;
        let n = out.len().min(buf.len());
        for (dst, src) in out.iter_mut().zip(buf.drain(..n)) {
            *dst = src;
        }
        n
    };
    if n == 0 {
        return if pipe.writers.load(Ordering::SeqCst) == 0 { Some(0) } else { None };
    }
    process::wake(pipe.key()); // room for blocked writers (queued: see process::wake)
    Some(n as i64)
}

/// A write without the kernel lock: all of `data` if it fits now. None:
/// it doesn't (the usual way waits or writes part), no readers (SIGPIPE:
/// the usual way), or the pipe was busy.
pub fn fast_write(pipe: &Arc<Pipe>, data: &[u8]) -> Option<i64> {
    if pipe.readers.load(Ordering::SeqCst) == 0 {
        return None;
    }
    {
        let mut buf = crate::smp::try_lock_spinning(&pipe.buf)?;
        if PIPE_CAPACITY - buf.len() < data.len() {
            return None;
        }
        buf.extend(data);
    }
    process::wake(pipe.key()); // data for blocked readers
    Some(data.len() as i64)
}

/// read_status without the kernel lock (lock-free poll); None if busy.
pub fn fast_read_status(pipe: &Arc<Pipe>) -> Option<(bool, bool)> {
    let has = !crate::smp::try_lock_spinning(&pipe.buf)?.is_empty();
    Some((has, pipe.writers.load(Ordering::SeqCst) == 0))
}

/// write_status without the kernel lock (lock-free poll); None if busy.
pub fn fast_write_status(pipe: &Arc<Pipe>) -> Option<(bool, bool)> {
    let room = crate::smp::try_lock_spinning(&pipe.buf)?.len() < PIPE_CAPACITY;
    Some((room, pipe.readers.load(Ordering::SeqCst) == 0))
}
