#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Weston for PalladiumOS: tools/ports/weston.sh -> the Wayland reference
# compositor on /dev/dri/card0 (its DRM backend, drawing with pixman), with
# its input through libinput (/dev/input/event*), and the libraries under
# it, as shared libraries in /usr/lib (Weston loads its backend and shell as
# modules, with dlopen: musl's dynamic linker, /lib/ld-musl-x86_64.so.1).
#
#   libffi, wayland (libwayland-client, -server, -cursor), wayland-protocols,
#   pixman, xkeyboard-config (/usr/share/X11/xkb) and libxkbcommon, libdrm,
#   mtdev, libevdev, libudev-zero (libudev from /sys, no udev daemon),
#   libinput, seatd's libseat (its built-in seat: no seatd or logind),
#   libdisplay-info, and for Weston's shell and clients: zlib, libpng,
#   expat, FreeType, Fontconfig, cairo and the DejaVu fonts; Weston; and
#   foot (a fast Wayland terminal, on fcft and tllist); and Xwayland (X
#   programs as Weston's windows) with the X libraries it and Weston's X
#   window manager use, shared: xorgproto, libXau, libXdmcp, xcb-proto,
#   libxcb, xtrans, libX11, libXext, libXfixes, libXrender, libXcursor,
#   libfontenc, libXfont2, libxkbfile, xkbcomp, libxcvt, libxshmfence, libmd
#
# Each is built for /usr and installed into target/ports/wayland/root
# (DESTDIR: what the next ones build against), then onto the system disk.
# wayland-scanner (it writes C from the protocols' XML) is built for this
# machine. Meson and Ninja: meson_host_tools (common.sh).
#
#   tools/ports/weston.sh            build what's missing (stamps in
#                                    target/ports/wayland/stamps)
#   tools/ports/weston.sh --rebuild  all of it again
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
if [ ! -x "$CC_DYN" ]; then
    echo "run tools/build-musl.sh first" >&2
    exit 1
fi
[ "${1:-}" = "--rebuild" ] && rm -rf "$W"
mkdir -p "$R" "$W/stamps"
meson_host_tools
# The build machine's pkg-config finds the host's wayland-scanner here;
# the cross builds find their libraries in $R (cross.ini).
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

cat >"$W/cross.ini" <<EOF
[binaries]
c = '$CC_DYN'
ar = 'ar'
strip = 'strip'
pkg-config = 'pkg-config'

[properties]
sys_root = '$R'
pkg_config_libdir = ['$R/usr/lib/pkgconfig', '$R/usr/share/pkgconfig']

[built-in options]
c_args = ['-I$R/usr/include']
c_link_args = ['-L$R/usr/lib', '-Wl,-rpath-link,$R/usr/lib']

[host_machine]
system = 'linux'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
EOF

done_() { [ -f "$W/stamps/$1" ]; }
# A component done: what it installed into the tree (the files changed since
# the last one finished) is weston.sh's, for the system disk. (Later ports
# install into this tree too: only these files are weston's package.)
mkdir -p "$W/owned"
[ -f "$W/owned/.mark" ] || touch "$W/owned/.mark"
stamp() {
    touch "$W/stamps/$1"
    find "$R" -cnewer "$W/owned/.mark" \( -type f -o -type l \) | sed "s|^$R/||" >"$W/owned/$1.list"
    touch "$W/owned/.mark"
}

# meson_port NAME [OPTIONS...]: configure, build and install (into $R) the
# source fetch just unpacked.
meson_port() {
    name=$1
    shift
    rm -rf build
    meson setup build --cross-file "$W/cross.ini" --prefix=/usr --libdir=lib --buildtype=release \
        -Ddefault_library=shared -Dbuild.pkg_config_path="$PKG_CONFIG_PATH" "$@" >setup.log 2>&1 ||
        { tail -30 setup.log; exit 1; }
    ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
    DESTDIR="$R" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    stamp "$name"
}

