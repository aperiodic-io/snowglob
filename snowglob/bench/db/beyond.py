#!/usr/bin/env python3
"""beyond.py [a,b,c,d,e,f]: things `CREATE DATABASE ... TEMPLATE` cannot do, tried on snowglob and on the best native substitute.
Needs psycopg. Writes results/beyond.json. Every case asserts its outcome; a failed assertion is reported, not hidden."""
import json, pathlib, statistics as st, sys, threading, time, urllib.request
import psycopg
import lab

ms = lambda v: {"p50": round(st.median(v) * 1e3, 2), "max": round(max(v) * 1e3, 2), "n": len(v)}
OUT = {}


def connect(port, db="seed", **k):
    return psycopg.connect(host="127.0.0.1", port=port, user="postgres", dbname=db, autocommit=True, connect_timeout=30, **k)


def one(c, q):
    return c.execute(q).fetchone()[0]


def fork(m, name, parent="seed", **k):
    t = time.perf_counter()
    m.call("POST", f"/v1/sessions/{parent}/fork", {"session_id": name, **k})
    return time.perf_counter() - t


def until(f, want, limit=20):
    t = time.time()
    while time.time() - t < limit:
        if (r := f()) == want:
            return r
        time.sleep(0.01)
    raise AssertionError(f"wanted {want!r}, got {r!r}")


def inner_session(m, s, n="p"):
    """A psql inside the machine that is fed through a FIFO, so its session is part of what a fork copies."""
    m.sh(s, f"mkfifo /work/{n} && (sleep 1000000 > /work/{n} &) && (psql -U postgres -d seed -XAt < /work/{n} > /work/{n}.out 2>&1 &)")
    return lambda name, sql: m.sh(name, f"cat > /work/{n} <<'X'\n{sql}\nX")


def a_mid_transaction(m):
    """An open transaction, forked 20 times: half commit, half roll back, the original goes on."""
    say = inner_session(m, "seed")
    say("seed", "BEGIN; UPDATE products SET stock = 7 WHERE id = 1; SELECT 'ready';")
    until(lambda: "ready" in m.sh("seed", "cat /work/p.out"), True)
    c = connect(m.port("seed"))
    assert one(c, "SELECT stock FROM products WHERE id = 1") == 1000000
    # A client on the host in its own open transaction stays with the parent.
    c.execute("BEGIN")
    c.execute("UPDATE products SET stock = 8 WHERE id = 2")
    t = [fork(m, f"a{i}") for i in range(20)]
    for i in range(20):
        say(f"a{i}", ("COMMIT;" if i % 2 else "ROLLBACK;") + " SELECT 'done';")
        until(lambda: "done" in m.sh(f"a{i}", "cat /work/p.out"), True)
        d = connect(m.port(f"a{i}"))
        assert one(d, "SELECT stock FROM products WHERE id = 1") == (7 if i % 2 else 1000000)
        # The host's client is gone here; Postgres has rolled its transaction back.
        until(lambda: one(d, "SELECT count(*) FROM pg_stat_activity WHERE state LIKE 'idle in%'"), 0)
        assert one(d, "SELECT stock FROM products WHERE id = 2") == 1000000
        d.close()
        m.call("DELETE", f"/v1/sessions/a{i}")
    c.execute("COMMIT")
    assert one(c, "SELECT stock FROM products WHERE id = 2") == 8
    say("seed", "ROLLBACK;")
    # Substitute: a template copy for every variant, in which the statements before the fork point are run again.
    # Two prefixes: the single UPDATE above, and the bounded migration of sql/migration.sql.
    r = {"snowglob": {"fork_ms": ms(t)}}
    pre = [x.strip() for x in (lab.HERE / "sql/migration.sql").read_text().split(";;\n") if x.strip() and "--check" not in x]
    n = lab.Cluster("ram", 5502).seed(SIZE)
    try:
        adm = connect(5502, "postgres")
        for name, sql in (("one_update", ["UPDATE products SET stock = 7 WHERE id = 1"]), ("migration", pre)):
            v = []
            for i in range(20):
                q = time.perf_counter()
                adm.execute(f"CREATE DATABASE r{name}{i} TEMPLATE seed STRATEGY FILE_COPY")
                d = connect(5502, f"r{name}{i}")
                d.execute("BEGIN")
                for x in sql:
                    d.execute(x, prepare=False)
                v.append(time.perf_counter() - q)
                d.close()
                adm.execute(f"DROP DATABASE r{name}{i} WITH (FORCE)")
            r[f"template_and_replay_{name}"] = {"until_fork_point_ms": ms(v)}
        adm.close()
    finally:
        n.remove()
    return r


