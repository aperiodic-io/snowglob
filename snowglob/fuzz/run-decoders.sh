#!/bin/sh
# Usage: ./run-decoders.sh [seconds]
# Runs every decoder fuzz target for the given time each (default 10), as a smoke test.
# `scripts/check.sh full` runs it in its `fuzz` step; the night workflow runs the targets longer.
set -e
cd "$(dirname "$0")"
ulimit -c 0
secs="${1:-10}"
cargo build --locked --release -p fuzz-targets
targets="edge_http edge_json fs_codec crystal_elf mold_tar mold_decompress mold_manifest net_http net_proto net_policy seal_decode storage_wal storage_tree"
rc=0
for t in $targets; do
    bin="target/release/$t"
    [ -x "$bin" ] || { echo "$t: not built"; rc=1; continue; }
    mkdir -p "corpus/$t"
    # -max_total_time: seconds; -timeout: a single input may not take longer (the watchdog of old).
    # -rss_limit_mb: the per-input memory limit of the target's counting allocator, with room.
    if ! timeout -k 5 $((secs + 30)) "$bin" -max_total_time="$secs" -timeout=25 -rss_limit_mb=4096 -max_len=65536 "corpus/$t" > /tmp/fuzz-$t.log 2>&1; then
        echo "$t: FAILED (see /tmp/fuzz-$t.log)"
        tail -5 /tmp/fuzz-$t.log
        rc=1
    else
        n=$(grep -c "^#" /tmp/fuzz-$t.log 2>/dev/null || echo 0)
        echo "$t: ok ($n pulses)"
    fi
done
exit $rc
