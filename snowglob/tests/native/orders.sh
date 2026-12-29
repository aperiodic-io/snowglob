#!/bin/sh
# orders.sh PK [ROUNDS]: what the fair run queue costs: the same programs in turn (PK_FIFO=1) and with it, alternating, medians. Nothing else may run.
# Needs the containers xcc, xpy and xpg, see guest/setup.sh. Wrong sums of Postgres and failed programs are counted.
cd "$(dirname "$0")"; PK=$(realpath "$1"); N=${2:-7}; T=$(mktemp); trap 'rm -f $T' EXIT; export PK_SECS=60
r() { echo /proc/$(docker inspect -f '{{.State.Pid}}' "$1")/root; }; docker cp -q guest/bank.sh xpg:/bank.sh
for i in $(seq "$N"); do for f in 1 0; do export PK_FIFO=$f
    t() { n=$1; shift; a=$(date +%s%N); o=$("$@" 2>&1); b=$(date +%s%N); echo "$n|$f|$(((b-a)/1000000))|$(echo "$o" | grep -a "^read \|^made 0\|passed\|^ok" | tr '\n' ' ')" >> "$T"; }
    t make "$PK" run "$(r xcc)" 4 -- sh -c 'rm -rf /tmp/w; cp -r /work /tmp/w; cd /tmp/w; for i in 1 2 3; do make clean >/dev/null 2>&1; rm -f *.o prog; make -j4 >/dev/null || exit 1; done; ./prog >/dev/null; echo made $?'
    t pytest "$PK" run "$(r xpy)" 4 -- sh -c 'cd /work && exec python3 -m pytest -q -n 4 -p no:cacheprovider'
    t short "$PK" run "$(r xcc)" 4 -- sh -c 'i=0; while [ $i -lt 1000 ]; do /bin/true; i=$((i+1)); done; echo made 0'
    for c in 4 32; do t pg$c env PK_UID=70 "$PK" run "$(r xpg)" 4 -- sh /bank.sh $c 3 4 128MB; done
    t pg200 env PK_UID=70 PK_MB=1536 "$PK" run "$(r xpg)" 4 -- sh /bank.sh 200 4 10 256MB
done; done
python3 - "$T" <<'P'
import re, statistics as st, sys
d, bad = {}, 0
for l in open(sys.argv[1]):
    n, f, ms, o = l.rstrip("\n").split("|"); m = re.search(r"read (\d+) write (\d+) right t", o); bad += not (m if n[:2] == "pg" else o)
    for k, v in ([(n + " reads/s", int(m[1])), (n + " writes/s", int(m[2]))] if m else [] if n[:2] == "pg" else [(n + " ms", int(ms))]): d.setdefault(k, {}).setdefault(f, []).append(v)
for k, v in d.items():
    a, b = st.median(v["1"]), st.median(v["0"]); print(f"{k:16} in turn {a:8.0f} ({min(v['1'])} to {max(v['1'])}), fair {b:8.0f} ({min(v['0'])} to {max(v['0'])}), {100 * (b - a) / a:+.1f}%")
print("WRONG" if bad else "ok", bad, "runs ended badly"); sys.exit(bad > 0)
P
