#!/bin/sh
# ci.sh DIR: what the part `forks` of test.sh needs, for the kernel in crates/: DIR/ci, the program of arch/cicd, and DIR/root with Postgres 17 (npm
# @embedded-postgres/linux-x64). Then: CI=DIR/ci CI_ROOT=DIR/root ./test.sh "" forks. arch/cicd/mk.sh builds the same program for the old base.
set -e; mkdir -p "$1"; D=$(realpath "$1"); H=$(realpath "$(dirname "$0")"); M=$H/../..; V=17.12.0-beta.19
rm -rf "$D/src"; mkdir "$D/src"; cp -r "$M/crates" "$M/Cargo.toml" "$M/Cargo.lock" "$D/src/"; cp -r "$M/arch/cicd/ci" "$D/src/crates/ci"
printf '[features]\nnative = ["snowglob-flake/native", "snowglob-flurry/native", "snowglob-fs/native", "snowglob-crystal/native"]\n' >> "$D/src/crates/ci/Cargo.toml"
# Three calls have changed since.
sed -i 's/Smp::new(m, Cpus::new(), n)/Smp::new(m, n, None)/; s/s\.finish(self\.threads)\.0/s.finish(self.threads)/' "$D/src/crates/ci/src/main.rs"
(cd "$D/src" && CARGO_TARGET_DIR=$D/target cargo build --release -p ci --features native); cp "$D/target/release/ci" "$D/ci"
[ -d "$D/root/pg" ] && exit
mkdir -p "$D/pg"; cd "$D/pg"; npm pack --silent @embedded-postgres/linux-x64@$V; tar xzf ./*.tgz
# npm packages hold no links; this one has a list of them. None may lead out of it.
python3 -I - <<'P'
import json, os
top = os.path.abspath("package"); at = lambda n: os.path.normpath(os.path.join(top, n))
for l in json.load(open("package/native/pg-symlinks.json")):
    a, b = at(l["source"]), at(l["target"]); assert a.startswith(top + "/") and b.startswith(top + "/"), l
    if not os.path.lexists(b): os.symlink(os.path.relpath(a, os.path.dirname(b)), b)
P
sh "$M/arch/cicd/root.sh" "$D/pg/package/native" "$D/root"
