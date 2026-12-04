#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Desktop programs for labwc (Wayland): tools/ports/apps.sh ->
# * PCManFM 1.4.0, a file manager (GTK 3), on libfm and menu-cache, with
#   the shared-mime-info database (what kind of file each one is);
# * fuzzel 1.15.0, an application launcher (Super+D in labwc);
# * grim 1.5.0 and slurp 1.5.0, screenshots (Print: the screen;
#   Shift+Print: an area you pick);
# * swaylock 1.8.6, the screen locker (Super+L; your password, through PAM);
# * mako 1.11.0, notifications (on D-Bus, through basu's sd-bus);
# * swayimg 5.7, an image viewer (PNG, JPEG, GIF, WebP, SVG);
# * galculator 2.1.4, a calculator, and l3afpad 0.8.18.1.11, a text editor.
# Built into weston.sh's tree, after images.sh and dbus.sh, with PAM
# (pam.sh). Versions: the SHA-512 Alpine's packages pin, but l3afpad's
# (not in Alpine): its GitHub archive's SHA-256 pinned here.
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
L="$PORTS/labwc"
A="$PORTS/apps"
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
for need in "$PORTS/images/stamps/librsvg:images.sh" "$R/usr/lib/libdbus-1.so:dbus.sh" "$PORTS/pam/root/usr/lib/libpam.so:pam.sh"; do
    [ -e "${need%%:*}" ] || { echo "run tools/ports/${need#*:} first" >&2; exit 1; }
done
[ "${1:-}" = "--rebuild" ] && rm -rf "$A"
mkdir -p "$A/stamps"
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

done_() { [ -f "$A/stamps/$1" ]; }
stamp() { touch "$A/stamps/$1"; }
CROSS="$L/cross.ini"
meson_port() {
    name=$1
    shift
    rm -rf build
    meson setup build --cross-file "$CROSS" --prefix=/usr --libdir=lib --sysconfdir=/etc --buildtype=release \
        -Ddefault_library=shared -Dbuild.pkg_config_path="$PKG_CONFIG_PATH" --wrap-mode=nofallback "$@" >setup.log 2>&1 ||
        { tail -30 setup.log; exit 1; }
    ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
    DESTDIR="$R" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    stamp "$name"
}
autotools_port() {
    name=$1
    shift
    # (C17: GCC's default is C23 now, where these programs' "f()" means no
    # arguments; -fcommon: their variables defined in headers.)
    ./configure --host=x86_64-linux-musl --prefix=/usr --libdir=/usr/lib --sysconfdir=/etc --enable-shared --disable-static \
        CC="$CC_DYN" CFLAGS="-O2 -std=gnu17 -fcommon" CPPFLAGS="-I$R/usr/include" LDFLAGS="-L$R/usr/lib -Wl,-rpath-link,$R/usr/lib" \
        PKG_CONFIG_LIBDIR="$R/usr/lib/pkgconfig:$R/usr/share/pkgconfig" PKG_CONFIG_SYSROOT_DIR="$R" \
        "$@" >configure.log 2>&1 || { tail -30 configure.log; exit 1; }
    make -j"$(nproc)" >make.log 2>&1 || { grep -B2 -A8 "error" make.log | tail -40; exit 1; }
    make DESTDIR="$R" install >install.log 2>&1 || { tail -20 install.log; exit 1; }
    find "$R/usr/lib" -name '*.la' -delete
    stamp "$name"
}
# (GitHub's archives have no configure script: made here.)
autogen() {
    intltoolize --force --copy --automake >autogen.log 2>&1 || true
    autoreconf -fi >>autogen.log 2>&1 || { tail -20 autogen.log; exit 1; }
}

# PAM's headers and libraries, for swaylock (pam.sh's tree).
cp -a "$PORTS/pam/root/usr/include/security" "$R/usr/include/"
cp -a "$PORTS/pam/root/usr/lib/"libpam*.so* "$R/usr/lib/"
cp -a "$PORTS/pam/root/usr/lib/pkgconfig/"pam*.pc "$R/usr/lib/pkgconfig/"

