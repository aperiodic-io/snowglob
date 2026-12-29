#!/bin/sh
# crates.sh server|others|all: the crates of this part of the suites that the change can break, as a line `crates=A,B` for
# $GITHUB_OUTPUT; `crates=` where it can break none of them. For a pull request (BASE and HEAD set, the commits of the pull request)
# scripts/affected.py says which, with its table read from BASE, so that a change can't make its own run smaller; for anything else
# (a push to main, a run by hand) all of them. server: base-server, whose suites take as long as all others; others: the rest.
set -e
cd "$(dirname "$0")/../.."
case $1 in
    server) mine=base-server ;;
    others) mine=$(for c in crates/*/Cargo.toml; do c=${c#crates/}; c=${c%/Cargo.toml}; [ "$c" = base-server ] || printf '%s,' "$c"; done) ;;
    all) mine=$(for c in crates/*/Cargo.toml; do c=${c#crates/}; printf '%s,' "${c%/Cargo.toml}"; done) ;;
    *) sed -n '2,6p' "$0" | cut -c3-; exit 2 ;;
esac
mine=${mine%,}
if [ -n "${BASE:-}" ] && [ -n "${HEAD:-}" ]; then
    git fetch -q --no-tags --depth=1 origin "$BASE" "$HEAD"
    can=$(python3 -I scripts/affected.py --table-of "$BASE" --diff "$BASE" "$HEAD")
    echo "affected.py: $can" >&2
else
    can=all
fi
case $can in
    all) want=$mine ;;
    none) want= ;;
    *) want=$(for c in $(echo "$mine" | tr , ' '); do case ",$can," in *",$c,"*) printf '%s,' "$c" ;; esac; done); want=${want%,} ;;
esac
if [ -n "$want" ]; then echo "crates.sh $1: $want" >&2; else echo "crates.sh $1: the change can break none of $mine: nothing to run" >&2; fi
echo "crates=$want"
