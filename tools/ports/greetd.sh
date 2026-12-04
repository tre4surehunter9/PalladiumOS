#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# greetd for PalladiumOS: tools/ports/greetd.sh -> /usr/sbin/greetd, the
# login daemon: it runs a greeter (a login screen) as the `greeter` account,
# checks the account and password the greeter sends it through PAM
# (pam.sh), and starts the session asked for as that user: an X session, a
# Wayland one (Weston, labwc), or a shell. With tuigreet, the greeter that
# lists the sessions to pick from, and agreety, greetd's plain one. Settings: /etc/greetd/config.toml. OpenRC's `display` service
# starts it (DISPLAY_MANAGER="greetd").
# In Rust: built with rustup's stable toolchain for musl, linked
# dynamically against PalladiumOS's musl and libpam (as Alpine builds it).
. "$(dirname "$0")/common.sh"

PAMR="$PORTS/pam/root"
[ -f "$PAMR/usr/lib/libpam.so" ] || { echo "Linux-PAM isn't built: run tools/ports/pam.sh first" >&2; exit 1; }
CC_DYN="$ROOT/target/musl/bin/palladium-cc-dyn"
CARGO="$HOME/.cargo/bin/cargo"
RUSTUP="$HOME/.cargo/bin/rustup"
[ -x "$RUSTUP" ] || { echo "greetd needs rustup (https://rustup.rs)" >&2; exit 1; }
"$RUSTUP" toolchain install stable --profile minimal >/dev/null 2>&1
"$RUSTUP" target add x86_64-unknown-linux-musl --toolchain stable >/dev/null 2>&1 ||
    { echo "couldn't add the musl target to rustup's stable toolchain" >&2; exit 1; }

# greetd 0.10.3 (sr.ht's archive of the tag): its SHA-512 is the one
# Alpine's greetd pins. Its crates: checked against Cargo.lock (--locked).
fetch greetd-0.10.3 https://git.sr.ht/~kennylevinsen/greetd/archive/0.10.3.tar.gz \
    ee5cb70e0add4ca9c9fe57e47581ab0002d44c07743fb5492469f3b570db640b
export CARGO_HOME="$PORTS/cargo-home"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="$CC_DYN"
# Dynamic (not musl's usual static), against PalladiumOS's own crt files and
# libc.so, and libpam.
# Rust's std on dynamic musl links GCC's unwinder, libgcc_s.so.1, which
# isn't on PalladiumOS (this machine's is built for glibc): LLVM's
# libunwind, which Rust's musl target ships, takes its place, linked in (a
# libgcc_s.a found first: the linker takes it instead of the .so).
UNW="$(dirname "$("$RUSTUP" which --toolchain stable rustc)")/../lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained/libunwind.a"
[ -f "$UNW" ] || { echo "Rust's musl libunwind.a isn't there: $UNW" >&2; exit 1; }
mkdir -p unwind && cp "$UNW" unwind/libgcc_s.a
export RUSTFLAGS="-C target-feature=-crt-static -C link-self-contained=no -L $PWD/unwind -L $PAMR/usr/lib"
"$CARGO" +stable build --release --locked --target x86_64-unknown-linux-musl -p greetd -p agreety >build.log 2>&1 ||
    { grep -B2 -A12 "error" build.log | head -60; exit 1; }
OUT=target/x86_64-unknown-linux-musl/release
GREETD_SRC="$PWD"

# tuigreet 0.11.1 (GitHub's archive of the tag): its SHA-512 is the one
# Alpine's greetd-tuigreet pins. A greeter for the console: the time, a
# login and a password, and a list of the sessions there are to start (X's
# and Wayland's). Built with stable Rust (it names a nightly of its own).
fetch tuigreet-0.11.1 https://github.com/apognu/tuigreet/archive/0.11.1/tuigreet-0.11.1.tar.gz \
    7d643ba224c40c6a63f9462a826630543071aea08e732ccd2e880bcd80d939e8
"$CARGO" +stable build --release --locked --target x86_64-unknown-linux-musl -p tuigreet >build.log 2>&1 ||
    { grep -B2 -A12 "error" build.log | head -60; exit 1; }
TUIGREET="$PWD/target/x86_64-unknown-linux-musl/release/tuigreet"
cd "$GREETD_SRC"

mkdir -p "$SYSROOT/sbin" "$SYSROOT/bin" "$SYSROOT/share/greetd" "$SYSROOT/share/man/man1" "$SYSROOT/share/man/man5"
install -m 755 -s "$OUT/greetd" "$SYSROOT/sbin/greetd"
install -m 755 -s "$OUT/agreety" "$SYSROOT/bin/agreety"
install -m 755 -s "$TUIGREET" "$SYSROOT/bin/tuigreet"
# PalladiumOS's settings (the template /etc/greetd starts from) and the
# session chooser's lists.
install -m 644 "$ROOT/tools/ports/greetd/config.toml" "$SYSROOT/share/greetd/config.toml"
# The sessions there are to pick from (the standard lists greeters read).
for kind in xsessions wayland-sessions; do
    mkdir -p "$SYSROOT/share/$kind"
    install -m 644 "$ROOT"/tools/ports/greetd/$kind/*.desktop "$SYSROOT/share/$kind/"
done
echo "greetd installed in $SYSROOT"
