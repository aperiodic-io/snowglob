#!/bin/sh
# npm.sh PK [ROUNDS]: npm ci of about 640 packages, tsc, jest, webpack and 40 programs at once, natively and in pk with 4 GB, 1 GB, and 1 GB without
# the limit on mappings, alternating. Makes the container xnode (node:22-alpine) if it is missing; npm must reach its registry the first time.
cd "$(dirname "$0")"; PK=$(realpath "$1"); N=${2:-5}; T=$(mktemp -d); trap 'rm -rf "$T"' EXIT; export PK_SECS=110
if ! docker inspect xnode >/dev/null 2>&1; then
    cp guest/npm.json "$T/package.json"; (cd "$T" && npm install --package-lock-only --ignore-scripts --no-audit --no-fund &&
        npm ci --ignore-scripts --no-audit --no-fund --cache "$T/cache" --libc musl --os linux --cpu x64) >/dev/null 2>&1 || exit 1
    docker run -d --name xnode node:22-alpine sleep 1000000 >/dev/null; docker exec xnode mkdir -p /p
    for f in package.json package-lock.json; do docker cp -q "$T/$f" xnode:/p/; done; docker cp -q "$T/cache" xnode:/cache
fi
docker cp -q guest/npm.sh xnode:/n.sh; R=/proc/$(docker inspect -f '{{.State.Pid}}' xnode)/root
for r in $(seq "$N"); do docker exec xnode sh /n.sh | sed "s/^/native /"; for v in PK_MB=4096 PK_MB=1024 "PK_MB=1024 PK_WEIGHTLESS=1"; do
    env $v "$PK" run "$R" 4 -- sh /n.sh 2>&1 | grep -a "^[a-z]* [0-9]* [0-9]* ms" | sed "s/^/$(echo "$v" | tr ' ' ,) /"; done; done > "$T/out"
python3 - "$T/out" "$N" <<'P'
import statistics as st, sys
d, bad, n = {}, 0, int(sys.argv[2])
for l in open(sys.argv[1]):
    v, k, c, t = l.split()[:4]; bad += c != "0"; d.setdefault(k, {}).setdefault(v, []).append(int(t))
for k, x in d.items():
    for v, t in x.items(): print(f"{k:8} {v:32} {st.median(t):6.0f} ms ({min(t)} to {max(t)})"); bad += len(t) != n
print("WRONG" if bad or len(d) != 5 else "ok", bad, "failed or missing"); sys.exit(bad > 0)
P
