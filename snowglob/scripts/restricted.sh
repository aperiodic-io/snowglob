#!/usr/bin/env bash
# What snowglob does on a host that gives it little: run as nobody without capabilities, where no memory may be writable and
# executable (PR_SET_MDWE, as MemoryDenyWriteExecute=yes does), with the fewest descriptors and the smallest address space that
# it takes, a guest runs; with less, or without /proc, it says what is missing and stops, and is never ended by a signal.
# Inside Docker, under its default seccomp profile, the same, where Docker runs.
#
#   scripts/restricted.sh BINARY      needs root, to become nobody and to hide /proc; 77 without it
# shellcheck disable=SC2015,SC2317
set -uo pipefail
. "$(dirname "$0")/lib.sh"
bin=${1:?usage: scripts/restricted.sh BINARY}
[ "$(id -u)" = 0 ] || { echo "restricted: needs root, to become nobody and to hide /proc"; exit 77; }
have setpriv && have prlimit && have unshare || { echo "restricted: needs setpriv, prlimit and unshare (util-linux)"; exit 77; }
have gcc || { echo "restricted: needs gcc"; exit 77; }
work=$(mktemp -d /tmp/snowglob-restricted-XXXXXX) rc=0
trap 'rm -rf "$work"' EXIT
chmod 755 "$work"
ulimit -c 0
# What the engine takes at least (crates/flake/src/slab.rs reserves 80 GiB; check.rs wants 256 descriptors).
AS=$((84 << 30)) FILES=256

# ---- what runs: a guest of one static file, and a wrapper that forbids W+X --------------------------------------------
cat > "$work/hello.c" << 'EOF'
#include <stdio.h>
int main(void){puts("restricted: the guest ran");return 0;}
EOF
cat > "$work/nowx.c" << 'EOF'
#include <stdio.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <unistd.h>
int main(int c,char**a){
  if(c<2)return 2;
  if(prctl(65,1,0,0,0)){perror("nowx: PR_SET_MDWE");return 77;}   /* PR_SET_MDWE, PR_MDWE_REFUSE_EXEC_GAIN */
  if(mmap(0,4096,PROT_READ|PROT_WRITE|PROT_EXEC,MAP_PRIVATE|MAP_ANONYMOUS,-1,0)!=MAP_FAILED){fputs("nowx: W+X memory is still allowed\n",stderr);return 1;}
  execv(a[1],a+1);perror("nowx: exec");return 127;}
EOF
gcc -static -O1 -o "$work/hello" "$work/hello.c" && gcc -O1 -o "$work/nowx" "$work/nowx.c" || { echo "restricted: cannot compile"; exit 1; }
cp "$bin" "$work/snowglob" && chmod 755 "$work/snowglob" || exit 1
python3 -I - "$work/hello" "$work/layout" << 'EOF' || { echo "restricted: cannot make the image"; exit 1; }
import hashlib, io, json, os, sys, tarfile
src, out = sys.argv[1], sys.argv[2]
os.makedirs(out + "/blobs/sha256")
def blob(b, kind):
    d = hashlib.sha256(b).hexdigest()
    open(f"{out}/blobs/sha256/{d}", "wb").write(b)
    return {"mediaType": kind, "digest": "sha256:" + d, "size": len(b)}
t = io.BytesIO()
with tarfile.open(fileobj=t, mode="w") as a:
    i = a.gettarinfo(src, "hello")
    i.uid = i.gid = 0; i.uname = i.gname = ""; i.mode = 0o755
    a.addfile(i, open(src, "rb"))
layer = blob(t.getvalue(), "application/vnd.oci.image.layer.v1.tar")
cfg = blob(json.dumps({"architecture": "amd64", "os": "linux", "config": {"Entrypoint": ["/hello"]},
                       "rootfs": {"type": "layers", "diff_ids": [layer["digest"]]}}).encode(), "application/vnd.oci.image.config.v1+json")
man = blob(json.dumps({"schemaVersion": 2, "mediaType": "application/vnd.oci.image.manifest.v1+json", "config": cfg, "layers": [layer]}).encode(),
           "application/vnd.oci.image.manifest.v1+json")
