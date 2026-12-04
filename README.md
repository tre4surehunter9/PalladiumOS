# PalladiumOS

A hobby operating system written in Rust (formerly FrostDOS) that runs real Linux programs. It has an X desktop, Wayland, OpenRC, Python, git and SSH, with no Linux kernel underneath.

![PalladiumOS](screenshots/Screenshot_20261113_184154.png)

> [!NOTE]
> This is my first kernel, and most of its code was written with AI (Claude Code). See [How AI was used](#how-ai-was-used).

## Try it

**From a release**: download `bootimage-palladiumos.bin` and `usr.img` (the system disk) from the [latest release](https://github.com/tre4surehunter9/PalladiumOS/releases/latest), then:

```sh
qemu-system-x86_64 -m 1G -smp 4 \
  -vga none -device virtio-vga,edid=on,xres=1280,yres=720 \
  -drive format=raw,file=bootimage-palladiumos.bin \
  -drive format=raw,file=usr.img,index=2,media=disk \
  -netdev user,id=net0,hostfwd=tcp:127.0.0.1:2222-:22 -device virtio-net-pci,netdev=net0 \
  -device virtio-keyboard-pci -device virtio-tablet-pci
```

Add `-enable-kvm -cpu host -machine q35` if your machine has KVM: it's much faster. The release notes have the full commands (UEFI, sound, the Alpine disk, keeping your files on a disk).

**From source**: install Rust with [rustup](https://rustup.rs), QEMU and e2fsprogs, then:

```sh
cargo run --release        # build and boot in QEMU
tools/build-all.sh         # optional: build the ported software (Python, X, Weston...)
```

Log in as `root`; there's no password until you set one with `passwd`. Then try `startx`, `startweston`, `python3`, `htop` or `fastfetch`.

## What it can do

- **Runs Linux programs unchanged**: it implements the Linux x86_64 system calls, so static and dynamic programs built for musl or glibc just run.
- **Multitasking on every CPU core**: processes, threads, signals, pipes, pseudo-terminals and job control.
- **Desktops**: an X server with IceWM and fvwm95, Wayland with Weston and Xwayland, OpenGL in software, and a graphical login (XDM).
- **Init system**: OpenRC, with services for SSH, logging, cron and network time.
- **Filesystems**: ext2 (read and write), XFS (read-only), `/proc`, `/dev`, and a folder shared with the host.
- **Networking**: TCP/IP over IPv4 and IPv6, DHCP, DNS, an SSH server, and a web browser.
- **Software**: Python 3, git, curl, bash, Vim, nano, tmux, htop, a C compiler, DOOM, DOSBox and more. Alpine Linux's packages run too.
- **Hardware**: BIOS and UEFI; virtio, AHCI and IDE disks; USB and PS/2 input; virtio GPU; sound.

## Documentation

Each topic has a full page in [`docs/`](docs/):

- **[Building, running and testing](docs/building.md)**: what you need, `cargo run` and its options (KVM, screen size, a shared folder, a second terminal), and the test suite.
- **[Programs and the shell](docs/programs.md)**: PalladiumOS's own 57 tools, its POSIX-style shell (pipes, job control, functions, scripts), the fallback kernel shell, and how to write a program in Rust.
- **[Ported software](docs/ports.md)**: the 44 ported programs and libraries, how `tools/build-all.sh` builds them, and what was changed to make each one work.
- **[Graphics: X11 and Wayland](docs/graphics.md)**: `startx` with IceWM, fvwm95 or evilwm; `startweston`; the X apps and games; OpenGL; and the kernel's framebuffer, DRM/KMS and input support behind them.
- **[OpenRC, services and the graphical login](docs/openrc.md)**: switching the init system on with `openrc-setup`, the services you can turn on, XDM's login screen and screen locking with slock.
- **[Disks, filesystems and devices](docs/filesystems.md)**: the disk layout, ext2 and XFS, `/proc` and `/dev`, keyboards, mice and evdev, making a bootable USB stick, and the boot log.
- **[Networking and SSH](docs/networking.md)**: sockets (TCP, UDP, raw, Unix), IPv6, routes and interfaces, `strace`, and logging in over SSH.
- **[Processes, threads and signals](docs/processes.md)**: the scheduler, SMP and TLB shootdowns, threads, signals, pipes, terminals and sessions.
- **[Users and permissions](docs/users.md)**: accounts, passwords, file permissions, setuid, `su` and `sudo`.
- **[C programs](docs/c-programs.md)**: building C programs with musl, and dynamic linking with musl or glibc.
- **[Sound](docs/sound.md)**: the OSS interface (`/dev/dsp`), the virtio and AC'97 sound cards, and the music players.
- **[Alpine Linux](docs/alpine.md)**: `alpine` installs a real Alpine root filesystem, where `apk add` gets packages such as Node.js, Apache and MariaDB.
- **[System calls](docs/syscalls.md)**: every Linux system call PalladiumOS implements, and how completely.
- **[Third-party software](docs/third-party.md)**: what's included in the release images, with versions, licences and exact sources.

## How AI was used

Up to 0.4.0, AI helped with the filesystem, the shell, the text editor (as a guide), finding bugs, and the move to user mode. From 0.5.0 on, almost all new code was written with Claude Code. That includes the Linux system calls and program loader, the userland, processes and threads, the filesystems and drivers, users and logins, networking, SMP, the graphics stack (X, DRM/KMS, Wayland), OpenRC support, every port, the tests and these docs.

## Credits

Philipp Oppermann, for his [Writing an OS in Rust](https://os.phil-opp.com) guide.
