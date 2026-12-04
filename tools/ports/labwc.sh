#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# labwc for PalladiumOS: tools/ports/labwc.sh -> /usr/bin/labwc, a Wayland
# compositor in the style of Openbox (window frames, a right-click menu,
# keyboard shortcuts, themes), on wlroots, drawing in software (pixman) on
# PalladiumOS's DRM/KMS device; X programs run in it too (Xwayland). And
# the libraries under it, as shared libraries in /usr/lib: wlroots, GLib,
# Pango (with HarfBuzz and FriBidi), libxml2, PCRE2, xcb-util-wm.
# Built into weston.sh's tree (target/ports/wayland/root), on the Wayland
# libraries, cairo and fontconfig it built: run tools/ports/weston.sh first.
# All versions: the SHA-512 Alpine's packages pin.
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
L="$PORTS/labwc"
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
[ -f "$W/stamps/weston" ] || { echo "the Wayland libraries aren't built: run tools/ports/weston.sh first" >&2; exit 1; }
[ -f "$ROOT/target/musl/include/c++/16.2.0/vector" ] || { echo "run tools/ports/cxx.sh first (HarfBuzz is C++)" >&2; exit 1; }
[ "${1:-}" = "--rebuild" ] && rm -rf "$L"
mkdir -p "$L/stamps"
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

# C++ for shared libraries (HarfBuzz): g++ with musl's headers and
# libstdc++'s (cxx.sh), libstdc++ itself linked in (no shared libstdc++).
CXX_DYN="$L/palladium-c++-dyn"
I="$ROOT/target/musl/include/c++/16.2.0"
cat >"$CXX_DYN" <<WRAP
#!/bin/sh
exec "\${REALGXX:-g++}" -nostdinc++ -isystem "$I" -isystem "$I/x86_64-linux-musl" -isystem "$I/backward" \\
    "\$@" -specs "$ROOT/target/musl/lib/palladium-dyn.specs" -L "$ROOT/target/musl/lib"
WRAP
chmod +x "$CXX_DYN"

# weston.sh's cross file, with C++, and GLib's answers for what it would
# otherwise run test programs to learn (they can't run on this machine).
{
    sed -e "/^\\[binaries\\]/a cpp = '$CXX_DYN'" -e "/^\\[built-in options\\]/a cpp_link_args = ['-L$R/usr/lib', '-Wl,-rpath-link,$R/usr/lib', '-static-libstdc++', '-static-libgcc']" \
        -e "/^\\[built-in options\\]/a cpp_args = ['-I$R/usr/include']" \
        -e "/^\\[properties\\]/a growing_stack = false\\nhave_c99_vsnprintf = true\\nhave_c99_snprintf = true\\nhave_unix98_printf = true\\nneeds_exe_wrapper = true" \
        "$W/cross.ini"
} >"$L/cross.ini"

done_() { [ -f "$L/stamps/$1" ]; }
stamp() { touch "$L/stamps/$1"; }
meson_port() {
    name=$1
    shift
    rm -rf build
    meson setup build --cross-file "$L/cross.ini" --prefix=/usr --libdir=lib --buildtype=release \
        -Ddefault_library=shared -Dbuild.pkg_config_path="$PKG_CONFIG_PATH" --wrap-mode=nofallback "$@" >setup.log 2>&1 ||
        { tail -30 setup.log; exit 1; }
    ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
    DESTDIR="$R" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    stamp "$name"
}
autotools_port() {
    name=$1
    shift
    ./configure --host=x86_64-linux-musl --prefix=/usr --libdir=/usr/lib --enable-shared --disable-static \
        CC="$CC_DYN" CPPFLAGS="-I$R/usr/include" LDFLAGS="-L$R/usr/lib" \
        PKG_CONFIG_LIBDIR="$R/usr/lib/pkgconfig:$R/usr/share/pkgconfig" PKG_CONFIG_SYSROOT_DIR="$R" \
        "$@" >configure.log 2>&1 || { tail -30 configure.log; exit 1; }
    make -j"$(nproc)" >make.log 2>&1 || { grep -B2 -A8 "error" make.log | tail -40; exit 1; }
    make DESTDIR="$R" install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    find "$R/usr/lib" -name '*.la' -delete
    stamp "$name"
}

