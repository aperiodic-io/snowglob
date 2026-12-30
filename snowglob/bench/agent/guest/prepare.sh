#!/bin/sh
# Runs once inside every backend's base sandbox, as root. Expects /bench (this directory); leaves the project in
# /work and a seeded, running Postgres.
set -e
export PGUSER=postgres PGDATABASE=postgres
chmod 1777 /tmp
mkdir -p /work /branches /var/run/postgresql
cp -r /bench/project/. /work/
cd /work
mkdir -p data
python3 - <<'P'
st = ["new", "paid", "shipped", "cancelled"]
with open("data/orders.csv", "w") as f:
    f.write("id,customer,cents,status\n")
    for i in range(1, 2001):
        f.write(f"{i},c{1 + i * 7919 % 97},{100 + i * 104729 % 150000},{st[i * 31 % 4]}\n")
P
# A 4 MB log to search, sort and compress.
awk 'BEGIN { x = 1; for (i = 0; i < 60000; i++) { x = (x * 16807) % 2147483647; printf "%d host%d GET /item/%d %d %d\n", i, x % 50, x % 5000, (x % 13 ? 200 : 500), x % 90000 } }' > data/access.log
printf '__pycache__/\n' > .gitignore
git config --global user.name agent; git config --global user.email agent@example.invalid
git config --global init.defaultBranch main; git config --global gc.auto 0; git config --global --add safe.directory '*'
git init -q; git add -A; git commit -qm start
rm -rf "$PGDATA"; mkdir -p "$PGDATA"; chown -R postgres:postgres "$PGDATA" /var/run/postgresql; chmod 700 "$PGDATA"
su postgres -c "initdb -D $PGDATA -A trust -E UTF8 --locale=C" > /tmp/initdb.log
# The same settings everywhere: what snowglob's server installs for Postgres images.
[ -e /etc/snowglob/postgresql.conf ] || { mkdir -p /etc/snowglob; cp /bench/snowglob.conf /etc/snowglob/postgresql.conf; }
printf "include '/etc/snowglob/postgresql.conf'\nlisten_addresses = ''\n" >> "$PGDATA/postgresql.conf"
sh /bench/pgstart.sh
psql -qXc 'create database app'
psql -qXd app -v ON_ERROR_STOP=1 -f /bench/schema.sql
psql -qXc checkpoint
# Warm-up, so that byte code exists and buffers are filled in every backend alike.
PGDATABASE=app python3 -m pytest -q >/dev/null 2>&1 || true
python3 tools/report.py >/dev/null
echo prepared
