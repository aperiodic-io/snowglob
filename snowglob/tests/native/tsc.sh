#!/bin/sh
# tsc.sh ROUNDS PK...: tsc on 24 small files with node of Alpine (musl) and of Debian (glibc), natively and in each PK, alternating, 4 CPUs.
# What tsc writes must be the same everywhere. Containers: xnode of npm.sh (run that first), and xnodeb (node:22-slim), made here.
cd "$(dirname "$0")"; N=$1; shift; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; export PK_SECS=50
docker inspect xnode >/dev/null 2>&1 || { echo "run npm.sh first"; exit 1; }
docker inspect xnodeb >/dev/null 2>&1 || docker run -d --name xnodeb node:22-slim sleep 1000000 >/dev/null
docker exec xnode sh -c 'rm -rf /t && mkdir /t && cd /t && cp /p/package*.json . && npm ci --offline --cache /cache --ignore-scripts --no-audit --no-fund >/dev/null 2>&1 &&
    mkdir src && for i in $(seq 24); do echo "export function f$i(a: number): number { return a * $i }" > src/f$i.ts; done' || exit 1
docker exec xnodeb rm -rf /t; docker cp -q xnode:/t "$T/t" && docker cp -q "$T/t" xnodeb:/t || exit 1
cat > "$T/r" <<'R'
cd /t; rm -rf out; t() { set -- $(cat /proc/uptime); echo "${1%.*}${1#*.}"; }
a=$(t); node node_modules/typescript/lib/tsc.js --strict --outDir out --module commonjs src/*.ts; c=$?; b=$(t)
echo "tsc $c $(((b - a) * 10)) $(cat out/*.js | md5sum | cut -c1-32)"
R
for x in xnode xnodeb; do docker cp -q "$T/r" $x:/r; done
for r in $(seq "$N"); do for x in xnode xnodeb; do
    echo "$x 0native $(docker exec $x sh /r)"; i=0
    for p in "$@"; do i=$((i + 1)); echo "$x $i:$(basename "$p") $("$p" run /proc/$(docker inspect -f '{{.State.Pid}}' $x)/root 4 -- sh /r 2>&1 | grep -a '^tsc ')"; done
done; done > "$T/out"
python3 - "$T/out" "$N" <<'P'
import statistics as st, sys
d, sums, bad, n = {}, set(), 0, int(sys.argv[2])
for l in open(sys.argv[1]):
    f = l.split()
    if len(f) != 6 or f[3] != "0": bad += 1; print("WRONG", l.strip()); continue
    d.setdefault(f[0], {}).setdefault(f[1], []).append(int(f[4])); sums.add(f[5])
for x, v in d.items():
    for k, t in v.items(): print(f"{'musl' if x == 'xnode' else 'glibc':6} {k:14} {st.median(t):6.0f} ms ({min(t)} to {max(t)}), {st.median(a / b for a, b in zip(t, v['0native'])):.2f} of native")
bad += len(sums) != 1
print("WRONG" if bad else "ok", "tsc:", bad, "failed, missing or different"); sys.exit(bad > 0)
P
