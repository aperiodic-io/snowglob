"""sqlite3: files, transactions, WAL, concurrent writers in processes, blobs, functions, rollback"""
import os, sqlite3, subprocess, sys, threading
c = sqlite3.connect("t.db")
print(c.execute("pragma journal_mode").fetchone(), c.execute("pragma integrity_check").fetchone())
c.execute("create table t(id integer primary key, name text unique, v real, b blob)")
with c: c.executemany("insert into t(name, v, b) values(?,?,?)", ((f"n{i}", i / 3, bytes([i % 256]) * 10) for i in range(5000)))
print(c.execute("select count(*), sum(v), max(name), sum(length(b)) from t").fetchone())
try:
    with c:
        c.execute("delete from t")
        c.execute("insert into t(name) values('x')"); c.execute("insert into t(name) values('x')")
except sqlite3.IntegrityError as e: print("IntegrityError", e)
print(c.execute("select count(*) from t").fetchone())
c.create_function("rev", 1, lambda s: s[::-1])
print(c.execute("select rev(name), v, b from t where id between 100 and 102").fetchall())
print(c.execute("with recursive f(a, b) as (select 0, 1 union all select b, a + b from f where b < 1000) select group_concat(a) from f").fetchone())
print(c.execute("explain query plan select * from t where name = 'n5'").fetchall()[0][3])
c.execute("create table n(x)"); c.commit()
prog = "import sqlite3,sys\nc = sqlite3.connect('t.db', timeout=60, isolation_level=None)\nfor i in range(25):\n c.execute('begin immediate'); c.execute('insert into n values(?)', (int(sys.argv[1]) * 1000 + i,)); c.execute('commit')"
def race():
    ps = [subprocess.Popen([sys.executable, "-c", prog, str(k)]) for k in range(4)]
    print([p.wait() for p in ps], c.execute("select count(*), count(distinct x), sum(x) from n").fetchone())
race()
print(c.execute("pragma journal_mode=wal").fetchone()); c.execute("delete from n"); c.commit()
race()
print(sorted(f for f in os.listdir() if f.startswith("t.db")))
r = sqlite3.connect("t.db"); r.execute("begin"); a = r.execute("select count(*) from n").fetchone(); c.execute("insert into n values(1)"); c.commit()
print("snapshot", a == r.execute("select count(*) from n").fetchone(), c.execute("select count(*) from n").fetchone()); r.close()
w = sqlite3.connect("t.db", timeout=0.05, isolation_level=None); w.execute("begin immediate")
try: sqlite3.connect("t.db", timeout=0.05, isolation_level=None).execute("begin immediate")
except sqlite3.OperationalError as e: print("OperationalError", e)
w.execute("rollback"); w.close()
m = sqlite3.connect(":memory:"); c.backup(m); print(m.execute("select count(*) from t").fetchone())
c.execute("vacuum"); c.close(); print(sorted(f for f in os.listdir() if f.startswith("t.db")), open("t.db", "rb").read(15))
m.execute("vacuum into 'copy.db'")
with open("copy.db", "r+b") as f: f.seek(4096); f.write(b"garbage" * 500)
try: print("corruption found", sqlite3.connect("copy.db").execute("pragma integrity_check").fetchone() != ("ok",))
except sqlite3.DatabaseError as e: print("corruption found", True)
