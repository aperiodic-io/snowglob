#!/bin/sh
# The work of the CI job `dogfood` in four places on one runner, in turns: bare, a snowglob machine, gVisor (systrap) and gVisor (KVM).
#
#   bench/gvisor-dogfood.sh ENGINE [ROUNDS] [MINUTES]
#
# ENGINE is the `snowglob` program, built from main, as for scripts/dogfood.sh. ROUNDS (3) rounds, each side once per round in the same
# order; no round begins after MINUTES (150). In the first round also gVisor's copy of a built sandbox (checkpoint and restore), against
# snowglob's copies of its built machine.
# From snowglob/ of a checkout, as an ordinary user with Docker and sudo; sudo only for gVisor, which runs as root. snowglob needs none.
#
# The work, in each place: `cargo build --workspace --locked && cargo test --workspace --locked --no-run`, then the four shards of
# scripts/dogfood.sh at the same time. All four places start from the image that scripts/dogfood.sh builds: the same toolchain, the
# same fetched crates, no network, an empty target directory. What differs:
#   - bare: a Docker container of the image (runc), no limits; its files on the runner's disk (overlayfs);
#   - snowglob: scripts/dogfood.sh (guest side): the image in a machine of a server with 10 GiB of memory, files in memory, and the
#     shards each in a copy of the built machine;
#   - gVisor: `runsc run` of an OCI bundle of the image's files (`docker export`), with its environment and working directory, no
#     network, the root's changes in memory (--overlay2=root:memory, as snowglob's); the shards in the one sandbox, as bare.
# Lines that begin with "bench:" are the results.
set -eu
ENGINE=$(realpath "$1")
ROUNDS=${2:-3}
MINUTES=${3:-150}
cd "$(dirname "$0")/.."
W=${BENCH_DIR:-${RUNNER_TEMP:-/tmp}/gvisor-bench}
rm -rf "$W" && mkdir -p "$W"
note() { echo "bench: $*"; }
now() { date +%s.%N; }
since() { echo "$(now) $1" | awk '{printf "%.1f", $1 - $2}'; }
START=$(now)

# gVisor, pinned: release 20261228, the tarball and the SHA-512 that gVisor publishes beside it.
GV=https://storage.googleapis.com/gvisor/releases/release/20261228/x86_64/gvisor.tar.bz2
GV_SHA512=762f9518dd5a0c9139ef0b27b5c85e5973b7a93308a04cf02fb23a1df229d4986070086edb192b0cfe21318a60c85172b4a665688b76aec2c6035cb35e71d417
curl -fsS -o "$W/gvisor.tar.bz2" "$GV"
echo "$GV_SHA512  $W/gvisor.tar.bz2" | sha512sum -c -
mkdir "$W/gv" && tar -xjf "$W/gvisor.tar.bz2" -C "$W/gv"
# runsc looks for its helpers in gvisor-bin beside it.
sudo install -d /usr/local/bin/gvisor-bin && sudo cp "$W/gv/gvisor-bin/"* /usr/local/bin/gvisor-bin/ && sudo install "$W/gv/runsc" /usr/local/bin/runsc
note "gVisor: $(runsc --version | head -1)"
KVM=no
if [ -e /dev/kvm ]; then
    sudo chmod 666 /dev/kvm
    # The device is there; whether gVisor can use it, a sandbox says.
    if sudo runsc --platform=kvm --network=none "do" true 2> "$W/kvm.err"; then KVM=yes; else note "gVisor KVM: not usable: $(tail -1 "$W/kvm.err")"; fi
else
    note "gVisor KVM: no /dev/kvm on this runner"
fi
note "KVM for gVisor: $KVM"

