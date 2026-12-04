#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# sfwbar for PalladiumOS: tools/ports/sfwbar.sh -> /usr/bin/sfwbar, a taskbar
# and panel for Wayland compositors (labwc): the windows' buttons, a start
# menu of the programs, a clock, CPU and memory, the keyboard layout. On
# GTK 3 (Wayland only) with gtk-layer-shell, and the libraries under it, as
# shared libraries in /usr/lib: gdk-pixbuf (its loaders built in), ATK,
# libepoxy, json-c; and the hicolor icon theme. Built into weston.sh's tree,
# after labwc.sh (GLib, Pango, its cross file).
# Versions: the SHA-512 Alpine's packages pin, but sfwbar's (Alpine has an
# older one): 1.0_beta17, its GitHub archive's SHA-256 pinned here.
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
L="$PORTS/labwc"
S="$PORTS/sfwbar"
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
[ -f "$L/stamps/labwc" ] || { echo "labwc's libraries aren't built: run tools/ports/labwc.sh first" >&2; exit 1; }
[ "${1:-}" = "--rebuild" ] && rm -rf "$S"
mkdir -p "$S/stamps"
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

done_() { [ -f "$S/stamps/$1" ]; }
stamp() { touch "$S/stamps/$1"; }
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

# ---- cairo 1.18.2 again (weston.sh's), now with GLib there: GTK needs
# its cairo-gobject. The same options otherwise.
if ! done_ cairo-gobject; then
    fetch cairo-1.18.2 https://cairographics.org/releases/cairo-1.18.2.tar.xz \
        a62b9bb42425e844cc3d6ddde043ff39dbabedd1542eba57a2eb79f85889d45a
    meson_port cairo-gobject -Dfontconfig=enabled -Dfreetype=enabled -Dpng=enabled -Dzlib=enabled -Dxlib=disabled \
        -Dxcb=enabled -Dglib=enabled -Dspectre=disabled -Dsymbol-lookup=disabled -Dtests=disabled -Dgtk_doc=false \
        -Dgtk2-utils=disabled -Ddwrite=disabled -Dquartz=disabled -Dtee=disabled -Dxlib-xcb=disabled
fi

# ---- gdk-pixbuf 2.44.8 (images): PNG, its other built-in formats, the
# loaders built in (a loaders.cache would need a program run on
# PalladiumOS to make), no glycin (its sandboxed loaders).
if ! done_ gdk-pixbuf; then
    fetch gdk-pixbuf-2.44.8 https://download.gnome.org/sources/gdk-pixbuf/2.44/gdk-pixbuf-2.44.8.tar.xz \
        919f529512961a12e81cd4b4b466a48c3933469e7f9a310c6513cd4fb252ba3c
    meson_port gdk-pixbuf -Dpng=enabled -Djpeg=disabled -Dtiff=disabled -Dgif=enabled -Dglycin=disabled -Dothers=enabled \
        -Dbuiltin_loaders=all -Dgio_sniffing=false -Dthumbnailer=disabled -Dman=false -Ddocumentation=false \
        -Dintrospection=disabled -Dtests=false -Dinstalled_tests=false
fi
# ---- libepoxy 1.5.10 (GL function pointers) and ATK (at-spi2-core
# 2.62.2, ATK alone: no D-Bus). GTK's Wayland side includes epoxy's EGL
# header: libepoxy with EGL, on Khronos' EGL headers (from Mesa's source,
# mesa.sh's tarball) and an egl.pc with no library: there's no libEGL here,
# and epoxy looks for one only when a program asks for OpenGL (GTK draws
# in software).
if ! done_ libepoxy; then
    MESA_TB="$PORTS/src/mesa-26.2.7.tar.xz"
    [ -f "$MESA_TB" ] || { echo "Mesa's source isn't here: run tools/ports/mesa.sh first (its EGL headers)" >&2; exit 1; }
    mkdir -p "$S/khr" && tar -xf "$MESA_TB" -C "$S/khr" mesa-26.2.7/include/EGL mesa-26.2.7/include/KHR
    mkdir -p "$R/usr/include" "$R/usr/lib/pkgconfig"
    cp -a "$S/khr/mesa-26.2.7/include/EGL" "$S/khr/mesa-26.2.7/include/KHR" "$R/usr/include/"
    printf 'prefix=/usr\nincludedir=${prefix}/include\n\nName: egl\nDescription: EGL headers (no library)\nVersion: 1.5\nCflags: -I${includedir}\nLibs:\n' >"$R/usr/lib/pkgconfig/egl.pc"
    fetch libepoxy-1.5.10 https://github.com/anholt/libepoxy/archive/refs/tags/1.5.10.tar.gz \
        a7ced37f4102b745ac86d6a70a9da399cc139ff168ba6b8002b4d8d43c900c15
    meson_port libepoxy -Dglx=no -Degl=yes -Dx11=false -Dtests=false -Ddocs=false
fi
if ! done_ atk; then
    fetch at-spi2-core-2.62.2 https://download.gnome.org/sources/at-spi2-core/2.62/at-spi2-core-2.62.2.tar.xz \
        7ce81820ddf873b8d930177e0790f730f60d22d8e0acee9ba8f75d8202598de3
    meson_port atk -Datk_only=true -Dintrospection=disabled -Ddocs=false -Dx11=disabled -Duse_systemd=false
