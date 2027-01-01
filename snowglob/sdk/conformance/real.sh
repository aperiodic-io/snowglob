#!/bin/sh
# The conformance suite against the real server, with real machines: `sh sdk/conformance/real.sh SNOWGLOB [CLIENTS]`.
#
# SNOWGLOB is a built server (target/release/snowglob). It runs twice, from empty data directories, with
# --console (the suite tests the console too; without it, /api/console answers 404 by design): as it is,
# and with --demo, which the tests of demo tokens and of the request rate need.
# The default template comes from Docker Hub (python:3.12-alpine). With CLIENTS, the published clients
# (PyPI, npm) are fetched there and run as well. Exit 0 only if both runs pass; the server's log is shown
# when one fails. Run in the night job (.github/workflows/night.yml), as it needs the network.
set -eu
[ $# -ge 1 ] || { echo "usage: $0 SNOWGLOB [CLIENTS]" >&2; exit 2; }
bin=$(realpath "$1")
clients=${2:+$(mkdir -p "$2" && realpath "$2")}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
pid=
stop() { [ -z "$pid" ] || { kill "$pid" 2> /dev/null; wait "$pid" 2> /dev/null || true; }; pid=; }
trap 'stop; rm -rf "$work"' EXIT
rc=0
for how in plain demo; do
    data=$work/$how log=$work/$how.log
    mkdir "$data"
    port=$(python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
    if [ $how = plain ]; then set -- --console; else set -- --console --demo; fi
    # shellcheck disable=SC3045 # dash and bash have it
    ulimit -c 0
    "$bin" serve --data "$data" --listen "127.0.0.1:$port" "$@" > "$log" 2>&1 &
    pid=$!
    i=0
    until grep -q "^template default is ready" "$log"; do
        i=$((i + 1))
        if [ $i -gt 600 ] || ! kill -0 $pid 2> /dev/null; then
            echo "$how: the server did not get ready"; tail -40 "$log"; exit 1
        fi
        sleep 0.5
    done
    # stdout was a file: no key in the log. Make an admin key for the conformance run.
    key=$("$bin" keys admin conformance --data "$data" | head -n 1)
    echo "== $how ($*): $(grep '^template default is ready' "$log")"
    set --
    if [ $how = demo ] && [ -n "$clients" ]; then set -- --official "$clients"; fi
    r=0
    # Not -I: run.py imports its own modules from its directory.
    (cd "$here" && python3 run.py --url "http://127.0.0.1:$port" --key "$key" "$@") || r=$?
    stop
    if [ $r != 0 ]; then
        rc=1
        echo "$how: FAILED (exit $r); the server's log:"
        tail -60 "$log"
    fi
done
exit $rc