# ---- PCRE2 10.49 (GLib's regular expressions).
if ! done_ pcre2; then
    fetch pcre2-10.49 https://github.com/PCRE2Project/pcre2/releases/download/pcre2-10.49/pcre2-10.49.tar.bz2 \
        53c156e1ba416a20da8e65395daa132da0d80e76910424caca3fcdae7831d384
    autotools_port pcre2 --disable-jit --disable-pcre2grep-libz --disable-pcre2grep-libbz2 --disable-pcre2test-libreadline
fi
# ---- GLib 2.90.2 (Pango and labwc are built on it).
if ! done_ glib; then
    fetch glib-2.90.2 https://download.gnome.org/sources/glib/2.90/glib-2.90.2.tar.xz \
        edf473b4f5ee70a31d2410622ee605dc4a2c8c46dbc0ec53c9abbaf3960232fd
    meson_port glib -Dtests=false -Dintrospection=disabled -Dnls=disabled -Dlibmount=disabled -Dselinux=disabled \
        -Dman-pages=disabled -Ddocumentation=false -Dsysprof=disabled -Dlibelf=disabled -Dglib_debug=disabled -Dxattr=false
fi
# ---- FriBidi 1.0.18 and HarfBuzz 15.1.0 (text: direction, shaping).
if ! done_ fribidi; then
    fetch fribidi-1.0.18 https://github.com/fribidi/fribidi/releases/download/v1.0.18/fribidi-1.0.18.tar.xz \
        1de5e8073d035388b71d0b2d452b1da1f8caeea8a7702997b401fe1b6250727f
    meson_port fribidi -Ddocs=false -Dtests=false -Dbin=false
fi
if ! done_ harfbuzz; then
    fetch harfbuzz-15.1.0 https://github.com/harfbuzz/harfbuzz/releases/download/15.1.0/harfbuzz-15.1.0.tar.xz \
        0fc7c565443a5f4be7da65ac5ee5bd737d9b158dc908708b7689a0a5796b0c8d
    meson_port harfbuzz -Dtests=disabled -Ddocs=disabled -Dglib=enabled -Dgobject=disabled -Dintrospection=disabled \
        -Dcairo=disabled -Dfreetype=enabled -Dicu=disabled -Dutilities=disabled -Dbenchmark=disabled
fi
# ---- Pango 1.58.2 (labwc's window titles and menus).
if ! done_ pango; then
    fetch pango-1.58.2 https://download.gnome.org/sources/pango/1.58/pango-1.58.2.tar.xz \
        342385b6ca3b7c73455d7c80a13b7dbe4489e00bc3bd4c5bd6ed4dce421e374a
    meson_port pango -Dintrospection=disabled -Dbuild-testsuite=false -Dbuild-examples=false -Dfontconfig=enabled \
        -Dcairo=enabled -Dfreetype=enabled -Dxft=disabled -Ddocumentation=false -Dman-pages=false -Dsysprof=disabled \
        -Dlibthai=disabled
fi
# ---- libxml2 2.13.9 (labwc's settings and menus are XML).
if ! done_ libxml2; then
    fetch libxml2-2.13.9 https://download.gnome.org/sources/libxml2/2.13/libxml2-2.13.9.tar.xz \
        a2c9ae7b770da34860050c309f903221c67830c86e4a7e760692b803df95143a
    autotools_port libxml2 --without-python --without-lzma --without-icu --without-readline --without-debug
fi
# ---- xcb-util-wm 0.4.2 (ICCCM and EWMH: X windows in labwc).
if ! done_ xcb-util-wm; then
    fetch xcb-util-wm-0.4.2 https://xcb.freedesktop.org/dist/xcb-util-wm-0.4.2.tar.xz \
        62c34e21d06264687faea7edbf63632c9f04d55e72114aa4a57bb95e4f888a0b
    autotools_port xcb-util-wm
