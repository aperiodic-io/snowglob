#!/bin/sh
# Usage: ./run-decoders.sh [seconds]
# Runs every decoder fuzz target for the given time each (default 10).
cd "$(dirname "$0")" && FUZZ_SECS="${1:-10}" exec cargo test --release -p fuzz-net -p fuzz-mold -p fuzz-edge -p fuzz-seal -- --nocapture