# autotools_port NAME [OPTIONS...]
autotools_port() {
    name=$1
    shift
    ./configure --host=x86_64-linux-musl --prefix=/usr --libdir=/usr/lib --enable-shared --disable-static \
        CC="$CC_DYN" CPPFLAGS="-I$R/usr/include" LDFLAGS="-L$R/usr/lib" \
        PKG_CONFIG_LIBDIR="$R/usr/lib/pkgconfig:$R/usr/share/pkgconfig" PKG_CONFIG_SYSROOT_DIR="$R" \
        "$@" >configure.log 2>&1 || { tail -30 configure.log; exit 1; }
    make -j"$(nproc)" >make.log 2>&1 || { grep -B2 -A8 "error" make.log | tail -40; exit 1; }
    make DESTDIR="$R" install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    # (libtool's .la files point at /usr/lib: the linker would look there.)
    find "$R/usr/lib" -name '*.la' -delete
    stamp "$name"
}

# ---- wayland-scanner, for this machine (wayland 1.26.0: its SHA-512 is the
# one Alpine's wayland pins; the versions below too, unless said).
fetch wayland-1.26.0 https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.26.0/downloads/wayland-1.26.0.tar.xz \
    64176eaa46e4969903e286f8e5ef8331affc17fdf03ac9b58381d2b23162b7a3
if ! done_ scanner; then
    rm -rf build-host
    meson setup build-host --prefix="$HOST" --libdir=lib -Dlibraries=false -Ddocumentation=false -Ddtd_validation=false \
        -Dtests=false >setup-host.log 2>&1 || { tail -30 setup-host.log; exit 1; }
    ninja -C build-host install >build-host.log 2>&1 || { tail -30 build-host.log; exit 1; }
    stamp scanner
fi

# ---- libffi 3.4.6 (libwayland's message marshalling calls through it).
if ! done_ libffi; then
    fetch libffi-3.4.6 https://github.com/libffi/libffi/releases/download/v3.4.6/libffi-3.4.6.tar.gz \
        b0dea9df23c863a7a50e825440f3ebffabd65df1497108e5d437747843895a4e
    autotools_port libffi --disable-docs --disable-multi-os-directory
fi

# ---- libwayland (client, server, cursor, egl stub).
if ! done_ wayland; then
    fetch wayland-1.26.0 https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.26.0/downloads/wayland-1.26.0.tar.xz \
        64176eaa46e4969903e286f8e5ef8331affc17fdf03ac9b58381d2b23162b7a3
    meson_port wayland -Dscanner=false -Dtests=false -Ddocumentation=false -Ddtd_validation=false
fi

# ---- wayland-protocols 1.49 (XML only: xdg-shell and the others).
if ! done_ wayland-protocols; then
    fetch wayland-protocols-1.49 https://gitlab.freedesktop.org/wayland/wayland-protocols/-/releases/1.49/downloads/wayland-protocols-1.49.tar.xz \
        ec4c8f74942d6dff7ace8b4ce4764f0ef9ff618a935d974ea77edee2ad240b14
    meson_port wayland-protocols -Dtests=false
fi

# ---- pixman 0.46.4 (Weston's and labwc's renderers draw with it).
if ! done_ pixman; then
    fetch pixman-0.46.4 https://xorg.freedesktop.org/releases/individual/lib/pixman-0.46.4.tar.xz \
        a098c33924754ad43f981b740f6d576c70f9ed1006e12221b1845431ebce1239
    meson_port pixman -Dtests=disabled -Ddemos=disabled -Dgtk=disabled -Dlibpng=disabled -Dopenmp=disabled
fi

# ---- xkeyboard-config 2.43 (the keymaps, /usr/share/X11/xkb) and
# libxkbcommon 1.13.2 (reads them: keys to characters for Wayland programs).
if ! done_ xkeyboard-config; then
    fetch xkeyboard-config-2.43 https://www.x.org/releases/individual/data/xkeyboard-config/xkeyboard-config-2.43.tar.xz \
        c810f362c82a834ee89da81e34cd1452c99789339f46f6037f4b9e227dd06c01
    meson_port xkeyboard-config -Dxorg-rules-symlinks=true
fi
if ! done_ libxkbcommon; then
    fetch libxkbcommon-xkbcommon-1.13.2 https://github.com/xkbcommon/libxkbcommon/archive/refs/tags/xkbcommon-1.13.2.tar.gz \
        acc4d5f7c3cbba5f9f8d08d8bdbeede84ecede46792f47929aa9321873385528
    meson_port libxkbcommon -Denable-x11=false -Denable-wayland=false -Denable-docs=false -Denable-tools=false \
        -Denable-xkbregistry=false -Denable-bash-completion=false -Dxkb-config-root=/usr/share/X11/xkb \
        -Dx-locale-root=/usr/share/X11/locale
fi

