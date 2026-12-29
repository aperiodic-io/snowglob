#!/bin/sh
# Fetch and build everything agentbench.py needs into .cache/ (root, x86-64 Ubuntu 24.04, about 2 min plus the snowglob build).
set -e
cd "$(dirname "$0")"; . ./pins.env; mkdir -p .cache
command -v bwrap >/dev/null && command -v qemu-riscv64-static >/dev/null && command -v runc >/dev/null || {
  apt-get update -qq; DEBIAN_FRONTEND=noninteractive apt-get install -y -qq bubblewrap qemu-user-static runc gcc; }
cargo build --release --manifest-path ../../Cargo.toml -p snowglob-base-server
gcc -O2 -static -o .cache/execd guest/execd.c; gcc -O2 -static -o .cache/launch guest/launch.c
[ -d .cache/gvisor ] || {
  curl -sfL -o .cache/gvisor.tar.bz2 "https://storage.googleapis.com/gvisor/releases/release/$GVISOR/x86_64/gvisor.tar.bz2"
  echo "$GVISOR_SHA256  .cache/gvisor.tar.bz2" | sha256sum -c; mkdir .cache/gvisor; tar -xjf .cache/gvisor.tar.bz2 -C .cache/gvisor; }
python3 ../binfmt.py   # lets apk's scripts for riscv64 run
for pair in x86_64:amd64 riscv64:riscv64; do a=${pair%:*}; r=.cache/rootfs-$a
  [ -d $r ] && continue
  python3 -I ../fetch_image.py library/postgres "$POSTGRES_IMAGE" ${pair#*:} $r.part
  (cd $r.part; find . \( -type f -o -type l \) -printf '%P %s %T@\n' | sort) > .cache/before-$a.txt
  cp /etc/resolv.conf $r.part/etc/; cp "${SSL_CERT_FILE:-/etc/ssl/certs/ca-certificates.crt}" $r.part/tmp/ca.crt; chmod 1777 $r.part/tmp
  chroot $r.part /usr/bin/env SSL_CERT_FILE=/tmp/ca.crt https_proxy="$HTTPS_PROXY" /sbin/apk add --no-cache $APK > .cache/apk-$a.log
  mv $r.part $r
done
