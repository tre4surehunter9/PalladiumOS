#!/usr/bin/env python3
# Copyright (c) 2026 tre4surehunter9
"""PalladiumOS's packages and their repository, for apk (apk.sh's).

    tools/make-packages.py            the packages and the signed index
    tools/make-packages.py --usr-img  ...and the release's system disk:
                                      palladium-desktop installed with them
    tools/make-packages.py --dev-img  ...and cargo run's (and the tests'):
                                      every package installed (build-all.sh
                                      makes it after building ports)

One package for each port: the files it installed (build-all.sh records
them in target/ports/manifests; their newest copies are in target/sysroot,
which is /usr). A file is the package's that installed it first (a later
port may build it again, newer: images.sh's labwc with SVG). Each package
depends on the packages whose shared libraries its programs need (found in
the files), and on what tools/packages/packages.conf adds. Two groups:
palladium-desktop (the default system) and palladium-x11 (the X11 desktop).

A package's version is PalladiumOS's with a release number (0.8.3-r2),
counted up when its files change (tools/packages/versions keeps them).
Packages and the index (Packages.adb) are signed with the private key in
~/.config/palladiumos/packages.rsa (PALLADIUM_PACKAGE_KEY), checked with
tools/packages/palladiumos.rsa.pub, which PalladiumOS has. The repository:
target/packages/repo (published as the files of a GitHub release: apk's
"ndx" repository, its packages next to its index).
"""

import configparser
import hashlib
import os
import re
import shutil
import stat
import struct
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SYSROOT = os.path.join(ROOT, "target/sysroot")
MANIFESTS = os.path.join(ROOT, "target/ports/manifests")
OUT = os.path.join(ROOT, "target/packages")
REPO = os.path.join(OUT, "repo")
CONF_DIR = os.path.join(ROOT, "tools/packages")
APK = os.path.join(ROOT, "target/ports/bin-host/apk")
KEY = os.environ.get("PALLADIUM_PACKAGE_KEY", os.path.expanduser("~/.config/palladiumos/packages.rsa"))
# Without the release key (anyone else's build): a key of this build's own,
# which only the dev system disk made here trusts.
DEV_KEY = os.path.join(OUT, "dev.rsa")
KEYS_DIR = os.path.join(OUT, "keys")
URL = "https://github.com/tre4surehunter9/PalladiumOS"


def die(msg):
    sys.exit(f"make-packages: {msg}")


def os_version():
    with open(os.path.join(ROOT, "Cargo.toml")) as f:
        return re.search(r'^version = "([^"]+)"', f.read(), re.M).group(1)


def all_ports():
    with open(os.path.join(ROOT, "tools/build-all.sh")) as f:
        return re.search(r'^ALL_PORTS="([^"]*)"', f.read(), re.M).group(1).split()


def header(port):
    """A port's description from its script's first line about it."""
    try:
        with open(os.path.join(ROOT, f"tools/ports/{port}.sh")) as f:
            line = f.read().splitlines()[2].lstrip("# ")
    except (OSError, IndexError):
        return port
    return re.split(r" for PalladiumOS|: ", line)[0].strip() or port


# ---- ELF: what a file needs and provides --------------------------------------

def elf_dynamic(path):
    """(SONAME, [NEEDED...]) of an ELF file, or None if it isn't one."""
    try:
        with open(path, "rb") as f:
            data = f.read()
    except OSError:
        return None
    if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2:
        return None
    shoff, = struct.unpack_from("<Q", data, 40)
    shentsize, shnum = struct.unpack_from("<HH", data, 58)
    sections = []
    for i in range(shnum):
        o = shoff + i * shentsize
        if o + 64 > len(data):
            return None
        kind, = struct.unpack_from("<I", data, o + 4)
        offset, size = struct.unpack_from("<QQ", data, o + 24)
        link, = struct.unpack_from("<I", data, o + 40)
        sections.append((kind, offset, size, link))
    soname, needed = None, []
    for kind, offset, size, link in sections:
        if kind != 6:  # SHT_DYNAMIC
            continue
        strtab = sections[link]
        def string(at):
            start = strtab[1] + at
            return data[start:data.index(b"\0", start)].decode(errors="replace")
        for o in range(offset, offset + size, 16):
            tag, val = struct.unpack_from("<qQ", data, o)
            if tag == 0:
                break
            if tag == 1:
                needed.append(string(val))
            elif tag == 14:
                soname = string(val)
    return soname, needed


# ---- Packages ---------------------------------------------------------------

