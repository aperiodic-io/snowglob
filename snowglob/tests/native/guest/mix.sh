#!/bin/sh
# mix.sh CLIENTS SECONDS: queries as a web application sends them, each kind alone, then mixed. Transactions per second.
D=/tmp/d$$; export PGHOST=/tmp; W=/tmp/w$$; mkdir $W
initdb -D $D -A trust --no-sync >/dev/null 2>&1
postgres -D $D -c unix_socket_directories=/tmp -c listen_addresses= -c fsync=off >/tmp/log 2>&1 &
P=$!
for i in $(seq 200); do psql -c 'select 1' postgres >/dev/null 2>&1 && break; sleep 0.05; done
pgbench -i -s 4 -q postgres >/dev/null 2>&1
cat > $W/lookup <<X
\set a random(1, 390000)
select abalance from pgbench_accounts where aid = :a;
X
cat > $W/list <<X
\set a random(1, 390000)
select aid, abalance, filler from pgbench_accounts where aid between :a and :a + 200 order by abalance, aid desc limit 20;
X
cat > $W/join <<X
\set a random(1, 390000)
select b.bid, count(*), sum(a.abalance), max(length(a.filler)) from pgbench_accounts a join pgbench_branches b using (bid) where a.aid between :a and :a + 3000 group by 1 order by 2;
X
cat > $W/write <<X
\set a random(1, 390000)
\set d random(-5000, 5000)
begin;
select abalance from pgbench_accounts where aid = :a for update;
update pgbench_accounts set abalance = abalance + :d where aid = :a;
insert into pgbench_history (tid, bid, aid, delta, mtime) values (1, 1, :a, :d, current_timestamp);
commit;
X
cat > $W/report <<X
\set a random(1, 300000)
select bid, count(*), avg(abalance), count(distinct abalance) from pgbench_accounts where aid between :a and :a + 50000 group by bid;
X
r() { n=$1; shift; echo "$n $(pgbench -n -c $C -j $C -T $S "$@" postgres 2>&1 | sed -n 's/^tps = \([0-9.]*\).*/\1/p')"; }
C=$1; S=$2
psql -q -c 'select count(*), sum(length(filler)) from pgbench_accounts' postgres >/dev/null
for k in lookup list join write report; do r $k -f $W/$k; done
r mix -f $W/lookup@40 -f $W/list@30 -f $W/join@10 -f $W/write@18 -f $W/report@2
kill -INT $P; wait $P; rm -rf $D $W
