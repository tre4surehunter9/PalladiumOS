# Packages

[Back to the README](../README.md)

## Packages
PalladiumOS installs, upgrades and removes software with **apk**, Alpine Linux's package manager (apk-tools 3), from PalladiumOS's own package repository:

```sh
apk update                 # the list of packages there are
apk search editor          # find one
apk add palladium-x11      # install (here: the X11 desktop)
apk del palladium-x11      # remove it again
apk upgrade                # update what's installed
apk info                   # what's installed
```

Installing and removing needs root. Any package can be removed on its own (`apk del htop`) unless another installed package needs it (apk says which), except those in `palladium-base`, as with Alpine's `alpine-base`: the C libraries, apk itself, OpenRC, PAM, BusyBox's tools and the login, without which PalladiumOS can't start, log you in or install anything. The other groups below are shortcuts for installing many packages at once; `apk del palladium-x11` removes what that group installed.

(On 0.8.3's system disk, apk's list of what you asked for, `/etc/apk/world`, has the group `palladium-desktop` instead of its packages, which keeps every one of them installed. To list them one by one instead, without changing what's installed: `apk add $(apk info -R palladium-desktop | tail -n +2) && apk del palladium-desktop`.) Packages install into `/usr`, the system disk (`usr.img`), which is writable for this. apk's settings and its list of what's installed live there too (`/etc/apk` and `/lib/apk` are links to `/usr/etc/apk` and `/usr/lib/apk`), so they stay with the files they describe. Upgrade with `apk upgrade` rather than replacing `usr.img`: a new `usr.img` would bring a fresh system without the packages you added.

### What there is
Each port (see [Ported Software](ports.md)) is a package of its own, named after it (`python`, `git`, `labwc`, `pcmanfm`...), plus two groups:

| Package | What's in it |
|---|---|
| `palladium-base` | What PalladiumOS can't do without: the C libraries (musl's, and glibc's for Linux programs), apk, OpenRC, PAM, BusyBox's tools, the login (greetd). In every system's world. |
| `palladium-desktop` | The default system: the labwc (Wayland) desktop and its programs, the shell tools, Python, git, curl, the C compiler and everything else. This is what `usr.img` has. |
| `palladium-x11` | The X11 desktop: the X server (TinyX, `startx`), IceWM, fvwm95, XDM, xterm, the X programs (xclock, xcalc...), xfm, Tcl/Tk, the X games, DOOM, DOSBox and the NES games, and Mesa's OpenGL. Not installed by default. |

X programs still run on the labwc desktop once installed (through Xwayland): `apk add x11-apps` and `xclock` opens in labwc. Each package depends on the packages with the shared libraries its programs need, so apk installs those too.

### The repository
The repository is the files of the GitHub release named [`packages`](https://github.com/tre4surehunter9/PalladiumOS/releases/tag/packages): the index, `Packages.adb`, and the packages beside it (apk's "ndx" kind of repository: `/etc/apk/repositories` names the index). apk downloads them over HTTPS. The index and every package are signed; apk checks them with the public key in `/etc/apk/keys/palladiumos.rsa.pub`, and refuses anything else.

### How packages are made
On the build machine:
1. `tools/build-all.sh` builds the ports as before, but each one installs into a folder of its own first; the list of files it installed is kept (`target/ports/manifests`), then they go into `target/sysroot` as before. (`tools/build-all.sh --restage` runs every port again to make all the lists.)
2. `tools/make-packages.py` makes one package for each port from its files. A file belongs to the first port that installed it, even if a later one built it again (labwc rebuilt with SVG support is still in `labwc`). Dependencies come from the programs' shared libraries, plus what `tools/packages/packages.conf` adds (programs scripts start by name). A package's version is PalladiumOS's with a release number (`0.8.3-r2`), counted up when its files change (`tools/packages/versions`). Packages and the index are signed with the private key in `~/.config/palladiumos/packages.rsa`, which never goes in the repository.
3. `tools/make-packages.py --usr-img` also makes the release's `usr.img` by installing `palladium-desktop` with apk into an empty system (`target/packages/usr.img`), so apk knows what's on it.
4. `cargo run`'s system disk (and the tests') is made the same way, with every package installed (`palladium-desktop`, `palladium-x11` and the tests' own files): `tools/build-all.sh` runs `tools/make-packages.py --dev-img` after building ports, and the kernel's build copies `target/packages/dev-usr.img` to `target/usr.img` (a fresh copy each build: what you install in a `cargo run` session is gone at the next build). Without your own signing key, the packages are signed with a key made for your build, which only that disk trusts.

To boot your kernel with the release's system disk instead: `PALLADIUM_USR=target/packages/usr.img cargo run --release`.

apk is one static program (musl, OpenSSL and zlib linked in), so the same `apk` runs on PalladiumOS and on the build machine, which uses it to make the packages and the index.
