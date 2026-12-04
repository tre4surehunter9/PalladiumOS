<p align="center">
  <img src="logo/palladium-banner.png" alt="PalladiumOS" width="820">
</p>

<p align="center">
  A hobby operating system written in Rust (formerly FrostDOS) that runs real Linux programs.<br>
  X and Wayland desktops, OpenRC, Python, git and SSH, with no Linux kernel underneath.
</p>

<p align="center">
  <a href="https://github.com/tre4surehunter9/PalladiumOS/releases/latest"><b>Download</b></a> ·
  <a href="#try-it"><b>Try it</b></a> ·
  <a href="docs/"><b>Documentation</b></a> ·
  <a href="docs/ports.md"><b>Ported software</b></a>
</p>

<p align="center">
  <img src="screenshots/Screenshot_20261204_102343.png" alt="PalladiumOS running a desktop" width="820">
</p>

<blockquote>
  <b>Note:</b> this is my first kernel, and most of its code was written with AI (Claude Code). See <a href="#how-ai-was-used">How AI was used</a>.
</blockquote>

<h2 id="try-it">Try it</h2>

<table>
  <tr>
    <th width="50%">From a release</th>
    <th width="50%">From source</th>
  </tr>
  <tr>
    <td valign="top">
      Download <code>bootimage-palladiumos.bin</code> and <code>usr.img.gz</code> (the system disk, with room for packages) from the <a href="https://github.com/tre4surehunter9/PalladiumOS/releases/latest">latest release</a>, then:
<pre>
gunzip usr.img.gz
qemu-system-x86_64 -m 1G -smp 4 \
  -vga none -device virtio-vga,edid=on,xres=1280,yres=720 \
  -drive format=raw,file=bootimage-palladiumos.bin \
  -drive format=raw,file=usr.img,index=2,media=disk \
  -netdev user,id=net0,hostfwd=tcp:127.0.0.1:2222-:22 \
  -device virtio-net-pci,netdev=net0 \
  -device virtio-keyboard-pci -device virtio-tablet-pci
</pre>
      Add <code>-enable-kvm -cpu host -machine q35</code> if your machine has KVM: it's much faster. The release notes have the full commands (UEFI, sound, the Alpine disk, keeping your files on a disk).
    </td>
    <td valign="top">
      Install Rust with <a href="https://rustup.rs">rustup</a>, QEMU and e2fsprogs, then:
<pre>
cargo run --release   # build and boot in QEMU
tools/build-all.sh    # optional: the ported software
                      # (Python, X, Weston...)
</pre>
      See <a href="docs/building.md">Building, running and testing</a> for the options: KVM, screen size, a shared folder, a second terminal.
    </td>
  </tr>
</table>

Log in as <code>root</code>; there's no password until you set one with <code>passwd</code>. Then try <code>startlabwc</code>, <code>startweston</code>, <code>python3</code>, <code>htop</code> or <code>fastfetch</code>, and <code>apk add palladium-x11</code> for the X11 desktop (<code>startx</code>).

<h2>What it can do</h2>