# The work, the same in each place but snowglob: /bench/inner.sh build, then /bench/inner.sh shards.
mkdir -p "$W/bench"
sed -n '/^SHARDS=/,/"}$/p' scripts/dogfood.sh | sed '1s/^SHARDS=${DOGFOOD_SHARDS:-"//; $s/"}$//' > "$W/bench/shards"
[ "$(grep -c . "$W/bench/shards")" = 4 ] || { cat "$W/bench/shards"; note "the shards of scripts/dogfood.sh were not found"; exit 1; }
cat > "$W/bench/inner.sh" <<'EOF'
#!/bin/sh
cd /work/snowglob
now() { date +%s.%N; }
since() { echo "$(now) $1" | awk '{printf "%.1f", $1 - $2}'; }
case $1 in
build)
    t=$(now); rc=0
    sh -c "cargo build --workspace --locked && cargo test --workspace --locked --no-run" > /tmp/build.log 2>&1 || rc=$?
    tail -2 /tmp/build.log
    echo "bench: phase build, exit $rc, $(since "$t") s" ;;
shards)
    t=$(now); i=0
    while IFS= read -r s; do
        i=$((i + 1))
        (
            t0=$(now); rc=0
            # shellcheck disable=SC2086 # the shard is words
            # A shard that hangs ends at SHARD_LIMIT seconds (bare takes under 3 minutes), so that one hang leaves the rest of
            # the round and the next ones; it says which tests were still running and how its log ends.
            timeout -k 10 "${SHARD_LIMIT:-1200}" cargo test --locked --no-fail-fast $s > /tmp/shard-$i.log 2>&1 || rc=$?
            echo "bench: shard $i, exit $rc, $(since "$t0") s, $(grep -c '^test result: ok' /tmp/shard-$i.log) programs passed"
            grep -E '^test .* FAILED$' /tmp/shard-$i.log | head -5 | sed "s/^/bench: shard $i failed: /"
            if [ "$rc" = 124 ] || [ "$rc" = 137 ]; then
                echo "bench: shard $i hung, ended after ${SHARD_LIMIT:-1200} s"
                grep -E 'has been running for over|^     Running ' /tmp/shard-$i.log | tail -4 | sed "s/^/bench: shard $i hung: /"
                tail -3 /tmp/shard-$i.log | sed "s/^/bench: shard $i hung, log ends: /"
            fi
        ) &
    done < /bench/shards
    wait
    echo "bench: phase shards, $(since "$t") s" ;;
esac
EOF
chmod +x "$W/bench/inner.sh"

