# Building, Running and Testing

[Back to the README](../README.md)

## Building and Running
You need Rust through [rustup](https://rustup.rs) (the nightly toolchain in `rust-toolchain.toml` is picked automatically, with `rust-src` and `llvm-tools-preview`), QEMU, and `mke2fs` (e2fsprogs, for the disk images). Then:

```sh
cargo run                  # build and boot in QEMU, with disks and a network card (SSH: port 2222, web: 8080)
cargo run --release        # the same with an optimized kernel (much faster)
tools/build-all.sh         # optional: musl and the ported software (see above)
```

**A distribution's own Rust** (`/usr/bin/cargo`, as Gentoo's and Arch's `rust` packages install) ignores `rust-toolchain.toml`, and the build stops at once with `` `.json` target specs require -Zjson-target-spec ``: use rustup's `cargo` (`~/.cargo/bin` first in `PATH`, or `~/.cargo/bin/cargo run`). On Gentoo, rustup is `dev-util/rustup` (keyworded `~amd64`; then `rustup-init-gentoo --symlink`). **QEMU without virtio-9p** (Gentoo: the `virtfs` USE flag is off by default) boots without the shared folder at `/host`; the runner says so. The ports build on multilib layouts too (Gentoo, Fedora, openSUSE: GCC installs libstdc++ in `lib64` there, which `tools/ports/cxx.sh` moves to `target/musl/lib`).

`cargo build` builds the kernel. PalladiumOS boots with the [bootloader](https://github.com/rust-osdev/bootloader) crate (0.11): cargo runs kernels through `tools/runner` (built by `build.rs`), which turns the kernel into a bootable disk image (UEFI or BIOS, below) and starts QEMU (with 1 GiB of memory), for `cargo run` and for each test kernel of `cargo test`. To make an image yourself: `target/runner/release/palladium-runner image KERNEL OUT.img` (it runs on its own: `qemu-system-x86_64 -drive format=raw,file=OUT.img`).

`cargo run` boots with UEFI when the OVMF firmware is installed (Arch: `edk2-ovmf`, Debian/Ubuntu: `ovmf`; or set `OVMF` to the firmware file), at 1280x720 (142x45 characters, through the screen's EDID; change `xres`/`yres` in `tools/runner` for another size); without OVMF, or with `cargo run -- --bios`, it boots with BIOS, also at 1280x720. It makes a UEFI disk image (GPT with an EFI system partition); `palladium-runner image KERNEL OUT.img --uefi` makes one to keep. `cargo test` boots with BIOS (`PALLADIUM_UEFI=1 cargo test` for UEFI). The console uses whatever screen the firmware offers, scaling the font up on very big ones (2x at 2560x1600).

**A shared folder.** `cargo run` shares the `shared/` folder here (made if missing; git ignores it) with PalladiumOS, which mounts it at `/host`: files you put there on your machine appear in PalladiumOS and the other way round, read and written as you. `PALLADIUM_SHARE=/some/folder cargo run --release` shares another folder. (virtio-9p, QEMU's `-virtfs`: its driver, the `virtio_9p` module, is loaded at boot and mounts it; `umount /host` and `rmmod virtio_9p` take it away again. With the release images, add `-virtfs local,path=/some/folder,mount_tag=host,security_model=none`.)

**A second terminal.** `cargo run` also gives PalladiumOS a virtio console on a socket, with a login on it: from another terminal on your machine, `socat -,raw,echo=0 UNIX-CONNECT:target/console.sock` (press Enter for the prompt; `nc -U target/console.sock` works too, without raw mode). It's an ordinary terminal for PalladiumOS (`/dev/pts/N`): line editing, Ctrl-C, full-screen programs. Logging out brings a fresh login prompt.

**Screen size.** `cargo run` gives PalladiumOS a 1280x720 screen, and QEMU's window takes that size (the runner starts QEMU's GTK window with `zoom-to-fit=off`: for the virtio GPU QEMU turns Zoom To Fit on by default, and then never enlarges the window to fit the screen). **View > Zoom To Fit** scales the screen into whatever size you make the window. `PALLADIUM_RESOLUTION=1920x1080 cargo run --release` picks another size (640x480 to 7680x4320). `PALLADIUM_FOLLOW_WINDOW=1` makes the screen take the window's size instead, once at boot (QEMU's virtio GPU reports the window's size; it doesn't yet follow the window as it's resized).

**KVM.** When `/dev/kvm` is usable (Linux with hardware virtualization; your user in the `kvm` group, or the device open to all), the runner turns it on for `cargo run` and every test kernel: `-enable-kvm -cpu host`. QEMU then runs PalladiumOS on the processor itself instead of translating each instruction, and the test suite takes about half the time. It also picks QEMU's q35 machine, whose disks are on AHCI: under KVM, QEMU's IDE disks take ~20 ms per sector (the ext2 tests, which test the IDE driver, keep it). Programs see the host CPU's features, AVX included: the kernel turns XSAVE on and saves the AVX registers (YMM) at every task switch and in signal frames (`test_avx` checks it). If `/dev/kvm` is there but you can't open it, the runner says so at every start: add yourself to its group (`sudo gpasswd -a "$USER" kvm`, or `usermod -aG kvm`), then log in again (`ls -l /dev/kvm` shows the group; `id` whether you're in it). `PALLADIUM_NO_KVM=1` turns it off (and the message); passing `-accel`, `-enable-kvm` or `-machine` to `cargo run --` chooses yourself. The release images: add `-enable-kvm -cpu host -machine q35` to QEMU.

## Running the Tests
`cargo test` boots each test kernel in QEMU (no window) and reports results over serial.
* `tests/usermode.rs` - ring 3 programs, syscalls, exit statuses and fault handling, and the C test programs in `userland-c/` (libc, threads, signals, events, shared memory (POSIX and System V), sockets (IPv4 and IPv6), pseudo-terminals, the framebuffer, threads on several cores changing mappings (TLB shootdowns)...), C++, sound, OpenGL under X (`glxinfo`, `glxgears`, `test_gl`), fastfetch in a desktop, and the soak test (`tools/soak.sh`)
* `tests/filesystem.rs` - the filesystem and shell commands
* `tests/ext2.rs` - the ext2 driver, the VFS, `/dev`, the ATA disk driver and the clock
* `tests/ahci.rs` - the AHCI (SATA) disk driver, on QEMU's q35 machine
* virtio disks (`-drive if=virtio`, `/dev/vda`...): `cargo run` and the usermode test kernel use them (a 32 MB write at 25 MB/s, 7.8 on AHCI; reads 70 MB/s, 23.5); `src/virtio_blk.rs`
* The usermode test kernel also gets an XFS disk made by Linux's `mkfs.xfs` as `/dev/vdd` (`tests/fixtures/xfs.img.gz`, unpacked by `build.rs`; `tools/make-xfs-fixture.sh` makes it again) and mounts and reads it
* `tests/usb.rs` - the USB keyboard and pointer driver, with QEMU's xHCI controller, a USB keyboard, tablet and mouse
* `tests/smp.rs` - starting the other CPU cores and running programs on them at once (`PALLADIUM_SMP=N cargo test` runs every test kernel on N cores)
* `tests/heap_allocation.rs`, `tests/stack_overflow.rs`, `tests/should_panic.rs`, `tests/basic_boot.rs` - kernel basics

Before a release, `tools/soak.sh [MINUTES] [CORES]` runs the soak test: the usermode test kernel on 4 cores, then round after round for 30 minutes (by default) of the stress program with processes starting and ending around it, the C test programs, and DOOM under X, stopping at the first failure or at any warning in the kernel log (a program's segfault, a disk error). Its output goes to `target/soak.log`.

The tiny user programs used by the tests live in `tests/user_progs` (`./build.sh` rebuilds them).
