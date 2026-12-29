#!/bin/sh
# The performance gate, run last by check.sh. Options and rules: scripts/perf-gate.py --help
exec python3 -I "$(dirname "$0")/perf-gate.py" "$@"
