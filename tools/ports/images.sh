#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Image libraries for PalladiumOS: tools/ports/images.sh -> shared libraries
# in /usr/lib and gdk-pixbuf's loaders, so GTK programs, sfwbar, swaybg and
# labwc read more than PNG and GIF:
# * librsvg (SVG: a Rust library with a C interface), its gdk-pixbuf loader
#   (GTK draws SVG icons, the symbolic ones its own buttons use too), and
#   rsvg-convert (SVG to PNG, PDF...);
# * libjpeg-turbo (JPEG: gdk-pixbuf rebuilt to read it);
# * libwebp and webp-pixbuf-loader (WebP);
# then labwc built again with SVG (its themes' and window icons).
# Built into weston.sh's tree, after sfwbar.sh (gdk-pixbuf, Pango, cairo).
# Versions: the SHA-512 Alpine's packages pin, but webp-pixbuf-loader's
# (not in Alpine): its GitHub archive's SHA-256 pinned here.
# librsvg is built as cargo-c would (its build's choice), without cargo-c:
# the C library a cdylib, its headers and pkg-config file written here.
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
L="$PORTS/labwc"
I="$PORTS/images"
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
CARGO="$HOME/.cargo/bin/cargo"
RUSTUP="$HOME/.cargo/bin/rustup"
[ -f "$PORTS/sfwbar/stamps/gdk-pixbuf" ] || { echo "gdk-pixbuf isn't built: run tools/ports/sfwbar.sh first" >&2; exit 1; }
[ -x "$RUSTUP" ] || { echo "librsvg needs rustup (https://rustup.rs)" >&2; exit 1; }
command -v cmake >/dev/null || { echo "libjpeg-turbo and libwebp need cmake" >&2; exit 1; }
[ "${1:-}" = "--rebuild" ] && rm -rf "$I"
mkdir -p "$I/stamps"
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

done_() { [ -f "$I/stamps/$1" ]; }
stamp() { touch "$I/stamps/$1"; }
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
# CMake for PalladiumOS: its musl C compiler, the tree's libraries.
cat >"$I/toolchain.cmake" <<EOF
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER $CC_DYN)
set(CMAKE_FIND_ROOT_PATH $R)
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
set(CMAKE_C_FLAGS_INIT "-I$R/usr/include")
set(CMAKE_SHARED_LINKER_FLAGS_INIT "-L$R/usr/lib -Wl,-rpath-link,$R/usr/lib")
set(CMAKE_EXE_LINKER_FLAGS_INIT "-L$R/usr/lib -Wl,-rpath-link,$R/usr/lib")
EOF
cmake_port() {
    name=$1
    shift
    rm -rf build && mkdir build
    (cd build && cmake .. -G Ninja -DCMAKE_TOOLCHAIN_FILE="$I/toolchain.cmake" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_INSTALL_PREFIX=/usr -DCMAKE_INSTALL_LIBDIR=lib "$@" >../cmake.log 2>&1) || { tail -30 cmake.log; exit 1; }
    ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
    DESTDIR="$R" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    stamp "$name"
}

# ---- libjpeg-turbo 3.1.3 (JPEG; SIMD with nasm when there is one).
if ! done_ libjpeg-turbo; then
    fetch libjpeg-turbo-3.1.3 https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/3.1.3/libjpeg-turbo-3.1.3.tar.gz \
        075920b826834ac4ddf97661cc73491047855859affd671d52079c6867c1c6c0
    simd=OFF
    command -v nasm >/dev/null && simd=ON
    cmake_port libjpeg-turbo -DENABLE_STATIC=OFF -DWITH_TURBOJPEG=OFF -DWITH_SIMD=$simd -DWITH_TOOLS=OFF
fi
# ---- gdk-pixbuf 2.44.8 again (sfwbar.sh's), now with JPEG, and loading
# the loaders below (their list: loaders.cache, written at the end).
if ! done_ gdk-pixbuf-jpeg; then
    fetch gdk-pixbuf-2.44.8 https://download.gnome.org/sources/gdk-pixbuf/2.44/gdk-pixbuf-2.44.8.tar.xz \
        919f529512961a12e81cd4b4b466a48c3933469e7f9a310c6513cd4fb252ba3c
    meson_port gdk-pixbuf-jpeg -Dpng=enabled -Djpeg=enabled -Dtiff=disabled -Dgif=enabled -Dglycin=disabled -Dothers=enabled \
        -Dbuiltin_loaders=all -Dgio_sniffing=false -Dthumbnailer=disabled -Dman=false -Ddocumentation=false \
        -Dintrospection=disabled -Dtests=false -Dinstalled_tests=false
