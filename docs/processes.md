# Processes, Threads and Signals

[Back to the README](../README.md)

## Processes
Every program runs as a process with its own address space, kernel stack, open files and working directory.
The scheduler is preemptive round-robin: the timer switches between processes running in ring 3.
Programs can start other programs with `fork` + `execve` and wait for them with `wait4` (`userlib::spawn` wraps this).
The kernel shell is task 0: `run` starts a program as its child and waits for it (and anything it started) to finish.
Orphaned processes are handed to the init system when one runs as PID 1 (OpenRC: see [OpenRC](openrc.md#openrc)), else to the kernel, which reaps them. Up to 64 processes can exist at once.

Paths follow symbolic links (up to 40 per lookup, then `ELOOP`). Files have permission bits (`chmod`, and `umask` for new files) and `execve` needs an execute bit; it also runs `#!` scripts. 

## Threads
Programs can have threads: musl's pthreads (mutexes, condition variables, semaphores, `pthread_join`, `pthread_kill`, thread-local storage) works unchanged, and MicroPython's `_thread` too. A thread shares its process's memory, open files, working directory and signal handlers; it has its own registers, stack, TLS, signal mask and pending signals. `kill` sends to a process (to a thread that isn't blocking the signal), `tgkill` to one thread. `exit` ends a thread, `exit_group` (or a fatal signal) the whole process; a process whose first thread called `pthread_exit` lives until its last thread ends. Limits: a process's threads take turns (they run one at a time, while separate programs run on every core: see [CPU Cores](#cpu-cores)), and only a process's first thread may `execve`.

## CPU Cores
PalladiumOS starts every CPU core the firmware lists (ACPI's MADT): the first one sends the others INIT and startup signals through its local APIC, and each runs a small trampoline below 1 MiB from 16-bit real mode into 64-bit mode, then takes processes from the same scheduler. `nproc`, `/proc/cpuinfo`, `/proc/stat`, htop and `getcpu` see them. `cargo run` gives QEMU as many cores as your machine has, up to 4 (`cargo run -- -smp 2` for another number); the release images boot with any number (`-smp 4` to QEMU).

* Programs run on all cores at the same time: four CPU-bound programs take about as long as one (3.2 times faster than on one core in QEMU).
* A process's threads run on several cores at once too. When the kernel takes a mapping away or changes it (`munmap`, `mprotect`, `MAP_FIXED`, copy-on-write after `fork`, `brk` shrinking), the other cores running that address space may still have the old one in their TLB: it sends them an interrupt to flush it and waits until they have (a TLB shootdown), and only then frees the pages. A core waiting for the kernel lock does its flush while it waits. A process ended by another core is freed only once it has left the core it was on. `test_tlb` checks it (with shootdowns switched off, it sees hundreds of thousands of stale reads and writes).
* The kernel runs on one core at a time for most system calls: a core takes the big kernel lock on its way into the kernel (a system call, an interrupt or fault from a program) and lets it go on its way back (or while it waits, and for a moment whenever it looks for something else to run and finds nothing), so the kernel's code stays as simple as on one CPU. A few calls are answered without it, so threads on several cores make them at the same moment: `clock_gettime` (the date and the monotonic clocks), `gettimeofday`, `time`, `getpid`, `gettid` (per-core values and atomics only; the answer is written only into memory already mapped and writable, else the call goes the usual way), `read` and `write` on a pipe when they needn't wait (the pipe's own lock; a full or empty pipe goes the usual way), `FUTEX_WAKE` on a private futex (what pthread mutexes and condition variables wake with), `poll` when every descriptor is a pipe and one is ready (or the timeout is 0), and `getppid`. Wakes from there are never lost: they're queued for the scheduler, which runs under the kernel lock that a process going to sleep holds from its check until it sleeps, and futex waits check their word again with the process table held. Four pipelines at once on 4 cores: about 10% faster.
* **Tickless idle**: a core other than core 0 with nothing to run stops its timer while it sleeps; core 0 (whose timer keeps the time) kicks a sleeping core a ready process may run on (its affinity) with an interrupt, at most a tick later. An idle VM with 4 cores: 2% of a host core, from 8% (1000 wake-ups a second instead of 4000).
* `bench_threads` measures it: 4 threads of one process on 4 cores against all on one core (KVM, 4 cores): arithmetic 4.0-4.3 times faster (before threads could run at once: the same as one core), `clock_gettime` 2.4-3.6 times, and `getppid` 1.5 times (0.6 while it took the kernel lock: the cores waited for each other).
* The first core keeps the PIT timer and the devices' interrupts (through its APIC in virtual-wire mode); the others have their APIC's timer, for preemption.
* `PALLADIUM_SMP=4 cargo test` runs the test suite's programs on 4 cores; `tests/smp.rs` checks starting them.

## Files, Pipes and Signals
Open files work like POSIX: an fd refers to a shared open file description, so after `fork` or `dup` both fds share one file offset. Pipes hold 16 KiB; readers wait for data and get end-of-file when every writer has closed, writers wait for room and get SIGPIPE/`EPIPE` when no reader is left. With `O_NONBLOCK` (`pipe2`, `fcntl` or `FIONBIO`) they return `EAGAIN` instead of waiting. `O_CLOEXEC` fds are closed by `execve`.

Signals work as in POSIX:
* Handlers (`sigaction`), with the Linux x86_64 signal frame and `rt_sigreturn`, so a C library's handlers work unchanged. A handler can interrupt a program in the middle of a computation (the timer interrupt saves every register), not only at syscalls.
* Signal masks (`sigprocmask`, `sigpending`, `sigsuspend`), `pause`, `alarm` and `setitimer`, `SIGCHLD`.
* Blocking syscalls interrupted by a handler fail with `EINTR`, or restart with `SA_RESTART`. Ignored and stop/continue signals never interrupt them: a `sleep 10` stopped and continued still sleeps 10 s.
* Job control: SIGSTOP/SIGTSTP/SIGTTIN/SIGTTOU stop a process, SIGCONT continues it, and `wait4` reports both. Ctrl-C sends SIGINT, Ctrl-Z SIGTSTP and Ctrl-\ SIGQUIT to the foreground process group. As POSIX says, Ctrl-Z doesn't stop orphaned process groups (like programs the kernel started), which nobody could continue.
* `execve` resets handlers to the default (ignored signals and the mask are kept).
* `SA_SIGINFO` handlers get the whole siginfo: who sent it and how (`SI_USER` from `kill`, `SI_TKILL`, `SI_QUEUE` with its value from `sigqueue`, `SI_TIMER`, `SI_KERNEL`), a child's pid and exit status with `SIGCHLD` (`CLD_EXITED`, `CLD_KILLED`, `CLD_STOPPED`, `CLD_CONTINUED`), and for faults the address and cause (`SEGV_MAPERR`, `SEGV_ACCERR`, `ILL_ILLOPN`, `FPE_INTDIV`...). `sigwaitinfo` reports the same.
* Faults can be handled: a program's own handler gets SIGSEGV, SIGILL, SIGFPE (integer division by zero, x87 and SSE errors) and SIGTRAP (`int3`) with all its registers in the ucontext, and can return (to try again, after mapping the page, say) or jump out (`siglongjmp`). Without a handler, or with the signal blocked, the program ends, and the kernel log says where (`dmesg`).
* Alternate signal stacks (`sigaltstack`, with `SS_AUTODISARM`): `SA_ONSTACK` handlers run on them, so a program (or a thread) can handle its own stack overflow.

## Terminals and Sessions
The console understands the usual ANSI escape sequences (cursor movement, absolute row and column, clearing, inserting and deleting characters and lines, scrolling, colors and reverse video), and wraps lines as `TERM=ansi` says, so full-screen programs like `edit`, BusyBox's `vi`, `nano`, `htop` and Vim work. It reads UTF-8: one cell per character (two for wide ones, as `wcwidth` says), Latin-1 letters (é, ü, °...) drawn as themselves, line drawing (`─ │ ┌ ┼`, rounded corners `╭ ╮ ╰ ╯`, double and heavy lines), blocks and shades (`█ ▀ ▄ ░ ▒ ▓`) drawn from the [Terminus](https://terminus-font.sourceforge.net) font (8x16; SIL Open Font License: `src/fonts/OFL-Terminus.txt`), arrows and the like as ASCII look-alikes (`v`, `>`...), anything else as `�`. `tools/make-console-glyphs.sh` makes `src/fonts/terminus-box.bin` from Terminus.

Besides the console, programs can make terminals of their own: **pseudo-terminals**. Opening `/dev/ptmx` gives the *master* end (the program playing the terminal, like an SSH server), and `/dev/pts/N` is the terminal programs run on (musl's `openpty`, `posix_openpt`, `grantpt`, `unlockpt` and `ptsname` work). Between them is a line discipline, as on Linux:
* Typed input is echoed and edited a line at a time (Backspace, Ctrl-U, Ctrl-W; Ctrl-D is end-of-file), or handed over at once in raw mode (`VMIN`/`VTIME`). Ctrl-C, Ctrl-Z and Ctrl-\\ send SIGINT, SIGTSTP and SIGQUIT to the terminal's foreground process group. Output gets `\r\n` line ends.
* The window size (`TIOCSWINSZ`) sends SIGWINCH to the foreground group.
* Closing the master hangs up: the session gets SIGHUP and the terminal reads end-of-file. Once every program has closed the terminal, the master reads `EIO`.

**Sessions** work as in POSIX: `setsid` starts one, and its leader gets a controlling terminal by opening one or with `TIOCSCTTY` (`login_tty` does both). `/dev/tty` is your controlling terminal (`/dev/console` is always the screen). A background process group reading its terminal gets SIGTTIN, so shells' job control works on pseudo-terminals too.
