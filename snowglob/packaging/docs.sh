#!/usr/bin/env bash
# The documents of a release archive: copies them from SRC (a snowglob/ tree) into STAGE as release.sh puts them there, and checks that
# no text of the archive leads to one that isn't in it. release.sh uses it, and check.sh's step `links` runs it, so a broken link is
# found before a release is made.
#   packaging/docs.sh SRC STAGE
set -euo pipefail
[ $# = 2 ] || { echo "usage: packaging/docs.sh SRC STAGE" >&2; exit 2; }
src=$1 stage=$2
cp "$src/docs/INSTALL.md" "$stage/README.md"
cp "$src"/docs/{OPERATING,LIMITS,HTTP_API,SDK,NETWORK,SECRETS_IN_COPIES}.md "$stage/"
sed -i 's/](INSTALL\.md/](README.md/g' "$stage"/*.md
python3 -I "$src/scripts/check-links.py" "$stage" || { echo "release: a text of the archive leads to one that isn't in it" >&2; exit 1; }
