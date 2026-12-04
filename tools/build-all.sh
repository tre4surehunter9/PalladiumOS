#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Build musl (if needed) and the ports in tools/ports, so their programs
# end up in /bin on the next kernel build.
#
#   tools/build-all.sh             build what's missing or out of date
#   tools/build-all.sh tcc lua     (re)build just these ports
#   tools/build-all.sh --rebuild   rebuild everything, musl included
#   tools/build-all.sh --restage   run every port again (their builds kept):
#                                  each one's list of files, for packages
#   tools/build-all.sh --run       ...then `cargo run`
#
# The order matters: ports on ncurses (xterm), OpenSSL and zlib (links),
# libcurl (curl), pylibs or PAM (pam) come after them, and mandoc comes last (it takes
# the manual pages of the ports already built).
#
# A port is up to date when its outputs exist and nothing it was built
# from changed: its script, tools/ports/common.sh, and musl's libc.a
# (recorded in target/ports/stamps after each successful build).
# A port that fails is reported at the end; the others still get built.
set -u

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

ALL_PORTS="lua dash tcc micropython busybox dropbear fonts tinyx x11-clients fvwm95 x11-apps xterm links apk tcltk vim xfm fastfetch cxx icewm sdl games doom dosbox nes sudo mpg123 vorbis sox mesa weston labwc sfwbar images dbus icons swaybg openrc pam greetd apps bash less nano htop tmux zip micro curl git pylibs python xdm mandoc"
STAMPS=target/ports/stamps
# Each port's files (what it installed): its package (make-packages.sh).
MANIFESTS=target/ports/manifests

