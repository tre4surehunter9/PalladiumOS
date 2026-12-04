#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Make src/fonts/terminus-box.bin: the console's line drawing, corners
# (rounded too), double and heavy lines, blocks and shades, from the
# Terminus font (ter-u16n.bdf, 8x16; SIL Open Font License: its OFL.TXT is
# src/fonts/OFL-Terminus.txt). 16 bytes a glyph (a row each, the leftmost
# pixel the top bit), in the order vga_buffer.rs's BOX_CHARS lists them.
#   tools/make-console-glyphs.sh [terminus-font-4.49.1.tar.gz]
set -e
ROOT=$(cd "$(dirname "$0")/.." && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
TB=${1:-}
if [ -z "$TB" ]; then
    TB="$W/terminus-font-4.49.1.tar.gz"
    curl -fL --proto '=https' -o "$TB" https://downloads.sourceforge.net/project/terminus-font/terminus-font-4.49/terminus-font-4.49.1.tar.gz
fi
# (Its SHA-512 is the one Alpine's font-terminus pins.)
echo "2e3a99960c459a453b5879bebbebeb653f0a22060177bf75c67bbeb7d32cfe1acce9e74a88fdc42e299b6dc402e0708552487abd26e80e985c7d6059b0d445a8  $TB" | sha512sum -c -
tar -xzf "$TB" -C "$W"
python3 -I - "$W/terminus-font-4.49.1/ter-u16n.bdf" "$ROOT/src/fonts/terminus-box.bin" <<'PY'
import sys
# The same order as BOX_CHARS in src/vga_buffer.rs.
chars = [0x2588, 0x2500, 0x2502, 0x250c, 0x2510, 0x2514, 0x2518, 0x251c, 0x2524, 0x252c, 0x2534, 0x253c,
         0x256d, 0x256e, 0x256f, 0x2570, 0x2550, 0x2551, 0x2554, 0x2557, 0x255a, 0x255d, 0x2501, 0x2503,
         0x2580, 0x2584, 0x258c, 0x2590, 0x2591, 0x2592, 0x2593]
glyphs, enc, rows, inbm = {}, None, [], False
for line in open(sys.argv[1]):
    w = line.split()
    if not w:
        continue
    if w[0] == "ENCODING":
        enc = int(w[1])
    elif w[0] == "BBX" and (w[1], w[2]) != ("8", "16"):
        enc = None  # (every Terminus 16 glyph is a whole 8x16 cell)
    elif w[0] == "BITMAP":
        rows, inbm = [], True
    elif w[0] == "ENDCHAR":
        if enc is not None and len(rows) == 16:
            glyphs[enc] = bytes(rows)
        inbm = False
    elif inbm:
        rows.append(int(w[0], 16))
missing = [hex(c) for c in chars if c not in glyphs]
if missing:
    sys.exit("not in the font: " + " ".join(missing))
open(sys.argv[2], "wb").write(b"".join(glyphs[c] for c in chars))
print(f"{len(chars)} glyphs, {16 * len(chars)} bytes")
PY
cp "$W/terminus-font-4.49.1/OFL.TXT" "$ROOT/src/fonts/OFL-Terminus.txt"