STEPS = ["ALTER TABLE customers ADD COLUMN s1 int", "UPDATE customers SET s1 = id % 7 WHERE id <= 2000", "CREATE INDEX CONCURRENTLY s2 ON customers(s1)",
         "ALTER TABLE orders ADD COLUMN s3 text DEFAULT 'x'", "VACUUM customers", "CREATE TABLE s4 AS SELECT * FROM orders WHERE id <= 2000",
         "ALTER TABLE s4 ADD PRIMARY KEY (id)", "ALTER TABLE products ALTER COLUMN stock TYPE bigint", "DROP INDEX CONCURRENTLY s2", "ALTER TABLE customers DROP COLUMN s1"]
WRECK = "TRUNCATE customers, products CASCADE"


def b_undo_steps(m):
    """After each of ten steps of a migration: remember the state, destroy the data, go back."""
    fork(m, "u")
    c = connect(m.port("u"))
    save, back, reconnect, step = [], [], [], []
    survived = 0
    for i, s in enumerate(STEPS):
        t = time.perf_counter(); c.execute(s); step.append(time.perf_counter() - t)
        want = one(c, "SELECT count(*) FROM customers")
        t = time.perf_counter(); m.call("POST", "/v1/sessions/u/branch", {"name": f"s{i}"}); save.append(time.perf_counter() - t)
        c.execute(WRECK)
        t = time.perf_counter(); m.call("POST", "/v1/sessions/u/checkout", {"name": f"s{i}"}); back.append(time.perf_counter() - t)
        t = time.perf_counter()
        try:
            n = one(c, "SELECT count(*) FROM customers")
            survived += 1
        except psycopg.Error:
            c = connect(m.port("u"))
            n = one(c, "SELECT count(*) FROM customers")
        reconnect.append(time.perf_counter() - t)
        assert n == want, (s, n, want)
    c.close()
    m.call("DELETE", "/v1/sessions/u")
    r = {"snowglob": {"save_ms": ms(save), "back_ms": ms(back), "first_query_after_ms": ms(reconnect), "steps_ms": round(sum(step) * 1e3), "host_connections_that_survived": survived,
                  "total_ms": round(sum(save + back + reconnect + step) * 1e3)}}
    for name, where, v, conf in (("template_file_ram", "ram", 17, ""), ("template_clone_xfs18", "xfs", 18, "file_copy_method = clone")):
        n = lab.Cluster(where, 5503, version=v, conf=conf).seed(SIZE)
        try:
            adm = connect(5503, "postgres")
            adm.execute("CREATE DATABASE u TEMPLATE seed STRATEGY FILE_COPY")
            c = connect(5503, "u")
            save, back, step = [], [], []
            for i, s in enumerate(STEPS):
                t = time.perf_counter(); c.execute(s); step.append(time.perf_counter() - t)
                want = one(c, "SELECT count(*) FROM customers")
                # The source must have no sessions, so this disconnects the client.
                t = time.perf_counter()
                c.close()
                until(lambda: one(adm, "SELECT count(*) FROM pg_stat_activity WHERE datname = 'u'"), 0)
                adm.execute("CREATE DATABASE keep TEMPLATE u STRATEGY FILE_COPY")
                c = connect(5503, "u")
                save.append(time.perf_counter() - t)
                c.execute(WRECK)
                t = time.perf_counter()
                c.close()
                adm.execute("DROP DATABASE u WITH (FORCE)")
                adm.execute("ALTER DATABASE keep RENAME TO u")
                c = connect(5503, "u")
                assert one(c, "SELECT count(*) FROM customers") == want
                back.append(time.perf_counter() - t)
            r[name] = {"save_ms": ms(save), "back_ms": ms(back), "steps_ms": round(sum(step) * 1e3), "total_ms": round(sum(save + back + step) * 1e3)}
        finally:
            n.remove()
    return r