json.dump({"schemaVersion": 2, "manifests": [man]}, open(out + "/index.json", "w"))
open(out + "/oci-layout", "w").write('{"imageLayoutVersion":"1.0.0"}')
EOF
"$work/snowglob" image load "$work/layout" --name r --data "$work/data0" > "$work/out" 2>&1 || { cat "$work/out"; exit 1; }
chown -R 65534:65534 "$work/data0"

# ---- the cases -------------------------------------------------------------------------------------------------------
say() { printf 'restricted: %-62s %s\n' "$1" "$2"; [ "$2" = ok ] || { rc=1; grep -v '^snowglob: limited' "$work/out" | tail -n 8; }; }
# as nobody, without capabilities and W+X; then `limits` (prlimit's) and, with `noproc`, an empty /proc
nobody() {
    local hide=$1 limits data
    read -ra limits <<< "$2"
    shift 2
    data=$(mktemp -d "$work/data.XXXX") && cp -a "$work/data0/." "$data" && chown 65534:65534 "$data"
    local run=(setpriv --reuid=65534 --regid=65534 --clear-groups --inh-caps=-all --bounding-set=-all --no-new-privs
        prlimit "${limits[@]}" -- "$work/nowx" "$work/snowglob" "$@")
    [ "$1" = run ] && run+=(--data "$data")
    if [ "$hide" = noproc ]; then
        timeout 120 unshare -m --propagation private sh -c 'mount -t tmpfs -o ro,mode=555 none /proc && exec "$@"' sh "${run[@]}"
    else
        timeout 120 "${run[@]}"
    fi > "$work/out" 2>&1
}
# The run went as it should: `ran` a guest that said so, or `stops`: a message with `words`, a status of 1, no signal.
expect() {
    local what=$1 how=$2 code=$3 words=${4:-}
    if [ "$how" = ran ] && [ "$code" = 0 ] && grep -q '^restricted: the guest ran' "$work/out"; then
        say "$what" ok
    elif [ "$how" = stops ] && [ "$code" = 1 ] && grep -q -- "$words" "$work/out"; then
        say "$what" ok
    else
        say "$what" "FAILED (status $code)"
    fi
}
nobody proc "--as=$AS --nofile=$FILES" check; c=$?
[ $c = 0 ] || [ $c = 1 ] && grep -q 'limited.*make code while they run' "$work/out" && say "check sees that W+X is forbidden" ok ||
    say "check sees that W+X is forbidden" "FAILED (status $c)"
nobody proc "--as=$AS --nofile=$FILES" run local:r; expect "a guest runs as nobody, no capabilities, no W+X, $((AS >> 30)) GiB, $FILES files" ran $?
nobody proc "--as=$((8 << 30)) --nofile=$FILES" run local:r; expect "8 GiB of address space: stops and says so" stops $? 'IMPOSSIBLE  address space'
nobody proc "--as=$AS --nofile=64" run local:r; expect "64 descriptors: stops and says so" stops $? 'IMPOSSIBLE  open files'
nobody noproc "--as=$AS --nofile=$FILES" run local:r; expect "no /proc: stops and says why" stops $? '/proc is needed'

# ---- Docker's default seccomp profile ---------------------------------------------------------------------------------
if docker info > /dev/null 2>&1; then
    empty=snowglob-restricted-empty:$$
    tar cf - -T /dev/null | docker import - "$empty" > /dev/null
    data=$(mktemp -d "$work/data.XXXX") && cp -a "$work/data0/." "$data" && chown 65534:65534 "$data"
    timeout 120 docker run --rm --user 65534:65534 --cap-drop ALL --security-opt no-new-privileges -v "$work:$work" "$empty" \
        "$work/snowglob" run local:r --data "$data" > "$work/out" 2>&1
    expect "a guest runs inside Docker, under its seccomp profile, as nobody" ran $?
    docker rmi "$empty" > /dev/null 2>&1
else
    echo "restricted: NOT RUN: Docker's seccomp profile: Docker does not run here"
fi
exit $rc
