#!/bin/sh
# snowglob's own build and tests, on this host and in a snowglob machine: the CI job `dogfood` (.github/workflows/ci.yml).
#
#   scripts/dogfood.sh ENGINE [bare|guest|both]
#
# ENGINE is the `snowglob` program that runs the machine, built from main and not from the tree under test: a change that
# breaks snowglob can't break its own run. From snowglob/ of the tree under test, as an ordinary user, with Docker.
#
# What it does, each side timed the same way:
#   1. the image: the official Rust image of packaging/toolchain, with this tree in /work/snowglob and its crates fetched
#      (the machine has no network); loaded into a server of ENGINE with --durability off: nothing of it is stored;
#   2. `cargo build --workspace` and the test programs of the shards below, once, here (bare) and in a machine (guest);
#   3. the machine is copied once per shard, after the build, and the shards run at the same time, each in its copy;
#      on the host they run at the same time as well, on one target directory.
# The numbers go to standard output and, on GitHub, to the job's summary. A shard that fails in the machine and passes
# here is a fault of the machine's (docs/KNOWN_ISSUES.md); one that fails on both is the tree's.
#
# Only tests that start no machine of their own are in the shards: a snowglob in a snowglob doesn't run (docs/KNOWN_ISSUES.md,
# "snowglob doesn't run inside its own machine"). DOGFOOD_CA=FILE gives the image a CA for a proxy that re-signs HTTPS.
set -eu
ENGINE=$(realpath "$1")
SIDES=${2:-both}
cd "$(dirname "$0")/.."
TREE=$(pwd)
W=${DOGFOOD_DIR:-${RUNNER_TEMP:-/tmp}/dogfood}
PORT=${DOGFOOD_PORT:-8787}
URL=http://127.0.0.1:$PORT
PY="python3 -I $TREE/scripts/dogfood.py"
# Each shard is the arguments of one `cargo test`; one line each. Left out, as the machine lacks what they need (docs/KNOWN_ISSUES.md):
# what starts machines or confines processes (base-server, scene, pk, flurry, dome, the broker of net, crystal's tests but its
# unit tests, and of those the codec's), `matches_host_tmpfs` (a thread that unshares CLONE_FS) and
# `commits_at_the_same_time_share_flushes` (it counts on flushes that take time; on tmpfs it fails on Linux as well) and
# `a_public_address_of_this_host_is_not_reached` (an address of its own on lo).
SHARDS=${DOGFOOD_SHARDS:-"-p snowglob-fs -p snowglob-glint -p snowglob-seal -p snowglob-base-sched -p snowglob-base-edge -- --skip matches_host_tmpfs
-p snowglob-storage -- --skip commits_at_the_same_time_share_flushes
-p snowglob-flake -p snowglob-mold -- --skip a_public_address_of_this_host_is_not_reached
-p snowglob-net -p snowglob-crystal --lib -- --skip codec::tests"}
# Line tables are enough for a backtrace. With full debug information the target of the workspace and its tests is 8 GB, in the
# machine's memory, and in each copy that writes over it.
export CARGO_PROFILE_DEV_DEBUG=line-tables-only
rm -rf "$W" && mkdir -p "$W" && chmod 700 "$W"
note() { echo "dogfood: $*"; }
summary() { [ -z "${GITHUB_STEP_SUMMARY:-}" ] || echo "$*" >> "$GITHUB_STEP_SUMMARY"; }
now() { date +%s.%N; }
since() { echo "$(now) $1" | awk '{printf "%.1f", $1 - $2}'; }

note "engine: $ENGINE ($("$ENGINE" --version 2>/dev/null || echo unknown version))"
"$ENGINE" check || true

# 1. The image.
TC=$(cat packaging/toolchain)
mkdir "$W/image"
git -C "$TREE/.." archive --format=tar HEAD snowglob | tar -x -C "$W/image"
{
    echo "FROM rust:$TC-slim-bookworm"
    if [ -n "${DOGFOOD_CA:-}" ]; then
        cp "$DOGFOOD_CA" "$W/image/ca.crt"
        echo "COPY ca.crt /ca.crt"
        echo "ENV SSL_CERT_FILE=/ca.crt CARGO_HTTP_CAINFO=/ca.crt"
        echo "RUN sed -i 's,http://,https://,' /etc/apt/sources.list.d/debian.sources"
    fi
    # A test of mold runs python3, as the runner has it.
    echo "RUN apt-get update -qq && apt-get install -qq -y --no-install-recommends python3 > /dev/null && rm -rf /var/lib/apt/lists"
    echo "RUN rustup component add rustfmt clippy && rustup target add x86_64-unknown-linux-musl"
    echo "COPY snowglob /work/snowglob"
    echo "WORKDIR /work/snowglob"
    echo "RUN cargo fetch --locked"
    echo "ENV CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only"
} > "$W/image/Dockerfile"
t=$(now)
docker build -q ${HTTPS_PROXY:+--network host --build-arg HTTPS_PROXY="$HTTPS_PROXY" --build-arg https_proxy="$HTTPS_PROXY"} -t snowglob-dogfood "$W/image"
docker save snowglob-dogfood -o "$W/image.tar"
note "image built and saved in $(since "$t") s"
# The same crates for the host, so that neither side fetches anything while it is timed.
cargo fetch --locked

# The server: no durability, as a CI run throws its machines away; the memory and disk that a build of the workspace needs. The console
# only for its stats, on this host's loopback: why a copy waits.
mkdir -m 700 "$W/data"
"$ENGINE" image load "$W/image.tar" --name dogfood --data "$W/data"
rm -f "$W/image.tar"
"$ENGINE" serve --data "$W/data" --durability off --console --listen "127.0.0.1:$PORT" --image local:dogfood:latest --cpus "$(nproc)" \
    --memory-mib "${DOGFOOD_MEMORY_MIB:-10240}" --tenant-mib "${DOGFOOD_TENANT_MIB:-13312}" --disk-mib "${DOGFOOD_DISK_MIB:-12288}" \
    --image-mib 4096 > "$W/serve.log" 2>&1 &
SERVER=$!
trap 'kill $SERVER 2> /dev/null || true' EXIT
i=0
until grep -qs "template default is ready" "$W/serve.log"; do
    i=$((i + 1))
    if [ $i -gt 600 ] || ! kill -0 $SERVER 2> /dev/null; then
        sed 's/^\(API key\|admin token\).*/\1: (not shown)/' "$W/serve.log"
        note "the server did not get ready"
        exit 1
    fi
    sleep 0.5
done
# stdout was a file: no key in the log. Make one for the steps below; a manager key, as the first-run key was.
SNOWGLOB_API_KEY=$("$ENGINE" keys manager dogfood --data "$W/data" | head -n 1)
export SNOWGLOB_API_KEY
grep -v "^API key\|^admin token" "$W/serve.log"

summary "### dogfood: snowglob's build and tests, bare and in a machine of main's snowglob"
summary ""
summary "| step | bare, s | in a machine, s |"
summary "|---|--:|--:|"
fails=0
row() { note "$1: bare $2 s, machine $3 s"; summary "| $1 | $2 | $3 |"; }

# 2. The build, here and in the machine. The host's target directory is its own.
BARE=$W/bare-target
build="cargo build --workspace --locked && cargo test --workspace --locked --no-run"
b=-
g=-
if [ "$SIDES" != guest ]; then
    t=$(now)
    CARGO_TARGET_DIR="$BARE" sh -c "$build" > "$W/bare-build.log" 2>&1 || { tail -40 "$W/bare-build.log"; note "the build failed on the host"; exit 1; }
    b=$(since "$t")
    tail -2 "$W/bare-build.log"
fi
if [ "$SIDES" != bare ]; then
    t=$(now)
    $PY run "$URL" - "$build 2>&1" --session dogfood --timeout 3000 > "$W/guest-build.log" 2>&1 || {
        tail -40 "$W/guest-build.log"
        note "the build failed in the machine"
        fails=$((fails + 1))
    }
    g=$(since "$t")
    tail -3 "$W/guest-build.log"
fi
row "build of the workspace and its tests" "$b" "$g"

# 3. The shards: one copy of the built machine for each, all at once; on the host all at once too.
n=$(printf '%s\n' "$SHARDS" | grep -c .)
if [ "$SIDES" != bare ] && [ $fails = 0 ]; then
    $PY fork "$URL" - dogfood "$n" | tee "$W/fork.log"
    summary "| copies of the built machine, $n | | $(sed -n 's/.*: 200, \(.*\) s$/\1/p' "$W/fork.log") |"
fi
i=0
bare_pids=
printf '%s\n' "$SHARDS" > "$W/shards"
if [ "$SIDES" != guest ]; then
    t=$(now)
    while IFS= read -r s; do
        i=$((i + 1))
        (
            export CARGO_TARGET_DIR="$BARE"
            t0=$(now)
            rc=0
            # shellcheck disable=SC2086 # the shard is words
            cargo test --locked --no-fail-fast $s > "$W/bare-shard-$i.log" 2>&1 || rc=$?
            echo "dogfood: exit $rc, wall $(since "$t0") s" >> "$W/bare-shard-$i.log"
        ) &
        bare_pids="$bare_pids $!"
    done < "$W/shards"
    # shellcheck disable=SC2086
    wait $bare_pids
    bare_all=$(since "$t")
fi
if [ "$SIDES" != bare ] && [ $fails = 0 ]; then
    t=$(now)
    i=0
    set --
    while IFS= read -r s; do
        set -- "$@" "cargo test --locked --no-fail-fast $s 2>&1"
    done < "$W/shards"
    $PY shards "$URL" - dogfood "$@" > "$W/guest-shards.log" 2>&1 || true
    guest_all=$(since "$t")
    # What the server saw while the shards ran: who waited in line for memory, who went to the disk, what was left.
    if grep -q "^dogfood: stats" "$W/guest-shards.log"; then
        echo "::group::the server while the shards ran, every 2 s"
        grep "^dogfood: stats" "$W/guest-shards.log" || true
        echo "::endgroup::"
        awk '/^dogfood: stats [0-9]/ {
                for (i = 1; i <= NF; i++) {
                    if ($i == "line") l = $(i + 1) + 0; if ($i == "disk") d = $(i + 1) + 0; if ($i == "left") f = $(i + 1) + 0
                }
                if (l > ml) ml = l; if (d > md) md = d; if (n == 0 || f < mf) mf = f; n++
            }
            END { if (n) printf "dogfood: while the shards ran: at most %d in line for memory, %d sent to the disk, at least %d MiB left\n", ml, md, mf }' \
            "$W/guest-shards.log" | tee -a "$W/stats-summary"
        summary "| the server while the shards ran | | $(sed 's/^dogfood: while the shards ran: //' "$W/stats-summary") |"
    fi
    i=0
    while IFS= read -r s; do
        i=$((i + 1))
        sed -n "s/^\[$i\] //p" "$W/guest-shards.log" > "$W/guest-shard-$i.log"
    done < "$W/shards"
