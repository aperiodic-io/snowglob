#!/bin/sh
# Database with the app's schema and rows. Leaves Postgres stopped.
set -e
export PGUSER=postgres PGDATABASE=postgres
chmod 1777 /tmp
mkdir -p "$PGDATA" /var/run/postgresql
chown -R postgres:postgres "$PGDATA" /var/run/postgresql; chmod 700 "$PGDATA"
su postgres -c "initdb -D $PGDATA -A trust -E UTF8 --locale=C" > /tmp/initdb.log 2>&1
[ -e /etc/snowglob/postgresql.conf ] || { mkdir -p /etc/snowglob; cp /bench/snowglob.conf /etc/snowglob/postgresql.conf; }
printf "include '/etc/snowglob/postgresql.conf'\nlisten_addresses = ''\n" >> "$PGDATA/postgresql.conf"
su postgres -c "pg_ctl -D $PGDATA -w -t 120 -l /tmp/pg.log start" > /dev/null
psql -qXc 'create database app'
cd /work/app
python3 manage.py migrate -v0
psql -qXd app -v ON_ERROR_STOP=1 -f /bench/real/seed.sql -c 'vacuum analyze' -c checkpoint
su postgres -c "pg_ctl -D $PGDATA -w -m fast stop" > /dev/null
rm -f /tmp/pg.log /tmp/initdb.log
