#!/bin/sh
# Copyright (c) 2026 tre4surehunter9
# Make tests/fixtures/xfs.img.gz, the XFS disk the usermode tests mount
# (/dev/vdd), with Linux's mkfs.xfs (xfsprogs; no root needed: a protofile
# fills it). It has each of XFS's formats the driver (src/xfs.rs) reads:
# directories in the inode (/), in one block (/block), with a leaf (/leaf)
# and a B+tree (/node); a file in extents (big.bin); symlinks in the inode
# (short) and in a block of their own (long).
#   tools/make-xfs-fixture.sh [MKFS.XFS]
set -e
MKFS=${1:-mkfs.xfs}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
printf 'hello from xfs\n' > "$W/hello.txt"
: > "$W/empty"
python3 -c "
import sys
open(sys.argv[1], 'wb').write(b''.join(('%08d line of the big file\n' % i).encode() for i in range(40000)))
" "$W/big.bin"
{
    echo /dev/null; echo "0 0"; echo "d--755 0 0"
    echo "hello.txt ---644 0 0 $W/hello.txt"
    echo "big.bin ---644 1000 1000 $W/big.bin"
    echo "empty ---600 0 0 $W/empty"
    echo "short l--777 0 0 hello.txt"
    echo "long l--777 0 0 $(python3 -c "print('/'.join(['y' * 99] * 10))")"
    echo "block d--755 0 0"; for i in $(seq 1 60); do echo " f$i ---644 0 0 $W/hello.txt"; done; echo " \$"
    echo "leaf d--755 0 0"; for i in $(seq 1 400); do echo " entry-number-$i ---644 0 0 $W/empty"; done; echo " \$"
    echo "node d--755 0 0"; for i in $(seq 1 4000); do echo " a-rather-long-file-name-number-$i ---644 0 0 $W/empty"; done; echo " \$"
    echo "\$"
} > "$W/proto"
truncate -s 300M "$W/xfs.img"
"$MKFS" -f -q -L pxfs-test -p "$W/proto" "$W/xfs.img"
mkdir -p "$ROOT/tests/fixtures"
gzip -9 -c "$W/xfs.img" > "$ROOT/tests/fixtures/xfs.img.gz"
echo "tests/fixtures/xfs.img.gz made"