fi
# ---- libwebp 1.6.0 (WebP: the libraries, not its tools).
if ! done_ libwebp; then
    fetch libwebp-1.6.0 https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-1.6.0.tar.gz \
        e4ab7009bf0629fd11982d4c2aa83964cf244cffba7347ecd39019a9e38c4564
    cmake_port libwebp -DBUILD_SHARED_LIBS=ON -DWEBP_BUILD_ANIM_UTILS=OFF -DWEBP_BUILD_CWEBP=OFF -DWEBP_BUILD_DWEBP=OFF \
        -DWEBP_BUILD_GIF2WEBP=OFF -DWEBP_BUILD_IMG2WEBP=OFF -DWEBP_BUILD_VWEBP=OFF -DWEBP_BUILD_WEBPINFO=OFF \
        -DWEBP_BUILD_WEBPMUX=OFF -DWEBP_BUILD_EXTRAS=OFF
fi
# ---- webp-pixbuf-loader 0.2.7 (gdk-pixbuf's WebP loader).
if ! done_ webp-pixbuf-loader; then
    fetch webp-pixbuf-loader-0.2.7 https://github.com/aruiz/webp-pixbuf-loader/archive/refs/tags/0.2.7.tar.gz \
        61ce5e8e036043f9d0e78c1596a621788e879c52aedf72ab5e78a8c44849411a
    # (Its folder named: from pkg-config, it would get the tree's path.)
    meson_port webp-pixbuf-loader -Dupdate_cache=false -Dgdk_pixbuf_moduledir=/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders
fi

# ---- librsvg 2.63.4 (SVG), in Rust: stable Rust for musl, linked
# dynamically against PalladiumOS's musl and the tree's libraries (cairo,
# Pango, GLib, gdk-pixbuf...), as greetd.sh builds Rust.
"$RUSTUP" toolchain install stable --profile minimal >/dev/null 2>&1
"$RUSTUP" target add x86_64-unknown-linux-musl --toolchain stable >/dev/null 2>&1 ||
    { echo "couldn't add the musl target to rustup's stable toolchain" >&2; exit 1; }
RSVG_VERSION=2.63.4
if ! done_ librsvg; then
    fetch librsvg-$RSVG_VERSION https://download.gnome.org/sources/librsvg/2.63/librsvg-$RSVG_VERSION.tar.xz \
        31f07d9350dad3f8964fd613c31309ac160fdef13dfac59df6fd082de78d6e8f
    export CARGO_HOME="$PORTS/cargo-home"
    export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="$CC_DYN"
    # (Rust's std on dynamic musl links GCC's unwinder, not on PalladiumOS:
    # LLVM's libunwind, which Rust's musl target ships, linked in instead.)
    UNW="$(dirname "$("$RUSTUP" which --toolchain stable rustc)")/../lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained/libunwind.a"
    mkdir -p unwind && cp "$UNW" unwind/libgcc_s.a
    # The C libraries through pkg-config, from the tree (paths in it).
    export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR="$R"
    export PKG_CONFIG_PATH="$R/usr/lib/pkgconfig:$R/usr/share/pkgconfig"
    export RUSTFLAGS="-C target-feature=-crt-static -C link-self-contained=no -L $PWD/unwind -L $R/usr/lib -C link-arg=-Wl,-rpath-link,$R/usr/lib"
    # The C library: librsvg-2.so.2, its rsvg_* functions.
    "$CARGO" +stable rustc --release --locked --target x86_64-unknown-linux-musl -p librsvg-c --features pixbuf \
        --crate-type cdylib -- -C link-arg=-Wl,-soname,librsvg-2.so.2 >build.log 2>&1 ||
        { grep -B2 -A12 "error" build.log | head -60; exit 1; }
    OUT=target/x86_64-unknown-linux-musl/release
    mkdir -p "$R/usr/lib" "$R/usr/include/librsvg-2.0/librsvg" "$R/usr/lib/pkgconfig" "$R/usr/bin"
    install -m 755 "$OUT/liblibrsvg_c.so" "$R/usr/lib/librsvg-2.so.$RSVG_VERSION"
    ln -sf "librsvg-2.so.$RSVG_VERSION" "$R/usr/lib/librsvg-2.so.2"
    ln -sf "librsvg-2.so.2" "$R/usr/lib/librsvg-2.so"
    # Its headers (the two generated ones as meson makes them) and .pc.
    cp include/librsvg/rsvg.h include/librsvg/rsvg-cairo.h include/librsvg/rsvg-pixbuf.h "$R/usr/include/librsvg-2.0/librsvg/"
    sed 's/@LIBRSVG_HAVE_PIXBUF@/1/' include/librsvg/rsvg-features.h.in >"$R/usr/include/librsvg-2.0/librsvg/rsvg-features.h"
    IFS=. read -r maj min mic <<V
