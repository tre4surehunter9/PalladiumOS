#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Icons for PalladiumOS: tools/ports/icons.sh -> /usr/share/icons/Papirus,
# the Papirus icon theme (GPL-3.0), which sfwbar's menu and taskbar, GTK
# programs and labwc's window titles use. Papirus is drawn as SVG; here
# its icons are turned into PNG (rsvg-convert, on this machine), which GTK
# and labwc load without an SVG library (librsvg) on PalladiumOS. Only the
# sizes and kinds a desktop shows: 16, 24 and 48 pixels; programs, actions (toolbars, menus), menu
# categories, places, devices, file types and status icons (about 16,000
# PNGs, 50 MB, and as many links for their other names). GTK is told to use
# it by /usr/etc/xdg/gtk-3.0/settings.ini (startlabwc's XDG_CONFIG_DIRS).
. "$(dirname "$0")/common.sh"

command -v rsvg-convert >/dev/null || { echo "rsvg-convert is needed (librsvg; e.g. librsvg2-bin or gnome-base/librsvg)" >&2; exit 1; }
I="$PORTS/icons"
mkdir -p "$I"

# Papirus 20250201 (GitHub's archive of the tag): its SHA-512 is the one
# Alpine's papirus-icon-theme pins.
fetch papirus-icon-theme-20250201 https://github.com/PapirusDevelopmentTeam/papirus-icon-theme/archive/20250201.tar.gz \
    01a7a07293db9e22437b96fae9d7fd8dad74c33c5460af8c86227973cb3a9846
SRC="$PWD/Papirus"
OUT="$I/Papirus"
SIZES="16 24 48"
KINDS="apps actions categories places devices mimetypes status"
rm -rf "$OUT"
for n in $SIZES; do
    for k in $KINDS; do
        d="${n}x${n}/$k"
        [ -d "$SRC/$d" ] || continue
        mkdir -p "$OUT/$d"
        # The icons themselves, as PNG, on every core.
        find "$SRC/$d" -maxdepth 1 -type f -name '*.svg' -printf '%f\n' |
            xargs -P "$(nproc)" -I{} sh -c 'rsvg-convert -w "$1" -h "$1" "$2/$3" -o "$4/$(basename "$3" .svg).png"' \
                sh "$n" "$SRC/$d" {} "$OUT/$d"
        # Their other names (links), pointing at the PNGs.
        find "$SRC/$d" -maxdepth 1 -type l -printf '%f\t%l\n' | while IFS="$(printf '\t')" read -r name target; do
            case $name in
                *.svg) ln -sf "${target%.svg}.png" "$OUT/$d/${name%.svg}.png" ;;
                *) ln -sf "$target" "$OUT/$d/$name" ;;
            esac
        done
    done
done
# The symbolic icons (one-color ones GTK draws its own buttons and menus
# with, in the text's color): SVG only, as they are (images.sh's librsvg
# loader draws them at any size).
cp -a "$SRC/symbolic" "$OUT/symbolic"
# (Other names for icons of kinds left out lead nowhere: gone.)
find "$OUT" -xtype l -delete
# Its index, listing just these folders (and hicolor, to fall back on).
{
    echo "[Icon Theme]"
    echo "Name=Papirus"
    echo "Comment=Papirus icon theme (PNG, its symbolic icons SVG; for PalladiumOS)"
    echo "Inherits=hicolor"
    printf "Directories="
    first=1
    for n in $SIZES; do for k in $KINDS; do
        [ -d "$OUT/${n}x${n}/$k" ] || continue
        [ $first = 1 ] || printf ","
        printf "%s" "${n}x${n}/$k"
        first=0
    done; done
    for d in "$OUT"/symbolic/*/; do printf ",symbolic/%s" "$(basename "$d")"; done
    echo
    for n in $SIZES; do for k in $KINDS; do
        [ -d "$OUT/${n}x${n}/$k" ] || continue
        case $k in
            apps) ctx=Applications ;; actions) ctx=Actions ;; categories) ctx=Categories ;; places) ctx=Places ;;
            devices) ctx=Devices ;; mimetypes) ctx=MimeTypes ;; status) ctx=Status ;;
        esac
        printf '\n[%s]\nContext=%s\nSize=%s\nType=Fixed\n' \
            "${n}x${n}/$k" "$ctx" "$n"
    done; done
    # (The symbolic folders' sections: Papirus's own.)
    for d in "$OUT"/symbolic/*/; do
        sed -n "/^\[symbolic\/$(basename "$d")\]/,/^\$/p" "$SRC/index.theme"
    done
} >"$OUT/index.theme"
cp LICENSE "$OUT/LICENSE"
# GTK's icon cache (the format is the same everywhere): it finds icons
# without reading every folder.
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -f "$OUT" || echo "(no gtk-update-icon-cache here: GTK reads the folders instead)" >&2

mkdir -p "$SYSROOT/share/icons" "$SYSROOT/etc/xdg/gtk-3.0"
rm -rf "$SYSROOT/share/icons/Papirus" && cp -a "$OUT" "$SYSROOT/share/icons/Papirus"
install -m 644 "$ROOT/tools/ports/icons/settings.ini" "$SYSROOT/etc/xdg/gtk-3.0/settings.ini"
echo "Papirus installed in $SYSROOT/share/icons ($(find "$OUT" -name '*.png' -type f | wc -l) icons)"