# ---- libdrm 2.4.134 (no GPU drivers: just the KMS calls).
if ! done_ libdrm; then
    fetch libdrm-libdrm-2.4.134 https://gitlab.freedesktop.org/mesa/libdrm/-/archive/libdrm-2.4.134/libdrm-libdrm-2.4.134.tar.gz \
        28af861f62e7a2c3a48c5ff2ad4d01cf440a419f7f877de5caa7f73d3afa5367
    meson_port libdrm -Dintel=disabled -Dradeon=disabled -Damdgpu=disabled -Dnouveau=disabled -Dvmwgfx=disabled \
        -Domap=disabled -Dexynos=disabled -Dfreedreno=disabled -Dtegra=disabled -Dvc4=disabled -Detnaviv=disabled \
        -Dcairo-tests=disabled -Dman-pages=disabled -Dvalgrind=disabled -Dtests=false -Dinstall-test-programs=false
fi

# ---- mtdev 1.1.7 and libevdev 1.13.3 (under libinput).
if ! done_ mtdev; then
    fetch mtdev-1.1.7 https://bitmath.org/code/mtdev/mtdev-1.1.7.tar.bz2 \
        a107adad2101fecac54ac7f9f0e0a0dd155d954193da55c2340c97f2ff1d814e
    autotools_port mtdev
fi
if ! done_ libevdev; then
    fetch libevdev-1.13.3 https://www.freedesktop.org/software/libevdev/libevdev-1.13.3.tar.xz \
        abf1aace86208eebdd5d3550ffded4c8d73bb405b796d51c389c9d0604cbcfbf
    meson_port libevdev -Dtests=disabled -Ddocumentation=disabled
fi

# ---- libudev-zero 1.0.3: libudev's interface, from /sys alone.
if ! done_ libudev-zero; then
    fetch libudev-zero-1.0.3 https://github.com/illiliti/libudev-zero/archive/refs/tags/1.0.3.tar.gz \
        0bd89b657d62d019598e6c7ed726ff8fed80e8ba092a83b484d66afb80b77da5
    make -j"$(nproc)" CC="$CC_DYN" PREFIX=/usr >make.log 2>&1 || { tail -20 make.log; exit 1; }
    make PREFIX=/usr DESTDIR="$R" install-shared install-headers install-pkgconfig >install.log 2>&1 ||
        make PREFIX=/usr DESTDIR="$R" install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    rm -f "$R/usr/lib/libudev.a"
    stamp libudev-zero
fi

# ---- libinput 1.27.1.
if ! done_ libinput; then
    fetch libinput-1.27.1 https://gitlab.freedesktop.org/libinput/libinput/-/archive/1.27.1/libinput-1.27.1.tar.gz \
        f6d623dd8230db337a6457645ebca96b9d4788a56385463bb14b8174910dfe23
    meson_port libinput -Dlibwacom=false -Ddebug-gui=false -Dtests=false -Ddocumentation=false \
        -Dzshcompletiondir=no -Dudev-dir=/usr/lib/udev
fi

# ---- seatd 0.9.1's libseat, with its built-in seat (root opens the
# devices itself: no seatd or logind needed).
if ! done_ seatd; then
    fetch seatd-0.9.1 https://git.sr.ht/~kennylevinsen/seatd/archive/0.9.1.tar.gz \
        819979c922a0be258aed133d93920bce6a3d3565a60588d6d372ce9db2712cd3
    meson_port seatd -Dlibseat-logind=disabled -Dlibseat-seatd=enabled -Dlibseat-builtin=enabled -Dserver=enabled \
        -Dexamples=disabled -Dman-pages=disabled
fi

# ---- libdisplay-info 0.2.0 (Weston reads the screen's EDID with it).
if ! done_ libdisplay-info; then
    fetch libdisplay-info-0.2.0 https://gitlab.freedesktop.org/emersion/libdisplay-info/-/releases/0.2.0/downloads/libdisplay-info-0.2.0.tar.xz \
        5a2f002a16f42dd3540c8846f80a90b8f4bdcd067a94b9d2087bc2feae974176
    meson_port libdisplay-info
fi

