#!/usr/bin/env bash
# Check the locked dependencies against the RustSec advisory database. The database is downloaded
# whole and matched here, so nobody learns what we depend on. Without network the last copy is used.
#   packaging/advisories.sh [--release]
#     --release   fail, instead of warning, if the database is older than 30 days or could not be updated
#   SNOWGLOB_ADVISORY_DB=DIR   use this clone of https://github.com/rustsec/advisory-db instead
set -euo pipefail
. "$(dirname "$0")/../scripts/lib.sh"
strict=0
case ${1:-} in
    '') ;;
    --release) strict=1 ;;
    *) echo "usage: advisories.sh [--release]" >&2; exit 2 ;;
esac
stale=0
warn() { if [ $strict = 1 ]; then echo "error: $*"; stale=1; else echo "warning: $*"; fi; }
db=${SNOWGLOB_ADVISORY_DB:-}
if [ -z "$db" ]; then
    db=$CACHE/advisory-db
    if [ -d "$db/.git" ]; then
        timeout 60 git -C "$db" pull -q --ff-only || warn "could not update the advisory database"
    else
        mkdir -p "$CACHE"
        timeout 120 git clone -q --depth 1 https://github.com/rustsec/advisory-db "$db" || { rm -rf "$db"; echo "the advisory database cannot be reached"; [ $strict = 0 ] && exit 77; exit 1; }
    fi
fi
last=$(git -C "$db" log -1 --format=%ct)
echo "advisory database of $(date -u -d "@$last" +%F)"
[ $(($(date +%s) - last)) -lt $((30 * 86400)) ] || warn "the database is older than 30 days"
# cargo-deny keeps its own copy in its own layout: let git serve that from the clone.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sed "s|^\[advisories\]\$|&\ndb-path = \"$work/db\"|" "$SNOWGLOB/packaging/deny.toml" > "$work/deny.toml"
real=$(realpath "$db")
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="url.file://$real.insteadOf" GIT_CONFIG_VALUE_0=https://github.com/RustSec/advisory-db
cd "$SNOWGLOB"
rc=$stale
# Every manifest with a lock of its own; scripts/replay, named here until 30 December 2026, is not in this tree.
for m in $(git ls-files '*Cargo.lock' | sed 's/Cargo.lock$/Cargo.toml/'); do
    echo "== $m"
    cargo deny --manifest-path "$m" --config "$work/deny.toml" check --hide-inclusion-graph advisories || rc=1
done
exit $rc