# ---- Lua 5.4.7 as a shared library (swayimg's settings are in Lua; lua.sh
# builds the programs, static).
if ! done_ liblua; then
    fetch lua-5.4.7 https://www.lua.org/ftp/lua-5.4.7.tar.gz \
        9fbf5e28ef86c69858f6d3d34eccc32e911c1a28b4120ff3e84aaa70cfbf1e30
    make -C src a CC="$CC_DYN" MYCFLAGS="-fPIC -DLUA_USE_LINUX" >make.log 2>&1 || { tail -20 make.log; exit 1; }
    "$CC_DYN" -shared -o liblua.so.5.4.7 -Wl,-soname,liblua.so.5.4 -Wl,--whole-archive src/liblua.a -Wl,--no-whole-archive -lm
    install -m 755 liblua.so.5.4.7 "$R/usr/lib/"
    ln -sf liblua.so.5.4.7 "$R/usr/lib/liblua.so.5.4" && ln -sf liblua.so.5.4 "$R/usr/lib/liblua.so"
    install -m 644 src/lua.h src/luaconf.h src/lualib.h src/lauxlib.h src/lua.hpp "$R/usr/include/"
    printf 'prefix=/usr\nlibdir=${prefix}/lib\nincludedir=${prefix}/include\n\nName: Lua\nDescription: Lua language engine\nVersion: 5.4.7\nLibs: -L${libdir} -llua -lm\nCflags: -I${includedir}\n' \
        >"$R/usr/lib/pkgconfig/lua.pc"
    stamp liblua
fi
# ---- basu 0.2.1 (sd-bus without systemd: mako's D-Bus).
if ! done_ basu; then
    fetch basu-v0.2.1 https://git.sr.ht/~emersion/basu/archive/v0.2.1.tar.gz \
        43b327073d1ac7bc6cbc0d3dfff729348fc970dfff0551ad40e366332e990204
    meson_port basu -Daudit=disabled -Dlibcap=disabled
fi
# ---- mako 1.11.0 (notifications).
if ! done_ mako; then
    fetch mako-1.11.0 https://github.com/emersion/mako/archive/v1.11.0.tar.gz \
        72d11d3fca20a3dfbca0107ff875eace479751be0cf2ddd1dd5bafa131ac7282
    meson_port mako -Dsd-bus-provider=basu -Dicons=enabled -Dman-pages=disabled -Dfish-completions=false \
        -Dzsh-completions=false -Dbash-completions=false
fi
# ---- libnotify 0.8.9 (notify-send: notifications from scripts, mako
# shows them).
if ! done_ libnotify; then
    fetch libnotify-0.8.9 https://download.gnome.org/sources/libnotify/0.8/libnotify-0.8.9.tar.xz \
        c906bb084027ea512f94a60fbfc0cc8d4f17e4b4d525bed370d07a6d8714c923
    meson_port libnotify -Dtests=false -Dintrospection=disabled -Dman=false -Dgtk_doc=false -Ddocbook_docs=disabled