<ul>
  <li><b>Runs Linux programs unchanged</b>: it implements the Linux x86_64 system calls, so static and dynamic programs built for musl or glibc just run.</li>
  <li><b>Multitasking on every CPU core</b>: processes, threads, signals, pipes, pseudo-terminals and job control.</li>
  <li><b>Desktops</b>: Wayland with labwc and its sfwbar taskbar (a file manager, a launcher, screenshots, a screen locker, notifications), or Weston, running X programs through Xwayland; and a graphical login (greetd). The X11 desktop (an X server with IceWM and fvwm95, XDM, OpenGL in software) is a package away.</li>
  <li><b>Packages</b>: <code>apk add</code>, <code>apk del</code> and <code>apk upgrade</code> (Alpine's apk) with PalladiumOS's own signed package repository.</li>
  <li><b>Loadable kernel modules</b>: drivers and filesystems (sound cards, XFS, the host's shared folder) load at boot for the hardware found, from the palladium-firmware bundle; <code>modprobe</code>, <code>rmmod</code> and <code>lsmod</code> work.</li>
  <li><b>Init system</b>: OpenRC, with services for SSH, logging, cron and network time.</li>
  <li><b>Filesystems</b>: ext2 (read and write), XFS (read-only), <code>/proc</code>, <code>/dev</code>, and a folder shared with the host.</li>
  <li><b>Networking</b>: TCP/IP over IPv4 and IPv6, DHCP, DNS, an SSH server, and a web browser.</li>
  <li><b>Software</b>: Python 3, git, curl, bash, Vim, nano, tmux, htop, a C compiler, DOOM, DOSBox and more. Alpine Linux's packages run too.</li>
  <li><b>Hardware</b>: BIOS and UEFI; virtio, AHCI and IDE disks; USB and PS/2 input; virtio GPU; sound.</li>
</ul>

<h2>Documentation</h2>

<p>Each topic has a full page in <a href="docs/"><code>docs/</code></a>:</p>

<table>
  <tr><th>Topic</th><th>What's in it</th></tr>
  <tr><td><a href="docs/building.md">Building, running and testing</a></td><td>What you need, <code>cargo run</code> and its options, and the test suite.</td></tr>
  <tr><td><a href="docs/programs.md">Programs and the shell</a></td><td>PalladiumOS's own 57 tools, its POSIX-style shell (pipes, job control, functions, scripts), the fallback kernel shell, and writing a program in Rust.</td></tr>
  <tr><td><a href="docs/ports.md">Ported software</a></td><td>The 54 ported programs and libraries, how <code>tools/build-all.sh</code> builds them, and what was changed to make each one work.</td></tr>
  <tr><td><a href="docs/graphics.md">Graphics: X11 and Wayland</a></td><td><code>startx</code> with IceWM, fvwm95 or evilwm; <code>startlabwc</code> (labwc and sfwbar) and <code>startweston</code>; the X apps and games; OpenGL; and the kernel's framebuffer, DRM/KMS and input support behind them.</td></tr>
  <tr><td><a href="docs/openrc.md">OpenRC, services and the graphical login</a></td><td>Turning the init system on with <code>openrc-setup</code>, the services you can add, the login screens (XDM, or greetd with X and Wayland sessions and PAM), and locking the screen with slock.</td></tr>
  <tr><td><a href="docs/packages.md">Packages</a></td><td>Installing and upgrading software with apk, the default system and the X11 desktop's packages, the signed repository, and how the packages are made from the ports.</td></tr>
  <tr><td><a href="docs/modules.md">Kernel modules</a></td><td>Loading code into the running kernel (<code>modprobe</code>, <code>rmmod</code>, <code>lsmod</code>), drivers that load themselves for the devices found, the palladium-firmware bundle, and how modules are built and checked against their kernel.</td></tr>
  <tr><td><a href="docs/filesystems.md">Disks, filesystems and devices</a></td><td>The disk layout, ext2 and XFS, <code>/proc</code> and <code>/dev</code>, keyboards, mice and evdev, a bootable USB stick, and the boot log.</td></tr>
  <tr><td><a href="docs/networking.md">Networking and SSH</a></td><td>Sockets (TCP, UDP, raw, Unix), IPv6, routes and interfaces, <code>strace</code>, and logging in over SSH.</td></tr>
  <tr><td><a href="docs/processes.md">Processes, threads and signals</a></td><td>The scheduler, SMP and TLB shootdowns, threads, signals, pipes, terminals and sessions.</td></tr>
  <tr><td><a href="docs/users.md">Users and permissions</a></td><td>Accounts, passwords, file permissions, setuid, <code>su</code> and <code>sudo</code>.</td></tr>
  <tr><td><a href="docs/c-programs.md">C programs</a></td><td>Building C programs with musl, and dynamic linking with musl or glibc.</td></tr>
  <tr><td><a href="docs/sound.md">Sound</a></td><td>The OSS interface (<code>/dev/dsp</code>), the virtio and AC'97 sound cards, and the music players.</td></tr>
  <tr><td><a href="docs/alpine.md">Alpine Linux</a></td><td><code>alpine</code> installs a real Alpine root filesystem, where <code>apk add</code> gets packages such as Node.js, Apache and MariaDB.</td></tr>
  <tr><td><a href="docs/syscalls.md">System calls</a></td><td>Every Linux system call PalladiumOS implements, and how completely.</td></tr>
  <tr><td><a href="docs/third-party.md">Third-party software</a></td><td>What's included in the release images, with versions, licenses and exact sources.</td></tr>
</table>

<h2 id="how-ai-was-used">How AI was used</h2>

<p>Up to 0.4.0, AI helped with the filesystem, the shell, the text editor (as a guide), finding bugs, and the move to user mode. From 0.5.0 on, almost all new code was written with Claude Code. That includes the Linux system calls and program loader, the userland, processes and threads, the filesystems and drivers, users and logins, networking, SMP, the graphics stack (X, DRM/KMS, Wayland), OpenRC support, every port, the tests and these docs.</p>

<h2>Credits</h2>

<p>Philipp Oppermann, for his <a href="https://os.phil-opp.com">Writing an OS in Rust</a> guide. The logo is in <a href="logo/"><code>logo/</code></a> (SVG and PNG: the tile, the banner and a small icon).</p>