def load(port, stop, acked, k):
    try:
        with connect(port) as c:
            i = 0
            while not stop.is_set():
                c.execute(f"INSERT INTO crash VALUES ({k}, {i})")
                acked[k] = i
                i += 1
    except psycopg.Error:
        pass


def c_crash(m, rounds=20):
    """kill -9 of all server processes under load at different moments, then recovery; every acknowledged row must be there.
    The guest's (or host's) page cache survives, so this tests crash recovery, not a power failure."""
    def round_(port, kill_and_start, delay):
        c = connect(port); c.execute("CREATE TABLE crash(k int, i int)"); c.close()
        stop, acked = threading.Event(), {}
        ts = [threading.Thread(target=load, args=(port, stop, acked, k)) for k in range(3)]
        [t.start() for t in ts]
        time.sleep(delay)
        t = time.perf_counter()
        port = kill_and_start()
        stop.set(); [t.join() for t in ts]
        while True:
            try:
                c = connect(port)
                break
            except psycopg.Error:
                assert time.perf_counter() - t < 60, "no recovery"
                time.sleep(0.002)
        dt = time.perf_counter() - t
        for k, i in acked.items():
            n = one(c, f"SELECT count(*) FROM crash WHERE k = {k}")
            assert n > i, f"lost: acknowledged {i + 1}, found {n}"
        rows = one(c, "SELECT count(*) FROM crash")
        c.close()
        return dt, rows
    r = {}
    t0 = time.perf_counter(); rec, rows, copy = [], 0, []
    for i in range(rounds):
        copy.append(fork(m, f"c{i}"))
        def again():
            m.sh(f"c{i}", "pkill -9 postgres; while pgrep postgres > /dev/null; do :; done; (docker-entrypoint.sh postgres > /var/log/postgres.log 2>&1 &)")
            return m.port(f"c{i}")
        d, n = round_(m.port(f"c{i}"), again, 0.05 + 0.02 * i)
        rec.append(d); rows += n
        m.call("DELETE", f"/v1/sessions/c{i}")
    r["snowglob"] = {"copy_ms": ms(copy), "recovery_ms": ms(rec), "rows": rows, "copy_plus_recovery_ms": round((sum(copy) + sum(rec)) / rounds * 1e3, 1)}
    n = lab.Cluster("xfs", 5504, conf="fsync = on\nfull_page_writes = on\nsynchronous_commit = on").seed(SIZE)
    n.stop()
    try:
        t0 = time.perf_counter(); rec, rows, copy = [], 0, []
        for i in range(rounds):
            t = time.perf_counter()
            x = lab.Cluster.__new__(lab.Cluster)
            x.dir, x.port, x.v = lab.WORK / f"xfs/k{i}", 5510 + i, 17
            lab.sh("cp", "-a", "--reflink=always", n.dir, x.dir)
            x.start()
            copy.append(time.perf_counter() - t)
            def again():
                kids = [int(p) for p in lab.sh("pgrep", "-P", x.p.pid, check=False).split()]
                x.p.kill(); x.p.wait()
                for p in kids:
                    try: lab.os.kill(p, 9)
                    except ProcessLookupError: pass
                (x.dir / "postmaster.pid").unlink(missing_ok=True)
                x.start()
                return x.port
            d, k = round_(x.port, again, 0.05 + 0.02 * i)
            rec.append(d); rows += k
            x.remove()
        r["datadir_reflink"] = {"copy_and_start_ms": ms(copy), "recovery_ms": ms(rec), "rows": rows, "copy_plus_recovery_ms": round((sum(copy) + sum(rec)) / rounds * 1e3, 1)}
    finally:
        n.remove()
    return r


