#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# D-Bus for PalladiumOS: tools/ports/dbus.sh -> libdbus-1 in /usr/lib, the
# message bus (dbus-daemon) and its tools (dbus-send, dbus-monitor,
# dbus-run-session, dbus-launch, dbus-uuidgen) in /usr/bin, its settings in
# /usr/share/dbus-1 (system.conf, session.conf). Programs talk to each other
# through it: GTK programs, notification daemons, file managers...
# * the session bus: startlabwc runs labwc under dbus-run-session (a bus
#   for the desktop's programs, gone when it ends);
# * the system bus: OpenRC's `dbus` service (`rc-update add dbus default`),
#   as the messagebus account, at /run/dbus/system_bus_socket.
# Built into weston.sh's tree (its expat), after labwc.sh (the cross file).
# Its SHA-512 is the one Alpine's dbus pins.
. "$(dirname "$0")/common.sh"

W="$PORTS/wayland"
R="$W/root"
L="$PORTS/labwc"
[ -f "$L/cross.ini" ] || { echo "run tools/ports/labwc.sh first (its cross file)" >&2; exit 1; }
meson_host_tools
PKG_CONFIG_PATH="$HOST/share/pkgconfig:$HOST/lib/pkgconfig"
export PKG_CONFIG_PATH

fetch dbus-1.16.4 https://dbus.freedesktop.org/releases/dbus/dbus-1.16.4.tar.xz \
    d08b05526c2cb7966a5fb79210d6112b1aca3d135f315c1b302e14b4b0297dac
rm -rf build
meson setup build --cross-file "$L/cross.ini" --prefix=/usr --libdir=lib --sysconfdir=/etc --localstatedir=/var \
    --buildtype=release -Ddefault_library=shared -Dbuild.pkg_config_path="$PKG_CONFIG_PATH" --wrap-mode=nofallback \
    -Dsystemd=disabled -Dselinux=disabled -Dapparmor=disabled -Dlibaudit=disabled -Dkqueue=disabled -Dlaunchd=disabled \
    -Depoll=enabled -Dinotify=enabled -Dx11_autolaunch=disabled -Ddoxygen_docs=disabled -Dxml_docs=disabled \
    -Dducktype_docs=disabled -Dqt_help=disabled -Dmodular_tests=disabled -Dinstalled_tests=false \
    -Dmessage_bus=true -Dtools=true -Duser_session=false -Dtraditional_activation=true \
    -Ddbus_user=messagebus -Druntime_dir=/run -Dsystem_socket=/run/dbus/system_bus_socket \
    -Dsystem_pid_file=/run/dbus/dbus.pid -Dsession_socket_dir=/tmp >setup.log 2>&1 || { tail -30 setup.log; exit 1; }
ninja -C build >build.log 2>&1 || { grep -B2 -A12 "error\|FAILED" build.log | head -60; exit 1; }
DESTDIR="$R" ninja -C build install >install.log 2>&1 || { tail -20 install.log; exit 1; }

# ---- Onto the system disk: the library, the programs, the settings (the
# defaults, which read /etc/dbus-1/*.d too, for anything you add).
mkdir -p "$SYSROOT/lib" "$SYSROOT/bin" "$SYSROOT/libexec" "$SYSROOT/share"
cp -a "$R"/usr/lib/libdbus-1.so* "$SYSROOT/lib/"
for p in dbus-daemon dbus-send dbus-monitor dbus-run-session dbus-launch dbus-uuidgen dbus-update-activation-environment \
    dbus-cleanup-sockets dbus-test-tool; do
    [ -f "$R/usr/bin/$p" ] && install -m 755 -s "$R/usr/bin/$p" "$SYSROOT/bin/$p"
done
# (The system bus starts services as their accounts through this helper:
# setuid root, runnable by the messagebus group, as on Linux.)
[ -f "$R/usr/libexec/dbus-daemon-launch-helper" ] && install -m 4750 -s "$R/usr/libexec/dbus-daemon-launch-helper" "$SYSROOT/libexec/"
rm -rf "$SYSROOT/share/dbus-1" && cp -a "$R/usr/share/dbus-1" "$SYSROOT/share/dbus-1"
echo "D-Bus installed in $SYSROOT"
