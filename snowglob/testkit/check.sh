#!/bin/sh
# Everything, on plain Postgres and on a fake snowglob: check.sh [python js examples]
# With TESTKIT_REAL_SNOWGLOB=1, SNOWGLOB_URL and SNOWGLOB_API_KEY: on that server instead of the fake one,
# which nobody else may use meanwhile.
# Needs Postgres' server programs, Node 22, a Python with ./requirements.txt ($PYTHON), and once `npm install` in js/ and
# `npm install --install-links` in examples/prisma/.
set -eu
cd "$(dirname "$0")"
PYTHON=$(command -v "${PYTHON:-python3}")
PATH=$(dirname "$PYTHON"):$PATH PYTHONDONTWRITEBYTECODE=1
export PYTHON PATH PYTHONDONTWRITEBYTECODE

workers=4
[ -z "${TESTKIT_REAL_SNOWGLOB:-}" ] || workers=0
python() { (cd python && "$PYTHON" -m mypy src && pytest -q -n $workers -p no:cacheprovider); }
js() { (cd js && node_modules/.bin/tsc -p test/types && npm test --silent); }
examples() {
    out=$(mktemp)
    "$PYTHON" devserver/servers.py >"$out" &
    server=$!
    trap 'kill $server; rm -f "$out"' EXIT
    until grep -q API_KEY "$out"; do kill -0 $server; sleep 0.1; done
    real=${TESTKIT_REAL_SNOWGLOB:+"$SNOWGLOB_URL $SNOWGLOB_API_KEY"}
    set -a; . "$out"; set +a
    [ -z "$real" ] || export SNOWGLOB_URL="${real% *}" SNOWGLOB_API_KEY="${real#* }"
    ln -sfn ../../../../sdk/typescript examples/prisma/node_modules/snowglob-sdk
    for backend in template snowglob; do
        export TESTKIT_BACKEND=$backend
        echo "== examples on $backend"
        (cd examples/sqlalchemy && pytest -q -p no:cacheprovider && pytest -q -n 3 -p no:cacheprovider)
        (cd examples/django && pytest -q -p no:cacheprovider && pytest -q -n 3 -p no:cacheprovider)
        (cd examples/django && "$PYTHON" manage.py test && "$PYTHON" manage.py test --parallel 3)
        (cd examples/prisma && node_modules/.bin/vitest run)
    done
}
for part in ${*:-python js examples}; do $part; done
echo "all passed"
