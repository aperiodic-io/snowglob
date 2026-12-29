#!/bin/sh
# tx.sh COUNT [pgbench options]: a new cluster, then COUNT transactions of one client, between two marks in the trace.
D=/tmp/d$$; export PGHOST=/tmp; N=$1; shift
initdb -D $D -A trust --no-sync >/dev/null 2>&1
postgres -D $D -c unix_socket_directories=/tmp -c listen_addresses= -c fsync=off -c autovacuum=off >/tmp/log 2>&1 &
P=$!
for i in $(seq 200); do psql -c 'select 1' postgres >/dev/null 2>&1 && break; sleep 0.05; done
pgbench -i -s 4 -q postgres >/dev/null 2>&1
pgbench -n -c 1 -j 1 -t $N "$@" postgres 2>&1 | grep -E "^(tps|latency av)"
kill -INT $P; wait $P; rm -rf $D