# ---- For Weston's shell and clients (they draw with cairo): zlib 1.3.1,
# libpng 1.6.59, expat 2.6.4, FreeType 2.13.3, Fontconfig 2.18.4, cairo
# 1.18.2, and the DejaVu fonts 2.37 (/usr/share/fonts/dejavu).
if ! done_ zlib; then
    fetch zlib-1.3.1 https://zlib.net/fossils/zlib-1.3.1.tar.gz \
        9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23
    CC="$CC_DYN" ./configure --prefix=/usr --libdir=/usr/lib --shared >configure.log 2>&1 || { tail -20 configure.log; exit 1; }
    make -j"$(nproc)" >make.log 2>&1 || { tail -20 make.log; exit 1; }
    make DESTDIR="$R" install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    rm -f "$R/usr/lib/libz.a"
    stamp zlib
fi
if ! done_ libpng; then
    fetch libpng-1.6.59 https://download.sourceforge.net/libpng/libpng-1.6.59.tar.xz \
        d80dd2a38a37f803cb9b6ac7b14bd6e74ddc3b654780a8380bdf93523fdb4389
    autotools_port libpng
fi
if ! done_ expat; then
    fetch expat-2.6.4 https://github.com/libexpat/libexpat/releases/download/R_2_6_4/expat-2.6.4.tar.xz \
        a695629dae047055b37d50a0ff4776d1d45d0a4c842cf4ccee158441f55ff7ee
    autotools_port expat --without-docs --without-examples --without-tests --without-xmlwf
fi
if ! done_ freetype; then
    fetch freetype-2.13.3 https://download.savannah.gnu.org/releases/freetype/freetype-2.13.3.tar.xz \
        0550350666d427c74daeb85d5ac7bb353acba5f76956395995311a9c6f063289
    meson_port freetype -Dharfbuzz=disabled -Dpng=enabled -Dzlib=enabled -Dbrotli=disabled -Dbzip2=disabled -Dtests=disabled
fi
if ! done_ fontconfig; then
    fetch fontconfig-2.18.4 https://gitlab.freedesktop.org/api/v4/projects/890/packages/generic/fontconfig/2.18.4/fontconfig-2.18.4.tar.xz \
        95013637eff5f81d4871dd16cd098c273264c16d0f9f0b27cc43b81b2794bee3
    meson_port fontconfig -Ddoc=disabled -Dtests=disabled -Dtools=disabled -Dcache-build=disabled -Dnls=disabled \
        --sysconfdir=/etc --localstatedir=/var
fi
# ---- X, for Xwayland and Weston's X window manager: the X libraries as
# shared libraries (TinyX's are static), xkbcomp (Xwayland runs it for its
# keymaps), and Xwayland 24.1.6. (The X programs already on the system disk
# are X clients: they talk to Xwayland as to TinyX.)
x_lib() { # x_lib NAME URL SHA256 [configure options]
    name=$1 url=$2 sum=$3
    shift 3
    if ! done_ "$name"; then
        fetch "$name" "$url" "$sum"
        autotools_port "$name" "$@"
    fi
}
x_lib xorgproto-2026.1 https://www.x.org/releases/individual/proto/xorgproto-2026.1.tar.xz \
    f9bfe4a9ed8c8ab9d2a3b0d49797f046052dadd06b7a8b45dbffaffb137e8290 --without-xmlto --without-fop
x_lib libXau-1.0.12 https://www.x.org/releases/individual/lib/libXau-1.0.12.tar.xz \
    74d0e4dfa3d39ad8939e99bda37f5967aba528211076828464d2777d477fc0fb
x_lib libXdmcp-1.1.5 https://www.x.org/releases/individual/lib/libXdmcp-1.1.5.tar.xz \
    d8a5222828c3adab70adf69a5583f1d32eb5ece04304f7f8392b6a353aa2228c --disable-docs
# xcb-proto: XML and the Python that turns it into libxcb's C (pkg-config
# gives the build its place in the staging root).
x_lib xcb-proto-1.17.0 https://www.x.org/releases/individual/proto/xcb-proto-1.17.0.tar.xz \
    2c1bacd2110f4799f74de6ebb714b94cf6f80fb112316b1219480fd22562148c PYTHON=python3
x_lib libxcb-1.17.0 https://www.x.org/releases/individual/lib/libxcb-1.17.0.tar.xz \
    599ebf9996710fea71622e6e184f3a8ad5b43d0e5fa8c4e407123c88a59a6d55 PYTHON=python3 --disable-devel-docs
x_lib xtrans-1.5.2 https://www.x.org/releases/individual/lib/xtrans-1.5.2.tar.xz \
    5c5cbfe34764a9131d048f03c31c19e57fb4c682d67713eab6a65541b4dff86c --disable-docs
