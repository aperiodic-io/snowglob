#!/bin/bash
# image.sh <new dir> <layer dir of postgres:17-alpine riscv64> [patched postgres]
#
# Makes a layer directory for bench/ (and the kernel's examples): the stock layers, untouched, plus one with
# snowglob.conf and an init script. With a third argument also the patched server and snowglob-patched.conf.
# Get the stock layers with scripts/image-layers.py library/postgres 17-alpine riscv64 <layer dir>.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"; out=$(cd "$1" && pwd) stock=$(cd "$2" && pwd)
[ -z "$(ls -A "$out")" ] || { echo "$out is not empty" >&2; exit 1; }
ln -s "$stock"/*.tar "$out"/
top=$(mktemp -d); trap 'rm -rf "${top:?}"' EXIT
mkdir -p "$top/etc/snowglob" "$top/docker-entrypoint-initdb.d"
cp "$here/snowglob.conf" "$top/etc/snowglob/"
if [ $# -gt 2 ]; then
  cp "$here/snowglob-patched.conf" "$top/etc/snowglob/"
  mkdir -p "$top/usr/local/bin"
  llvm-strip -o "$top/usr/local/bin/postgres" "$3"
  chmod 755 "$top/usr/local/bin/postgres"
fi
# Clients from 10.0.2.2 log in without a password, all others with SCRAM, so one machine measures both.
cat > "$top/docker-entrypoint-initdb.d/10-snowglob.sh" <<'SH'
printf 'local all all trust\nhost all all 10.0.2.2/32 trust\nhost all all 0.0.0.0/0 scram-sha-256\n' > "$PGDATA/pg_hba.conf"
if [ -z "$SNOWGLOB_STOCK_CONF" ]; then
  echo "include '/etc/snowglob/snowglob.conf'" >> "$PGDATA/postgresql.conf"
  # 17 does not know this one. The default of 18, "worker", adds processes and two switches per read.
  case $(postgres --version) in *" 17."*) ;; *) echo "io_method = sync" >> "$PGDATA/postgresql.conf" ;; esac
  if [ -e /etc/snowglob/snowglob-patched.conf ]; then echo "include '/etc/snowglob/snowglob-patched.conf'" >> "$PGDATA/postgresql.conf"; fi
else
  echo "jit = off" >> "$PGDATA/postgresql.conf"
fi
psql -qU postgres -c 'create table kv (id int primary key, v int)' -c 'insert into kv select i, i from generate_series(1, 10000) i' -c 'vacuum analyze'
SH
chmod 755 "$top" "$top/docker-entrypoint-initdb.d/10-snowglob.sh"
tar --owner=0 --group=0 --mtime=@0 --sort=name -C "$top" -cf "$out/90-snowglob.tar" etc docker-entrypoint-initdb.d $([ $# -gt 2 ] && echo usr)
ls "$out"
