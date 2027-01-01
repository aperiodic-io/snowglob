# Sourced by the other scripts: paths and cross toolchains. No side effects beyond variables.
# shellcheck shell=bash
SNOWGLOB=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
export SNOWGLOB
CACHE=${SNOWGLOB_CACHE:-$HOME/.cache/snowglob}

# C code in dependencies (ring) needs a compiler per target; Rust's bundled lld links musl.
export CC_x86_64_unknown_linux_musl=${CC_x86_64_unknown_linux_musl:-musl-gcc}

have() { command -v "$1" >/dev/null 2>&1; }
# Name of the first tool missing to build and run for target $1; empty if it can be used.
missing_for() {
    local t=$1 c
    rustc --print target-libdir --target "$t" 2>/dev/null | xargs -r test -d || { echo "rustup target $t"; return; }
    case $t in
        x86_64-*-musl) c="musl-gcc" ;;
        *) c="cc" ;;
    esac
    for c in $c; do have "$c" || { echo "$c"; return; }; done
}
fetch() { # url sha256 -> path of the verified file
    mkdir -p "$CACHE"
    local f=$CACHE/${1##*/}
    if ! echo "$2  $f" | sha256sum -c --status 2>/dev/null; then
        curl -fsSL -o "$f.part" "$1"
        echo "$2  $f.part" | sha256sum -c --status || { echo "bad checksum for $1" >&2; return 1; }
        mv "$f.part" "$f"
    fi
    echo "$f"
}
# What guests see, as `snowglob-PACKAGE/N`; `GUEST_VERSION` in the kernel crate is N's only definition.
# Logs carry `ENGINE` instead (server crate), which changes with every source change.
engine_version() { # [snowglob tree, the working one if not given]
    local rev pkg root=${1:-$SNOWGLOB}
    rev=$(sed -n 's/^pub const GUEST_VERSION: u32 = \([0-9]*\);$/\1/p' "$root/crates/crystal/src/lib.rs")
    pkg=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")
    if [ -z "$rev" ] || [ -z "$pkg" ]; then
        echo "cannot find GUEST_VERSION in crates/crystal/src/lib.rs" >&2
        return 1
    fi
    echo "snowglob-$pkg/$rev"
}
