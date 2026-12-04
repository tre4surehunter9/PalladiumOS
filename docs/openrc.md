# OpenRC, Services and the Graphical Login

[Back to the README](../README.md)

## OpenRC
[OpenRC](https://github.com/OpenRC/openrc) 0.62, the init system of Gentoo and Alpine, after `tools/ports/openrc.sh` (in `tools/build-all.sh`). As root, `openrc-setup` copies its configuration into `/etc` (from the template on the system disk, `/usr/share/openrc/etc`; files already there stay as they are) and names `openrc-init` in `/etc/palladium/init`: at the next boot the kernel starts it as **PID 1**, and it runs the runlevels: `sysinit`, `boot` (`hostname`), `default` (`palladium-login`, the login on the console, kept running by `supervise-daemon`; `local`). `rc-status`, `rc-service NAME start|stop|status`, `rc-update add NAME default` work as on Gentoo and Alpine; services are scripts in `/etc/init.d` (OpenRC's own, in `dash`), settings in `/etc/conf.d` and `/etc/rc.conf` (PalladiumOS's: `/etc/rc.conf.d/palladium.conf`). `poweroff` and `reboot` go through OpenRC then (`openrc-shutdown`: its `shutdown` runlevel stops the services first). `openrc-setup off`: the kernel's own login at the next boot again (as without it: if the init can't start, or ends, the kernel's login takes over too). The virtio console's login is the kernel's either way.

What the kernel does for an init: the program `/etc/palladium/init` names runs first, as PID 1, before any other; orphans (processes whose parent ended) go to it, not the kernel, and it's told of those already gone; signals it doesn't handle are dropped when another process sends them (`kill -9 1` does nothing, as on Linux; `kill -1` leaves it out). OpenRC also uses named pipes (`mkfifo`: `supervise-daemon`'s control, `openrc-init`'s), `/proc/PID/environ`, `/proc/filesystems`, `/run` (in memory) and the `uucp` group (`/run/lock`). `test_init` checks the PID 1 rules, run as the init by the usermode test kernel.

### Services
What each runlevel starts, and what you can add (`rc-update add NAME default`; `rc-update del NAME default` again; `rc-service NAME start` now). Their settings: `/etc/conf.d/NAME`.

| Service | What | Runlevel |
|---|---|---|
| `hwclock` | the CMOS clock: the time read from it at boot, and saved into it at shutdown (`/dev/rtc`), so the time `ntpd` or `date -s` set survives a reboot | boot |
| `localmount` | the disks in `/etc/fstab` (BusyBox's `mount -a`; the kernel mounts `/`, `/usr`, `/proc` and the rest itself: list only disks you add, e.g. `/dev/vdd /mnt/data xfs ro 0 0`) | boot |
| `bootmisc` | OpenRC's own: `/tmp` wiped, `/var/run` cleaned, login records | boot |
| `syslog`, `klogd` | the system log (BusyBox's `syslogd` and `klogd`): programs' messages (`logger`, Dropbear, crond, ntpd) and the kernel's in `/var/log/messages` | boot |
| `palladium-login` | the login on the screen's console, started again when it ends | default |
| `dropbear` | the SSH server, its host keys made the first time (see [SSH](networking.md#ssh)) | add it |
| `crond` | scheduled jobs (BusyBox's `crond`): `crontab -e` | add it |
| `ntpd` | the clock set and kept right from the network (BusyBox's `ntpd`, `pool.ntp.org`) | add it |
| `dbus` | D-Bus's system bus (`/run/dbus/system_bus_socket`, as the `messagebus` account): see below | add it |
| `display` | the graphical login (XDM or greetd), or a desktop for one account without one: see below | add it |

`/var/run` and `/var/lock` are links to `/run` (in memory) once `openrc-setup` has run, as on Linux. Running `openrc-setup` again after an update brings the services' scripts up to date (your `/etc/conf.d` settings stay).

### The graphical login (XDM)
XDM is part of the X11 desktop package (`apk add palladium-x11`, or just `apk add xdm`).

`rc-update add display default` (then reboot, or `rc-service display start`): [XDM](https://gitlab.freedesktop.org/xorg/app/xdm) 1.1.17, the X display manager, puts a login screen on the X server: your account and password, then **your X session as you** (your `~/.xsession` if it's executable, e.g. `exec fvwm95`; IceWM with an xterm otherwise; F1 instead of Enter: just an xterm). Logging out (IceWM's Logout) brings the login screen back, on a fresh X server; Ctrl+R restarts it. Each session's X server takes only that session's programs (an `-auth` cookie in `~/.Xauthority`). Its log: `/var/log/xdm.log`; the session's messages: `~/.xsession-errors`. Accounts without a password log in with an empty one, as at the console (until `passwd` sets one).

**Locking the screen**: `slock` (suckless.org's, 1.7), or IceWM's Lock Workstation (Ctrl+Alt+Del, or the Logout menu): the screen goes black, typing turns it blue, a wrong password red, yours back to the desktop. It needs your account to have a password (`passwd`): without one it says so instead of locking (nothing could unlock it).

### D-Bus
[D-Bus](https://www.freedesktop.org/wiki/Software/dbus/) 1.16 (`tools/ports/dbus.sh`) is the message bus programs talk to each other through (GTK programs, notification daemons, file managers). There are two: a **session bus** for a desktop's programs, which `startlabwc` starts with labwc (`dbus-run-session`) and which goes away when it ends; and the **system bus**, for system services, which OpenRC's `dbus` service starts (`rc-update add dbus default`). Try `dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus.ListNames` in a terminal under labwc. PalladiumOS makes the machine ID D-Bus needs (`/etc/machine-id`) at the first boot.

### greetd: X and Wayland sessions
`DISPLAY_MANAGER="greetd"` in `/etc/conf.d/display` (the default) uses [greetd](https://sr.ht/~kennylevinsen/greetd/) 0.10 with the [tuigreet](https://github.com/apognu/tuigreet) greeter instead of XDM: a login screen on the console, where **F3** picks the session. The Wayland sessions are labwc and Weston (`/usr/share/wayland-sessions`); the X sessions, IceWM and fvwm95 (`/usr/share/xsessions`), are there once the X11 desktop is installed (`apk add palladium-x11`) ; without a session, you get a shell. It remembers each account's last session. greetd runs the greeter as the `greeter` account, checks the password through PAM, then starts the session as you; the session's end brings the login screen back. Its settings: `/etc/greetd/config.toml`.

**PAM**: [Linux-PAM](https://github.com/linux-pam/linux-pam) 1.7 (`tools/ports/pam.sh`), for the programs that log people in through it (greetd). Its modules are in `/usr/lib/security`, and the services' settings in `/usr/lib/pam.d` (`login`, `greetd`, `other`...). Your own `/etc/pam.d` files come first. `unix_chkpwd` (setuid root) checks a password for a program running as you. PalladiumOS's own `login`, `su` and `passwd` keep reading `/etc/shadow` themselves.

In `/etc/conf.d/display`, `DISPLAY_MANAGER="x11"` starts X with IceWM for `DISPLAY_USER` without a login (`startx`), `"weston"` Weston (`startweston`). While the graphical side runs it has the keyboard; the console's text login waits underneath (the virtio console and SSH work as ever). PalladiumOS has one screen (no Ctrl+Alt+F2 consoles yet).
