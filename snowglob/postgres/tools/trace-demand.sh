#!/bin/bash
# trace-demand.sh <riscv64 rootfs prepared by rootfs.sh> <out dir>
# Set NATIVE=1 (with an amd64 rootfs of the same tag) to trace with strace instead, as a cross-check.
# Runs the stock entrypoint (initdb included) and a broad workload with qemu's -strace on everything.
set -uo pipefail
umask 0   # the entrypoint starts as root and re-execs itself as postgres; both write the trace
root=$1 out=$2 here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out" "$root/trace"; rm -f "$root"/trace/* "$out"/*; chmod 777 "$root/trace"
rm -rf "$root"/var/lib/postgresql/data/*
python3 "$here/mc.py" "$root/trace/mc" 2
Q="QEMU_LOG_FILENAME=/trace/s.%d QEMU_STRACE=1 QEMU_PLUGIN=/opt/qemu/motecount.so,out=/trace/mc,marks=/opt/qemu/marks"
E="env -i PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin LANG=en_US.utf8 HOME=/root PG_MAJOR=17 PGDATA=/var/lib/postgresql/data"
port=${PORT:-5499}
if [ -n "${NATIVE:-}" ]; then Q=; strc() { strace -ff -s 80 -o "$root/trace/s$BASHPID" "$@"; }; T=strc; else T=; fi
guest() { $T chroot "$root" $E $Q PGPASSWORD=secret "$@"; }
psql_() { guest psql -X -v ON_ERROR_STOP=1 -h 127.0.0.1 -p $port -U postgres "$@"; }
$T chroot "$root" $E $Q POSTGRES_PASSWORD=secret docker-entrypoint.sh postgres -p $port -c autovacuum_naptime=5s \
  -c log_checkpoints=on -c max_wal_size=48MB -c checkpoint_timeout=30s -c fsync=on > "$out/server.log" 2>&1 &
srv=$!
for i in $(seq 240); do grep -q 'init process complete' "$out/server.log" && grep -c 'ready to accept' "$out/server.log" | grep -q 2 && break
  kill -0 $srv || exit 1; sleep 0.5; done
echo "server up after $SECONDS s"
psql_ <<'SQL' > "$out/psql.log" 2>&1
select backend_type, pid from pg_stat_activity;
create extension pgcrypto; create extension pg_trgm;
select crypt('x', gen_salt('bf', 4)), gen_random_uuid(), digest('a','sha256');
create table t(id serial primary key, v text, n int);
insert into t(v,n) select md5(i::text), i from generate_series(1,20000) i;
create index on t using gin (v gin_trgm_ops); create index on t(n);
select count(*) from t where v like '%abc%';
set max_parallel_workers_per_gather=2; set parallel_setup_cost=0; set parallel_tuple_cost=0; set min_parallel_table_scan_size=0;
set debug_parallel_query=on; select sum(n) from t; explain analyze select v, count(*) from t group by v order by 2 desc limit 3;
set work_mem='64kB'; select v from t order by v desc limit 2 offset 15000;
begin; update t set n=n+1 where id<5000; savepoint a; delete from t where id<100; rollback to a; commit;
vacuum (analyze, verbose) t; vacuum full t; reindex table t; cluster t using t_pkey; checkpoint;
create database d2; drop database d2;
listen ch; notify ch, 'hello'; create temp table tt as select * from t; discard all;
select pg_sleep(0.1); set statement_timeout='50ms';
\set ON_ERROR_STOP off
select pg_sleep(1);
reset statement_timeout; set lock_timeout='10ms'; reset lock_timeout;
select pg_reload_conf(); select pg_switch_wal(); select pg_stat_file('postgresql.conf'); select count(*) from pg_ls_waldir();
create tablespace ts location '/tmp/ts';
copy t to stdout \g /dev/null
\copy t to '/tmp/t.txt'
truncate t;
\copy t from '/tmp/t.txt'
SQL
echo "psql done after $SECONDS s"
guest pgbench -h 127.0.0.1 -p $port -U postgres -i -s 1 postgres > "$out/pgbench-i.log" 2>&1
guest pgbench -h 127.0.0.1 -p $port -U postgres -c 4 -j 2 -T 8 postgres > "$out/pgbench.log" 2>&1
guest psql -X -h /var/run/postgresql -p $port -U postgres -c 'select 1' > "$out/unix.log" 2>&1
sleep ${IDLE:-12}   # idle: autovacuum, bgwriter hibernation, checkpoint timeout
stop() { kill -$1 "$(head -1 "$root/var/lib/postgresql/data/postmaster.pid")"; wait $2; } # signal, shell job
stop QUIT $srv   # immediate shutdown, so that the second start goes through crash recovery
$T chroot "$root" $E $Q docker-entrypoint.sh postgres -p $port > "$out/server2.log" 2>&1 &
srv=$!
for i in $(seq 240); do grep -q 'ready to accept' "$out/server2.log" && break; sleep 0.25; done
psql_ -c 'select count(*) from t' > "$out/recovered.log" 2>&1
stop INT $srv
echo "done after $SECONDS s"; du -sh "$root/trace"
