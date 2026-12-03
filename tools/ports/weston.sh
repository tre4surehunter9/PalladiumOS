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
#   expat, FreeType, Fontconfig, cairo and the DejaVu fonts; Weston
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
stamp() { touch "$W/stamps/$1"; }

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

# ---- wayland-scanner, for this machine (wayland 1.23.1, signed by Simon Ser).
fetch wayland-1.23.1 https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.23.1/downloads/wayland-1.23.1.tar.xz \
    864fb2a8399e2d0ec39d56e9d9b753c093775beadc6022ce81f441929a81e5ed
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
    fetch wayland-1.23.1 https://gitlab.freedesktop.org/wayland/wayland/-/releases/1.23.1/downloads/wayland-1.23.1.tar.xz \
        864fb2a8399e2d0ec39d56e9d9b753c093775beadc6022ce81f441929a81e5ed
    meson_port wayland -Dscanner=false -Dtests=false -Ddocumentation=false -Ddtd_validation=false
fi

# ---- wayland-protocols 1.38 (XML only: xdg-shell and the others).
if ! done_ wayland-protocols; then
    fetch wayland-protocols-1.38 https://gitlab.freedesktop.org/wayland/wayland-protocols/-/releases/1.38/downloads/wayland-protocols-1.38.tar.xz \
        ff17292c05159d2b20ce6cacfe42d7e31a28198fa1429a769b03af7c38581dbe
    meson_port wayland-protocols -Dtests=false
fi

# ---- pixman 0.44.2 (Weston's renderer draws with it).
if ! done_ pixman; then
    fetch pixman-0.44.2 https://cairographics.org/releases/pixman-0.44.2.tar.gz \
        6349061ce1a338ab6952b92194d1b0377472244208d47ff25bef86fc71973466
    meson_port pixman -Dtests=disabled -Ddemos=disabled -Dgtk=disabled -Dlibpng=disabled -Dopenmp=disabled
fi

# ---- xkeyboard-config 2.43 (the keymaps, /usr/share/X11/xkb) and
# libxkbcommon 1.7.0 (reads them: keys to characters for Wayland programs).
if ! done_ xkeyboard-config; then
    fetch xkeyboard-config-2.43 https://www.x.org/releases/individual/data/xkeyboard-config/xkeyboard-config-2.43.tar.xz \
        c810f362c82a834ee89da81e34cd1452c99789339f46f6037f4b9e227dd06c01
    meson_port xkeyboard-config -Dxorg-rules-symlinks=true
fi
if ! done_ libxkbcommon; then
    fetch libxkbcommon-1.7.0 https://xkbcommon.org/download/libxkbcommon-1.7.0.tar.xz \
        65782f0a10a4b455af9c6baab7040e2f537520caa2ec2092805cdfd36863b247
    meson_port libxkbcommon -Denable-x11=false -Denable-wayland=false -Denable-docs=false -Denable-tools=false \
        -Denable-xkbregistry=false -Denable-bash-completion=false -Dxkb-config-root=/usr/share/X11/xkb \
        -Dx-locale-root=/usr/share/X11/locale
fi

# ---- libdrm 2.4.124 (no GPU drivers: just the KMS calls).
if ! done_ libdrm; then
    fetch libdrm-2.4.124 https://dri.freedesktop.org/libdrm/libdrm-2.4.124.tar.xz \
        ac36293f61ca4aafaf4b16a2a7afff312aa4f5c37c9fbd797de9e3c0863ca379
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
# libpng 1.6.59, expat 2.6.4, FreeType 2.13.3, Fontconfig 2.15.0, cairo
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
    fetch fontconfig-2.15.0 https://www.freedesktop.org/software/fontconfig/release/fontconfig-2.15.0.tar.xz \
        63a0658d0e06e0fa886106452b58ef04f21f58202ea02a94c39de0d3335d7c0e
    meson_port fontconfig -Ddoc=disabled -Dtests=disabled -Dtools=disabled -Dcache-build=disabled -Dnls=disabled \
        --sysconfdir=/etc --localstatedir=/var
fi
if ! done_ cairo; then
    fetch cairo-1.18.2 https://cairographics.org/releases/cairo-1.18.2.tar.xz \
        a62b9bb42425e844cc3d6ddde043ff39dbabedd1542eba57a2eb79f85889d45a
    meson_port cairo -Dfontconfig=enabled -Dfreetype=enabled -Dpng=enabled -Dzlib=enabled -Dxlib=disabled \
        -Dxcb=disabled -Dglib=disabled -Dspectre=disabled -Dsymbol-lookup=disabled -Dtests=disabled -Dgtk_doc=false \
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
    meson_port weston -Dbackend-drm=true -Dbackend-headless=true -Dbackend-wayland=false -Dbackend-x11=false \
        -Dbackend-rdp=false -Dbackend-vnc=false -Dbackend-pipewire=false -Dbackend-drm-screencast-vaapi=false \
        -Dbackend-default=drm -Drenderer-gl=false -Dxwayland=false -Dsystemd=false -Dremoting=false -Dpipewire=false \
        -Dshell-desktop=true -Dshell-ivi=false -Dshell-kiosk=true -Dcolor-management-lcms=false -Dimage-jpeg=false \
        -Dimage-webp=false -Ddemo-clients=true -Dsimple-clients=shm -Dtools=terminal,debug,info -Dtests=false -Ddoc=false \
        -Dresize-pool=true -Dwcap-decode=false -Dscreenshare=false -Dshell-fullscreen=false
fi

# ---- Onto the system disk: the libraries, programs and data.
mkdir -p "$SYSROOT/lib" "$SYSROOT/bin" "$SYSROOT/share" "$SYSROOT/libexec"
cp -a "$R"/usr/lib/*.so* "$SYSROOT/lib/"
for d in weston libweston-14 libinput udev; do
    [ -d "$R/usr/lib/$d" ] && rm -rf "$SYSROOT/lib/$d" && cp -a "$R/usr/lib/$d" "$SYSROOT/lib/"
done
for f in "$R"/usr/bin/*; do
    case $(basename "$f") in
        wayland-scanner | *-config) ;;
        *) cp -a "$f" "$SYSROOT/bin/" ;;
    esac
done
[ -d "$R/usr/libexec" ] && cp -a "$R"/usr/libexec/. "$SYSROOT/libexec/"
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
for d in X11/xkb libinput weston wayland fonts/dejavu fontconfig; do
    if [ -d "$R/usr/share/$d" ]; then
        mkdir -p "$SYSROOT/share/$(dirname "$d")"
        rm -rf "$SYSROOT/share/$d" && cp -a "$R/usr/share/$d" "$SYSROOT/share/$d"
    fi
done
install -m 755 "$ROOT/tools/ports/weston/startweston" "$SYSROOT/bin/startweston"
strip --strip-unneeded "$SYSROOT"/lib/lib*.so.* "$SYSROOT/bin/weston" 2>/dev/null || true
echo "Weston and the Wayland libraries installed in $SYSROOT (/usr): weston, weston-terminal, weston-simple-shm..."
