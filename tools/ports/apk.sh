#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# apk-tools for PalladiumOS: tools/ports/apk.sh -> /usr/bin/apk, Alpine's
# package manager (version 3): `apk add`, `apk del`, `apk upgrade` with
# PalladiumOS's own package repository (tools/make-packages.sh makes it).
# One static program (musl, OpenSSL and zlib linked in: links.sh's and
# tinyx.sh's), so it works whatever state /usr is in, and it runs on this
# machine too: make-packages.sh uses this same apk (target/ports/bin-host/apk)
# to make the packages and their signed index.
# Its SHA-512 is the one Alpine's apk-tools pins.
. "$(dirname "$0")/common.sh"

X="$PORTS/x11"
CC_STATIC="$ROOT/target/musl/bin/palladium-cc"
[ -f "$X/lib/libcrypto.a" ] || { echo "OpenSSL isn't built: run tools/ports/links.sh first" >&2; exit 1; }
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH
A="$PORTS/apk"
mkdir -p "$A"
cat >"$A/cross.ini" <<EOF
[binaries]
c = '$CC_STATIC'
ar = 'ar'
strip = 'strip'
pkg-config = 'pkg-config'

[properties]
needs_exe_wrapper = true
pkg_config_libdir = ['$X/lib/pkgconfig']

[built-in options]
c_args = ['-I$X/include']
c_link_args = ['-L$X/lib', '-static']

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF

fetch apk-tools-v3.0.11 https://gitlab.alpinelinux.org/alpine/apk-tools/-/archive/v3.0.11/apk-tools-v3.0.11.tar.gz \
    6098fed5888a392bf5337a728a78ce1707a28cf9ec2650f078e29f21e9bc926f
rm -rf build
meson setup build --cross-file "$A/cross.ini" --prefix=/usr --libdir=lib --buildtype=release \
    -Ddefault_library=static -Dbuild.pkg_config_path="$PKG_CONFIG_PATH" --wrap-mode=nofallback \
    -Darch=x86_64 -Dcrypto_backend=openssl -Durl_backend=libfetch -Dzstd=disabled -Dlua=disabled -Dpython=disabled \
    -Ddocs=disabled -Dhelp=disabled -Dtests=disabled >setup.log 2>&1 || { tail -30 setup.log; exit 1; }
ninja -C build src/apk >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
file build/src/apk | grep -qE 'statically linked|static-pie linked' || { echo "apk isn't static" >&2; exit 1; }

mkdir -p "$SYSROOT/bin" "$PORTS/bin-host" "$SYSROOT/etc/apk/keys"
install -m 755 -s build/src/apk "$SYSROOT/bin/apk"
# PalladiumOS's repository (the packages make-packages.py makes, as the
# files of a GitHub release: apk's "ndx" kind, its packages beside its
# index) and the key its packages are signed with. (/etc/apk is /usr/etc/apk
# on PalladiumOS: apk's settings and database stay with the files.)
cat >"$SYSROOT/etc/apk/repositories" <<'EOF2'
ndx https://github.com/tre4surehunter9/PalladiumOS/releases/download/packages/Packages.adb
EOF2
install -m 644 "$ROOT/tools/packages/palladiumos.rsa.pub" "$SYSROOT/etc/apk/keys/palladiumos.rsa.pub"
# (The same program for this machine: static, it runs on Linux as it is.)
install -m 755 -s build/src/apk "$PORTS/bin-host/apk"
"$PORTS/bin-host/apk" --version
echo "apk installed in $SYSROOT/bin"
