#!/bin/sh
# gettime.sh ROUNDS PK...: what clock_gettime costs a guest through our vDSO, and getppid, which enters the guest again through
# `Go::load` each time, in each PK in turn, ROUNDS times, 1 CPU: as the host is
# (mode 1 where the CPU has RDTSCP) and with PK_CLAMP=1, as if its counters differed (mode 2). p50 and p99 of batches of calls, the
# medians over the rounds. Every read must be at least the one before it. Needs gcc; no containers. Compare builds of one kind:
# PK_CLAMP needs --features hostile.
cd "$(dirname "$0")" || exit; N=$1; shift; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; export PK_SECS=50
mkdir -p "$T/root/tmp" && gcc -O2 -static guest/gettime.c -o "$T/root/gettime" || exit 1
# Mode 2 only where the build reads PK_CLAMP (--features hostile); elsewhere it is said to be not run.
hostile() { ! env PK_CLAMP=1 "$1" run "$T/root" 1 -- /gettime 2>&1 | grep -q 'only a build with --features hostile'; }
for p in "$@"; do hostile "$p" || echo "not run: mode 2 in $p, a build without --features hostile"; done
for _ in $(seq "$N"); do for clamp in 0 1; do i=0; for p in "$@"; do i=$((i + 1))
    if [ $clamp = 1 ]; then hostile "$p" || continue; c=PK_CLAMP=1; else c=MODE=1; fi
    env "$c" "$p" run "$T/root" 1 -- /gettime 2>&1 | grep -a -e ' gettime ' -e ' getppid ' | sed "s|^|$clamp $i:$(basename "$p") |"
done; done; done > "$T/out"
python3 -I - "$T/out" <<'P'
import statistics as st, sys
d, bad = {}, 0
for l in open(sys.argv[1]):
    f = l.split()
    if len(f) != 7 or f[2] != "ok": bad += 1; print("WRONG", l.strip()); continue
    d.setdefault((f[3], f[0], f[1]), []).append((float(f[4]), float(f[5])))
for (what, clamp, pk), v in sorted(d.items()):
    print(f"{what:8} mode {'2 (PK_CLAMP=1)' if clamp == '1' else '1 (as the host is)'} {pk:12} p50 {st.median(x[0] for x in v):.2f} ns, p99 {st.median(x[1] for x in v):.2f} ns ({len(v)} rounds)")
bad += any(len(v) != len(next(iter(d.values()))) for v in d.values())
print("WRONG" if bad else "ok", "gettime:", bad, "failed or missing"); sys.exit(bad > 0)
P
