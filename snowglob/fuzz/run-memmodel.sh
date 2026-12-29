#!/bin/sh
# Usage: ./run-memmodel.sh [seconds]
cd "$(dirname "$0")" && MODEL_SECS="${1:-10}" exec cargo test --release -p memmodel -- --nocapture
