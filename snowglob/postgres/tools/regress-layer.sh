#!/bin/bash
# regress-layer.sh <work>/<variant> <layer dir of image.sh> <new dir>
#
# PostgreSQL's regression tests as one more layer, to run inside the machine with server, psql and files in one place:
#   pgfork -j --stock-conf <new dir> run "$(cat tools/regress-guest.sh)"               stock or patched
#   pgfork -j --stock-conf <new dir> run "SPARES=4; $(cat tools/regress-guest.sh)"     patched, tests served by spares
# <work>/<variant> is what build.sh made; its regress.so also fits the stock server. snowglob.conf changes plans, hence --stock-conf.
set -euo pipefail
src=$(cd "$1/src/src/test/regress" && pwd); layers=$(cd "$2" && pwd)
mkdir -p "$3"; out=$(cd "$3" && pwd)
[ -z "$(ls -A "$out")" ] || { echo "$out is not empty" >&2; exit 1; }
make -s -C "$src" > /dev/null
ln -s "$layers"/*.tar "$out"/
tar --owner=70 --group=70 --transform 's,^,regress/,' -C "$src" -cf "$out/95-regress.tar" \
  sql expected data parallel_schedule resultmap pg_regress regress.so refint.so autoinc.so
