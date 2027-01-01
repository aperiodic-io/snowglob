#!/usr/bin/env bash
# Build the release artifacts of a commit into target/dist/. Nothing is uploaded anywhere.
#
#   packaging/release.sh [--rev REV] [--targets "T..."] [--verify] [--quick]
#
# For each target: a static binary, its debug symbols, an SBOM (CycloneDX), every third-party licence
# text, a container image (OCI layout, loadable with `docker load`), a Debian package and a tarball with the
# systemd unit, documents, Python wheels and examples; then MANIFEST.json and SHA256SUMS. The same commit and toolchain give the same bytes on any
# machine: the source is a fresh export of the commit, build paths are mapped away and all times are
# the commit's. --verify proves it by building and packing again in another directory
# and comparing every artifact. --quick optimises less,
# to test this script.
set -euo pipefail
. "$(dirname "$0")/../scripts/lib.sh"

rev=HEAD targets="x86_64-unknown-linux-musl" verify=0 quick=()
while [ $# -gt 0 ]; do
    case $1 in
        --rev) rev=$2; shift ;;
        --targets) targets=$2; shift ;;
        --verify) verify=1 ;;
        --quick) quick=(--config profile.release.opt-level=1) ;;
        *) sed -n '2,15p' "$0" | cut -c3-; exit 2 ;;
    esac
    shift
