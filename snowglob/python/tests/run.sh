#!/bin/sh
# Compare the programs in programs.txt, or whatever the arguments say (see ../compare/src/main.rs).
# The kernel's own test of the patch: cd ../kernel-tree && cargo test --release -p snowglob-crystal --test abi frozen
set -eu
cd "$(dirname "$0")/.."
[ -d template/site ] || template/prepare.sh
if [ ! -d kernel-tree ] || [ kernel.patch -nt kernel-tree ]; then
    rm -rf kernel-tree
    mkdir kernel-tree
    cp -r ../crates ../Cargo.toml ../Cargo.lock kernel-tree/
    patch -s -p2 -d kernel-tree < kernel.patch
fi
[ -f compare/Cargo.lock ] || cp ../Cargo.lock compare/
cd compare
cargo build --release -q
if [ $# = 0 ]; then
    set -- same=../tests/programs.txt
fi
exec "${CARGO_TARGET_DIR:-target}/release/compare" ../template/template.toml setup=../tests/setup.sh "$@"