# The snowglob side builds the image (scripts/dogfood.sh), which the others then use.
snowglob_side() {
    DOGFOOD_DIR="$W/sg" sh scripts/dogfood.sh "$ENGINE" guest > "$W/sg.log" 2>&1 || true
    sed -n 's/^dogfood: build of the workspace and its tests: bare - s, machine \(.*\) s$/bench: phase build, \1 s/p' "$W/sg.log"
    sed -n 's/^dogfood: fork of dogfood into 4: 200, \(.*\) s$/bench: copies of the built machine, 4, \1 s/p' "$W/sg.log"
    sed -n 's/^dogfood: shard \([0-9]\): .*machine \([0-9.]*\) (exit \([0-9None]*\).*/bench: shard \1, exit \3, \2 s/p' "$W/sg.log"
    sed -n 's/^dogfood: all shards: bare - s, machine \(.*\) s$/bench: phase shards, \1 s/p' "$W/sg.log"
    sed -n 's/^dogfood: \([0-9]*\) failures in the machine$/bench: \1 shards failed in the machine/p' "$W/sg.log"
}
bare_side() {
    docker run --rm --network none -v "$W/bench:/bench:ro" snowglob-dogfood sh -c '/bench/inner.sh build && /bench/inner.sh shards'
}
# An OCI bundle of the image: its files, environment and working directory.
bundle() {
    [ -d "$W/bundle/rootfs" ] && return
    mkdir -p "$W/bundle/rootfs"
    c=$(docker create snowglob-dogfood)
    docker export "$c" | sudo tar -x -C "$W/bundle/rootfs"
    docker rm "$c" > /dev/null
    sudo cp -r "$W/bench" "$W/bundle/rootfs/bench"
    docker inspect snowglob-dogfood --format '{{json .Config.Env}}' > "$W/env.json"
    (cd "$W/bundle" && runsc spec) && sudo python3 -I - "$W/bundle/config.json" "$W/env.json" <<'EOF'
import json, sys
c = json.load(open(sys.argv[1]))
c["process"].update(args=["sh", "-c", "sleep 100000"], cwd="/work/snowglob", env=json.load(open(sys.argv[2])), terminal=False)
c["root"]["readonly"] = False
# As Docker gives its containers.
c["process"]["rlimits"] = [{"type": "RLIMIT_NOFILE", "hard": 1048576, "soft": 1048576}]
json.dump(c, open(sys.argv[1], "w"), indent=1)
EOF
}
runsc_() { sudo runsc --root "$W/runsc-state" --network=none --overlay2=root:memory "$@"; }
gvisor_side() {
    bundle
    id=bench-$1-$2
    runsc_ --platform="$1" run --detach --bundle "$W/bundle" "$id"
    runsc_ --platform="$1" exec "$id" /bench/inner.sh build || true
    runsc_ --platform="$1" exec "$id" /bench/inner.sh shards || true
    # The fork, once: gVisor's copy of the built sandbox is a checkpoint and a restore.
    if [ "$3" = fork ]; then gvisor_fork "$1" "$id"; fi
    runsc_ --platform="$1" kill "$id" KILL 2> /dev/null || true
    sleep 1
    runsc_ --platform="$1" delete -force "$id" 2> /dev/null || true
}
gvisor_fork() {
    # The image holds the sandbox's memory, files in it included: on the larger disk, where there is one. The checkpoint ends the
    # sandbox, so the copy has the host's memory to itself.
    ck=$W/ck
    if [ -d /mnt ] && [ "$(df -m --output=avail /mnt | tail -1)" -gt "$(df -m --output=avail "$W" | tail -1)" ]; then ck=/mnt/gvisor-ck; fi
    sudo rm -rf "$ck" && sudo mkdir -p "$ck"
    note "host memory available before the checkpoint: $(awk '/MemAvailable/ {print int($2 / 1024)}' /proc/meminfo) MiB"
    t=$(now)
    runsc_ --platform="$1" checkpoint --image-path "$ck" "$2"
    note "gVisor checkpoint of the built sandbox: $(since "$t") s, $(sudo du -sm "$ck" | cut -f1) MiB on disk"
    t=$(now)
    runsc_ --platform="$1" restore --detach --image-path "$ck" --bundle "$W/bundle" "$2-copy"
    note "gVisor restore of one copy: $(since "$t") s; host memory available after it: $(awk '/MemAvailable/ {print int($2 / 1024)}' /proc/meminfo) MiB"
    t=$(now)
    runsc_ --platform="$1" exec "$2-copy" sh -c 'cd /work/snowglob && cargo test --locked --no-fail-fast '"$(head -1 "$W/bench/shards")"' > /tmp/copy.log 2>&1; echo "exit $?"; grep -c "^test result: ok" /tmp/copy.log' | tr '\n' ' ' | sed 's/^/bench: shard 1 in the restored copy: /'
    echo ", $(since "$t") s"
    runsc_ --platform="$1" kill "$2-copy" KILL 2> /dev/null || true
    sleep 1
    runsc_ --platform="$1" delete -force "$2-copy" 2> /dev/null || true
}

sides="snowglob bare systrap"
[ $KVM = yes ] && sides="$sides kvm"
r=0
while [ $r -lt "$ROUNDS" ]; do
    r=$((r + 1))
    if [ $r -gt 1 ] && [ "$(echo "$(now) $START $MINUTES" | awk '{print ($1 - $2 > $3 * 60)}')" = 1 ]; then
        note "round $r: not run, the $MINUTES minutes are spent"
        break
    fi
    for side in $sides; do
        echo "::group::round $r, $side"
        note "round $r, $side, begins at $(since "$START") s"
        t=$(now)
        case $side in
        snowglob) snowglob_side ;;
        bare) bare_side ;;
        # The copy of a built gVisor sandbox, once, after the shards of the first round.
        systrap) gvisor_side systrap "$r" "$([ $r = 1 ] && echo fork || echo no)" ;;
        kvm) gvisor_side kvm "$r" no ;;
        esac 2>&1 | tee "$W/round-$r-$side.log"
        note "round $r, $side, all of it: $(since "$t") s"
        echo "::endgroup::"
        grep "^bench: " "$W/round-$r-$side.log" | sed "s/^bench: /bench: round $r, $side: /"
    done
done
note "everything: $(since "$START") s"