x_lib libX11-1.8.14 https://www.x.org/releases/individual/lib/libX11-1.8.14.tar.xz \
    bbc78c46217174655c2b32b138ad119f3ac15f50808b4d0b3a2677a4b1afc950 CC_FOR_BUILD=gcc --disable-xf86bigfont \
    --disable-specs --without-xmlto
x_lib libXext-1.3.7 https://www.x.org/releases/individual/lib/libXext-1.3.7.tar.xz \
    6c643c7035cdacf67afd68f25d01b90ef889d546c9fcd7c0adf7c2cf91e3a32d --disable-specs --without-xmlto
x_lib libXfixes-6.0.2 https://www.x.org/releases/individual/lib/libXfixes-6.0.2.tar.xz \
    39f115d72d9c5f8111e4684164d3d68cc1fd21f9b27ff2401b08fddfc0f409ba
x_lib libXrender-0.9.13 https://www.x.org/releases/individual/lib/libXrender-0.9.13.tar.xz \
    3fe88c609df6782e1e7af2e4de36b2563d70cd70ff7dcb1cda561ad64912bb64
x_lib libXcursor-1.2.3 https://www.x.org/releases/individual/lib/libXcursor-1.2.3.tar.xz \
    fde9402dd4cfe79da71e2d96bb980afc5e6ff4f8a7d74c159e1966afb2b2c2c0
x_lib libfontenc-1.1.8 https://www.x.org/releases/individual/lib/libfontenc-1.1.8.tar.xz \
    7b02c3d405236e0d86806b1de9d6868fe60c313628b38350b032914aa4fd14c6
x_lib libXfont2-2.0.7 https://www.x.org/releases/individual/lib/libXfont2-2.0.7.tar.xz \
    8b7b82fdeba48769b69433e8e3fbb984a5f6bf368b0d5f47abeec49de3e58efb --disable-devel-docs --without-bzip2
x_lib libxkbfile-1.1.3 https://www.x.org/releases/individual/lib/libxkbfile-1.1.3.tar.xz \
    a9b63eea997abb9ee6a8b4fbb515831c841f471af845a09de443b28003874bec
x_lib xkbcomp-1.4.7 https://www.x.org/releases/individual/app/xkbcomp-1.4.7.tar.xz \
    0a288114e5f44e31987042c79aecff1ffad53a8154b8ec971c24a69a80f81f77 --with-xkb-config-root=/usr/share/X11/xkb
x_lib libxshmfence-1.3.3 https://www.x.org/releases/individual/lib/libxshmfence-1.3.3.tar.xz \
    d4a4df096aba96fea02c029ee3a44e11a47eb7f7213c1a729be83e85ec3fde10
# libmd 1.1.0: SHA-1 for the X server (musl has none).
x_lib libmd-1.1.0 https://libbsd.freedesktop.org/releases/libmd-1.1.0.tar.xz \
    1bd6aa42275313af3141c7cf2e5b964e8b1fd488025caf2f971f43b00776b332
if ! done_ libxcvt; then
    fetch libxcvt-0.1.3 https://www.x.org/releases/individual/lib/libxcvt-0.1.3.tar.xz \
        a929998a8767de7dfa36d6da4751cdbeef34ed630714f2f4a767b351f2442e01
    meson_port libxcvt
fi
if ! done_ xwayland; then
    fetch xwayland-24.1.6 https://www.x.org/releases/individual/xserver/xwayland-24.1.6.tar.xz \
        737e612ca36bbdf415a911644eb7592cf9389846847b47fa46dc705bd754d2d7
    meson_port xwayland -Dglamor=false -Dsecure-rpc=false -Dsha1=libmd -Ddri3=false -Dglx=false -Dxwayland_ei=false -Dxvfb=false \
        -Dlibdecor=false -Ddocs=false -Ddevel-docs=false -Ddtrace=false -Dxselinux=false -Dxdmcp=false \
        -Dxkb_dir=/usr/share/X11/xkb -Dxkb_output_dir=/tmp -Dxkb_bin_dir=/usr/bin \
        -Ddefault_font_path=/usr/share/fonts/X11/misc,/usr/share/fonts/X11/75dpi,built-ins
fi