def content_hash(root):
    h = hashlib.sha256()
    for dirpath, dirs, files in sorted(os.walk(root)):
        dirs.sort()
        for name in sorted(files + [d for d in dirs if os.path.islink(os.path.join(dirpath, d))]):
            p = os.path.join(dirpath, name)
            st = os.lstat(p)
            h.update(os.path.relpath(p, root).encode() + b"\0" + oct(st.st_mode).encode())
            if stat.S_ISLNK(st.st_mode):
                h.update(os.readlink(p).encode())
            elif stat.S_ISREG(st.st_mode):
                with open(p, "rb") as f:
                    h.update(hashlib.sha256(f.read()).digest())
    return h.hexdigest()


def copy_into(rel, dest_root):
    """target/sysroot/REL into DEST_ROOT/usr/REL (links as links)."""
    src = os.path.join(SYSROOT, rel)
    dst = os.path.join(dest_root, "usr", rel)
    if not os.path.lexists(src):
        return False
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    if os.path.islink(src):
        os.symlink(os.readlink(src), dst)
    elif os.path.isdir(src):
        os.makedirs(dst, exist_ok=True)
    else:
        try:
            os.link(src, dst)  # (no copy: the same file)
        except OSError:
            shutil.copy2(src, dst)
    return True


def signing_key():
    """The release key, or this build's own (made once); and the folder of
    public keys apk checks packages with."""
    global KEY
    os.makedirs(KEYS_DIR, exist_ok=True)
    shutil.copy(os.path.join(CONF_DIR, "palladiumos.rsa.pub"), KEYS_DIR)
    if not os.path.exists(KEY):
        if not os.path.exists(DEV_KEY):
            subprocess.run(["openssl", "genrsa", "-out", DEV_KEY, "2048"], capture_output=True, check=True)
        print(f"(no release key at {KEY}: signed with this build's own, {DEV_KEY})")
        KEY = DEV_KEY
        subprocess.run(["openssl", "rsa", "-in", DEV_KEY, "-pubout", "-out", os.path.join(KEYS_DIR, "dev.rsa.pub")],
                       capture_output=True, check=True)