$RSVG_VERSION
V
    sed -e "s/@LIBRSVG_MAJOR_VERSION@/$maj/" -e "s/@LIBRSVG_MINOR_VERSION@/$min/" -e "s/@LIBRSVG_MICRO_VERSION@/$mic/" \
        -e "s/@PACKAGE_VERSION@/$RSVG_VERSION/" include/librsvg/rsvg-version.h.in >"$R/usr/include/librsvg-2.0/librsvg/rsvg-version.h"
    cat >"$R/usr/lib/pkgconfig/librsvg-2.0.pc" <<PC
prefix=/usr
libdir=\${prefix}/lib
includedir=\${prefix}/include

Name: librsvg
Description: library that renders svg files
Version: $RSVG_VERSION
Requires: glib-2.0 gio-2.0 gdk-pixbuf-2.0 cairo
Libs: -L\${libdir} -lrsvg-2 -lm
Cflags: -I\${includedir}/librsvg-2.0
PC
    # gdk-pixbuf's SVG loader (a cdylib on librsvg-2.so) and rsvg-convert.
    "$CARGO" +stable build --release --locked --target x86_64-unknown-linux-musl -p pixbufloader-svg -p rsvg_convert \
        >build2.log 2>&1 || { grep -B2 -A12 "error" build2.log | head -60; exit 1; }
    mkdir -p "$R/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders"
    install -m 755 "$OUT/libpixbufloader_svg.so" "$R/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders/libpixbufloader-svg.so"
    install -m 755 "$OUT/rsvg-convert" "$R/usr/bin/rsvg-convert"
    stamp librsvg
fi

# ---- The loaders' list (what gdk-pixbuf-query-loaders writes, which would
# have to run on PalladiumOS): each loader, its format, MIME types,
# extensions and file signatures. Flags: 1 writable, 2 scalable, 4 thread-safe.
LD=/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders
cat >"$R/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache" <<EOF
# GdkPixbuf Image Loader Modules file (PalladiumOS: tools/ports/images.sh)

"$LD/libpixbufloader-svg.so"
"svg" 6 "gdk-pixbuf" "Scalable Vector Graphics" "LGPL"
"image/svg+xml" "image/svg" "image/svg-xml" "image/vnd.adobe.svg+xml" "text/xml-svg" "image/svg+xml-compressed" ""
"svg" "svgz" "svg.gz" ""
" <svg" "*    " 100
" <!DOCTYPE svg" "*             " 100

"$LD/libpixbufloader-webp.so"
"webp" 5 "gdk-pixbuf" "The WebP image format" "LGPL"
"image/webp" "audio/x-riff" ""
"webp" ""
"RIFFsizeWEBP" "    xxxx    " 100

EOF

# ---- Onto the system disk.
mkdir -p "$SYSROOT/lib" "$SYSROOT/bin"
for lib in libjpeg libwebp libwebpdemux libwebpmux libsharpyuv librsvg-2 libgdk_pixbuf-2.0; do
    cp -a "$R"/usr/lib/$lib.so* "$SYSROOT/lib/"
done
rm -rf "$SYSROOT/lib/gdk-pixbuf-2.0" && cp -a "$R/usr/lib/gdk-pixbuf-2.0" "$SYSROOT/lib/gdk-pixbuf-2.0"
install -m 755 -s "$R/usr/bin/rsvg-convert" "$SYSROOT/bin/rsvg-convert"
# (gdk-pixbuf's tool for the loaders' list: `gdk-pixbuf-query-loaders
# --update-cache` after adding a loader; it prints the list it finds.)
install -m 755 -s "$R/usr/bin/gdk-pixbuf-query-loaders" "$SYSROOT/bin/gdk-pixbuf-query-loaders"
strip --strip-unneeded "$SYSROOT"/lib/librsvg-2.so.* "$SYSROOT"/lib/gdk-pixbuf-2.0/2.10.0/loaders/*.so 2>/dev/null || true
echo "image libraries installed in $SYSROOT"

# ---- labwc again, with SVG (labwc.sh sees librsvg and builds it so).
"$ROOT/tools/ports/labwc.sh"