# What each port produces (relative to target/).
outputs() {
    case $1 in
        lua) echo "ports/bin/lua ports/bin/luac" ;;
        dash) echo "ports/bin/dash" ;;
        fastfetch) echo "sysroot/bin/fastfetch" ;;
        tcc) echo "ports/bin/tcc sysroot/lib/tcc/libtcc1.a sysroot/src/tinycc/tcc.c" ;;
        micropython) echo "ports/bin/micropython" ;;
        busybox) echo "ports/bin/busybox sysroot/bin/vi" ;;
        dropbear) echo "ports/bin/dropbear ports/bin/dbclient ports/bin/dropbearkey ports/bin/scp" ;;
        fonts) echo "sysroot/share/fonts/X11/misc/fonts.dir sysroot/share/fonts/X11/75dpi/fonts.dir" ;;
        tinyx) echo "sysroot/bin/Xfbdev ports/x11/lib/libX11.a" ;;
        x11-clients) echo "sysroot/bin/rxvt sysroot/bin/evilwm" ;;
        x11-apps) echo "sysroot/bin/xclock sysroot/bin/xeyes sysroot/bin/xcalc sysroot/bin/xlogo" ;;
        sdl) echo "ports/x11/lib/libSDL2.a ports/x11/lib/libSDL2x.a ports/x11/lib/libSDL.a ports/x11/bin/sdl-config" ;;
        nes) echo "sysroot/bin/nes sysroot/share/games/nes/nova.nes" ;;
        dosbox) echo "sysroot/bin/dosbox.bin sysroot/share/games/dos/WORDLOS.COM sysroot/share/games/dos/FLOPBIRD.COM" ;;
        icewm) echo "sysroot/bin/icewm sysroot/bin/icewmbg sysroot/share/icewm/menu" ;;
        vorbis) echo "sysroot/bin/ogg123 sysroot/bin/oggenc ports/vorbis/lib/libvorbis.a" ;;
        sox) echo "sysroot/bin/sox_ng" ;;
        mpg123) echo "sysroot/bin/mpg123 sysroot/bin/out123" ;;
        sudo) echo "sysroot/bin/sudo sysroot/bin/visudo" ;;
        mesa) echo "ports/mesa/lib/libGL.a sysroot/bin/glxgears sysroot/bin/glxinfo" ;;
        labwc) echo "sysroot/bin/labwc sysroot/bin/startlabwc sysroot/lib/libwlroots-0.20.so sysroot/share/wayland-sessions/labwc.desktop" ;;
        sfwbar) echo "sysroot/bin/sfwbar sysroot/lib/libgtk-3.so.0 sysroot/share/sfwbar/sfwbar.config" ;;
        images) echo "sysroot/lib/librsvg-2.so.2 sysroot/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache sysroot/bin/rsvg-convert" ;;
        dbus) echo "sysroot/bin/dbus-daemon sysroot/lib/libdbus-1.so.3" ;;
        apps) echo "sysroot/bin/pcmanfm sysroot/bin/fuzzel sysroot/bin/swaylock sysroot/bin/mako sysroot/share/mime/globs2" ;;
        icons) echo "sysroot/share/icons/Papirus/index.theme sysroot/etc/xdg/gtk-3.0/settings.ini" ;;
        swaybg) echo "sysroot/bin/swaybg sysroot/share/backgrounds/palladiumos.png" ;;
        pam) echo "sysroot/lib/libpam.so.0 sysroot/lib/security/pam_unix.so sysroot/sbin/unix_chkpwd sysroot/lib/pam.d/login" ;;
        greetd) echo "sysroot/sbin/greetd sysroot/bin/tuigreet sysroot/share/greetd/config.toml" ;;
        openrc) echo "sysroot/sbin/openrc-init sysroot/sbin/openrc-setup sysroot/libexec/rc/sh/init.sh sysroot/share/openrc/etc/init.d/palladium-login" ;;
        bash) echo "sysroot/bin/bash" ;;
        less) echo "sysroot/bin/less" ;;
        nano) echo "sysroot/bin/nano sysroot/share/nano" ;;
        htop) echo "sysroot/bin/htop" ;;
        tmux) echo "sysroot/bin/tmux" ;;
        zip) echo "sysroot/bin/zip sysroot/bin/unzip" ;;
        micro) echo "sysroot/bin/micro" ;;
        curl) echo "sysroot/bin/curl" ;;
        git) echo "sysroot/bin/git sysroot/libexec/git-core" ;;
        pylibs) echo "sysroot/bin/sqlite3 sysroot/bin/xz sysroot/bin/bzip2 ports/pylibs/lib/libsqlite3.a" ;;
        python) echo "sysroot/bin/python3 sysroot/lib/python3.14" ;;
        xdm) echo "sysroot/bin/xdm sysroot/bin/slock sysroot/lib/X11/xdm/xdm-config" ;;
        mandoc) echo "sysroot/bin/mandoc sysroot/bin/man" ;;
        weston) echo "sysroot/bin/weston sysroot/bin/startweston sysroot/bin/weston-terminal sysroot/lib/libweston-14/drm-backend.so" ;;
        cxx) echo "musl/lib/libstdc++.a musl/lib/libdlfo.a musl/bin/palladium-c++" ;;
        games) echo "sysroot/bin/xboard sysroot/bin/fairymax sysroot/bin/xjewel sysroot/bin/xsnow sysroot/bin/xroach sysroot/bin/xmahjongg" ;;
        doom) echo "sysroot/bin/doomgeneric sysroot/share/games/doom/freedoom1.wad" ;;
        vim) echo "sysroot/bin/vim" ;;
        xfm) echo "sysroot/bin/xfm sysroot/lib/X11/xfm/Apps.xfm" ;;
        tcltk) echo "sysroot/bin/tclsh sysroot/bin/wish sysroot/lib/tk8.6/demos/widget" ;;
        links) echo "sysroot/bin/links sysroot/share/ssl/cert.pem" ;;
        apk) echo "sysroot/bin/apk ports/bin-host/apk" ;;
        xterm) echo "sysroot/bin/xterm sysroot/share/terminfo/x/xterm ports/x11/lib/libncursesw.a" ;;
        fvwm95) echo "sysroot/bin/fvwm95 sysroot/bin/xpmroot sysroot/lib/X11/fvwm95/FvwmTaskBar" ;;
    esac
}

# Fingerprint of everything a port is built from.
fingerprint() {
    # (Its own files too, like tools/ports/fvwm95/'s configuration.)
    { cat "tools/ports/$1.sh" tools/ports/common.sh target/musl/lib/libc.a; [ -d "tools/ports/$1" ] && find "tools/ports/$1" -type f | sort | xargs cat; } 2>/dev/null | sha256sum | cut -d' ' -f1
}

up_to_date() {
    for f in $(outputs "$1"); do
        # (-L too: BusyBox's links point at /bin/busybox inside PalladiumOS)
        [ -e "target/$f" ] || [ -L "target/$f" ] || return 1
    done
    [ -f "$STAMPS/$1" ] && [ "$(cat "$STAMPS/$1")" = "$(fingerprint "$1")" ]
}