fi
# ---- wlroots 0.20.2 (the compositor library): DRM/KMS and libinput,
# drawing with pixman (no GPU renderer), Xwayland, seats through libseat.
if ! done_ wlroots; then
    fetch wlroots-0.20.2 https://gitlab.freedesktop.org/wlroots/wlroots/-/archive/0.20.2/wlroots-0.20.2.tar.gz \
        972c7ac44b17828f4702bfae7cd8347346a3fb5b2c1076cfa2c3fcedac5ec343
    meson_port wlroots -Dbackends=drm,libinput -Drenderers=[] -Dallocators=[] -Dxwayland=enabled -Dsession=enabled \
        -Dexamples=false -Dcolor-management=disabled -Dlibliftoff=disabled -Dxcb-errors=disabled
fi
# ---- libsfdo 0.1.4 (freedesktop.org's desktop entries and icon themes:
# labwc's window and menu icons).
if ! done_ libsfdo; then
    fetch libsfdo-v0.1.4 https://gitlab.freedesktop.org/vyivel/libsfdo/-/archive/v0.1.4/libsfdo-v0.1.4.tar.gz \
        9d74a9bff1f872e38ab662d8e2b5f6ecd404d7f82f84e9c324013f856688fa2d
    meson_port libsfdo -Dexamples=false -Dtests=false
fi
# ---- labwc 0.20.3: with icons (icons.sh's Papirus), and SVG once
# images.sh has built librsvg (it runs this again then). (Its stamp names
# what it has: a build without it is done again.)
SVG=disabled
[ -f "$R/usr/lib/pkgconfig/librsvg-2.0.pc" ] && SVG=enabled
if ! done_ "labwc-icons-svg-$SVG"; then
    fetch labwc-0.20.3 https://github.com/labwc/labwc/archive/0.20.3/labwc-0.20.3.tar.gz \
        1e70a5b74f149c5b47da76063dbdf967c44b2d7b6e94d3fdf65f70fc252f65c9
    meson_port "labwc-icons-svg-$SVG" -Dxwayland=enabled -Dsvg=$SVG -Dicon=enabled -Dnls=disabled -Dman-pages=disabled \
        -Dlabnag=disabled -Dsystemd-session=disabled -Dtest=disabled
fi

# ---- Onto the system disk.
mkdir -p "$SYSROOT/lib" "$SYSROOT/bin" "$SYSROOT/share"
for lib in libpcre2-8 libglib-2.0 libgobject-2.0 libgio-2.0 libgmodule-2.0 libgthread-2.0 libfribidi libharfbuzz \
    libpango-1.0 libpangocairo-1.0 libpangoft2-1.0 libxml2 libxcb-icccm libxcb-ewmh libwlroots-0.20 libsfdo-basedir libsfdo-desktop libsfdo-desktop-file libsfdo-icon; do
    cp -a "$R"/usr/lib/$lib.so* "$SYSROOT/lib/"
done
install -m 755 -s "$R/usr/bin/labwc" "$SYSROOT/bin/labwc"
for d in labwc doc/labwc; do
    [ -d "$R/usr/share/$d" ] && mkdir -p "$SYSROOT/share/$(dirname "$d")" && rm -rf "$SYSROOT/share/$d" && cp -a "$R/usr/share/$d" "$SYSROOT/share/$d"
done
# PalladiumOS's launcher, settings (/usr/etc/xdg/labwc, which startlabwc
# adds to XDG_CONFIG_DIRS) and session entry (greetd lists it).
install -m 755 "$ROOT/tools/ports/labwc/startlabwc" "$SYSROOT/bin/startlabwc"
mkdir -p "$SYSROOT/etc/xdg/labwc" "$SYSROOT/share/wayland-sessions"
for f in rc.xml menu.xml autostart; do install -m 644 "$ROOT/tools/ports/labwc/$f" "$SYSROOT/etc/xdg/labwc/$f"; done
install -m 644 "$ROOT/tools/ports/labwc/labwc.desktop" "$SYSROOT/share/wayland-sessions/labwc.desktop"
strip --strip-unneeded "$SYSROOT"/lib/libwlroots-0.20.so* "$SYSROOT"/lib/libglib-2.0.so.* 2>/dev/null || true
echo "labwc installed in $SYSROOT (/usr)"
