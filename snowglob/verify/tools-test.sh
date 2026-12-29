#!/usr/bin/env bash
# tools.sh must not say that a prover is there when a step of its installation failed. Here nothing can be fetched (git, curl and python3 fail),
# and everything after that seems to work, the last step included. Nothing is installed.
set -uo pipefail
cd "$(dirname "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin" "$work/to/kani/bin"
for p in git curl python3; do printf '#!/bin/sh\nexit 1\n' > "$work/bin/$p"; done
for p in "$work"/bin/{javac,rustup,rustc,cargo} "$work/to/kani/bin/cargo-kani"; do printf '#!/bin/sh\n' > "$p"; done
chmod +x "$work"/bin/* "$work/to/kani/bin/cargo-kani"
bad=0
for t in tlc verus kani; do
    said=$(PATH=$work/bin:$PATH SNOWGLOB_VERIFY_TOOLS=$work/to ./tools.sh $t 2>&1)
    st=$?
    if [ $st = 0 ] || [[ $said == *"$t: in "* ]]; then
        echo "error: tools.sh $t: exit status $st though nothing could be fetched: $said"
        bad=1
    fi
done
exit $bad