def main():
    usr_img = "--usr-img" in sys.argv
    dev_img = "--dev-img" in sys.argv
    for need, what in [(APK, "apk (tools/ports/apk.sh)"), (MANIFESTS, "the ports' file lists (tools/build-all.sh --restage)")]:
        if not os.path.exists(need):
            die(f"no {what}: {need}")
    signing_key()
    version = os_version()
    conf = configparser.ConfigParser(interpolation=None, delimiters=("=",))
    conf.optionxform = str
    conf.read(os.path.join(CONF_DIR, "packages.conf"))
    ports = all_ports()

    # Who has each file: the first port that installed it (then the moves).
    owner, files = {}, {}
    for port in ports:
        path = os.path.join(MANIFESTS, f"{port}.list")
        if not os.path.exists(path):
            continue
        with open(path) as f:
            for rel in f.read().splitlines():
                # (BusyBox's links to itself give way to the real programs
                # later ports install: less, unzip...)
                if rel and (rel not in owner or owner[rel] == "busybox"):
                    owner[rel] = port
    # Packages that aren't ports: their files, named (build.rs's base).
    for sec in conf.sections():
        if sec.startswith("package "):
            for rel in conf[sec].get("files", "").split():
                if os.path.lexists(os.path.join(SYSROOT, rel)):
                    owner.setdefault(rel, sec.split(None, 1)[1])
    if conf.has_section("moves"):
        for rel, pkg in conf.items("moves"):
            if rel in owner:
                owner[rel] = pkg
    # (The manual pages' index describes every package's pages: made where
    # they're installed, by mandoc's trigger, not part of a package.)
    owner.pop("share/man/mandoc.db", None)
    for rel, pkg in owner.items():
        files.setdefault(pkg, []).append(rel)

    # Each package's files, copied out of target/sysroot.
    roots = os.path.join(OUT, "root")
    shutil.rmtree(roots, ignore_errors=True)
    provides, needs = {}, {}
    for pkg, rels in files.items():
        root = os.path.join(roots, pkg)
        os.makedirs(os.path.join(root, "usr"), exist_ok=True)
        for rel in sorted(rels):
            if not copy_into(rel, root):
                continue
            p = os.path.join(SYSROOT, rel)
            if os.path.isfile(p) and not os.path.islink(p):
                dyn = elf_dynamic(p)
                if dyn:
                    soname, needed = dyn
                    if soname:
                        provides.setdefault(soname, pkg)
                    needs.setdefault(pkg, set()).update(needed)
            # (Libraries named like their soname: a link libfoo.so.1 counts.)
            base = os.path.basename(rel)
            if re.match(r"lib.*\.so(\.\d+)*$", base):
                provides.setdefault(base, pkg)

    # Versions: counted up when a package's files change.
    versions_file = os.path.join(CONF_DIR, "versions")
    versions = {}
    if os.path.exists(versions_file):
        with open(versions_file) as f:
            for line in f:
                name, ver, digest = line.split()
                versions[name] = (ver, digest)

    def next_version(name, digest):
        old = versions.get(name)
        if old and old[1] == digest:
            return old[0]
        n = 0
        if old and old[0].startswith(version + "-r"):
            n = int(old[0].rsplit("-r", 1)[1]) + 1
        versions[name] = (f"{version}-r{n}", digest)
        return versions[name][0]

    os.makedirs(REPO, exist_ok=True)
    made, current = [], set()

    # mandoc: the index made again whenever packages add or remove pages.
    trigger = os.path.join(OUT, "mandoc.trigger")
    with open(trigger, "w") as f:
        f.write("#!/bin/sh\nmakewhatis /usr/share/man 2>/dev/null\nexit 0\n")
    extra = {"mandoc": ["--trigger", "/usr/share/man/*", "--script", f"trigger:{trigger}"]}

    def mkpkg(name, ver, root, description, license_, depends, origin):
        out = os.path.join(REPO, f"{name}-{ver}.apk")
        current.add(os.path.basename(out))
        if os.path.exists(out):
            return
        cmd = ["unshare", "-r", APK, "mkpkg", "--sign-key", KEY,
               "-I", f"name:{name}", "-I", f"version:{ver}", "-I", "arch:x86_64",
               "-I", f"description:{description}", "-I", f"license:{license_}",
               "-I", f"origin:{origin}", "-I", f"url:{URL}", "-I", f"depends:{' '.join(sorted(depends))}",
               "-F", root, "-o", out] + extra.get(name, [])
        r = subprocess.run(cmd, capture_output=True, text=True)
        if r.returncode != 0:
            die(f"{name}: {r.stderr.strip()}")
        made.append(name)

    groups = {s.split(None, 1)[1]: conf[s] for s in conf.sections() if s.startswith("group ")}
    grouped = {p for g in groups.values() for p in g.get("packages", "").split() if p != "*" and p not in groups}
    unresolved = {}
    for pkg in sorted(files):
        sec = conf[f"package {pkg}"] if conf.has_section(f"package {pkg}") else {}
        deps = set()
        for so in needs.get(pkg, ()):
            dep = provides.get(so)
            if dep is None:
                unresolved.setdefault(so, set()).add(pkg)
            elif dep != pkg:
                deps.add(dep)
        deps.update(sec.get("depends", "").split())
        root = os.path.join(roots, pkg)
        digest = content_hash(root) + " ".join(sorted(deps))
        digest = hashlib.sha256(digest.encode()).hexdigest()
        mkpkg(pkg, next_version(pkg, digest), root, sec.get("description", header(pkg)),
              sec.get("license", "see docs/third-party.md"), deps, pkg)

    # The groups: packages with nothing but dependencies.
    empty = os.path.join(roots, ".empty")
    os.makedirs(empty, exist_ok=True)
    group_members = {}
    for name, sec in groups.items():
        members = sec.get("packages", "").split()
        if "*" in members:
            members = [p for p in files if p not in grouped]
        members = [p for p in members if p in files or p in groups]
        group_members[name] = members
        digest = hashlib.sha256(" ".join(sorted(members)).encode()).hexdigest()
        mkpkg(name, next_version(name, digest), empty, sec.get("description", name), "MIT", members, name)

    with open(versions_file, "w") as f:
        for name in sorted(versions):
            f.write(f"{name} {versions[name][0]} {versions[name][1]}\n")
    # (Older versions: gone from the repository.)
    for f in os.listdir(REPO):
        if f.endswith(".apk") and f not in current:
            os.remove(os.path.join(REPO, f))
    r = subprocess.run([APK, "mkndx", "--keys-dir", KEYS_DIR, "--sign-key", KEY, "-o", os.path.join(REPO, "Packages.adb")]
                       + sorted(os.path.join(REPO, f) for f in current), capture_output=True, text=True)
    if r.returncode != 0:
        die(f"index: {r.stderr.strip()}")
    print(f"{len(current)} packages ({len(made)} new or changed: {' '.join(made) or 'none'}), {r.stdout.strip()}")
    for so, users in sorted(unresolved.items()):
        if so not in ("ld-linux-x86-64.so.2", "libm.so.6"):
            print(f"  (no package provides {so}, needed by {' '.join(sorted(users))})")
    # The system disks' world (/etc/apk/world): palladium-base, as Alpine's
    # alpine-base (its packages stay: the C library, apk, OpenRC...), and
    # every other package by name, not their groups, so `apk del htop` just
    # removes htop (a group in the world keeps every package it names).
    def members(*names):
        base = set(group_members["palladium-base"])
        out = set()
        for n in names:
            for p in group_members[n]:
                if p in groups:
                    continue  # (palladium-base: added below)
                if p not in base:
                    out.add(p)
        return ["palladium-base"] + sorted(out)
    if usr_img:
        make_usr_img(members("palladium-desktop"), os.path.join(OUT, "usr.img"), 1024)
    if dev_img:
        # Everything (the tests use the X11 desktop too, and their own files).
        make_usr_img(members(*groups), os.path.join(OUT, "dev-usr.img"), 256)