fi
# ---- fcft 3.3.3 (fonts for fuzzel; foot's newer: the same library
# version, libfcft.so.4, so foot uses it too). (Its archive's folder is
# "fcft", as foot's older one's: fetched under its version here.)
if ! done_ fcft; then
    tb="$PORTS/src/fcft-3.3.3.tar.gz"
    [ -f "$tb" ] || { curl -fL --proto '=https' -o "$tb.part" https://codeberg.org/dnkl/fcft/archive/3.3.3.tar.gz && mv "$tb.part" "$tb"; }
    echo "b0c0f4a599f43723736c8565b8b84337c4195077f07f1bb8bb3252bb13a2306a  $tb" | sha256sum -c -
    rm -rf "$PORTS/src/fcft-3.3.3" "$PORTS/src/fcft-3.3.3.x" && mkdir "$PORTS/src/fcft-3.3.3.x"
    tar -xf "$tb" -C "$PORTS/src/fcft-3.3.3.x" && mv "$PORTS/src/fcft-3.3.3.x/fcft" "$PORTS/src/fcft-3.3.3" && rmdir "$PORTS/src/fcft-3.3.3.x"
    cd "$PORTS/src/fcft-3.3.3"
    meson_port fcft -Dgrapheme-shaping=enabled -Drun-shaping=disabled -Dsvg-backend=nanosvg -Dexamples=false \
        -Dtest-text-shaping=false -Ddocs=disabled
fi
# ---- fuzzel 1.15.0 (the launcher: tllist from weston.sh's foot).
if ! done_ fuzzel; then
    fetch fuzzel https://codeberg.org/dnkl/fuzzel/archive/1.15.0.tar.gz \
        95b6c022fc1f1c7ab586d47c1594417cc311bf41ea8f5f8b5641478da7b5cf3b
    meson_port fuzzel -Denable-cairo=enabled -Dpng-backend=libpng -Dsvg-backend=librsvg
fi
# ---- grim 1.5.0 and slurp 1.5.0 (screenshots: the screen, or an area).
if ! done_ grim; then
    fetch grim-v1.5.0 https://gitlab.freedesktop.org/emersion/grim/-/archive/v1.5.0/grim-v1.5.0.tar.gz \
        9e72a98f7621b1f5741b405b8dbd447acf7d300ddb12667ec526db1ce6154eaa
    meson_port grim -Djpeg=enabled -Dman-pages=disabled -Dfish-completions=false -Dbash-completions=false
fi
if ! done_ slurp; then
    fetch slurp-1.5.0 https://github.com/emersion/slurp/archive/v1.5.0/slurp-1.5.0.tar.gz \
        0fa880d4a93e1c795e3b5929fbea47546df0955bea34fc2f7ffeb1751678f663
    meson_port slurp -Dman-pages=disabled
fi
# ---- swaylock 1.8.6 (PAM: its settings are pam.sh's swaylock).
if ! done_ swaylock; then
    fetch swaylock-1.8.6 https://github.com/swaywm/swaylock/archive/v1.8.6/swaylock-1.8.6.tar.gz \
        904376fd012bfff888d042606539c677d90e11f8beeeccc50a9fe387fc41a686
    meson_port swaylock -Dpam=enabled -Dgdk-pixbuf=enabled -Dman-pages=disabled -Dzsh-completions=false \
        -Dbash-completions=false -Dfish-completions=false
fi
# ---- swayimg 5.7 (images: the formats there are libraries for). In C++
# with exceptions: this machine's GCC's unwinder (libgcc_eh) wants a glibc
# function musl hasn't (_dl_find_object), so LLVM's libunwind (Rust's
# musl target ships it, as greetd.sh uses) is linked in to unwind instead.
if ! done_ swayimg; then
    UNW="$(dirname "$("$HOME/.cargo/bin/rustup" which --toolchain stable rustc)")/../lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained/libunwind.a"
    [ -f "$UNW" ] || { echo "swayimg needs Rust's musl libunwind.a (rustup target add x86_64-unknown-linux-musl)" >&2; exit 1; }
    # (The musl toolchain's specs name libgcc_eh.a: this copy names it, and a
    # C++ compiler wrapper uses it.)
    mkdir -p "$A/unwind" && cp "$UNW" "$A/unwind/libunwind.a"
    sed "s|%:if-exists(libgcc_eh.a%s)|$A/unwind/libunwind.a|" "$ROOT/target/musl/lib/palladium-dyn.specs" >"$A/unwind/dyn.specs"
    sed "s|$ROOT/target/musl/lib/palladium-dyn.specs|$A/unwind/dyn.specs|" "$L/palladium-c++-dyn" >"$A/unwind/c++"
    chmod +x "$A/unwind/c++"
    sed "s|^cpp = .*|cpp = '$A/unwind/c++'|" "$L/cross.ini" >"$A/cross-unwind.ini"
    CROSS="$A/cross-unwind.ini"
    fetch swayimg-5.7 https://github.com/artemsen/swayimg/archive/v5.7/swayimg-5.7.tar.gz \
        22e602cba022972ccc6e9701827135282679a5a8efc818132fdf56ce40a7d6fa
    meson_port swayimg -Dliblua=lua -Dman=false -Dbash=disabled -Dzsh=disabled -Dvideo=disabled -Dexr=disabled -Dgif=disabled \
        -Dheif=disabled -Davif=disabled -Djp2=disabled -Djxl=disabled -Dkrita=disabled -Dtiff=disabled -Dsixel=disabled \
        -Draw=disabled
    CROSS="$L/cross.ini"
fi
# ---- galculator 2.1.4 and l3afpad 0.8.18.1.11 (GTK 3).
if ! done_ galculator; then
    fetch galculator-2.1.4 https://github.com/galculator/galculator/archive/refs/tags/v2.1.4.tar.gz \
        dcbdb48ddf8a3f68b9aa5902f880f174fd269de2b7410988148d05871012e142
    autogen
    # (Without libquadmath: GCC's, not on PalladiumOS; doubles are enough.)
    autotools_port galculator --disable-quadmath
fi
if ! done_ l3afpad; then
    fetch l3afpad-0.8.18.1.11 https://github.com/stevenhoneyman/l3afpad/archive/refs/tags/v0.8.18.1.11.tar.gz \
        86f374b2f950b7c60dda50aa80a5034b8e3c80ded5cd3284c2d5921b31652793
    autogen
    autotools_port l3afpad
fi
# ---- libfm 1.4.0, menu-cache 1.1.0, PCManFM 1.4.0 (the file manager).
# libfm-extra first (menu-cache needs it), then menu-cache, then libfm with
# GTK 3. Without Vala (its old custom actions left out) or gtk-doc (its
# reference manual: the macro stands in as "off").
libfm_source() {
    fetch libfm-1.4.0 https://github.com/lxde/libfm/archive/1.4.0.tar.gz \
        7d7b616411992389a4b7f35796109d605f30bc2ceab84d4081d1665254ebbf82
    patch -p1 <"$ROOT/tools/ports/apps/libfm-cached-thumbnails.patch" >/dev/null
    sed -i 's/^GTK_DOC_CHECK(.*/AM_CONDITIONAL([ENABLE_GTK_DOC], [false])\nAM_CONDITIONAL([GTK_DOC_BUILD_HTML], [false])\nAM_CONDITIONAL([GTK_DOC_BUILD_PDF], [false])\nAM_CONDITIONAL([GTK_DOC_USE_LIBTOOL], [false])\nAM_CONDITIONAL([GTK_DOC_USE_REBASE], [false])/' configure.ac
    # (gtk-doc's make rules, standing in: the variables its users add to.)
    printf 'EXTRA_DIST =\n' >gtk-doc.make
    autogen
}
if ! done_ libfm-extra; then
    libfm_source
    autotools_port libfm-extra --with-extra-only --with-gtk=no --disable-old-actions
fi
if ! done_ menu-cache; then
    fetch menu-cache-1.1.0 https://downloads.sourceforge.net/lxde/menu-cache-1.1.0.tar.xz \
        ed02eb459dcb398f69b9fa5bf4dd813020405afc84331115469cdf7be9273ec7
    autotools_port menu-cache
fi
if ! done_ libfm; then
    libfm_source
    autotools_port libfm --with-gtk=3 --disable-old-actions --disable-exif --disable-udisks
fi
if ! done_ pcmanfm; then
    fetch pcmanfm-1.4.0 https://github.com/lxde/pcmanfm/archive/refs/tags/1.4.0.tar.gz \
        cda4f5ad7e049dcdf3b051b9de4c779adcd55bd720e9c96c45275389aa84264e
    # (GTK here is Wayland's only: its X11 parts behind GDK_WINDOWING_X11,
    # the desktop-icons mode, an X11 root window feature, left out.)
    patch -p1 <"$ROOT/tools/ports/apps/pcmanfm-wayland-only.patch" >/dev/null
    autogen
    autotools_port pcmanfm --with-gtk=3
fi
# ---- shared-mime-info 2.4: what kind of file each is (the database,
# made on this machine with update-mime-database: it's the same anywhere).
if ! done_ mime; then
    command -v update-mime-database >/dev/null || { echo "update-mime-database is needed (shared-mime-info)" >&2; exit 1; }
    fetch shared-mime-info-2.4 https://gitlab.freedesktop.org/xdg/shared-mime-info/-/archive/2.4/shared-mime-info-2.4.tar.gz \
        531291d0387eb94e16e775d7e73788d06d2b2fdd8cd2ac6b6b15287593b6a2de
    rm -rf "$A/mime" && mkdir -p "$A/mime/packages"
    msgfmt --xml --template data/freedesktop.org.xml.in -d po -o "$A/mime/packages/freedesktop.org.xml" 2>/dev/null ||
        sed 's/<_comment/<comment/g; s/<\/_comment>/<\/comment>/g' data/freedesktop.org.xml.in >"$A/mime/packages/freedesktop.org.xml"
    update-mime-database "$A/mime"
    stamp mime
fi

# ---- Onto the system disk.
mkdir -p "$SYSROOT/bin" "$SYSROOT/lib" "$SYSROOT/libexec" "$SYSROOT/share/applications" "$SYSROOT/etc/xdg/menus"
for p in mako makoctl notify-send fuzzel grim slurp swaylock swayimg galculator l3afpad pcmanfm libfm-pref-apps lxshortcut; do
    [ -f "$R/usr/bin/$p" ] && install -m 755 -s "$R/usr/bin/$p" "$SYSROOT/bin/$p"
done
for lib in liblua libbasu libfcft libnotify libfm libfm-gtk3 libfm-extra libmenu-cache; do
    cp -a "$R"/usr/lib/$lib.so* "$SYSROOT/lib/" 2>/dev/null || true
done
[ -d "$R/usr/libexec/menu-cache" ] && rm -rf "$SYSROOT/libexec/menu-cache" && cp -a "$R/usr/libexec/menu-cache" "$SYSROOT/libexec/"
for d in pcmanfm libfm galculator l3afpad swayimg; do
    [ -d "$R/usr/share/$d" ] && rm -rf "$SYSROOT/share/$d" && cp -a "$R/usr/share/$d" "$SYSROOT/share/$d"
done
for f in pcmanfm.desktop galculator.desktop l3afpad.desktop swayimg.desktop; do
    [ -f "$R/usr/share/applications/$f" ] && install -m 644 "$R/usr/share/applications/$f" "$SYSROOT/share/applications/"
done
# (Their icons, into the hicolor theme.)
[ -d "$R/usr/share/icons/hicolor" ] && cp -a "$R/usr/share/icons/hicolor/." "$SYSROOT/share/icons/hicolor/"
# libfm's settings and the applications menu menu-cache reads ("Open with").
[ -d "$R/etc/xdg/libfm" ] && rm -rf "$SYSROOT/etc/xdg/libfm" && cp -a "$R/etc/xdg/libfm" "$SYSROOT/etc/xdg/libfm"
[ -d "$R/etc/xdg/pcmanfm" ] && rm -rf "$SYSROOT/etc/xdg/pcmanfm" && cp -a "$R/etc/xdg/pcmanfm" "$SYSROOT/etc/xdg/pcmanfm"
install -m 644 "$ROOT/tools/ports/apps/applications.menu" "$SYSROOT/etc/xdg/menus/applications.menu"
rm -rf "$SYSROOT/share/mime" && cp -a "$A/mime" "$SYSROOT/share/mime"
# fuzzel's settings (startlabwc's XDG_CONFIG_DIRS has /usr/etc/xdg).
mkdir -p "$SYSROOT/etc/xdg/fuzzel" && install -m 644 "$ROOT/tools/ports/apps/fuzzel/fuzzel.ini" "$SYSROOT/etc/xdg/fuzzel/fuzzel.ini"
# PalladiumOS's screenshot command (labwc's Print keys).
install -m 755 "$ROOT/tools/ports/apps/screenshot" "$SYSROOT/bin/screenshot"
echo "desktop programs installed in $SYSROOT"
