#!/usr/bin/env bash
# Whether the functions that were made for the proofs cost time: cost.sh OLD-PK NEW-PK [ROUNDS]. Two builds of `pk`
# (cargo build --release -p pk --features native), alternating, on a machine with nothing else to do.
set -eu
here=$(dirname "$(readlink -f "$0")") w=$(mktemp -d); trap 'rm -rf "$w"' EXIT; ulimit -c 0
mkdir -p "$w/root/bin" "$w/root/tmp" "$w/root/dev" "$w/root/proc"; gcc -O2 -static -o "$w/root/bin/stops" "$here/stops.c"
for i in $(seq "${3:-9}"); do for s in old new; do
    [ $s = old ] && p=$1 || p=$2
    echo "$s $(env -i PATH="$PATH" "$p" run "$w/root" 1 -- /bin/stops 40000 | grep -E '^[0-9]+ [0-9]+ 0$')" | tee -a "$w/all" >&2; done; done
python3 -I - "$w/all" <<'P'
import sys
from statistics import median
r = [l.split() for l in open(sys.argv[1])]
for i, what in (1, "a call that we answer"), (2, "a first write to a page"):
    v = {s: sorted(int(x[i]) for x in r if x[0] == s) for s in ("old", "new")}
    m = {s: median(x) for s, x in v.items()}
    print(f"{what}: old {m['old']:.0f} ns ({v['old'][0]} to {v['old'][-1]}), new {m['new']:.0f} ns ({v['new'][0]} to {v['new'][-1]}), {100 * (m['new'] / m['old'] - 1):+.1f} %")
P