fi
# The results, shard by shard, and each test that differs.
i=0
while IFS= read -r s; do
    i=$((i + 1))
    # Wall time and exit; in the machine also how long the copy waited before its command began (summon).
    res() {
        [ -f "$1" ] || { echo -; return; }
        sed -n -e 's/^dogfood: exit \([0-9None]*\), wall \([0-9.]*\) s, summon \([0-9.]*\) s.*/\2 (exit \1, waited \3)/p' \
            -e 's/^dogfood: exit \([0-9None]*\), wall \([0-9.]*\) s$/\2 (exit \1)/p' "$1" | tail -n 1
    }
    row "shard $i: \`$s\`" "$(res "$W/bare-shard-$i.log")" "$(res "$W/guest-shard-$i.log")"
    for side in bare guest; do
        f=$W/$side-shard-$i.log
        [ -f "$f" ] || continue
        if ! grep -q "^dogfood: exit 0," "$f"; then
            echo "::group::shard $i, $side: what failed"
            # The message of a panic is on the lines after it.
            grep -E -A3 "^test .* FAILED$|panicked at|test result: FAILED|^dogfood: " "$f" | head -150 || true
            echo "::endgroup::"
            [ $side = guest ] && fails=$((fails + 1))
        fi
    done
done < "$W/shards"
row "all shards" "${bare_all:--}" "${guest_all:--}"
for side in bare guest; do
    cat "$W"/$side-shard-*.log 2> /dev/null | grep -E "^test .* \.\.\. (FAILED|ok|ignored)" | sed 's/ - should panic//' | sort > "$W/$side-tests" || true
done
if [ "$SIDES" = both ]; then
    # Tests that fail in the machine and not here: faults of the machine. Not seen at all: a shard that ended early.
    grep " FAILED$" "$W/guest-tests" | sed 's/ \.\.\. FAILED$//' | while IFS= read -r t; do
        grep -qxF "$t ... ok" "$W/bare-tests" && echo "dogfood: fails only in the machine: $t"
    done | tee "$W/only-guest" || true
    summary ""
    summary "Tests: $(grep -c " ok$" "$W/bare-tests" || true) pass bare, $(grep -c " ok$" "$W/guest-tests" || true) in the machine; failing only in the machine: $(grep -c . "$W/only-guest" || true)."
fi
note "$fails failures in the machine"
[ $fails = 0 ]
