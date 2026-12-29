#!/bin/sh
# current.sh ROOT...: were the test programs in each ROOT built from the sources of this tree? If not it says "stale guest" and why, and exits 1.
# current.sh sum: the sum of the sources, which setup.sh puts into its containers when all is built and copied. An old program looks like a fault of
# our kernel: on 28 December 2026 an older `reads` took "60000steps" for 60,000 seconds, and three tests "hung".
# It does not see a single program that somebody replaced by hand afterwards.
cd "$(dirname "$0")" || exit 1
sum() { for f in *.c *.h *.sh own/*.c own/*.h ../../../crates/crystal/tests/guest/bomb.c ../../../crates/crystal/tests/guest/caps.c ../../../crates/dome/stub/abi.h; do
    [ ! -f "$f" ] || { echo "$f"; cat "$f"; }; done | sha256sum | cut -d' ' -f1; }
[ "${1:?current.sh ROOT... or current.sh sum}" != sum ] || { sum; exit; }
want=$(sum); bad=0
for r in "$@"; do
    if [ ! -d "$r/usr" ]; then echo "stale guest: there is no root at $r (does the container run?)"; bad=1; continue; fi
    have=$(cat "$r/usr/local/share/snowglob-guests" 2>/dev/null)
    [ "$have" != "$want" ] || continue
    if [ "$have" ]; then why="were built from other sources ($have, here $want)"; else why="don't say what they were built from"; fi
    echo "stale guest: the test programs in $r $why: run tests/native/guest/setup.sh from this tree"; bad=1
done
exit $bad
