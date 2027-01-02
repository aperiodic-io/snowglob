#!/bin/sh
# The control of the fuzz targets: a fault planted in `wal::unframe` behind the switch PK_FUZZ_WAL
# (only in a build with the feature `hostile`) reads the record's length without its bound and
# indexes the input with it, which panics on a record that names more bytes than the input holds.
# The target `storage_wal` must find it; without the switch the same input is refused, and the
# target stays quiet. Usage: ./planted.sh
set -e
cd "$(dirname "$0")"
ulimit -c 0

echo "== build with the feature hostile =="
cargo build --locked --release --features hostile -p fuzz-targets --bin storage_wal

echo "== the input: a record header that names 4 GiB, with no body =="
python3 -c "
import struct
# len = 0xFFFFFFFF (4 GiB), crc = 0, no body: the fault indexes past the end of the input.
print(struct.pack('<II', 0xFFFFFFFF, 0).decode('latin-1'), end='')
" > /tmp/fuzz-planted.bin
wc -c /tmp/fuzz-planted.bin

echo "== without the switch: refused, no crash =="
env -u PK_FUZZ_WAL ./target/release/storage_wal -runs=1 /tmp/fuzz-planted.bin 2>&1 | tail -2 || {
    echo "FAILED: the target crashed without the switch"
    exit 1
}

echo "== with the switch PK_FUZZ_WAL=1: the bound is gone, the target must crash =="
if PK_FUZZ_WAL=1 ./target/release/storage_wal -runs=1 /tmp/fuzz-planted.bin > /tmp/fuzz-planted.log 2>&1; then
    echo "FAILED: the target did not find the planted fault"
    tail -5 /tmp/fuzz-planted.log
    exit 1
fi
grep -q "panicked\|index out of bounds\|range end\|SEGV\|deadly signal\|ERROR" /tmp/fuzz-planted.log \
    && echo "OK: the target found the planted fault" \
    || { echo "FAILED: the target crashed, but not on the planted fault:"; tail -10 /tmp/fuzz-planted.log; exit 1; }

echo "== rebuild without hostile, so the next run is of the shipped code =="
cargo build --locked --release -p fuzz-targets --bin storage_wal