if ! done_ cairo; then
    fetch cairo-1.18.2 https://cairographics.org/releases/cairo-1.18.2.tar.xz \
        a62b9bb42425e844cc3d6ddde043ff39dbabedd1542eba57a2eb79f85889d45a
    # (With XCB: Weston's X window manager draws X windows' frames with it.)
    meson_port cairo -Dfontconfig=enabled -Dfreetype=enabled -Dpng=enabled -Dzlib=enabled -Dxlib=disabled \
        -Dxcb=enabled -Dglib=disabled -Dspectre=disabled -Dsymbol-lookup=disabled -Dtests=disabled -Dgtk_doc=false \
        -Dgtk2-utils=disabled -Ddwrite=disabled -Dquartz=disabled -Dtee=disabled -Dxlib-xcb=disabled
fi
if ! done_ dejavu; then
    fetch dejavu-fonts-ttf-2.37 https://github.com/dejavu-fonts/dejavu-fonts/releases/download/version_2_37/dejavu-fonts-ttf-2.37.tar.bz2 \
        fa9ca4d13871dd122f61258a80d01751d603b4d3ee14095d65453b4e846e17d7
    mkdir -p "$R/usr/share/fonts/dejavu"
    cp ttf/DejaVuSans.ttf ttf/DejaVuSans-Bold.ttf ttf/DejaVuSansMono.ttf ttf/DejaVuSansMono-Bold.ttf ttf/DejaVuSerif.ttf \
        "$R/usr/share/fonts/dejavu/"
    stamp dejavu
fi

# ---- Weston 14.0.1: the DRM backend, the pixman renderer, the desktop
# and kiosk shells, its demo clients (weston-flower, -clickdot, -smoke...),
# the simple shm one (weston-simple-shm), and its tools (weston-terminal,
# -debug, -info).
if ! done_ weston; then
    fetch weston-14.0.1 https://gitlab.freedesktop.org/wayland/weston/-/releases/14.0.1/downloads/weston-14.0.1.tar.xz \
        a8150505b126a59df781fe8c30c8e6f87da7013e179039eb844a5bbbcc7c79b3
    # (Demo clients whose libraries are missing are left out: weston-editor.)
    python3 -I "$ROOT/tools/ports/weston/demo-clients-optional.py" || exit 1
    # (The pointer on the cursor plane with pixman too: the hardware cursor.)
    python3 -I "$ROOT/tools/ports/weston/pixman-cursor.py" || exit 1
    meson_port weston -Dbackend-drm=true -Dbackend-headless=true -Dbackend-wayland=false -Dbackend-x11=false \
        -Dbackend-rdp=false -Dbackend-vnc=false -Dbackend-pipewire=false -Dbackend-drm-screencast-vaapi=false \
        -Dbackend-default=drm -Drenderer-gl=false -Dxwayland=true -Dxwayland-path=/usr/bin/Xwayland -Dsystemd=false -Dremoting=false -Dpipewire=false \
        -Dshell-desktop=true -Dshell-ivi=false -Dshell-kiosk=true -Dcolor-management-lcms=false -Dimage-jpeg=false \
        -Dimage-webp=false -Ddemo-clients=true -Dsimple-clients=shm -Dtools=terminal,debug,info -Dtests=false -Ddoc=false \
        -Dresize-pool=true -Dwcap-decode=false -Dscreenshare=false -Dshell-fullscreen=false
fi

# ---- foot 1.18.1, a fast Wayland terminal (Codeberg's tarballs of the
# tags), on tllist 1.1.0 (a header) and fcft 3.3.3 (fonts, with FreeType and
# Fontconfig; apps.sh's fuzzel uses it too). Its TERM: xterm-256color (whose
# terminfo is on the system disk; foot's own needs the build machine's tic).
if ! done_ tllist; then
    fetch tllist https://codeberg.org/dnkl/tllist/archive/1.1.0.tar.gz \
        0e7b7094a02550dd80b7243bcffc3671550b0f1d8ba625e4dff52517827d5d23
    meson_port tllist
