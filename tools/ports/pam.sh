#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Linux-PAM for PalladiumOS: tools/ports/pam.sh -> libpam (and libpamc,
# libpam_misc) as shared libraries in /usr/lib, its modules (pam_unix,
# pam_env, pam_limits, pam_nologin, pam_deny, pam_permit, ...) in
# /usr/lib/security, unix_chkpwd (setuid root: how a program running as you,
# like a screen locker, checks your password in /etc/shadow), and the
# services' configuration in /usr/lib/pam.d (tools/ports/pam/; yours in
# /etc/pam.d comes first). For the programs that log people in through PAM:
# greetd, swaylock. (PalladiumOS's own login, su, passwd and the static
# ports keep checking /etc/shadow themselves.)
# Headers and libraries for those ports: target/ports/pam/root.
. "$(dirname "$0")/common.sh"

P="$PORTS/pam"
R="$P/root"
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
[ -x "$CC_DYN" ] || { echo "run tools/build-musl.sh first" >&2; exit 1; }
rm -rf "$P" && mkdir -p "$R"
meson_host_tools

# Linux-PAM 1.7.4 (GitHub release; GPG signature good from Dmitry V.
# Levin's key FB3DCD19FF874735E4F61CE64E9FE8522F160EC2).
fetch Linux-PAM-1.7.4 https://github.com/linux-pam/linux-pam/releases/download/v1.7.4/Linux-PAM-1.7.4.tar.xz \
    c343f85891c6fbdd039599612a63144a4c6ebc1b74cad7cfd1e49315d67c0ab2
cat >cross.ini <<CROSS
[binaries]
c = '$CC_DYN'
ar = 'ar'
strip = 'strip'
pkg-config = 'pkg-config'

[properties]
sys_root = '$R'
pkg_config_libdir = ['$R/usr/lib/pkgconfig']

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
CROSS
rm -rf build
meson setup build --cross-file cross.ini --prefix=/usr --libdir=lib --sbindir=sbin --sysconfdir=/etc \
    --buildtype=release -Ddocs=disabled -Di18n=disabled -Daudit=disabled -Deconf=disabled \
    -Dlogind=disabled -Delogind=disabled -Dselinux=disabled -Dnis=disabled -Dpwaccess=disabled \
    -Dpam_userdb=disabled -Dpam_lastlog=disabled -Dxtests=false -Dexamples=true \
    -Dvendordir=/usr/lib >setup.log 2>&1 || { tail -40 setup.log; exit 1; }
ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
DESTDIR="$R" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }

# ---- Onto the system disk.
mkdir -p "$SYSROOT/lib/security" "$SYSROOT/lib/pam.d" "$SYSROOT/sbin" "$SYSROOT/libexec" "$SYSROOT/include/security"
cp -a "$R"/usr/lib/libpam*.so* "$SYSROOT/lib/"
cp -a "$R"/usr/lib/security/. "$SYSROOT/lib/security/"
cp -a "$R"/usr/include/security/. "$SYSROOT/include/security/"
for f in "$R"/usr/sbin/*; do
    install -m 755 "$f" "$SYSROOT/sbin/"
    strip "$SYSROOT/sbin/${f##*/}" 2>/dev/null || true # (one is a script)
done
chmod 4755 "$SYSROOT/sbin/unix_chkpwd"
# The example that checks a password (for the tests): check_user USER.
install -m 755 -s build/examples/check_user "$SYSROOT/libexec/pam-check-user"
strip "$SYSROOT"/lib/libpam*.so.* "$SYSROOT"/lib/security/*.so 2>/dev/null || true
for f in "$ROOT"/tools/ports/pam/*; do install -m 644 "$f" "$SYSROOT/lib/pam.d/"; done
# pam_env's system-wide variables (none: /etc/environment is yours).
: >"$SYSROOT/lib/environment"
echo "Linux-PAM installed in $SYSROOT (/usr)"
