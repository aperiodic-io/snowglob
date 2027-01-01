#!/usr/bin/env bash
# Model-check the memory ordering of the page reference counts, the cold pages, the table of measured CPUs and the clock page, with one writer and two (see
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
# These lines in this order, each after the one before.
in_order() {
    local src=$SNOWGLOB/crates/$1; shift
    python3 -I - "$src" "$@" <<'PY' || { echo "ordering: $src no longer has these lines in this order: $*: update the model"; exit 1; }
import sys
lines, at = [l.strip() for l in open(sys.argv[1])], 0
for want in sys.argv[2:]:
    at = next((i + 1 for i in range(at, len(lines)) if want in lines[i]), None)
    if at is None:
        sys.exit(1)
PY
}
in_order flurry/src/watchdog.rs 'OFF[c].store(off, Relaxed);' 'SKEWED.store(true, Relaxed);' 'KNOWN[c / 64].fetch_or(1 << (c % 64), Release);'
in_order crystal/src/vdso/amd64.c '*m=CTL[3];' 'bit=*m&&c<CPUS?CTL[32+c/64]>>(c%64)&1:0;o=bit?CTL[96+c]:0;' \
    '}while(z!=CTL[1]||b!=CTL[0]||r!=CTL[2]||*m!=CTL[3]);'
in_order flurry/src/native.rs 'let (n, known, off) = table();' 'page.atomic(280).fetch_max(mode(), Relaxed);' 'if page.word(288) < n {' \
    '.filter(|(c, _)| known[c / 64] >> (c % 64) & 1 != 0)' 'page.atomic(512 + 8 * i).fetch_or(*k, Release);' \
    'page.atomic(288).fetch_max(n, Relaxed);'
cd "$SNOWGLOB/scripts/ordering"
cargo run -q --release --target-dir "$SNOWGLOB/target/ordering"