fi
if ! done_ fcft3; then
    # (Its archive's folder is "fcft", as older versions': fetched under its
    # version.)
    tb="$PORTS/src/fcft-3.3.3.tar.gz"
    [ -f "$tb" ] || { curl -fL --proto '=https' -o "$tb.part" https://codeberg.org/dnkl/fcft/archive/3.3.3.tar.gz && mv "$tb.part" "$tb"; }
    echo "b0c0f4a599f43723736c8565b8b84337c4195077f07f1bb8bb3252bb13a2306a  $tb" | sha256sum -c -
    rm -rf "$PORTS/src/fcft-3.3.3" "$PORTS/src/fcft-3.3.3.x" && mkdir "$PORTS/src/fcft-3.3.3.x"
    tar -xf "$tb" -C "$PORTS/src/fcft-3.3.3.x" && mv "$PORTS/src/fcft-3.3.3.x/fcft" "$PORTS/src/fcft-3.3.3" && rmdir "$PORTS/src/fcft-3.3.3.x"
    cd "$PORTS/src/fcft-3.3.3"
    meson_port fcft3 -Dwerror=false -Ddocs=disabled -Dgrapheme-shaping=disabled -Drun-shaping=disabled \
        -Dtest-text-shaping=false -Dexamples=false -Dsvg-backend=nanosvg
fi
if ! done_ foot; then
    fetch foot https://codeberg.org/dnkl/foot/archive/1.18.1.tar.gz \
        f1438298117b1346405f175e8a052ba9828a610e061971cc8dde9153939344c5
    meson_port foot -Dwerror=false -Ddocs=disabled -Dthemes=false -Dgrapheme-clustering=disabled -Dterminfo=disabled \
        -Ddefault-terminfo=xterm-256color -Dtests=false
fi

# ---- Onto the system disk: the libraries, programs and data weston.sh's
# components installed (the tree has later ports' too).
mkdir -p "$SYSROOT/lib" "$SYSROOT/bin" "$SYSROOT/share" "$SYSROOT/libexec"
OWNED="$W/owned/all"
cat "$W"/owned/*.list | sort -u >"$OWNED"
mine() { grep -qxF "$1" "$OWNED"; }
for f in "$R"/usr/lib/*.so*; do
    mine "usr/lib/$(basename "$f")" && cp -a "$f" "$SYSROOT/lib/"
done
for d in weston libweston-14 libinput udev xorg; do
    [ -d "$R/usr/lib/$d" ] && rm -rf "$SYSROOT/lib/$d" && cp -a "$R/usr/lib/$d" "$SYSROOT/lib/"
done
for f in "$R"/usr/bin/*; do
    case $(basename "$f") in
        wayland-scanner | *-config) ;;
        *) mine "usr/bin/$(basename "$f")" && cp -a "$f" "$SYSROOT/bin/" ;;
    esac
done
if [ -d "$R/usr/libexec" ]; then
    (cd "$R" && find usr/libexec \( -type f -o -type l \)) | while read -r f; do
        mine "$f" || continue
        mkdir -p "$(dirname "$SYSROOT/${f#usr/}")" && cp -a "$R/$f" "$SYSROOT/${f#usr/}"
    done
fi
# Fontconfig's configuration (/etc/fonts in PalladiumOS: the system disk
# has it as /usr/etc/fonts; see filesystem.rs).
# Its conf.d links are relative, made for /etc/fonts/conf.d: the files are
# a level deeper there (/usr/etc), so the links become absolute.
if [ -d "$R/etc/fonts" ]; then
    rm -rf "$SYSROOT/etc/fonts" && mkdir -p "$SYSROOT/etc" && cp -a "$R/etc/fonts" "$SYSROOT/etc/"
    for l in "$SYSROOT"/etc/fonts/conf.d/*.conf; do
        [ -L "$l" ] && ln -sfn "/usr/share/fontconfig/conf.avail/$(basename "$(readlink "$l")")" "$l"
    done
fi
for d in X11/xkb libinput weston wayland fonts/dejavu fontconfig foot; do
    if [ -d "$R/usr/share/$d" ]; then
        mkdir -p "$SYSROOT/share/$(dirname "$d")"
        rm -rf "$SYSROOT/share/$d" && cp -a "$R/usr/share/$d" "$SYSROOT/share/$d"
    fi
done
install -m 755 "$ROOT/tools/ports/weston/startweston" "$SYSROOT/bin/startweston"
# seatd-launch starts seatd (as root) and then the program as you: setuid
# root, so Weston runs without root (startweston uses it).
chmod 4755 "$SYSROOT/bin/seatd-launch"
strip --strip-unneeded "$SYSROOT"/lib/lib*.so.* "$SYSROOT/bin/weston" 2>/dev/null || true
echo "Weston and the Wayland libraries installed in $SYSROOT (/usr): weston, weston-terminal, weston-simple-shm..."
