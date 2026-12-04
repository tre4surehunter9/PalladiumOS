# System Calls

[Back to the README](../README.md)

## Syscalls
PalladiumOS uses the Linux x86_64 syscall ABI (`rax` = number, arguments in `rdi`, `rsi`, `rdx`, `r10`, `r8`, `r9`, result in `rax`, negative errno on failure), entered with `int 0x80` (PalladiumOS's own programs) or the `syscall` instruction (what Linux programs and musl use).

| # | Name | Status |
|---|------|--------|
| 0 | read | yes (stdin is line-buffered, Ctrl-D is end-of-file) |
| 1 | write | yes |
| 2 | open | yes (`O_CREAT`, `O_EXCL`, `O_TRUNC`, `O_APPEND`, `O_DIRECTORY`) |
| 3 | close | yes |
| 4 | stat | yes |
| 5 | fstat | yes |
| 6 | lstat | yes |
| 7 / 271 | poll, ppoll | yes (pipes, sockets, terminals; files are always ready) |
| 8 | lseek | yes |
| 9 / 10 / 11 | mmap, mprotect, munmap | anonymous (memory comes when a page is first used, so reserving gigabytes is free), private file mappings, shared mappings (`MAP_SHARED`: anonymous memory shared with forked children, and files such as `/dev/shm`, written back on `msync` and when unmapped), and the screen itself (`/dev/fb0`) |
| 12 | brk | yes (the heap behind `userlib`'s allocator) |
| 13 | rt_sigaction | yes (handlers, `SA_RESTART`, `SA_NODEFER`, `SA_RESETHAND`, `SA_NOCLDSTOP`, `sa_mask`) |
| 14 | rt_sigprocmask | yes |
| 15 | rt_sigreturn | yes |
| 16 | ioctl | terminals: `TCGETS`/`TCSETS` (raw and cooked mode), `TIOCGWINSZ`/`TIOCSWINSZ`, `TIOCGPGRP`/`TIOCSPGRP`, `TIOCSCTTY`/`TIOCNOTTY`, `TIOCGSID`, `TCFLSH`, and for pseudo-terminals `TIOCGPTN`/`TIOCSPTLCK`; the console's virtual terminal and keyboard ioctls (`VT_GETSTATE`, `VT_OPENQRY`, `VT_SETMODE`, `VT_ACTIVATE`..., `KDSETMODE` for graphics mode, `KDSKBMODE` for raw keycodes, `KDGKBENT` for the keymap, the LEDs and the bell); the framebuffer `/dev/fb0` (`FBIOGET_VSCREENINFO`, `FBIOGET_FSCREENINFO`, `FBIOPUT_VSCREENINFO`, `FBIOGETCMAP`/`FBIOPUTCMAP`, `FBIOPAN_DISPLAY`, `FBIOBLANK`); sound: OSS's `SNDCTL_DSP_*` on `/dev/dsp` and `SOUND_MIXER_*` on `/dev/mixer` (see [Sound](sound.md#sound)); pipes and sockets: `FIONBIO`, `FIONREAD`; sockets: the interface queries (`SIOCGIFNAME`, `SIOCGIFADDR`...) |
| 17 / 18 | pread64, pwrite64 | yes |
| 19 / 20 | readv, writev | yes |
| 21 | access | yes |
| 22 | pipe | yes |
| 23 / 270 | select, pselect6 | yes (on top of poll) |
| 24 | sched_yield | yes |
| 25 | mremap | resizes mmap'd memory: smaller, bigger in place, or moved (`MREMAP_MAYMOVE`, `MREMAP_FIXED`: the pages move, nothing is copied), shared file mappings too (libwayland's shared memory pools); the main thread's stack answers as on Linux (`ENOMEM`, or `EFAULT` past it: musl measures it so) |
| 26 | msync | writes shared file mappings back to their files |
| 29 / 30 / 31 / 67 | shmget, shmat, shmctl, shmdt | System V shared memory: segments by key or `IPC_PRIVATE`, kept while attached after `IPC_RMID`, inherited by `fork`, `SHM_RDONLY`, `SHM_RND`, `SHM_REMAP`, owner and mode, `IPC_STAT`/`IPC_SET`, and `ipcs`'s queries. X's MIT-SHM extension uses it, and Mesa drawing to X (glxgears: from 60 to about 100 frames a second) |
| 32 | dup | yes |
| 33 | dup2 | yes |
| 34 | pause | yes |
| 35 | nanosleep | yes (1 ms timer resolution: the timer runs at 1000 Hz) |
| 36/38 | getitimer, setitimer | `ITIMER_REAL` |
| 37 | alarm | yes |
| 39 | getpid | yes |
| 40 | sendfile | yes |
| 41-55, 288 | socket, connect, accept, sendto, recvfrom, sendmsg, recvmsg, shutdown, bind, listen, getsockname, getpeername, socketpair, setsockopt, getsockopt, accept4 | `AF_INET` TCP, UDP and raw IP; `AF_UNIX` stream and datagram |
| 56 | clone | fork, vfork-style `CLONE_VM \| CLONE_VFORK` (what `posix_spawn`, `system` and `popen` use), and threads (`CLONE_THREAD` with `SETTLS`, `PARENT_SETTID`, `CHILD_SETTID`, `CHILD_CLEARTID`) |
| 57 | fork | yes (copy-on-write: pages are copied only when written) |
| 58 | vfork | yes (same as fork, which POSIX allows) |
| 59 | execve | yes (ELF executables, static or dynamically linked: the kernel loads the `PT_INTERP` dynamic linker too) |
| 60 | exit | yes |
| 61 | wait4 | yes (`WNOHANG`, `WUNTRACED`, `WCONTINUED`, process groups, rusage) |
| 62 | kill | yes (pid, process group, or -1 for all; `EPERM` for other users' processes) |
| 63 | uname | yes |
| 72 | fcntl | `F_DUPFD`(`_CLOEXEC`), `F_GETFD`/`F_SETFD` (close-on-exec), `F_GETFL`/`F_SETFL` (`O_NONBLOCK`, `O_ASYNC`), `F_SETOWN`/`F_GETOWN` (who gets `SIGIO` when keyboard or mouse input arrives), record locks (`F_SETLK` & co.: always granted) |
| 73 | flock | always granted (nobody is made to wait) |
| 76 / 77 | truncate, ftruncate | yes |
| 79 | getcwd | yes |
| 80 | chdir | yes |
| 81 | fchdir | yes |
| 82 | rename | yes (also renameat, renameat2 without flags) |
| 83 | mkdir | yes |
| 84 | rmdir | yes |
| 86 | link | yes (also linkat; not on in-memory filesystems) |
| 87 | unlink | yes |
| 88 | symlink | yes (also symlinkat) |
| 89 | readlink | yes (also readlinkat) |
| 90 | chmod | yes (also fchmod, fchmodat) |
| 92/93/94/260 | chown, fchown, lchown, fchownat | yes |
| 95 | umask | yes |
| 96 | gettimeofday | yes |
| 164 / 227 | settimeofday, clock_settime | the date (root only; `date -s`, ntpd); `hwclock -w` (or OpenRC's `hwclock` service at shutdown) saves it in the CMOS clock through `/dev/rtc` |
| 159 / 305 | adjtimex, clock_adjtime | ntpd's: offsets applied at once (not slewed), frequency and status kept and read back |
| 103 | syslog | the kernel's log (klogctl: klogd, `busybox dmesg`) |
| 97 / 302 | getrlimit, prlimit64 | reports the limits (setting is ignored) |
| 99 | sysinfo | uptime, memory, number of processes |
| 100 | times | the process's CPU time, ticks since boot |
| 102/104/107/108 | getuid, getgid, geteuid, getegid | yes |
| 105/106/113/114/117/119 | setuid, setgid, setreuid, setregid, setresuid, setresgid | yes (POSIX rules) |
| 109 | setpgid | yes |
| 110 | getppid | yes |
| 111 | getpgrp | yes |
| 112 / 124 | setsid, getsid | yes |
| 115/116 | getgroups, setgroups | yes |
| 118/120 | getresuid, getresgid | yes |
| 121 | getpgid | yes |
| 125 | capget | no capabilities (root is uid 0) |
| 127 | rt_sigpending | yes |
| 128 | rt_sigtimedwait | yes (sigwait; a signal blocked where it was sent goes to a thread waiting for it) |
| 130 | rt_sigsuspend | yes |
| 131 | sigaltstack | remembered (handlers run on the normal stack) |
| 132 / 235 | utime, utimes | the modification time |
| 135 | personality | Linux only |
| 137 | statfs | yes (also fstatfs) |
| 140 / 141 | getpriority, setpriority | every process has nice 0 |
| 143-148 | sched_getparam, sched_setscheduler, sched_getscheduler, sched_get_priority_max/min, sched_rr_get_interval | normal scheduling (`SCHED_OTHER`, priority 0); real-time policies accepted from root |
| 149-152 / 325 | mlock, munlock, mlockall, munlockall, mlock2 | accepted (no swap: memory never leaves RAM) |
| 157 | prctl | `PR_SET_NAME`/`PR_GET_NAME`; the precautionary options are accepted |
| 158 | arch_prctl | FS/GS base (thread-local storage) |
| 161 | chroot | yes (root only; paths, symlinks, `..` and the program interpreter stay inside) |
| 162 | sync | yes |
| 165 / 166 | mount, umount2 | `proc`, `devtmpfs` and `tmpfs`, and disks by name (`/dev/vda`..., `/dev/sda`..., `/dev/hda`...) with `ext2`, or a type a module adds (`xfs`, read-only: its module is loaded if needed) (root only; the kernel mounts its own disks at boot) |
| 175 / 313 / 176 | init_module, finit_module, delete_module | loadable kernel modules (root only; see [Kernel Modules](modules.md)) |
| 133 / 259 | mknod, mknodat | named pipes (`S_IFIFO`: mkfifo), files and sockets' names; not device files (`EPERM`: `/dev` has every device). Sockets' names and named pipes can be made in `/dev` too (syslogd's `/dev/log`), in memory |
| 169 | reboot | yes (restart, power off, halt; syncs first) |
| 170 | sethostname | root; `/etc/hostname` is read at boot |
| 186 | gettid | yes (`getpid` is the process, `gettid` the thread) |
| 187 | readahead | accepted (a hint) |
| 200/234 | tkill, tgkill | yes |
| 201 | time | yes |
| 202 | futex | `WAIT`, `WAKE` (and `_BITSET`), `REQUEUE`, `CMP_REQUEUE`, timeouts |
| 203 / 204 | sched_setaffinity, sched_getaffinity | every core (`nproc` counts them); setting is accepted, processes still run on any core |
| 206 | io_setup | not supported (Linux native AIO: callers fall back) |
| 213 / 291 | epoll_create, epoll_create1 | yes |
| 217 | getdents64 | yes |
| 218 | set_tid_address | yes |
| 228 | clock_gettime | yes (time since boot) |
| 230 | clock_nanosleep | yes (`TIMER_ABSTIME` too) |
| 231 | exit_group | yes |
| 232 / 281 / 441 | epoll_wait, epoll_pwait, epoll_pwait2 | level-triggered and edge-triggered (`EPOLLET`: reported again only when something new happens to the file), `EPOLLONESHOT`, timeouts |
| 233 | epoll_ctl | `ADD`, `MOD`, `DEL` (regular files refused, as on Linux) |
| 247 | waitid | `P_ALL`, `P_PID`, `P_PGID`; `WEXITED`, `WSTOPPED`, `WCONTINUED`, `WNOHANG`, `WNOWAIT` |
| 251 / 252 | ioprio_set, ioprio_get | accepted (no I/O priorities) |
| 253 / 254 / 255 / 294 | inotify_init, inotify_add_watch, inotify_rm_watch, inotify_init1 | create, modify, close, delete, move (with cookies), attrib; watches on files and directories |
| 257 | openat | yes |
| 258-263 | mkdirat, newfstatat, unlinkat | yes |
| 275 | splice | between a pipe and another fd |
| 277 | sync_file_range | accepted |
| 280 | utimensat | modification time |
| 282 / 289 | signalfd, signalfd4 | yes (readable in poll/epoll) |
| 222-226 | timer_create, timer_settime, timer_gettime, timer_getoverrun, timer_delete | POSIX timers: one-shot and repeating, relative or absolute, on CLOCK_REALTIME/MONOTONIC; a signal to the process or a thread (`SIGEV_SIGNAL`, `SIGEV_THREAD_ID`, so musl's `SIGEV_THREAD` works), `SIGEV_NONE`; `sigwaitinfo` reports `SI_TIMER` with the timer's value (1 ms resolution) |
| 283 / 286 / 287 | timerfd_create, timerfd_settime, timerfd_gettime | one-shot and repeating, relative or absolute (1 ms resolution) |
| 284 / 290 | eventfd, eventfd2 | yes (`EFD_SEMAPHORE`, `EFD_NONBLOCK`) |
| 285 | fallocate | growing a file |
| 292 | dup3 | yes (`O_CLOEXEC`) |
| 293 | pipe2 | yes (`O_CLOEXEC`, `O_NONBLOCK`) |
| 295 / 296 / 327 / 328 | preadv, pwritev, preadv2, pwritev2 | yes |
| 306 | syncfs | a full sync |
| 309 | getcpu | the core it runs on |
| 318 | getrandom | yes (RDRAND when available) |
| 319 | memfd_create | an anonymous file in memory (its pages ordinary memory, up to 256 MiB), with seals (`fcntl` `F_ADD_SEALS`/`F_GET_SEALS`: shrink, grow, write, future write, seal) |
| 324 | membarrier | yes (a process's threads never run at the same moment: every command is already satisfied) |
| 326 | copy_file_range | yes |
| 332 | statx | yes |
| 436 | close_range | closing, or `CLOSE_RANGE_CLOEXEC` |
| 452 | fchmodat2 | `AT_SYMLINK_NOFOLLOW`, `AT_EMPTY_PATH` |