REBUILD=0
RUN=0
CHOSEN=""
for arg in "$@"; do
    case $arg in
        --rebuild) REBUILD=1 ;;
        --run) RUN=1 ;;
        --restage) CHOSEN="$ALL_PORTS" ;;
        -h | --help)
            sed -n '3,20p' "$0" | sed 's/^# \{0,1\}//'
            echo "Ports: $ALL_PORTS"
            exit 0
            ;;
        -*)
            echo "unknown option: $arg (try --help)" >&2
            exit 2
            ;;
        *)
            case " $ALL_PORTS " in
                *" $arg "*) CHOSEN="$CHOSEN $arg" ;;
                *)
                    echo "unknown port: $arg (ports: $ALL_PORTS)" >&2
                    exit 2
                    ;;
            esac
            ;;
    esac
done

# 1. musl libc and palladium-cc
if [ "$REBUILD" = 1 ] || [ ! -x target/musl/bin/palladium-cc ]; then
    echo "==> musl"
    tools/build-musl.sh || { echo "musl failed to build; stopping" >&2; exit 1; }
else
    echo "==> musl: up to date"
fi

# 2. the ports: the ones named (always rebuilt), or all of them (when needed)
mkdir -p "$STAMPS"
built=""
current=""
skipped=""
failed=""
for port in ${CHOSEN:-$ALL_PORTS}; do
    if [ -z "$CHOSEN" ] && [ "$REBUILD" = 0 ] && up_to_date "$port"; then
        echo "==> $port: up to date"
        current="$current $port"
        continue
    fi
    if [ "$port" = fastfetch ] && ! command -v cmake >/dev/null 2>&1; then
        echo "==> $port: skipped (needs cmake on the host)"
        skipped="$skipped $port"
        continue
    fi
    echo "==> $port"
    rm -f "$STAMPS/$port"
    # Into a folder of its own (its files: its package, tools/make-packages.sh),
    # then merged into target/sysroot (/usr) as before.
    stage="$ROOT/target/ports/stage/$port"
    rm -rf "$stage" && mkdir -p "$stage" "$MANIFESTS"
    if SYSROOT="$stage" tools/ports/$port.sh; then
        (cd "$stage" && find . -mindepth 1 \( -type f -o -type l -o \( -type d -empty \) \) | sed 's|^\./||' | LC_ALL=C sort) \
            > "$MANIFESTS/$port.list"
        # (Replacing what's there: BusyBox's links to itself, read-only files.)
        mkdir -p target/sysroot && cp -a --remove-destination "$stage/." target/sysroot/
        rm -rf "$stage"
        fingerprint "$port" > "$STAMPS/$port"
        built="$built $port"
    else
        echo "==> $port FAILED" >&2
        failed="$failed $port"
    fi
done

# The manual pages' index, over every port's pages (each port's own folder
# had only its own: mandoc.sh's index is out of date by now).
if [ -n "$built" ] && [ -x target/sysroot/bin/makewhatis ]; then
    target/sysroot/bin/makewhatis target/sysroot/share/man 2>/dev/null || true
fi
# The packages, and cargo run's system disk made with them (every package
# installed by apk: what's on it is apk's to add, remove and upgrade).
if { [ -n "$built" ] || [ ! -f target/packages/dev-usr.img ]; } && [ -x target/ports/bin-host/apk ]; then
    echo "==> packages, and the dev system disk"
    python3 tools/make-packages.py --dev-img || echo "==> packages FAILED (cargo run keeps its old system disk)" >&2
fi

echo
echo "Built:${built:- nothing}"
[ -n "$current" ] && echo "Up to date:$current"
[ -n "$skipped" ] && echo "Skipped:$skipped"
[ -n "$failed" ] && echo "Failed:$failed"
echo "Programs in target/ports/bin: $(ls target/ports/bin 2>/dev/null | tr '\n' ' ')"

if [ -n "$failed" ]; then
    exit 1
fi

# 3. optionally, boot PalladiumOS with them in /bin
if [ "$RUN" = 1 ]; then
    echo "==> cargo run"
    exec cargo run
fi
echo "Now run: cargo run"
