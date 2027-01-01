#!/bin/sh
# Puts the test programs into the three containers (xpy, xcc, xpg), which run natively from there and are loaded by pk.
cd "$(dirname "$0")"
# A program that is not built or not there stops the script: its tests would run an old one, or none.
gcc() { command gcc "$@" || { echo "setup.sh: does not build: gcc $*" >&2; exit 1; }; }
docker() { command docker "$@" || { echo "setup.sh: failed: docker $(echo "$*" | head -1)" >&2; exit 1; }; }
# From here until the end the programs are of no known age: test.sh refuses them (current.sh).
for c in xpy xcc xpg; do docker exec $c rm -f /usr/local/share/snowglob-guests; done
SUM=$(./current.sh sum)
gcc -O2 -static -w mt.c -o /tmp/mt -lpthread
gcc -O2 -static -w evil.c -o /tmp/evil -lpthread && docker cp -q /tmp/evil xcc:/usr/local/bin/evil
gcc -O2 -static -w tx.c -o /tmp/tx && docker cp -q /tmp/tx xpg:/usr/local/bin/tx; gcc -O2 -static pin.c -o /tmp/pin && docker cp -q /tmp/pin xpg:/usr/local/bin/pin
for f in tx.sh mix.sh; do docker cp -q $f xpg:/$f; done   # natively: docker exec -u 70 xpg pin 1 /mix.sh 1 6
gcc -O2 -static -w ../../../crates/crystal/tests/guest/bomb.c -o /tmp/bomb -lpthread && docker cp -q /tmp/bomb xcc:/usr/local/bin/bomb
gcc -O2 -static -w opened.c -o /tmp/opened -lpthread && docker cp -q /tmp/opened xcc:/usr/local/bin/opened
gcc -O2 -static -w shared.c -o /tmp/shared && docker cp -q /tmp/shared xcc:/usr/local/bin/shared
for c in py cc pg; do docker cp -q /tmp/mt x$c:/usr/local/bin/mt; done
docker exec xpy sh -c 'mkdir -p /work'
docker exec -i xpy sh -c 'cat > /work/gen.py' <<'P'
for i in range(8):
    open(f"/work/test_{i}.py","w").write('''
import json, re, subprocess, sys, sqlite3, pytest
def primes(n): return [p for p in range(2, n) if all(p % q for q in range(2, int(p**.5) + 1))]
@pytest.mark.parametrize("k", range(6))
def test_compute(k): assert len(primes(20000)) == 2262
def test_files(tmp_path):
    for i in range(100): (tmp_path / f"f{i}").write_text("x" * 5000)
    assert sum(len(p.read_text()) for p in tmp_path.iterdir()) == 500000
def test_json():
    d = {str(i): [i, str(i) * 3, {"a": i}] for i in range(8000)}
    assert json.loads(json.dumps(d)) == d
def test_child(): assert subprocess.run([sys.executable, "-c", "print(6*7)"], capture_output=True, text=True).stdout == "42\\n"
def test_db():
    c = sqlite3.connect(":memory:"); c.execute("create table t(a)")
    c.executemany("insert into t values(?)", ((i,) for i in range(20000)))
    assert c.execute("select sum(a) from t").fetchone()[0] == 199990000
''')
P
docker exec xpy python3 /work/gen.py
docker exec xcc sh -c 'mkdir -p /work && cd /work && for i in $(seq 12); do { echo "#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <pthread.h>"; for j in $(seq 40); do echo "int f${i}_$j(int n,char*s){int t=0;for(int i=0;i<n;i++){switch((i+$j)%7){case 0:t+=s[i%5]*$j;break;case 1:t^=i<<$((j%9));break;case 2:t-=strlen(s+i%3);break;default:t+=(int)sqrt(i*$j);}}printf(\"%d\",t);return t;}"; done; } > m$i.c; done
echo "int main(){return 0;}" > main.c
printf "O=\$(patsubst %%.c,%%.o,\$(wildcard *.c))\nall: prog\nprog: \$(O)\n\tgcc -o \$@ \$(O) -lm\n%%.o: %%.c\n\tgcc -O1 -c -o \$@ \$<\n" > Makefile'
gcc -O1 -static -pthread -w asked.c -o /tmp/asked && docker cp -q /tmp/asked xcc:/usr/local/bin/asked
gcc -O1 -static -pthread -w nsnum.c -o /tmp/nsnum && docker cp -q /tmp/nsnum xcc:/usr/local/bin/nsnum
for p in trace calls; do gcc -O1 -static -w -DDIR='"/usr/local/bin"' $p.c -o /tmp/$p -lpthread && docker cp -q /tmp/$p xcc:/usr/local/bin/$p && docker exec xcc sh -c "cp /usr/local/bin/$p /usr/local/bin/$p-suid && chmod 4755 /usr/local/bin/$p-suid"; done
docker exec -i xpg sh -c 'cat > /bench.sh; chmod 755 /bench.sh' <<'P'
#!/bin/sh
# bench.sh CLIENTS SECONDS: a new cluster, then transactions per second: read only, then read and write.
D=/tmp/d$$; export PGHOST=/tmp
initdb -D $D -A trust --no-sync >/dev/null 2>&1
postgres -D $D -c unix_socket_directories=/tmp -c listen_addresses= -c fsync=off >/tmp/log 2>&1 &
P=$!
for i in $(seq 200); do psql -c 'select 1' postgres >/dev/null 2>&1 && break; sleep 0.05; done
pgbench -i -s 4 -q postgres >/dev/null 2>&1
r=$(pgbench -n -S -c $1 -j $1 -T $2 postgres 2>&1 | sed -n 's/^tps = \([0-9]*\).*/\1/p')
w=$(pgbench -n -N -c $1 -j $1 -T $2 postgres 2>&1 | sed -n 's/^tps = \([0-9]*\).*/\1/p')
echo "$r $w"
kill -INT $P; wait $P; rm -rf $D
P
gcc -O2 -static -w ../../../crates/crystal/tests/guest/caps.c -o /tmp/caps && docker cp -q /tmp/caps xcc:/usr/local/bin/caps
gcc -O2 -static -w vfork.c -o /tmp/vfork -lpthread && docker cp -q /tmp/vfork xcc:/usr/local/bin/vfork
gcc -O2 -static -w tick.c -o /tmp/tick -lpthread && docker cp -q /tmp/tick xcc:/usr/local/bin/tick
for p in edges frames holds naps sleeper hoard mono futex wake once stuck steps spin hog victim fresh reads fixes notes gate; do gcc -O2 -static -w $p.c -o /tmp/$p -lpthread && docker cp -q /tmp/$p xcc:/usr/local/bin/$p; done
gcc -O1 -static -w stack.c -o /tmp/stack && docker cp -q /tmp/stack xcc:/usr/local/bin/stack
for p in xattr bloat bytes behind back punch handed; do gcc -O2 -static -w $p.c -o /tmp/$p && docker cp -q /tmp/$p xcc:/usr/local/bin/$p; done
docker exec xcc mkdir -p /own; for p in own/*.c; do n=$(basename $p .c); gcc -O2 -static -w -Iown $p -o /tmp/own_$n -lpthread -lm && docker cp -q /tmp/own_$n xcc:/own/$n; done
[ "$SUM" = "$(./current.sh sum)" ] || { echo "setup.sh: the sources changed while it ran" >&2; exit 1; }
echo "$SUM" > /tmp/snowglob-guests; for c in xpy xcc xpg; do docker exec $c mkdir -p /usr/local/share; docker cp -q /tmp/snowglob-guests $c:/usr/local/share/snowglob-guests; done