fi
# ---- GTK 3.24.52: the Wayland backend.
if ! done_ gtk3; then
    fetch gtk-3.24.52 https://download.gnome.org/sources/gtk/3.24/gtk-3.24.52.tar.xz \
        80931fa472a77b9a164f6740e3c0b444fac6770054632d35a7ff9d679e5e7b9f
    meson_port gtk3 -Dx11_backend=false -Dwayland_backend=true -Dbroadway_backend=false -Dxinerama=no \
        -Dcloudproviders=false -Dprofiler=false -Dtracker3=false -Dprint_backends=file -Dcolord=no -Dgtk_doc=false \
        -Dman=false -Dintrospection=false -Ddemos=false -Dexamples=false -Dtests=false -Dinstalled_tests=false \
        -Dbuiltin_immodules=yes
fi
# ---- gtk-layer-shell 0.10.1 (GTK windows as panels: layer-shell).
if ! done_ gtk-layer-shell; then
    fetch gtk-layer-shell-0.10.1 https://github.com/wmww/gtk-layer-shell/archive/v0.10.1.tar.gz \
        88c3a3e0a5300532f3d368d5df64838a87f1fb85273f22d41df0a6b8d0ec59c6
    meson_port gtk-layer-shell -Dexamples=false -Ddocs=false -Dtests=false -Dintrospection=false -Dvapi=false
fi
# ---- json-c 0.19 (CMake).
if ! done_ json-c; then
    fetch json-c-0.19 https://s3.amazonaws.com/json-c_releases/releases/json-c-0.19.tar.gz \
        37ad0249902e301bd9052bf712e511fcc6acff4ecaad4b5900aad9ce564e26de
    cat >toolchain.cmake <<TC
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER "$CC_DYN")
set(CMAKE_FIND_ROOT_PATH "$R")
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
TC
    rm -rf build && mkdir build && cd build
    cmake .. -DCMAKE_TOOLCHAIN_FILE=../toolchain.cmake -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_INSTALL_LIBDIR=lib \
        -DCMAKE_BUILD_TYPE=Release -DBUILD_STATIC_LIBS=OFF -DBUILD_TESTING=OFF -DDISABLE_WERROR=ON \
        -DBUILD_APPS=OFF >cmake.log 2>&1 || { tail -20 cmake.log; exit 1; }
    make -j"$(nproc)" >make.log 2>&1 && make DESTDIR="$R" install >install.log 2>&1 ||
        { grep -B2 -A6 error make.log | tail -20; exit 1; }
    stamp json-c
fi
# ---- hicolor-icon-theme 0.18 (the icon theme every other falls back to).
if ! done_ hicolor; then
    fetch hicolor-icon-theme-0.18 https://icon-theme.freedesktop.org/releases/hicolor-icon-theme-0.18.tar.xz \
        db0e50a80aa3bf64bb45cbca5cf9f75efd9348cf2ac690b907435238c3cf81d7
    meson_port hicolor
fi
# ---- sfwbar 1.0_beta17: the optional modules whose libraries aren't here
# (sound servers, MPD, Bluetooth, NetworkManager...) left out. Its
# application menu (appmenu: the start button's) is built from the
# programs' entries in /usr/share/applications.
if ! done_ sfwbar; then
    fetch sfwbar-1.0_beta17 https://github.com/LBCrion/sfwbar/archive/refs/tags/v1.0_beta17.tar.gz \
        a4915bc7dd0873c45d0d6b01b070e39a91fd16cfadf730d6a9e48db68a8cd09e
    meson_port sfwbar -Dalsa=disabled -Dbluez=disabled -Ddbus=disabled -Diwd=disabled -Dnm=disabled -Dpulse=disabled \
        -Dpipewire=disabled -Dmpd=disabled -Dxkb=disabled -Dappmenu=enabled -Dncenter=disabled -Dbsdctl=disabled \
        -Dbuild-docs=disabled
fi

# ---- Onto the system disk.
mkdir -p "$SYSROOT/lib" "$SYSROOT/bin" "$SYSROOT/share" "$SYSROOT/share/glib-2.0/schemas"
for lib in libcairo libcairo-gobject libgdk_pixbuf-2.0 libepoxy libatk-1.0 libgtk-3 libgdk-3 libgailutil-3 libgtk-layer-shell libjson-c; do
    cp -a "$R"/usr/lib/$lib.so* "$SYSROOT/lib/"
done
[ -d "$R/usr/lib/sfwbar" ] && rm -rf "$SYSROOT/lib/sfwbar" && cp -a "$R/usr/lib/sfwbar" "$SYSROOT/lib/"
install -m 755 -s "$R/usr/bin/sfwbar" "$SYSROOT/bin/sfwbar"
for d in sfwbar icons/hicolor themes gtk-3.0; do
    if [ -d "$R/usr/share/$d" ]; then
        mkdir -p "$SYSROOT/share/$(dirname "$d")"
        rm -rf "$SYSROOT/share/$d" && cp -a "$R/usr/share/$d" "$SYSROOT/share/$d"
    fi
done
# The programs' entries for the application menu: PalladiumOS's
# (tools/ports/sfwbar/applications/) and foot's own.
mkdir -p "$SYSROOT/share/applications"
install -m 644 "$ROOT"/tools/ports/sfwbar/applications/*.desktop "$SYSROOT/share/applications/"
cp "$R"/usr/share/applications/org.codeberg.dnkl.foot.desktop "$SYSROOT/share/applications/" 2>/dev/null
# GTK's settings' schemas, compiled here (the format is the same everywhere).
cp "$R"/usr/share/glib-2.0/schemas/*.xml "$SYSROOT/share/glib-2.0/schemas/" 2>/dev/null
glib-compile-schemas "$SYSROOT/share/glib-2.0/schemas"
strip --strip-unneeded "$SYSROOT"/lib/libgtk-3.so.* "$SYSROOT"/lib/libgdk-3.so.* 2>/dev/null || true
echo "sfwbar installed in $SYSROOT (/usr)"
