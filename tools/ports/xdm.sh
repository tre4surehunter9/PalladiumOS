#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# The graphical login for PalladiumOS: tools/ports/xdm.sh -> /usr/bin/xdm
# (XDM, the X display manager: a login screen on the X server that starts
# your session as you once your password checks out, and comes back when
# you log out) and /usr/bin/slock (a screen locker: your password to get
# back in; IceWM's Lock Workstation). XDM's settings and session scripts:
# /usr/lib/X11/xdm (tools/ports/xdm/). OpenRC's `display` service starts it.
# On the X libraries of tinyx.sh and x11-apps.sh.
. "$(dirname "$0")/common.sh"

X="$PORTS/x11"
for f in libXaw7.a libXmu.a libXdmcp.a libXrandr.a libXpm.a; do
    [ -f "$X/lib/$f" ] || { echo "$f isn't built: run tools/ports/tinyx.sh, fvwm95.sh and x11-apps.sh first" >&2; exit 1; }
done
PKG_CONFIG_LIBDIR="$X/lib/pkgconfig:$X/share/pkgconfig"
PKG_CONFIG_PATH="$PKG_CONFIG_LIBDIR"
export PKG_CONFIG_LIBDIR PKG_CONFIG_PATH
mkdir -p "$SYSROOT/bin" "$SYSROOT/lib/X11/xdm" "$SYSROOT/share/man/man1"

# ---- XDM 1.1.17 (X.Org; GPG signature good from Alan Coopersmith's key
# 2F7DBCAD5B30E668BBD516C1CFDF148828C642A7).
fetch xdm-1.1.17 https://www.x.org/releases/individual/app/xdm-1.1.17.tar.xz \
    9494aef0911a031c53670725b5c8c9bb9d3f7c5ea7318b1f72ddd9dcbbeceb6a
# The login screen (the greeter) built into xdm instead of loaded as a
# shared library (dlopen): PalladiumOS's ports are static. It calls back
# into xdm only through the table of functions xdm hands it, so it links
# in as it is.
python3 -I - <<'PATCH' || exit 1
import sys
s = open("xdm/session.c").read()
old = """    greet_lib_handle = dlopen(greeterLib, RTLD_NOW);
    if (greet_lib_handle != NULL)
	greet_user_proc = (GreetUserProc)dlsym(greet_lib_handle, "GreetUser");"""
new = """    greet_lib_handle = NULL; /* PalladiumOS: the greeter is built in */
    greet_user_proc = GreetUser;"""
if s.count(old) != 1 or s.count("dlclose(greet_lib_handle);") != 1:
    sys.exit("xdm.sh: session.c isn't as expected")
s = s.replace(old, new).replace("dlclose(greet_lib_handle);", "(void)greet_lib_handle;")
s = s.replace('LogError ("%s while loading %s\\n", dlerror(), greeterLib);', 'LogError ("no greeter\\n");')
open("xdm/session.c", "w").write(s)
# allowNullPasswd looks at /etc/passwd's field, which is "x" whenever the
# hash is in /etc/shadow: an empty password there could never log in. The
# hash it checked instead.
v = open("greeter/verify.c").read()
old = "if(!greet->allow_null_passwd || strlen(p->pw_passwd) > 0) {"
if v.count(old) != 1:
    sys.exit("xdm.sh: verify.c isn't as expected")
open("greeter/verify.c", "w").write(v.replace(old, "if(!greet->allow_null_passwd || strlen(user_pass) > 0) {"))
PATCH
./configure --host=x86_64-linux-musl --prefix=/usr --sysconfdir=/etc CC="$PCC" \
    CPPFLAGS="-I$X/include" LDFLAGS="-L$X/lib" --disable-shared --enable-static \
    --without-pam --without-selinux --without-xft --without-xinerama --disable-ipv6 \
    --disable-secure-rpc --with-random-device=/dev/urandom \
    --with-xdmconfigdir=/usr/lib/X11/xdm --with-xdmlibdir=/usr/lib/X11/xdm --with-xdmscriptdir=/usr/lib/X11/xdm \
    --with-logdir=/var/log --with-piddir=/run --with-utmp-file=none --with-wtmp-file=none \
    >configure.log 2>&1 || { tail -25 configure.log; exit 1; }
make -C greeter >make.log 2>&1 || { grep -B2 -A8 "error" make.log | tail -30; exit 1; }
XLIBS="$(pkg-config --static --libs xaw7 xmu xt sm ice xpm xext xdmcp xau x11)"
make -C xdm xdm LIBS="$PWD/greeter/.libs/libXdmGreet.a $XLIBS -lcrypt" >>make.log 2>&1 ||
    { grep -B2 -A8 "error\|undefined" make.log | tail -30; exit 1; }
install -m 755 -s xdm/xdm "$SYSROOT/bin/xdm"
[ -f man/xdm.man ] && cp man/xdm.man "$SYSROOT/share/man/man1/xdm.1"
# PalladiumOS's settings and scripts.
for f in "$ROOT"/tools/ports/xdm/*; do
    case $f in
        */Xsession | */Xsetup | */Xstartup | */Xreset) install -m 755 "$f" "$SYSROOT/lib/X11/xdm/" ;;
        # The login screen's look, as its app-defaults (the X toolkit reads
        # them itself; XDM would load them with xrdb, which isn't here).
        */Xresources) mkdir -p "$SYSROOT/share/X11/app-defaults" && install -m 644 "$f" "$SYSROOT/share/X11/app-defaults/Xlogin" ;;
        *) install -m 644 "$f" "$SYSROOT/lib/X11/xdm/" ;;
    esac
done

# ---- slock 1.7 (suckless.org): its SHA-512 is the one Alpine's slock pins.
fetch slock-1.7 https://dl.suckless.org/tools/slock-1.7.tar.gz \
    99711e6b419b221ae9fc3e9c8f31e6b168db51154278996f3d02ce65cc198301
python3 -I - <<'PATCH' || exit 1
import sys
s = open("slock.c").read()
# No OOM killer to opt out of on PalladiumOS (/proc/self/oom_score_adj).
if s.count("#ifdef __linux__") != 2:
    sys.exit("xdm.sh: slock.c isn't as expected")
s = s.replace("#ifdef __linux__", "#if 0 /* PalladiumOS: no OOM killer */")
# An account without a password (PalladiumOS's are, until `passwd`) could
# never unlock: say so instead of locking.
old = "\treturn hash;\n}"
if s.count(old) != 1:
    sys.exit("xdm.sh: slock.c's gethash isn't as expected")
s = s.replace(old, '\tif (!*hash)\n\t\tdie("slock: your account has no password, so nothing could unlock "\n\t\t    "the screen: set one with passwd first\\n");\n\n\treturn hash;\n}')
open("slock.c", "w").write(s)
PATCH
cp config.def.h config.h
# (musl's explicit_bzero, not slock's own: as Alpine.)
$PCC -static -std=c99 -Os -DVERSION=\"1.7\" -D_DEFAULT_SOURCE -DHAVE_SHADOW_H -I"$X/include" \
    -o slock slock.c -L"$X/lib" $(pkg-config --static --libs xrandr xext x11) -lcrypt >make.log 2>&1 ||
    { cat make.log | tail -20; exit 1; }
# Setuid root: it reads your password's hash in /etc/shadow, then becomes
# nobody.
install -m 4755 -s slock "$SYSROOT/bin/slock"
cp slock.1 "$SYSROOT/share/man/man1/slock.1"
echo "xdm and slock installed in $SYSROOT/bin"
