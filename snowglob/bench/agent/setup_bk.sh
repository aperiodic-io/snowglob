#!/bin/sh
# Builds .cache/bk-adapter: the common base of the native-execution prototype (snowglob/arch/base).
# setup_bk.sh DIR: DIR is that directory in a checkout; its build/ is made anew. Then: ./real.py run .cache/bk-adapter
set -e
here=$(cd "$(dirname "$0")" && pwd); cd "$1"
NOBUILD=1 ./mk.sh; cd build
ln -sfn "$here/bk" bk-adapter; sed -i '/^members/s/\]/, "bk-adapter"]/' Cargo.toml
cargo build --release -p bk-adapter
cp target/release/bk-adapter "$here/.cache/bk-adapter"
