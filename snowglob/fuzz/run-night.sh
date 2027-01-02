#!/bin/sh
# The night's fuzzing run: every target for a fixed time, the corpus kept in the directory given as
# $1 (the Actions cache, not the repository). Fails on any crash and on a target that did not run.
# Usage: ./run-night.sh CORPUS_DIR [seconds-per-target]
set -e
cd "$(dirname "$0")"
ulimit -c 0
corpus="${1:?usage: run-night.sh CORPUS_DIR [seconds]}"
secs="${2:-240}"
cargo build --locked --release -p fuzz-targets
targets="edge_http edge_json fs_codec crystal_elf mold_tar mold_decompress mold_manifest net_http net_proto net_policy seal_decode storage_wal storage_tree"
rc=0
ran=0
for t in $targets; do
    bin="target/release/$t"
    [ -x "$bin" ] || { echo "$t: NOT RUN: not built"; rc=1; continue; }
    mkdir -p "$corpus/$t"
    echo "=== $t: ${secs}s ==="
    if ! timeout -k 20 $((secs + 60)) "$bin" -max_total_time="$secs" -timeout=25 -rss_limit_mb=4096 -max_len=1048576 \
        -print_coverage=1 "$corpus/$t" > "$corpus/$t.log" 2>&1; then
        echo "$t: CRASH (see $corpus/$t.log)"
        tail -20 "$corpus/$t.log"
        rc=1
        continue
    fi
    # A target that did not run is a failure: the log must show pulses and a DONE line.
    if ! grep -q "DONE" "$corpus/$t.log"; then
        echo "$t: NOT RUN: no DONE in the log"
        tail -5 "$corpus/$t.log"
        rc=1
        continue
    fi
    pulses=$(grep -c "^#" "$corpus/$t.log" 2>/dev/null || echo 0)
    cov=$(grep "cov:" "$corpus/$t.log" | tail -1 | grep -o "cov: [0-9]*" | grep -o "[0-9]*" || echo 0)
    echo "$t: ok ($pulses pulses, cov: $cov)"
    ran=$((ran + 1))
done
echo "== $ran of $(echo $targets | wc -w) targets ran =="
[ "$ran" -eq "$(echo $targets | wc -w)" ] || rc=1
exit $rc
