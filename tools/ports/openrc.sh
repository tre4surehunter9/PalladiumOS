#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# OpenRC for PalladiumOS: tools/ports/openrc.sh -> the init system (Gentoo's
# and Alpine's): openrc-init as PID 1, which runs the services of each
# runlevel (sysinit, boot, default; shutdown and reboot at the end), and
# their tools (rc-service, rc-update, rc-status, openrc-shutdown...). On
# libcap 2.76. Static programs in /usr/sbin and /usr/bin, OpenRC's scripts
# in /usr/libexec/rc; its configuration (/etc/init.d, /etc/conf.d,
# /etc/runlevels, /etc/rc.conf) goes on the system disk as a template,
# /usr/share/openrc/etc, with PalladiumOS's own services (tools/ports/openrc/):
# `openrc-setup` copies it into /etc and makes OpenRC the init at the next
# boot (`openrc-setup off`: the kernel's login again).
. "$(dirname "$0")/common.sh"

O="$PORTS/openrc"
R="$O/root"
rm -rf "$O" && mkdir -p "$R/usr/lib/pkgconfig" "$R/usr/include/sys"
meson_host_tools

# ---- libcap 2.76 (kernel.org; signed by Andrew Morgan): static.
fetch libcap-2.76 https://mirrors.edge.kernel.org/pub/linux/libs/security/linux-privs/libcap2/libcap-2.76.tar.xz \
    629da4ab29900d0f7fcc36227073743119925fd711c99a1689bbf5c9b40c8e6f
make -C libcap CC="$PCC" BUILD_CC=gcc AR=ar RANLIB=ranlib SHARED=no PAM_CAP=no GOLANG=no prefix=/usr lib=lib \
    libcap.a libcap.pc >make.log 2>&1 || { tail -30 make.log; exit 1; }
cp libcap/libcap.a "$R/usr/lib/"
cp libcap/include/sys/capability.h "$R/usr/include/sys/"
sed "s|^prefix=.*|prefix=/usr|" libcap/libcap.pc >"$R/usr/lib/pkgconfig/libcap.pc"

# ---- OpenRC 0.62.10 (GitHub's tarball of the tag).
fetch openrc-0.62.10 https://github.com/OpenRC/openrc/archive/refs/tags/0.62.10.tar.gz \
    a297578e16a28f3ab13259e2699a77867a9b215a4569c90f30e32927de27a3ab
# No PAM: its lookup falls back to the compiler's library search, which
# finds the build machine's libpam (and the static link fails).
python3 -I - <<'PATCH' || exit 1
import sys
s = open("meson.build").read()
old = """pam_dep = dependency('pam', required: false)
if not pam_dep.found()
  pam_dep = cc.find_library('pam', required: false)
endif"""
if s.count(old) != 1:
    sys.exit("openrc.sh: meson.build's PAM lookup isn't as expected")
open("meson.build", "w").write(s.replace(old, "pam_dep = dependency('', required: false) # PalladiumOS: no PAM"))
PATCH
cat >cross.ini <<EOF
[binaries]
c = '$PCC'
ar = 'ar'
strip = 'strip'
pkg-config = 'pkg-config'

[properties]
sys_root = '$R'
pkg_config_libdir = ['$R/usr/lib/pkgconfig']

[built-in options]
c_args = ['-I$R/usr/include']
c_link_args = ['-L$R/usr/lib']

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF
rm -rf build
meson setup build --cross-file cross.ini --prefix=/usr --bindir=/usr/bin --sbindir=/usr/sbin --sysconfdir=/etc \
    --localstatedir=/var --libdir=lib \
    --buildtype=release -Ddefault_library=static -Dos=Linux -Dpam=false -Daudit=disabled -Dselinux=disabled \
    -Dnewnet=false -Dsysvinit=false -Dbash-completions=false -Dzsh-completions=false -Dpkgconfig=false \
    -Dshell=/bin/dash -Dbranding='"PalladiumOS"' >setup.log 2>&1 || { tail -40 setup.log; exit 1; }
ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
rm -rf "$O/stage"
DESTDIR="$O/stage" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }

# ---- Onto the system disk.
S="$O/stage"
mkdir -p "$SYSROOT/bin" "$SYSROOT/sbin" "$SYSROOT/libexec" "$SYSROOT/share/openrc"
cp -a "$S"/usr/bin/. "$SYSROOT/bin/"
cp -a "$S"/usr/sbin/. "$SYSROOT/sbin/"
rm -rf "$SYSROOT/libexec/rc" && cp -a "$S/usr/libexec/rc" "$SYSROOT/libexec/"
# Its scripts in dash (PalladiumOS's own sh lacks `command` and more).
for f in "$SYSROOT"/libexec/rc/sh/*.sh "$SYSROOT"/libexec/rc/bin/* "$SYSROOT"/libexec/rc/sbin/*; do
    [ -f "$f" ] && head -c 9 "$f" | grep -q '^#!/bin/sh' && sed -i '1s|^#!/bin/sh|#!/bin/dash|' "$f"
done
[ -d "$S/usr/share/openrc" ] && cp -a "$S/usr/share/openrc/." "$SYSROOT/share/openrc/"
# The configuration's template, and PalladiumOS's services and settings.
rm -rf "$SYSROOT/share/openrc/etc" && cp -a "$S/etc" "$SYSROOT/share/openrc/etc"
E="$SYSROOT/share/openrc/etc"
# (Services: the login, SSH, the system log, scheduled jobs, network time,
# the graphical login; localmount replaces OpenRC's own, which checks and
# remounts the root disk first.)
for f in "$ROOT"/tools/ports/openrc/*.initd; do
    install -m 755 "$f" "$E/init.d/$(basename "$f" .initd)"
done
for f in "$ROOT"/tools/ports/openrc/*.confd; do
    install -m 644 "$f" "$E/conf.d/$(basename "$f" .confd)"
done
install -m 644 "$ROOT/tools/ports/openrc/rc.conf" "$E/rc.conf.d/palladium.conf" 2>/dev/null ||
    { mkdir -p "$E/rc.conf.d" && install -m 644 "$ROOT/tools/ports/openrc/rc.conf" "$E/rc.conf.d/palladium.conf"; }
# No network scripts here (PalladiumOS sets the network up itself).
rm -f "$E/init.d/netmount" "$E/init.d/net-online" "$E/conf.d/netmount" "$E/conf.d/net-online"
# fstab: the disks you add (the kernel mounts its own): examples only.
install -m 644 "$ROOT/tools/ports/openrc/fstab" "$E/fstab"
# The runlevels: only what works here (no udev, modules, fsck, swap: the
# kernel mounts everything itself).
rm -rf "$E/runlevels" && mkdir -p "$E/runlevels/sysinit" "$E/runlevels/boot" "$E/runlevels/default" "$E/runlevels/shutdown"
for s in hostname hwclock localmount bootmisc syslog klogd; do ln -s "/etc/init.d/$s" "$E/runlevels/boot/$s"; done
for s in palladium-login local; do ln -s "/etc/init.d/$s" "$E/runlevels/default/$s"; done
ln -s /etc/init.d/killprocs "$E/runlevels/shutdown/killprocs"
install -m 755 "$ROOT/tools/ports/openrc/openrc-setup" "$SYSROOT/sbin/openrc-setup"
strip "$SYSROOT"/sbin/openrc* "$SYSROOT"/sbin/rc-* "$SYSROOT"/sbin/start-stop-daemon "$SYSROOT"/sbin/supervise-daemon 2>/dev/null || true
echo "OpenRC installed in $SYSROOT (/usr): openrc-setup makes it the init"
