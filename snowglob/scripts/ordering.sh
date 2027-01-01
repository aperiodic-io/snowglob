#!/usr/bin/env bash
# Model-check the memory ordering of the page reference counts, the cold pages and the table of measured CPUs (see
# scripts/ordering/src/main.rs).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
has() {
    local src=$SNOWGLOB/crates/$1; shift
    for want in "$@"; do
        grep -qF "$want" "$src" || { echo "ordering: $src no longer has '$want': update the model"; exit 1; }
    done
}
has flake/src/slab.rs 'self.rc(i).store(1, Relaxed)' 'self.rc(i).fetch_add(1, Relaxed)' 'self.rc(i).load(Acquire) == 1' \
    'self.rc(i).fetch_sub(1, AcqRel) == 1'
has flake/src/cold.rs 'COLD.load(Acquire) != 0 && bits()[i as usize / 64].load(Acquire)' \
    'bits()[i as usize / 64].fetch_and(!(1 << (i % 64)), Release);' 'COLD.fetch_sub(1, Release);'
has flurry/src/watchdog.rs 'KNOWN[c / 64].fetch_or(1 << (c % 64), Release);' 'KNOWN[c / 64].load(Acquire) & 1 << (c % 64)' \
    'std::array::from_fn(|i| KNOWN[i].load(Acquire))'
cd "$SNOWGLOB/scripts/ordering"
cargo run -q --release --target-dir "$SNOWGLOB/target/ordering"
