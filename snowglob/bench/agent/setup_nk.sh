#!/bin/sh
# Builds .cache/nk-adapter: the set `real` on the native-execution prototype (fde3e91, snowglob/arch/native).
# setup_nk.sh DIR: DIR is that directory in a checkout of the branch; its build/ is made anew. Then: ./real.py run .cache/nk-adapter --quick
set -e
here=$(cd "$(dirname "$0")" && pwd); cd "$1"
./mk.sh 2>/dev/null || true  # ends early when its patch does not apply
cd build
# mk.sh ignores a patch that does not apply. Two hunks repeat what its own `sed` has done to these files, which rejects all of it.
[ -e crates/flurry/src/native.rs ] || grep -q 'src/native.rs' crates/flurry/src/lib.rs || git apply --exclude=crates/fs/Cargo.toml --exclude=crates/crystal/Cargo.toml ../kernel.patch
ln -sfn "$here/nk" nk-adapter; sed -i 's/"nk"\]/"nk", "nk-adapter"]/' Cargo.toml
cargo build --release -p nk-adapter
cp target/release/nk-adapter "$here/.cache/nk-adapter"
