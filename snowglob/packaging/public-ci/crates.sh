#!/bin/sh
# crates.sh server|crystal|others|rest|all: the crates of this part of the suites that the change can break, as a line `crates=A,B` for
# $GITHUB_OUTPUT; `crates=` where it can break none of them. crates.sh hostile: `run=yes` or `run=no`, whether the hostile programs
# (tests/native, which attack pk and all it is built from) are for this change.
# For a pull request (BASE and HEAD set, the commits of the pull request) scripts/affected.py says which, the program and its table
# both as BASE has them, so that a change can't make its own run smaller; for anything else (a push to main, a run by hand) all.
# Shards by time measured on ubuntu-latest: server, base-server (its suites took 9-11 min with the build); crystal (abi.rs 83-114 s,
# hostile.rs 28-401 s); others, the rest. The controls are in two parts: server, and rest, all but base-server.
#   crates.sh --self-test   checks the choice on made-up changes, against this tree's affected.py.
set -e
cd "$(dirname "$0")/../.."
all=$(for c in crates/*/Cargo.toml; do c=${c#crates/}; printf '%s,' "${c%/Cargo.toml}"; done); all=${all%,}
# What the paths on stdin can break: all, none, or crates. $1: the affected.py to ask, $2: the ref of the table.
can() { python3 -I "$1" --tree "$(cd .. && pwd)" ${2:+--table-of "$2"} --stdin; }
# hostile: yes where the change can break pk (and so anything it is built from) or touches the hostile set and how it runs.
hostile() {
    case ,$1, in
        ,all,|*,pk,*) echo yes ;;
        *) if grep -qE '^(snowglob/(tests/native|packaging/public-ci)/|\.github/workflows/)' "$2"; then echo yes; else echo no; fi ;;
    esac
}
if [ "${1:-}" = --self-test ]; then
    t=$(mktemp); bad=0
    check() { # PATH WANT_CRATES WANT_HOSTILE
        echo "$1" > "$t"; c=$(can scripts/affected.py < "$t"); h=$(hostile "$c" "$t")
        if [ "$c" = "$2" ] && [ "$h" = "$3" ]; then echo "ok    $1: $c, hostile $h"; else echo "WRONG $1: $c, hostile $h; wanted $2, hostile $3"; bad=1; fi
    }
    # One crate: it and what depends on it; one of its tests: it alone.
    check snowglob/crates/pk/src/main.rs pk yes
    check snowglob/crates/crystal/tests/abi.rs crystal no
    check snowglob/crates/fs/src/lib.rs agent,base-server,crystal,flurry,fs,mold,pk,storage yes
    # What decides how tests run, and the Cargo files: all.
    check snowglob/scripts/check.sh all yes
    check snowglob/scripts/affected.txt all yes
    check snowglob/Cargo.lock all yes
    check snowglob/Cargo.toml all yes
    check snowglob/crates/flake/Cargo.toml all yes
    # The hostile set alone, and the docs; what the table names nowhere (packaging/public-ci) is all.
    check snowglob/tests/native/test.sh none yes
    check snowglob/packaging/public-ci/setup.sh all yes
    check snowglob/docs/KNOWN_ISSUES.md none no
    rm -f "$t"; [ $bad = 0 ] && echo "crates.sh: ALL AS EXPECTED"; exit $bad
fi
case ${1:-} in
    server) mine=base-server ;;
    crystal) mine=crystal ;;
    others) mine=$(echo "$all" | tr , '\n' | grep -vxE 'base-server|crystal' | paste -sd, -) ;;
    rest) mine=$(echo "$all" | tr , '\n' | grep -vx base-server | paste -sd, -) ;;
    all|hostile) mine=$all ;;
    *) sed -n '2,8p' "$0" | cut -c3-; exit 2 ;;
esac
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
if [ -n "${BASE:-}" ] && [ -n "${HEAD:-}" ]; then
    git fetch -q --no-tags --depth=1 origin "$BASE" "$HEAD"
    git show "$BASE:snowglob/scripts/affected.py" > "$t/affected.py"
    git diff --name-only "$BASE" "$HEAD" > "$t/paths"
    can=$(can "$t/affected.py" "$BASE" < "$t/paths")
    echo "affected.py of $BASE: $can" >&2
else
    can=all; : > "$t/paths"
fi
if [ "$1" = hostile ]; then
    h=$(hostile "$can" "$t/paths"); echo "crates.sh hostile: $h" >&2; echo "run=$h"; exit 0
fi
case $can in
    all) want=$mine ;;
    none) want= ;;
    *) want=$(for c in $(echo "$mine" | tr , ' '); do case ",$can," in *",$c,"*) printf '%s,' "$c" ;; esac; done); want=${want%,} ;;
esac
if [ -n "$want" ]; then echo "crates.sh $1: $want" >&2; else echo "crates.sh $1: the change can break none of $mine: nothing to run" >&2; fi
echo "crates=$want"
