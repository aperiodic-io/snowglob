#!/usr/bin/env bash
# Model-check the memory ordering of the page reference counts (see scripts/ordering/src/main.rs).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
src=$SNOWGLOB/crates/flake/src/slab.rs
for want in 'self.rc(i).store(1, Relaxed)' 'self.rc(i).fetch_add(1, Relaxed)' 'self.rc(i).load(Acquire) == 1' 'self.rc(i).fetch_sub(1, AcqRel) == 1'; do
    grep -qF "$want" "$src" || { echo "ordering: slab.rs no longer has '$want': update the model"; exit 1; }
done
cd "$SNOWGLOB/scripts/ordering"
cargo run -q --release --target-dir "$SNOWGLOB/target/ordering"
