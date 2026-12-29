#!/bin/sh
# bank.sh CLIENTS SECONDS SCALE BUFFERS: reads and writes per second of a new Postgres. Checks the sum of all accounts.
D=/tmp/d$$; export PGHOST=/tmp
initdb -D $D -A trust --no-sync >/dev/null 2>&1
postgres -D $D -c unix_socket_directories=/tmp -c listen_addresses= -c fsync=off -c max_connections=250 -c shared_buffers=$4 >/tmp/log 2>&1 &
P=$!
for i in $(seq 200); do psql -c 'select 1' postgres >/dev/null 2>&1 && break; sleep 0.05; done
pgbench -i -s $3 -q postgres >/dev/null 2>&1
r=$(pgbench -n -S -c $1 -j 4 -T $2 postgres 2>&1 | sed -n 's/^tps = \([0-9]*\).*/\1/p')
w=$(pgbench -n -N -c $1 -j 4 -T $2 postgres 2>&1 | sed -n 's/^tps = \([0-9]*\).*/\1/p')
s=$(psql -At postgres -c 'select (select sum(abalance) from pgbench_accounts)=(select sum(delta) from pgbench_history)')
echo "read $r write $w right $s"
kill -INT $P; wait $P; rm -rf $D