def make_usr_img(packages, img, room_mib):
    """IMG: PACKAGES installed by apk into an empty system, with ROOM_MIB
    free for more (apk's database in it: /usr/lib/apk, /usr/etc/apk;
    PalladiumOS links /lib/apk and /etc/apk there)."""
    root = img + ".root"
    shutil.rmtree(root, ignore_errors=True)
    os.makedirs(os.path.join(root, "etc/apk"))
    shutil.copytree(KEYS_DIR, os.path.join(root, "etc/apk/keys"))
    # (Without scripts: they'd run in the new system, which has no shell
    # until PalladiumOS boots it. The one there is, mandoc's, is done below.)
    r = subprocess.run(["unshare", "-r", APK, "--root", root, "--initdb", "--no-cache", "--no-scripts", "--repository",
                        os.path.join(REPO, "Packages.adb"), "add"] + packages, capture_output=True, text=True)
    if r.returncode != 0:
        die(f"installing {' '.join(packages)}: {r.stdout}{r.stderr}")
    # apk's state with the files it describes, in /usr.
    for state, dest in [("lib/apk", "usr/lib/apk"), ("etc/apk", "usr/etc/apk")]:
        src, dst = os.path.join(root, state), os.path.join(root, dest)
        os.makedirs(dst, exist_ok=True)
        for name in os.listdir(src):
            if name == "keys" and os.path.exists(os.path.join(dst, "keys")):
                # (apk's package has the release key; this build's own, if
                # it was signed with one, goes beside it.)
                for k in os.listdir(os.path.join(src, "keys")):
                    if not os.path.exists(os.path.join(dst, "keys", k)):
                        shutil.move(os.path.join(src, "keys", k), os.path.join(dst, "keys", k))
                continue
            shutil.move(os.path.join(src, name), os.path.join(dst, name))
    usr = os.path.join(root, "usr")
    if os.path.exists(os.path.join(usr, "bin/mandoc")):
        subprocess.run([os.path.join(usr, "bin/makewhatis"), os.path.join(usr, "share/man")], capture_output=True)
    used = sum(os.lstat(os.path.join(d, f)).st_size for d, _, fs in os.walk(usr) for f in fs) // 1024
    entries = sum(len(fs) + len(ds) for _, ds, fs in os.walk(usr))
    if os.path.exists(img):
        os.remove(img)
    # Room for packages (most of the file is empty: the release ships it
    # compressed), and inodes for them.
    subprocess.run(["mke2fs", "-q", "-t", "ext2", "-b", "1024", "-O", "^dir_index,^resize_inode,^ext_attr",
                    "-L", "palladium", "-N", str(entries * 3 + 32768), "-d", usr, "-F", img,
                    f"{used * 11 // 10 + room_mib * 1024}K"], check=True)
    # (Owned by root, as build.rs's system disk.)
    cmds = img + ".debugfs"
    with open(cmds, "w") as f:
        for d, ds, fs in os.walk(usr):
            for n in ds + fs:
                p = "/" + os.path.relpath(os.path.join(d, n), usr)
                f.write(f'sif "{p}" uid 0\nsif "{p}" gid 0\n')
        f.write("sif / uid 0\nsif / gid 0\n")
    subprocess.run(["debugfs", "-w", "-f", cmds, img], capture_output=True, check=True)
    shutil.rmtree(root, ignore_errors=True)
    print(f"{img}: {os.path.getsize(img) // (1 << 20)} MiB, {len(packages)} packages installed")


if __name__ == "__main__":
    main()
