#!/bin/sh
# Measure the cost a confined process pays for PR_SPEC_INDIRECT_BRANCH + PR_SPEC_STORE_BYPASS force-disable
# (the IBPB barrier the kernel issues on each context switch to/from a force-disabled task). Two parts:
#  1. pingpong: two processes pinned to one CPU trade a byte; each round-trip is two context switches, so this
#     is the "cost per stop" primitive (a mote guest stop is a worker<->kernel switch). 5 rounds, p50/p99.
#  2. macro: grep / pytest / npm ci run under `launch`, which sets the force-disable then execs, so the cost
#     lands on the workload's own context switches. 5 alternating rounds.
# Run on a quiet machine; say which CPU, whether SMT is on, and what /sys/.../vulnerabilities reports.
set -e
d=$(dirname "$0"); cc -O2 -o "$d/pingpong" "$d/pingpong.c"; cc -O2 -o "$d/launch" "$d/launch.c"
echo "# per-stop primitive (ns/roundtrip = 2 switches), control then force-disable, x5"
for i in 1 2 3 4 5; do "$d/pingpong" 0 200000 5; "$d/pingpong" 1 200000 5; done
echo "# macro grep (ms), alternating"
T=${1:-.}
for i in 1 2 3 4 5; do for f in 0 1; do s=$(date +%s%N); "$d/launch" $f grep -rl x "$T" >/dev/null 2>&1 || true; e=$(date +%s%N); echo "grep force=$f $(( (e-s)/1000000 )) ms"; done; done