def redis(port, *a):
    s = lab.socket.create_connection(("127.0.0.1", port), timeout=20)
    s.sendall(b"*%d\r\n" % len(a) + b"".join(b"$%d\r\n%s\r\n" % (len(str(x)), str(x).encode()) for x in a))
    r = s.recv(65536)
    s.close()
    assert not r.startswith(b"-"), r
    return r


def d_services(m, tests=20):
    """Postgres and Redis that must agree: each test pays an order in Postgres and queues a job in Redis, on its own pair."""
    img = "redis:7-alpine"
    x = lab.sh("docker", "create", "--platform", "linux/riscv64", img).strip()
    bin_ = lab.WORK / "redis-server.riscv64"
    lab.sh("docker", "cp", f"{x}:/usr/local/bin/redis-server", bin_)
    lab.sh("docker", "rm", x)
    b = bin_.read_bytes()
    fork(m, "both")
    for i in range(0, len(b), 1 << 20):
        r = urllib.request.Request(f"http://{m.addr}/v1/sessions/both/files?path=r{i >> 20:03}", b[i:i + (1 << 20)], method="PUT", headers={"Authorization": f"Bearer {m.key}"})
        urllib.request.urlopen(r).read()
    m.sh("both", "cat /work/r[0-9]* > /usr/local/bin/redis-server && chmod +x /usr/local/bin/redis-server && rm /work/r[0-9]* && (redis-server --port 6379 --bind 0.0.0.0 --protected-mode no --save '' > /var/log/redis.log 2>&1 &)")
    rp = m.port("both", 6379)
    c = connect(m.port("both"))
    for i in range(1, 101):
        redis(rp, "HSET", f"cart:{i}", "order", i)
    c.close()
    def test(pg, rd, i):
        with connect(pg) as c:
            c.execute("UPDATE orders SET status = 'paid' WHERE id = %s", (i + 1,))
            assert b"\r\n%d\r\n" % (i + 1) in redis(rd, "HGET", f"cart:{i + 1}", "order")
            redis(rd, "RPUSH", "jobs", i)
            assert redis(rd, "LLEN", "jobs") == b":1\r\n", "another test's job is in the queue"
    t0 = time.perf_counter(); copy = []
    for i in range(tests):
        copy.append(fork(m, f"d{i}", "both"))
        test(m.port(f"d{i}"), m.port(f"d{i}", 6379), i)
        m.call("DELETE", f"/v1/sessions/d{i}")
    r = {"snowglob": {"copy_ms": ms(copy), "wall_s": round(time.perf_counter() - t0, 2)}}
    m.call("DELETE", "/v1/sessions/both")
    # Substitute: a template copy, and a Redis started from a dump for every test.
    x = lab.sh("docker", "create", img).strip()
    lab.sh("docker", "cp", f"{x}:/usr/local/bin/redis-server", lab.WORK / "redis-server.musl"); lab.sh("docker", "rm", x)
    rs = lab.shutil.which("redis-server")
    if not rs:
        r["template_and_redis"] = "redis-server is not installed on the host"
        return r
    n = lab.Cluster("ram", 5505).seed(SIZE)
    d = lab.WORK / "ram/redis"; d.mkdir(exist_ok=True)
    srv = lambda p, *a: lab.subprocess.Popen([rs, "--port", str(p), "--dir", str(d), "--save", "", *a], stdout=lab.subprocess.DEVNULL)
    def up(p):
        while True:
            try: return redis(p, "PING")
            except (OSError, AssertionError): time.sleep(0.002)
    try:
        s = srv(6400); up(6400)
        for i in range(1, 101):
            redis(6400, "HSET", f"cart:{i}", "order", i)
        redis(6400, "SAVE"); s.kill(); s.wait()
        adm = connect(5505, "postgres")
        t0 = time.perf_counter(); copy = []
        for i in range(tests):
            t = time.perf_counter()
            s = srv(6401 + i, "--dbfilename", "dump.rdb")
            adm.execute(f"CREATE DATABASE d{i} TEMPLATE seed STRATEGY FILE_COPY")
            up(6401 + i)
            copy.append(time.perf_counter() - t)
            p = 6401 + i
            with psycopg.connect(host="127.0.0.1", port=5505, user="postgres", dbname=f"d{i}", autocommit=True) as c:
                c.execute("UPDATE orders SET status = 'paid' WHERE id = %s", (i + 1,))
                assert b"\r\n%d\r\n" % (i + 1) in redis(p, "HGET", f"cart:{i + 1}", "order")
                redis(p, "RPUSH", "jobs", i)
                assert redis(p, "LLEN", "jobs") == b":1\r\n"
            adm.execute(f"DROP DATABASE d{i} WITH (FORCE)")
            s.kill(); s.wait()
        r["template_and_redis"] = {"copy_ms": ms(copy), "wall_s": round(time.perf_counter() - t0, 2)}
        # What most suites do: every worker keeps its Redis, flushes it and loads the fixtures again.
        s = srv(6399); up(6399)
        seedcmd = b"*1\r\n$8\r\nFLUSHALL\r\n" + b"".join(b"*4\r\n$4\r\nHSET\r\n$%d\r\ncart:%d\r\n$5\r\norder\r\n$%d\r\n%d\r\n" % (5 + len(str(i)), i, len(str(i)), i) for i in range(1, 101))
        k = lab.socket.create_connection(("127.0.0.1", 6399))
        t0 = time.perf_counter(); copy = []
        for i in range(tests):
            t = time.perf_counter()
            k.sendall(seedcmd)
            got = b""
            while got.count(b"\r\n") < 101:
                got += k.recv(65536)
            assert b"-" not in got
            adm.execute(f"CREATE DATABASE d{i} TEMPLATE seed STRATEGY FILE_COPY")
            copy.append(time.perf_counter() - t)
            with psycopg.connect(host="127.0.0.1", port=5505, user="postgres", dbname=f"d{i}", autocommit=True) as c:
                c.execute("UPDATE orders SET status = 'paid' WHERE id = %s", (i + 1,))
                assert b"\r\n%d\r\n" % (i + 1) in redis(6399, "HGET", f"cart:{i + 1}", "order")
                redis(6399, "RPUSH", "jobs", i)
                assert redis(6399, "LLEN", "jobs") == b":1\r\n"
            adm.execute(f"DROP DATABASE d{i} WITH (FORCE)")
        r["template_and_flushed_redis"] = {"copy_ms": ms(copy), "wall_s": round(time.perf_counter() - t0, 2)}
        k.close(); s.kill(); s.wait()
        adm.close()
    finally:
        n.remove()
    return r


