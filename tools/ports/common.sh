# Copyright (c) 2026 tre4surehunter9
# Shared helpers for tools/ports/*.sh: download a pinned, checksum-verified
# source tarball and build it with palladium-cc (see tools/build-musl.sh).
# Programs are installed into target/ports/bin, which build.rs puts in /bin.
set -eu

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
PCC="$ROOT/target/musl/bin/palladium-cc"
PORTS="$ROOT/target/ports"
BIN="$PORTS/bin"
mkdir -p "$PORTS/src" "$BIN"
# Sources are unpacked inside the PalladiumOS repository: don't let their
# build scripts find *its* git history (MicroPython took its version
# from `git describe`).
GIT_CEILING_DIRECTORIES="$PORTS/src"
export GIT_CEILING_DIRECTORIES

if [ ! -x "$PCC" ]; then
    echo "palladium-cc not found: run tools/build-musl.sh first" >&2
    exit 1
fi

# fetch NAME-VERSION URL SHA256: download (once), verify, unpack fresh into
# $PORTS/src/NAME-VERSION, and cd there.
fetch() {
    dir=$1 url=$2 sum=$3
    case $url in
        *.tar.xz) tarball="$PORTS/src/$dir.tar.xz" ;;
        *.tar.bz2) tarball="$PORTS/src/$dir.tar.bz2" ;;
        *) tarball="$PORTS/src/$dir.tar.gz" ;;
    esac
    if [ ! -f "$tarball" ]; then
        echo "Downloading $url"
        curl -fL --proto '=https' -o "$tarball.part" "$url"
        mv "$tarball.part" "$tarball"
    fi
    echo "$sum  $tarball" | sha256sum -c -
    rm -rf "$PORTS/src/$dir"
    tar -xf "$tarball" -C "$PORTS/src"
    cd "$PORTS/src/$dir"
}

# fetch_git NAME URL COMMIT: clone (once) and check out exactly COMMIT (git
# verifies the content by its hash), into a fresh $PORTS/src/NAME.
fetch_git() {
    dir=$1 url=$2 commit=$3
    mirror="$PORTS/src/$dir.git"
    if [ ! -d "$mirror" ]; then
        echo "Cloning $url"
        git clone -q --bare "$url" "$mirror"
    fi
    if ! git -C "$mirror" cat-file -e "$commit^{commit}" 2>/dev/null; then
        git -C "$mirror" fetch -q origin '+refs/heads/*:refs/heads/*'
    fi
    rm -rf "$PORTS/src/$dir"
    git clone -q "$mirror" "$PORTS/src/$dir"
    cd "$PORTS/src/$dir"
    git -c advice.detachedHead=false checkout -q "$commit"
    echo "$dir at $(git rev-parse HEAD)"
}

# The files that go on the system disk, mounted at /usr in PalladiumOS
# (build.rs makes target/usr.img from it).
# (build-all.sh points it at a fresh folder for each port: the files a
# port installs are its package; it merges them into target/sysroot.)
SYSROOT="${SYSROOT:-$ROOT/target/sysroot}"

# linux_headers: Linux's userspace headers (linux/, asm/, asm-generic/, mtd/,
# drm/), which musl doesn't ship: the host's sanitized copy
# (linux-api-headers), kept apart from musl's own headers. Prints the
# directory to pass with -isystem.
linux_headers() {
    khdr="$PORTS/linux-headers"
    rm -rf "$khdr" && mkdir -p "$khdr"
    cp -r /usr/include/linux /usr/include/asm /usr/include/asm-generic /usr/include/drm /usr/include/mtd "$khdr/"
    echo "$khdr"
}

# meson_host_tools: Meson and Ninja (and the pure-Python modules Mesa's
# generators need: Mako, MarkupSafe, PyYAML, packaging) in
# target/ports/host, for the builds on this machine; puts them first in
# PATH and PYTHONPATH. (Used by mesa.sh and weston.sh.)
meson_host_tools() {
    HOST="$PORTS/host"
    PY="$HOST/python"
    mkdir -p "$HOST/bin" "$PY"
    wheel() { # wheel FILE URL SHA256: a pure-Python wheel, unpacked into $PY
        f="$PORTS/src/$1"
        if [ ! -f "$f" ]; then
            curl -fL --proto '=https' -o "$f.part" "$2"
            mv "$f.part" "$f"
        fi
        echo "$3  $f" | sha256sum -c -
        python3 -I -m zipfile -e "$f" "$PY"
    }
    wheel meson-1.12.1-py3-none-any.whl \
        https://files.pythonhosted.org/packages/57/99/36cd25f9598eef70db97577440a70a360af505f6f01c2338a18d1556079c/meson-1.12.1-py3-none-any.whl \
        930bc7542cbd9f57009e182fd014eba48cf1a0180a7b9006d2d32d8f168d8b02
    wheel mako-1.4.3-py3-none-any.whl \
        https://files.pythonhosted.org/packages/6d/a0/053d6af3e8f871e0073b4a36732d9e65be77a72e5434c31b94f6af78a6bb/mako-1.4.3-py3-none-any.whl \
        723296007c870bfd6b3f0c3230dba7198096e5269297ebf5e4eff9e7ffa39d4f
    wheel packaging-26.3-py3-none-any.whl \
        https://files.pythonhosted.org/packages/63/34/ba1c580383c9eada3711951fef0795c80b829a078d72188184bcab9dd527/packaging-26.3-py3-none-any.whl \
        d7193f7c8e4e93f444fde0262bf90af30e16fa0ad0ad44cb553c87339b23cd1c
    # (MarkupSafe and PyYAML: their pure-Python packages, from the source releases.)
    fetch markupsafe-3.0.4 \
        https://files.pythonhosted.org/packages/38/9b/e422a865e1d5d57d0e509b4e0bf1c1a70a7f6382c29a5aa428df994c8bc8/markupsafe-3.0.4.tar.gz \
        2e9ad7dd851bf45fab9f75cbff4cb493fee9979e8d8c7c9c3ee119022518edd6
    rm -rf "$PY/markupsafe" && cp -r src/markupsafe "$PY/"
    fetch pyyaml-6.0.3 \
        https://files.pythonhosted.org/packages/05/8e/961c0007c59b8dd7729d542c61a4d537767a59645b82a0b521206e1e25c2/pyyaml-6.0.3.tar.gz \
        d76623373421df22fb4cf8817020cbb7ef15c725b9d5e45f17e189bfc384190f
    rm -rf "$PY/yaml" && cp -r lib/yaml "$PY/"
    # Ninja 1.13.2 (GitHub's tarball of the tag; Arch's checksum).
    fetch ninja-1.13.2 https://github.com/ninja-build/ninja/archive/refs/tags/v1.13.2.tar.gz \
        974d6b2f4eeefa25625d34da3cb36bdcebe7fbce40f4c16ac0835fd1c0cbae17
    if [ ! -x "$HOST/bin/ninja" ]; then
        python3 -I configure.py --bootstrap >bootstrap.log 2>&1 || { tail -20 bootstrap.log; exit 1; }
        install -m 755 ninja "$HOST/bin/ninja"
    fi
    # (A script file: Meson runs itself again by its own path.)
    cat >"$HOST/bin/meson" <<EOF
#!/usr/bin/env python3
import sys
sys.path.insert(0, "$PY")
from mesonbuild.mesonmain import main
sys.exit(main())
EOF
    chmod +x "$HOST/bin/meson"
    PATH="$HOST/bin:$PATH"
    PYTHONPATH="$PY"
    export PATH PYTHONPATH
    cd "$ROOT"
}
