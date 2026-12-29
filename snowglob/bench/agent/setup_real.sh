#!/bin/sh
# Roots for the set `real`: .cache/real-x86_64 (ready to use) and .cache/real-riscv64 (same content, no database yet). After setup.sh.
set -e
cd "$(dirname "$0")"; . ./pins.env; mkdir -p .cache/dj
fetch() { f=.cache/dj/$(basename "$1"); [ -f "$f" ] || curl -sfL -o "$f" "$1"; echo "$2  $f" | sha256sum -c --quiet; }
fetch $DJANGO $DJANGO_SHA256; fetch $ASGIREF $ASGIREF_SHA256; fetch $SQLPARSE $SQLPARSE_SHA256
CA=${SSL_CERT_FILE:-/etc/ssl/certs/ca-certificates.crt}
apks() { # root: packages on top of rootfs-ARCH; the find list lets the harness tell what is new against the stock image
  cp "$CA" $1/tmp/ca.crt; cp /etc/resolv.conf $1/etc/
  chroot $1 /usr/bin/env SSL_CERT_FILE=/tmp/ca.crt https_proxy="$HTTPS_PROXY" /sbin/apk add --no-cache $REAL_APK; }
X=.cache/real-x86_64 V=.cache/real-riscv64
[ -d $X ] || {
  P=$X.part; rm -rf .cache/real-x86_64.part; cp -a .cache/rootfs-x86_64 $P; apks $P > .cache/apk-real-x86_64.log
  mkdir -p $P/dev/shm $P/bench/real $P/srv/index $P/work; chmod 1777 $P/dev/shm $P/tmp
  i=0; for n in "null 1 3" "zero 1 5" "random 1 8" "urandom 1 9"; do set -- $n; [ -e $P/dev/$1 ] || mknod -m 666 $P/dev/$1 c $2 $3; done
  cp -r guest/real/. $P/bench/real/; cp ../../postgres/snowglob.conf $P/bench/; cp .cache/dj/*.whl $P/srv/index/
  tar -xzf .cache/dj/django-6.1.4.tar.gz -C $P/work --strip-components=1 --no-same-owner
  E="/usr/bin/env -i PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin HOME=/root LANG=en_US.utf8 PGDATA=/var/lib/postgresql/data PYTHONPATH=/work"
  chroot $P $E sh /bench/real/prepare.sh; chroot $P $E sh /bench/real/initdb.sh
  mv $P $X; }
[ -d $V ] || {
  P=$V.part; rm -rf .cache/real-riscv64.part; cp -a .cache/rootfs-riscv64 $P; apks $P > .cache/apk-real-riscv64.log
  chmod 1777 $P/tmp; mkdir -p $P/dev/shm
  S=usr/lib/python3.14/site-packages
  tar -C $X -cf - work data srv bench etc/gitconfig $S/asgiref $S/sqlparse | tar -C $P -xf -
  mv $P $V; }
echo roots ready