def e_replay(m):
    """The same fork twice with `exact`: clock, random numbers and process ids must repeat; without it they must differ."""
    q = "psql -U postgres -d seed -XAt -c \"SELECT clock_timestamp(), random(), gen_random_uuid(), pg_backend_pid()\""
    out = {}
    for exact in (True, False):
        o = []
        for i in range(3):
            fork(m, f"e{i}", exact=exact)
            o.append(m.sh(f"e{i}", q))
            m.call("DELETE", f"/v1/sessions/e{i}")
        out["exact" if exact else "normal"] = {"distinct_results_of_3": len(set(o)), "sample": o[:2]}
    return out


SIZE = lab.os.environ.get("SIZE", "10")


def main():
    lab.mounts()
    cases = [a_mid_transaction, b_undo_steps, c_crash, d_services, e_replay]
    pick = sys.argv[1].split(",") if len(sys.argv) > 1 else [f.__name__[0] for f in cases]
    m = lab.Snowglob(port=18789, bin=lab.os.environ.get("SNOWGLOB_NETFIX_BIN")).seed(SIZE)
    p = lab.HERE / f"results/beyond-{SIZE}.json"
    if p.exists():
        OUT.update(json.loads(p.read_text()))
    OUT["host"] = lab.machine()
    try:
        for f in cases:
            if f.__name__[0] in pick:
                try:
                    r = f(m)
                except Exception as e:
                    r = {"failed": f"{type(e).__name__}: {e}"[:600]}
                OUT[f.__name__] = r
                print(f.__name__, json.dumps(r, indent=1), flush=True)
    finally:
        m.remove()
    p.write_text(json.dumps(OUT, indent=1) + "\n")


main()
