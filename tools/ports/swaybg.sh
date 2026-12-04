#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# swaybg for PalladiumOS: tools/ports/swaybg.sh -> /usr/bin/swaybg, the
# wallpaper for Wayland compositors (labwc starts it): a picture (PNG, its
# other formats through gdk-pixbuf) or a color, on every output. And
# PalladiumOS's wallpaper, /usr/share/backgrounds/palladiumos.png, drawn
# from logo/palladium-wallpaper.svg (rsvg-convert, on this machine).
# Built into weston.sh's tree, after sfwbar.sh (gdk-pixbuf, the cross file).
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
L="$PORTS/labwc"
[ -f "$PORTS/sfwbar/stamps/gdk-pixbuf" ] || { echo "gdk-pixbuf isn't built: run tools/ports/sfwbar.sh first" >&2; exit 1; }
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

# swaybg 1.2.2 (GitHub's archive of the tag): its SHA-512 is the one
# Alpine's swaybg pins.
fetch swaybg-1.2.2 https://github.com/swaywm/swaybg/archive/v1.2.2/swaybg-1.2.2.tar.gz \
    94e5c06a765d969e554b0f321f9cdf9c283a3fdaf70ad4e3d28163b21bd4d240
rm -rf build
meson setup build --cross-file "$L/cross.ini" --prefix=/usr --libdir=lib --buildtype=release \
    -Dbuild.pkg_config_path="$PKG_CONFIG_PATH" --wrap-mode=nofallback -Dgdk-pixbuf=enabled -Dman-pages=disabled \
    >setup.log 2>&1 || { tail -30 setup.log; exit 1; }
ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -40; exit 1; }
mkdir -p "$SYSROOT/bin" "$SYSROOT/share/backgrounds"
install -m 755 -s build/swaybg "$SYSROOT/bin/swaybg"
if command -v rsvg-convert >/dev/null; then
    rsvg-convert -w 1920 -h 1080 "$ROOT/logo/palladium-wallpaper.svg" -o "$SYSROOT/share/backgrounds/palladiumos.png"
else
    echo "(no rsvg-convert here: no wallpaper picture; labwc's autostart falls back to a color)" >&2
fi
echo "swaybg installed in $SYSROOT/bin"
