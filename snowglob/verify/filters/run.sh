#!/usr/bin/env bash
# That the filters of a running snowglob are table.txt (README.md): captures them, proves it, compares the translation with the host.
#
#   run.sh [plant]      plant: the controls, each fault must be found
#
# SNOWGLOB_NATIVE: the program (default target/release/snowglob, which this builds).
# SNOWGLOB_REAL_DATA: a data directory whose `blobs` have IMAGE, as for tests/real.rs.
set -euo pipefail
cd "$(dirname "$0")/../.."
# The steps look there for what they have built. Elsewhere, a program from another time would be checked in its place.
export CARGO_TARGET_DIR=$PWD/target
image=${SNOWGLOB_FILTERS_IMAGE:-alpine@sha256:9db2934886712d877c932e07249c75a59e6ca27adfbccc05261987a17bef2d63}
skip() { echo "skipped: the filters are not compared with the table: $1"; exit 77; }
[ "$(uname -m)" = x86_64 ] || skip "this knows x86-64 only"
[ "$(id -u)" = 0 ] || skip "only root may read filters back from the host"
[ -d "${SNOWGLOB_REAL_DATA:-}/blobs" ] || skip "SNOWGLOB_REAL_DATA has no images"
[ -f /usr/include/x86_64-linux-gnu/asm/unistd_64.h ] || [ -f /usr/include/asm/unistd_64.h ] || skip "no asm/unistd_64.h (linux-libc-dev)"
py=target/verify-venv/bin/python
if ! "$py" -c 'import z3, bitwuzla' 2> /dev/null; then
    python3 -m venv target/verify-venv && target/verify-venv/bin/pip install -q --require-hashes -r verify/filters/requirements.txt || skip "no solvers: requirements.txt could not be installed"
fi
if [ -z "${SNOWGLOB_NATIVE:-}" ]; then
    cargo build --locked --release -p snowglob-base-server --bins
    SNOWGLOB_NATIVE=target/release/snowglob
fi
ulimit -c 0 # filters end processes here on purpose
# That a thread is left out of the capture only when it has ended; the control must lose one that lives.
if [ "${1:-}" = plant ]; then
    ! out=$(python3 -I verify/filters/look-test.py plant) && echo "$out" | grep -q "without a name was left out" || { echo "$out"; echo "WRONG the control of look-test.py finds nothing"; exit 1; }
    echo "ok    look-test.py's control: a living thread without a name was left out"
else
    python3 -I verify/filters/look-test.py
fi
# That kernel.py's own failures are not taken for answers of a filter, and that its heap can't lie where it puts the code that calls.
"$py" verify/filters/kernel-test.py
got=$(mktemp)
trap 'rm -f "$got"' EXIT
python3 -I verify/filters/capture.py "$(realpath "$SNOWGLOB_NATIVE")" "$image" "$SNOWGLOB_REAL_DATA" > "$got"
if [ "${1:-}" = plant ]; then
    "$py" verify/filters/prove.py "$got" --plant
    "$py" verify/filters/kernel.py "$got" --plant
else
    "$py" verify/filters/prove.py "$got"
    "$py" verify/filters/kernel.py "$got"
fi