done
die() { echo "release: $*" >&2; exit 1; }
want=$(cat "$SNOWGLOB/packaging/toolchain")
rustc=$(rustc -V | cut -d' ' -f2)
[ "$rustc" = "$want" ] || die "rustc is $rustc but packaging/toolchain pins $want"
commit=$(git -C "$SNOWGLOB" rev-parse --verify "$rev^{commit}")
[ "$rev" != HEAD ] || [ -z "$(git -C "$SNOWGLOB" status --porcelain -- .)" ] || echo "release: warning: uncommitted changes are left out"
epoch=$(git -C "$SNOWGLOB" log -1 --format=%ct "$commit")
work=$SNOWGLOB/target/release-build
dist=$SNOWGLOB/target/dist
export_to() { # directory: the commit's snowglob/ tree, and nothing else
    rm -rf "$1"
    mkdir -p "$1"
    git -C "$SNOWGLOB" archive "$commit" . | tar -x -C "$1"
}
# The versions are the commit's, not those of the working tree: --rev builds another commit, and a version file may be edited.
export_to "$work/source"
guest=$(engine_version "$work/source") data=''
# Commits from before `snowglob version` printed the guest version can still be built.
says_guest=1
grep -qF '"guest ' "$work/source/crates/base-server/src/main.rs" || { says_guest=0; echo "release: warning: this commit does not print its guest version, so the program's is not compared"; }
version=${guest#snowglob-} version=${version%/*}
engine=
for t in $targets; do
    m=$(missing_for "$t")
    [ -z "$m" ] || die "$t needs $m"
done

export SOURCE_DATE_EPOCH=$epoch TZ=UTC LC_ALL=C CARGO_INCREMENTAL=0
umask 022
rm -rf "$dist"
mkdir -p "$dist"

build() { # directory target: builds DIR/bin/TARGET/{snowglob,snowglob.debug}
    local src=$1/src t=$2 T flags sysroot cargo
    export_to "$src"
    mkdir -p "$1/bin/$t"
    sysroot=$(rustc --print sysroot) cargo=${CARGO_HOME:-$HOME/.cargo}
    T=${t//-/_}
    flags=(--remap-path-prefix="$src=/snowglob" --remap-path-prefix="$1=/build" --remap-path-prefix="$cargo=/cargo" --remap-path-prefix="$sysroot=/rust")
    (
        cd "$src"
        # Only what is set here may influence the result.
        unset RUSTFLAGS CFLAGS CXXFLAGS LDFLAGS
        export "CFLAGS_$T=-ffile-prefix-map=$src=/snowglob -ffile-prefix-map=$1=/build -ffile-prefix-map=$cargo=/cargo -ffile-prefix-map=$CACHE=/cache"
        CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}")
        SNOWGLOB_BUILD="build $version+${commit:0:12} $t"
        export CARGO_ENCODED_RUSTFLAGS SNOWGLOB_BUILD
        cargo build --locked --release "${quick[@]}" -p snowglob-base-server --bin snowglob --target "$t" --target-dir "$1/target"
    )
    local bin=$1/target/$t/release/snowglob
    objcopy --only-keep-debug "$bin" "$1/bin/$t/snowglob.debug"
    (cd "$1/bin/$t" && objcopy --strip-all --add-gnu-debuglink=snowglob.debug "$bin" snowglob)
    if grep -q INTERP < <(readelf -lW "$1/bin/$t/snowglob") || grep -q NEEDED < <(readelf -dW "$1/bin/$t/snowglob"); then
        die "the $t binary is not static"
    fi
    python3 -I "$SNOWGLOB/scripts/switches.py" --program "$bin" || die "the $t binary has switches of the tests"
    ! grep -aqF -e "$HOME" -e "$SNOWGLOB" "$1/bin/$t/snowglob" || die "the $t binary contains build paths"
}

package() { # build-directory out-directory target: everything that is released for one target
    local src=$1/src out=$2 t=$3 arch name stage p
    arch=${t%%-*}
    name=snowglob-$version-$arch-linux
    stage=$1/stage/$name
    rm -rf "$stage"
    mkdir -p "$stage/systemd" "$out"
    cp "$1/bin/$t/snowglob" "$stage/"
    # Everything but the binary comes from the exported commit, too.
    cp "$src/packaging/snowglob.service" "$src/packaging/snowglob.sysusers.conf" "$stage/systemd/"
    "$src/packaging/docs.sh" "$src" "$stage" || die "a text of the archive leads to one that isn't in it"
    mkdir "$stage/python"
    for p in sdk/python mcp; do python3 -I "$src/packaging/wheel.py" "$src/$p" "$epoch" "$stage/python"; done
    cp -R "$src/sdk/examples" "$stage/examples"
    python3 "$src/packaging/inventory.py" "$t" "$version" "$epoch" "$stage/sbom.cdx.json" "$stage/THIRD-PARTY.txt"
    tar -C "$1/stage" --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner --format=ustar -cf - "$name" | gzip -n9 > "$out/$name.tar.gz"
    cp "$stage/sbom.cdx.json" "$out/$name.sbom.cdx.json"
    gzip -n9 < "$1/bin/$t/snowglob.debug" > "$out/$name.debug.gz"
    python3 -I "$src/packaging/deb.py" "$stage" "$arch" "$version" "$epoch" "$out/$name.deb"
    python3 -I "$src/packaging/image.py" "$stage" "$arch" "$version" "$commit" "$epoch" "$out/$name.image.tar"
}

unlike() { # what differs between the two builds; nothing is left that looks like a release
    cd "$SNOWGLOB"
    rm -rf "$dist"
    die "$1 is not reproducible"
}

files=()
again=$work/another-directory
rm -rf "$again/dist"
for t in $targets; do
    echo "== $t"
    build "$work/a" "$t"
    if [ $verify = 1 ]; then
        build "$again" "$t"
        for f in snowglob snowglob.debug; do
            cmp "$work/a/bin/$t/$f" "$again/bin/$t/$f" || unlike "$t/$f"
        done
    fi
    # The binary must know which logs it can read, or users find out during recovery.
    if [ "${t%%-*}" = "$(uname -m)" ]; then
        got=$("$work/a/bin/$t/snowglob" version | sed -n 1p)
        [[ $got =~ ^snowglob-"$version"/native-[0-9a-f]{16}$ ]] || die "the $t binary reports engine '$got', not snowglob-$version/FINGERPRINT"
        [ "${engine:-$got}" = "$got" ] || die "the $t binary reports engine $got, another one $engine"
        engine=$got
        if [ $says_guest = 1 ]; then
            got=$("$work/a/bin/$t/snowglob" version | sed -n 's/^guest //p')
            [ "$got" = "$guest" ] || die "the $t binary reports guest version ${got:-none}, but the commit's sources say $guest"
        fi
        data=$("$work/a/bin/$t/snowglob" version | sed -n 's/^data //p')
    fi
    package "$work/a" "$dist" "$t"
    [ $verify = 0 ] || package "$again" "$again/dist" "$t"
    name=snowglob-$version-${t%%-*}-linux
    files+=("$name.tar.gz" "$name.sbom.cdx.json" "$name.debug.gz" "$name.image.tar" "$name.deb")
done
[ -n "$engine" ] || die "none of the binaries runs here, so the engine version is unknown"
sums() ( # directory: MANIFEST.json and SHA256SUMS of the artifacts in it
    cd "$1"
    {
        printf '{\n  "version": "%s",\n  "engine": "%s",\n  "data": "%s",\n  "guest_version": "%s",\n  "commit": "%s",\n  "commit_time": %s,\n  "rustc": "%s",\n  "optimised": %s,\n  "files": {' \
            "$version" "$engine" "$data" "$guest" "$commit" "$epoch" "$rustc" "$([ ${#quick[@]} = 0 ] && echo true || echo false)"
        sep=
        for f in "${files[@]}"; do printf '%s\n    "%s": "%s"' "$sep" "$f" "$(sha256sum "$f" | cut -d' ' -f1)"; sep=,; done
        printf '\n  }\n}\n'
    } > MANIFEST.json
    sha256sum -- *.tar.gz *.json *.debug.gz *.image.tar *.deb | sort -u -k2 > SHA256SUMS
)
sums "$dist"
if [ $verify = 1 ]; then
    sums "$again/dist"
    for f in "${files[@]}" MANIFEST.json SHA256SUMS; do
        cmp "$dist/$f" "$again/dist/$f" || unlike "$f"
    done
    echo "release: $targets is reproducible"
fi
cd "$dist"
echo "== target/dist"
cat SHA256SUMS
