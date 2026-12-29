#!/usr/bin/env python3
"""Acceptance suite for a PostgreSQL server behind a TCP endpoint. Standard library only.

    run.py --host H --port P --user U --password PW [--database D]
           [--kill-cmd 'CMD'] [--idle SECONDS] [--pgbench PATH] [--only a,b] [--json FILE]

Every check runs in a scratch database that is dropped at the end. The user must be a superuser.
--kill-cmd must stop the server or the whole machine without warning and start it again (from its durable
state); without it the recovery check is skipped. Exit status is 0 only if nothing failed."""
import argparse, hashlib, json, os, random, socket, statistics, struct, subprocess, sys, threading, time, traceback
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from pgwire import Conn, Disconnected, PgError, cstr, msg

TESTS = []
GONE = (Disconnected, OSError)


class Skip(Exception):
    pass


def test(fn):
    TESTS.append(fn)
    return fn


def eq(got, want, what="value"):
    if got != want:
        raise AssertionError(f"{what}: got {got!r:.200}, expected {want!r:.200}")


def fails(code, fn, *a, **k):
    try:
        fn(*a, **k)
    except PgError as e:
        eq(e.code, code, "SQLSTATE")
        return e
    raise AssertionError(f"expected SQLSTATE {code}, but it succeeded")


def pct(ms):
    ms = sorted(ms)
    at = lambda q: ms[min(len(ms) - 1, int(q * len(ms)))]
    return f"p50 {at(.5):.2f} ms, p99 {at(.99):.2f} ms, max {ms[-1]:.2f} ms (n={len(ms)})"


class Ctx:
    def __init__(self, a, database):
        self.a, self.database = a, database

    def connect(self, **kw):
        kw = {"user": self.a.user, "password": self.a.password, "database": self.database, "timeout": self.a.timeout, **kw}
        return Conn(self.a.host, self.a.port, **kw)

    def wait_up(self, limit):
        end = time.time() + limit
        while True:
            try:
                return self.connect(timeout=5)
            except (PgError, *GONE) as e:
                if isinstance(e, PgError) and e.code not in ("57P03", "57P01", "57P02") or time.time() > end:
                    raise
                time.sleep(0.05)


def parallel(n, fn):
    """Run fn(i) in n threads; re-raise the first failure; return the results."""
    out, err = [None] * n, []

    def go(i):
        try:
            out[i] = fn(i)
        except BaseException as e:
            err.append(e)
    ts = [threading.Thread(target=go, args=(i,)) for i in range(n)]
    [t.start() for t in ts]
    [t.join() for t in ts]
    if err:
        raise err[0]
    return out


# --- connecting -----------------------------------------------------------------------------------

@test
def connect(x):
    """startup, authentication, parameters, orderly close"""
    ms = []
    for _ in range(20):
        t = time.perf_counter()
        c = x.connect(application_name="snowglob-acceptance")
        eq(c.value("SELECT 1"), "1")
        ms.append((time.perf_counter() - t) * 1e3)
        eq(c.value("SELECT current_setting('application_name')"), "snowglob-acceptance")
        c.close()
    v = c.params["server_version"]
    return f"server {v}, auth {c.auth}; connect+auth+SELECT 1 {pct(ms)}"


@test
def auth(x):
    """SCRAM verifies the password, both ways; a new role can log in"""
    c = x.connect()
    c.query("SET password_encryption='scram-sha-256'; DROP ROLE IF EXISTS snowglob_user; CREATE ROLE snowglob_user LOGIN PASSWORD 'pw-ü'")
    try:
        u = x.connect(user="snowglob_user", password="pw-ü")
        eq(u.value("SELECT current_user"), "snowglob_user")
        u.close()
        if u.auth == "trust":
            raise Skip("the server trusts this host (pg_hba.conf); nothing to verify")
        fails("28P01", x.connect, user="snowglob_user", password="wrong")
        fails("28P01", x.connect, user="no_such_role", password="wrong")
        return u.auth
    finally:
        c.query("DROP ROLE snowglob_user")
        c.close()


@test
def refusals(x):
    """unknown database, TLS probe, garbage, half a startup packet, connection dropped early"""
    fails("3D000", x.connect, database="no_such_database")
    addr = (x.a.host, x.a.port)
    with socket.create_connection(addr, 10) as s:
        s.sendall(struct.pack("!II", 8, 80877103))
        answer = s.recv(1)
        assert answer in (b"N", b"S"), answer
        if answer == b"N":
            body = struct.pack("!I", 196608) + cstr("user") + cstr(x.a.user) + cstr("database") + cstr(x.database) + b"\0"
            s.sendall(struct.pack("!I", len(body) + 4) + body)
            eq(s.recv(1), b"R", "answer to a startup packet after a declined TLS request")
    with socket.create_connection(addr, 10) as s:
        s.sendall(b"GET / HTTP/1.1\r\n\r\n")
        s.settimeout(10)
        while s.recv(4096): pass
    half = socket.create_connection(addr, 10)
    half.sendall(struct.pack("!II", 100, 196608) + b"user\0")
    socket.create_connection(addr, 10).close()
    with x.connect() as c:      # none of these may block others
        eq(c.value("SELECT 1"), "1")
    half.close()
    return "TLS " + ("offered" if answer == b"S" else "declined")


@test
def sessions_differ(x):
    """secrets are not repeated between connections (a cloned random generator would)"""
    seen = {"cancel key": set(), "uuid": set(), "random()": set(), "salt": set()}
    boot = x.connect()
    boot.query("CREATE EXTENSION IF NOT EXISTS pgcrypto")
    boot.close()
    n = 25
    for _ in range(n):
        with x.connect() as c:
            seen["cancel key"].add(c.key)
            row = c.query("SELECT gen_random_uuid(), random(), gen_salt('md5')").rows[0]
            for k, v in zip(("uuid", "random()", "salt"), row): seen[k].add(v)
    for k, v in seen.items():
        eq(len(v), n, f"distinct {k}s")


# --- protocol -------------------------------------------------------------------------------------

@test
def extended_protocol(x):
    """parse/bind/describe/execute, text and binary, NULL, portals, pipelining, error recovery"""
    c = x.connect()
    r = c.extended("SELECT $1::int+1 AS a, $2::text AS b, $3::int AS c", (41, "x'\"é", None))
    eq(r.rows, [[b"42", "x'\"é".encode(), None]])
    eq([n for n, _ in r.columns], ["a", "b", "c"])
    c.send(c.parse("SELECT $1::int8 * 2", "dbl"), c.SYNC); c.collect()
    for v in (1, -5, 1 << 40):
        c.send(c.bind((struct.pack("!q", v),), "dbl", binary_args=True, binary_result=True), c.execute(), c.SYNC)
        eq(struct.unpack("!q", c.collect()[-1].rows[0][0])[0], 2 * v)
    # a portal read in pieces
    c.send(c.parse("SELECT g FROM generate_series(1,10) g"), c.bind(portal="p"), *[c.execute("p", 4)] * 3, c.SYNC)
    eq([len(r.rows) for r in c.collect()], [4, 4, 2], "rows per Execute")
    # 200 statements in one write; the 100th fails; the rest is skipped up to Sync
    c.query("CREATE TEMP TABLE pipe(i int primary key)")
    c.send(*[m for i in range(200) for m in (c.parse("INSERT INTO pipe VALUES ($1)"), c.bind((i if i != 100 else 5,)), c.execute())], c.SYNC)
    e = fails("23505", c.collect)
    eq(c.value("SELECT count(*) FROM pipe"), "0", "rows after a failed pipeline")
    # many cycles on one prepared statement
    c.send(c.parse("SELECT $1::int", "s1"), c.SYNC); c.collect()
    ms = []
    for i in range(300):
        t = time.perf_counter()
        c.send(c.bind((i,), "s1"), c.execute(), c.SYNC)
        eq(c.collect()[-1].rows, [[str(i).encode()]])
        ms.append((time.perf_counter() - t) * 1e3)
    c.close()
    return "prepared SELECT " + pct(ms)


@test
def types_and_text(x):
    """numeric, timestamps, arrays, json, collation, regular expressions, full-text search"""
    c = x.connect()
    for sql, want in {
        "SELECT (1::numeric/3)::numeric(20,15)": "0.333333333333333",
        "SELECT 0.1::float8+0.2::float8": "0.30000000000000004",
        "SELECT exp(1)::float8": "2.718281828459045",
        "SELECT round(sqrt(2.000000000000000000000000000000::numeric),30)": "1.414213562373095048801688724210",
        "SELECT ('2024-02-29'::date + interval '1 year')::date": "2025-02-28",
        "SELECT timestamptz '2024-07-01 12:00 America/New_York' AT TIME ZONE 'UTC'": "2024-07-01 16:00:00",
        "SELECT array_agg(x ORDER BY x DESC) FROM unnest('{3,1,2}'::int[]) x": "{3,2,1}",
        "SELECT ('{\"a\":[1,{\"b\":2}]}'::jsonb #>> '{a,1,b}')": "2",
        "SELECT regexp_replace('foo.bar','(\\w+)\\.(\\w+)','\\2.\\1')": "bar.foo",
        "SELECT to_tsvector('english','the running dogs') @@ to_tsquery('run & dog')": "t",
        "SELECT upper('straße') || length('日本語')": "STRASSE3|STRAßE3|STRAẞE3",
        "SELECT md5('snowglob')": hashlib.md5(b"snowglob").hexdigest(),
        "SELECT encode(sha256('snowglob'),'hex')": hashlib.sha256(b"snowglob").hexdigest(),
    }.items():
        got = c.value(sql)
        assert got in want.split("|"), f"{sql}: got {got!r}, expected {want!r}"
    c.close()


@test
def expensive_query(x):
    """a query costly enough for JIT and parallel plans, with the server's own settings"""
    c = x.connect()
    c.query("CREATE TABLE big AS SELECT g AS id, g%1000 AS k, md5(g::text) AS t FROM generate_series(1,200000) g; ANALYZE big")
    jit = c.value("SHOW jit")
    c.query("SET jit_above_cost=0; SET jit_inline_above_cost=0; SET jit_optimize_above_cost=0")   # as if it were huge
    eq(c.value("SELECT sum(k*2+1) FROM big WHERE length(t)=32"), str(sum(2 * (g % 1000) + 1 for g in range(1, 200001))))
    eq(c.value("SELECT count(*) FROM big a JOIN big b USING (id) WHERE a.k=b.k"), "200000")
    c.close()
    return f"jit={jit}"


# --- transactions ---------------------------------------------------------------------------------

@test
def transactions(x):
    """commit, rollback, savepoints, isolation, serialization failure, deadlock, timeouts"""
    a, b = x.connect(), x.connect()
    a.query("CREATE TABLE tx(id int primary key, v int); INSERT INTO tx VALUES (1,0),(2,0)")
    a.query("BEGIN"); a.query("UPDATE tx SET v=1 WHERE id=1")
    eq(b.value("SELECT v FROM tx WHERE id=1"), "0", "uncommitted change seen by others")
    a.query("ROLLBACK"); eq(a.value("SELECT v FROM tx WHERE id=1"), "0", "after rollback")
    a.query("BEGIN"); a.query("UPDATE tx SET v=1 WHERE id=1"); a.query("SAVEPOINT s")
    fails("22012", a.query, "SELECT 1/0")
    eq(a.status, "E"); fails("25P02", a.query, "SELECT 1")
    a.query("ROLLBACK TO s"); a.query("COMMIT")
    eq(b.value("SELECT v FROM tx WHERE id=1"), "1", "after commit")
    for c in (a, b): c.query("BEGIN ISOLATION LEVEL SERIALIZABLE"); c.query("SELECT sum(v) FROM tx")
    a.query("INSERT INTO tx VALUES (3,1)"); b.query("INSERT INTO tx VALUES (4,1)")
    a.query("COMMIT")
    fails("40001", b.query, "COMMIT")
    a.query("BEGIN; UPDATE tx SET v=2 WHERE id=1"); b.query("BEGIN; UPDATE tx SET v=2 WHERE id=2")
    codes, t = [], time.perf_counter()

    def cross(i):
        try:
            (a, b)[i].query(f"UPDATE tx SET v=3 WHERE id={2 - i}")
        except PgError as e:
            codes.append(e.code)
    parallel(2, cross)
    dl = time.perf_counter() - t
    eq(codes, ["40P01"], "deadlock victims")
    for c in (a, b): c.query("ROLLBACK")
    t = time.perf_counter()
    fails("57014", a.query, "SET statement_timeout='200ms'; SELECT pg_sleep(20)")
    st = time.perf_counter() - t
    assert 0.15 < st < 2, f"statement_timeout of 200 ms fired after {st:.2f} s"
    a.query("SET statement_timeout=0; SET lock_timeout='100ms'; BEGIN"); b.query("BEGIN; LOCK TABLE tx")
    fails("55P03", a.query, "SELECT * FROM tx")
    a.close(); b.close()
    return f"deadlock found after {dl:.2f} s, 200 ms statement timeout after {st * 1e3:.0f} ms"


@test
def concurrent_clients(x):
    """many sessions updating the same and different rows; row, advisory and buffer locks"""
    n, rounds = x.a.clients, 40
    c = x.connect()
    c.query("CREATE TABLE cc(id int primary key, v int); INSERT INTO cc SELECT g,0 FROM generate_series(0,%d) g" % n)
    gate = threading.Barrier(n)

    def work(i):
        with x.connect() as w:
            gate.wait(60)
            t = time.perf_counter()
            for _ in range(rounds):
                w.query("BEGIN"); w.query("UPDATE cc SET v=v+1 WHERE id=0"); w.query(f"UPDATE cc SET v=v+1 WHERE id={i + 1}"); w.query("COMMIT")
            w.query("SELECT pg_advisory_lock(7)"); w.query("SELECT pg_advisory_unlock(7)")
            return time.perf_counter() - t
    ts = parallel(n, work)
    eq(c.query("SELECT v FROM cc ORDER BY id").rows, [[str(n * rounds).encode()]] + [[str(rounds).encode()]] * n)
    c.close()
    return f"{n} clients, {n * rounds / max(ts):.0f} contended transactions/s"


# --- bulk -----------------------------------------------------------------------------------------

@test
def copy(x):
    """COPY in and out, text and binary, error in the middle"""
    c = x.connect()
    c.query("CREATE TABLE cp(id int, t text)")
    n = 200000
    rows = [f"{i}\t{i * 7919 % 100003}-abc\n" for i in range(n)]
    data = "".join(rows).encode()
    t = time.perf_counter()
    r = c.query("COPY cp FROM STDIN", copy_in=[data[i:i + 65536] for i in range(0, len(data), 65536)])
    tin = time.perf_counter() - t
    eq(r.tag, f"COPY {n}")
    t = time.perf_counter()
    out = b"".join(c.query("COPY cp TO STDOUT").copy)
    tout = time.perf_counter() - t
    eq(hashlib.sha256(out).digest(), hashlib.sha256(data).digest(), "data after a round trip")
    bin_ = c.query("COPY cp TO STDOUT (FORMAT binary)").copy
    c.query("CREATE TABLE cp2 (LIKE cp)"); c.query("COPY cp2 FROM STDIN (FORMAT binary)", copy_in=bin_)
    eq(c.value("SELECT count(*) FROM cp JOIN cp2 USING (id,t)"), str(n))
    fails("22P02", c.query, "COPY cp FROM STDIN", copy_in=[b"1\ta\nx\tb\n"])
    eq(c.value("SELECT count(*) FROM cp"), str(n), "rows after a failed COPY")
    c.close()
    return f"in {len(data) / tin / 1e6:.0f} MB/s, out {len(out) / tout / 1e6:.0f} MB/s"


@test
def large_results(x):
    """a million small rows, a 64 MB value, a slow reader, sort spilling to disk"""
    c = x.connect()
    t = time.perf_counter()
    r = c.query("SELECT g FROM generate_series(1,1000000) g").rows
    dt = time.perf_counter() - t
    eq((len(r), r[0], r[-1]), (1000000, [b"1"], [b"1000000"]))
    eq(hashlib.md5(c.query("SELECT repeat('0123456789abcdef', 4*1024*1024)").rows[0][0]).hexdigest(), hashlib.md5(b"0123456789abcdef" * (4 << 20)).hexdigest())
    big = os.urandom(8 << 20).hex()
    eq(c.extended("SELECT md5($1::text)", (big,)).rows[0][0].decode(), hashlib.md5(big.encode()).hexdigest(), "16 MB parameter")
    s = x.connect()
    s.send(msg(b"Q", cstr("SELECT repeat('x',1000) FROM generate_series(1,30000)")))
    time.sleep(1.5)     # the server has to wait for us, and others must not
    eq(c.value("SELECT 1"), "1")
    eq(len(s.collect()[-1].rows), 30000, "rows of a slow reader")
    s.close()
    c.query("SET work_mem='64kB'")
    eq(c.value("SELECT sum(d) FROM (SELECT g - lag(g) OVER (ORDER BY g) d FROM generate_series(300000,1,-1) g) s"), "299999", "external sort")
    c.close()
    return f"1M rows in {dt:.2f} s"


# --- signals and wakeups --------------------------------------------------------------------------

@test
def listen_notify(x):
    """a session blocked in read() receives notifications from another"""
    a, b = x.connect(), x.connect()
    a.query("LISTEN ch")
    ms = []
    for i in range(20):
        t = time.perf_counter()
        b.query(f"NOTIFY ch, 'm{i}'")
        eq(a.wait_notify(10)[1:], ("ch", f"m{i}"))
        ms.append((time.perf_counter() - t) * 1e3)
    b.query("BEGIN; NOTIFY ch, 'rolled back'; ROLLBACK")
    b.query("SELECT pg_notify('ch', g::text) FROM generate_series(1,1000) g")
    eq([a.wait_notify(10)[2] for _ in range(1000)], [str(i) for i in range(1, 1001)])
    a.close(); b.close()
    return "NOTIFY to delivery " + pct(ms)


@test
def cancel_request(x):
    """cancel by a second connection; a wrong key does nothing; the session goes on"""
    c = x.connect()
    for what, sql in {"sleeping": "SELECT pg_sleep(60)", "computing": "SELECT count(*) FROM generate_series(1,100000000000) g"}.items():
        c.send(msg(b"Q", cstr(sql)))
        time.sleep(0.3)
        good = c.key
        c.key = good ^ 1; c.cancel(); c.key = good
        time.sleep(0.1)
        t = time.perf_counter()
        c.cancel()
        fails("57014", c.collect)
        dt = time.perf_counter() - t
        assert dt < 5, f"cancel of a {what} query took {dt:.1f} s"
    eq(c.value("SELECT 1"), "1")
    c.close()
    return f"cancelled after {dt * 1e3:.1f} ms"


@test
def terminate_backend(x):
    """pg_terminate_backend ends the session with an error; others go on"""
    a, b = x.connect(), x.connect()
    eq(a.value(f"SELECT pg_terminate_backend({b.pid})"), "t")
    try:
        b.query("SELECT 1")
        raise AssertionError("the terminated session still answers")
    except PgError as e:
        eq(e.code, "57P01")
    except GONE:
        pass
    eq(a.value("SELECT 1"), "1")
    a.close()


@test
def time_passes(x):
    """clocks and sleeps are right"""
    c = x.connect()
    skew = float(c.value("SELECT extract(epoch FROM clock_timestamp())")) - time.time()
    t = time.perf_counter()
    d = float(c.value("SELECT extract(epoch FROM clock_timestamp()-t) FROM (SELECT clock_timestamp() t, pg_sleep(0.5) OFFSET 0) s, LATERAL (SELECT pg_sleep(0)) z"))
    real = time.perf_counter() - t
    assert real > 0.49, f"pg_sleep(0.5) took {real:.3f} s"
    assert abs(skew) < x.a.max_skew, f"server clock is off by {skew:.1f} s"
    c.close()
    return f"skew {skew * 1e3:.0f} ms, pg_sleep(0.5) took {real * 1e3:.0f} ms"


# --- storage --------------------------------------------------------------------------------------

@test
def index_and_vacuum(x):
    """every index type, concurrent build, VACUUM, VACUUM FULL, REINDEX, CLUSTER, checkpoint"""
    c = x.connect()
    c.query("CREATE TABLE ix(id int, k int, a int[], p point, t text)")
    c.query("INSERT INTO ix SELECT g, g%500, ARRAY[g%100,g%7], point(g%100,g/100), md5(g::text) FROM generate_series(1,50000) g")
    c.query("CREATE UNIQUE INDEX ix_id ON ix(id)")
    for s in ("btree(k)", "hash(t)", "gin(a)", "gist(p)", "spgist(p)", "brin(id)"):
        c.query("CREATE INDEX CONCURRENTLY ON ix USING " + s)
    c.query("ANALYZE ix")
    checks = {"k=77": 100, "t=md5('123')": 1, "a @> '{99}'": 500, "p <@ box '(0,0),(4,4)'": 24, "id BETWEEN 100 AND 200": 101}

    def verify(when):
        for scan in ("on", "off"):
            c.query(f"SET enable_seqscan={scan}; SET enable_indexscan={'off' if scan == 'on' else 'on'}; SET enable_bitmapscan={'off' if scan == 'on' else 'on'}")
            for w, n in checks.items():
                eq(c.value("SELECT count(*) FROM ix WHERE " + w), str(n), f"{w} {when}, seqscan {scan}")
        c.query("RESET ALL")
    verify("after build")
    c.query("UPDATE ix SET k=k+0 WHERE id%3=0"); c.query("DELETE FROM ix WHERE id>50000"); c.query("VACUUM (ANALYZE, FREEZE) ix"); verify("after vacuum")
    c.query("REINDEX TABLE CONCURRENTLY ix"); c.query("CLUSTER ix USING ix_id"); c.query("VACUUM FULL ix"); c.query("CHECKPOINT"); verify("after rewrite")
    try:
        c.query("CREATE EXTENSION amcheck")
        c.query("SELECT bt_index_check(indexrelid, true) FROM pg_index JOIN pg_class c ON c.oid=indexrelid JOIN pg_am a ON a.oid=relam WHERE amname='btree' AND relpersistence='p'")
        note = "amcheck of all btree indexes passed"
    except PgError as e:
        if e.code not in ("58P01", "0A000"): raise
        note = "amcheck not installed"
    c.close()
    return note


@test
def extensions(x):
    """pgcrypto and pg_trgm"""
    c = x.connect()
    c.query("CREATE EXTENSION IF NOT EXISTS pgcrypto; CREATE EXTENSION IF NOT EXISTS pg_trgm")
    eq(c.value("SELECT encode(hmac('data','key','sha256'),'hex')"), "5031fe3d989c6d1537a013fa6e739da23463fdaec3b70137d828e36ace221bd0")
    eq(c.value("SELECT crypt('pw', s)=crypt('pw', crypt('pw', s)) FROM gen_salt('bf',5) s"), "t")
    eq(c.value("SELECT pgp_sym_decrypt(pgp_sym_encrypt('secret','k'),'k')"), "secret")
    eq(c.value("SELECT similarity('word','two words')::numeric(6,5)"), "0.36364")
    c.query("CREATE TABLE tg AS SELECT md5(g::text) t FROM generate_series(1,20000) g; CREATE INDEX tg_i ON tg USING gin(t gin_trgm_ops); ANALYZE tg")
    want = c.value("SELECT count(*) FROM tg WHERE strpos(t,'abcd')>0")
    c.query("SET enable_seqscan=off")
    assert "tg_i" in "".join(r[0].decode() for r in c.query("EXPLAIN SELECT count(*) FROM tg WHERE t LIKE '%abcd%'").rows)
    eq(c.value("SELECT count(*) FROM tg WHERE t LIKE '%abcd%'"), want)
    c.close()


@test
def databases(x):
    """CREATE DATABASE (both strategies), rename and drop, also right after the last client left"""
    c = x.connect()
    for s in ("wal_log", "file_copy"):
        c.query(f"CREATE DATABASE snowglob_a STRATEGY {s}")
        with x.connect(database="snowglob_a") as d: d.query("CREATE TABLE t(i int)")
        c.query("ALTER DATABASE snowglob_a RENAME TO snowglob_b")
        fails("3D000", x.connect, database="snowglob_a")
        c.query("DROP DATABASE snowglob_b")
    c.close()


# --- load -----------------------------------------------------------------------------------------

def bench_init(c, scale):
    c.query(f"""DROP TABLE IF EXISTS pgbench_accounts, pgbench_branches, pgbench_tellers, pgbench_history;
      CREATE TABLE pgbench_history(tid int,bid int,aid int,delta int,mtime timestamp,filler char(22));
      CREATE TABLE pgbench_tellers(tid int not null,bid int,tbalance int,filler char(84)) with (fillfactor=100);
      CREATE TABLE pgbench_accounts(aid int not null,bid int,abalance int,filler char(84)) with (fillfactor=100);
      CREATE TABLE pgbench_branches(bid int not null,bbalance int,filler char(88)) with (fillfactor=100);
      INSERT INTO pgbench_branches SELECT g,0 FROM generate_series(1,{scale}) g;
      INSERT INTO pgbench_tellers SELECT g,(g-1)/10+1,0 FROM generate_series(1,{scale * 10}) g;
      INSERT INTO pgbench_accounts SELECT g,(g-1)/100000+1,0,'' FROM generate_series(1,{scale * 100000}) g;
      ALTER TABLE pgbench_branches ADD PRIMARY KEY(bid); ALTER TABLE pgbench_tellers ADD PRIMARY KEY(tid);
      ALTER TABLE pgbench_accounts ADD PRIMARY KEY(aid)""")
    for t in ("accounts", "branches", "tellers"): c.query(f"VACUUM ANALYZE pgbench_{t}")


def bench_books(c):
    """tpcb's invariant: all four tables add up to the same amount"""
    r = c.query("""SELECT (SELECT coalesce(sum(delta),0) FROM pgbench_history),(SELECT sum(abalance) FROM pgbench_accounts),
      (SELECT sum(tbalance) FROM pgbench_tellers),(SELECT sum(bbalance) FROM pgbench_branches),(SELECT count(*) FROM pgbench_history)""").rows[0]
    eq(len(set(r[:4])), 1, f"distinct balances {r[:4]}")
    return int(r[4])


def tpcb(c, scale, rnd):
    aid, bid, tid, d = rnd.randint(1, 100000 * scale), rnd.randint(1, scale), rnd.randint(1, 10 * scale), rnd.randint(-5000, 5000)
    for q in ("BEGIN", f"UPDATE pgbench_accounts SET abalance=abalance+{d} WHERE aid={aid}", f"SELECT abalance FROM pgbench_accounts WHERE aid={aid}",
              f"UPDATE pgbench_tellers SET tbalance=tbalance+{d} WHERE tid={tid}", f"UPDATE pgbench_branches SET bbalance=bbalance+{d} WHERE bid={bid}",
              f"INSERT INTO pgbench_history(tid,bid,aid,delta,mtime) VALUES ({tid},{bid},{aid},{d},CURRENT_TIMESTAMP)", "END"):
        c.query(q)


def select_only(c, scale, rnd):
    eq(len(c.query(f"SELECT abalance FROM pgbench_accounts WHERE aid={rnd.randint(1, 100000 * scale)}").rows), 1)


def bench(x, name, script):
    a = x.a
    c = x.connect()
    bench_init(c, a.scale)
    notes = []
    for clients in (1, a.bench_clients):
        if a.pgbench:
            r = subprocess.run([a.pgbench, "-n", "-b", name, "-T", str(a.bench_seconds), "-c", str(clients), "-j", str(min(clients, 4)), "-h", a.host, "-p", str(a.port),
                                "-U", a.user, x.database], env={**os.environ, "PGPASSWORD": a.password or "", "PGSSLMODE": "prefer"}, capture_output=True, text=True)
            if r.returncode: raise AssertionError(r.stderr[-400:])
            get = lambda k: [l for l in r.stdout.splitlines() if l.startswith(k)][0].split("=")[1].split("(")[0].strip()
            assert "number of failed transactions: 0" in r.stdout, r.stdout[-600:]
            notes.append(f"{clients} client{'s' * (clients > 1)}: {float(get('tps')):.0f} tps, {get('latency average')}")
        else:
            end = time.time() + a.bench_seconds

            def work(i):
                rnd, ms = random.Random(i), []
                with x.connect() as w:
                    while time.time() < end:
                        t = time.perf_counter(); script(w, a.scale, rnd); ms.append((time.perf_counter() - t) * 1e3)
                return ms
            ms = [m for l in parallel(clients, work) for m in l]
            notes.append(f"{clients} client{'s' * (clients > 1)}: {len(ms) / a.bench_seconds:.0f} tps, {pct(ms)}")
    n = bench_books(c)
    assert n > 0 or script is select_only, "no transactions ran"
    c.close()
    return ("pgbench" if a.pgbench else "built-in driver") + "; " + "; ".join(notes)


@test
def bench_tpcb_like(x):
    """pgbench tpcb-like, and its books balance afterwards"""
    return bench(x, "tpcb-like", tpcb)


@test
def bench_select_only(x):
    """pgbench select-only"""
    return bench(x, "select-only", select_only)


# --- sleep and death ------------------------------------------------------------------------------

@test
def idle_to_first_query(x):
    """latency of the first query after --idle seconds without traffic: open connection and new connection"""
    out = []
    default = lambda: x.connect(database=x.a.database)      # a prepared backend can only serve its own database
    for what in ("open connection", "new connection"):
        ms = []
        c = default() if what[0] == "o" else None
        if c: c.query("SELECT 1")
        for _ in range(x.a.idle_rounds):
            time.sleep(x.a.idle)
            t = time.perf_counter()
            n = c or default()
            eq(n.value("SELECT 1"), "1")
            ms.append((time.perf_counter() - t) * 1e3)
            if n is not c: n.close()
        if c: c.close()
        out.append(f"{what} {pct(ms)}")
    return f"idle {x.a.idle:g} s: " + "; ".join(out)


@test
def kill_and_recover(x):
    """kill the server under load; every acknowledged commit survives, nothing unacknowledged appears twice or in part"""
    a = x.a
    if not a.kill_cmd:
        raise Skip("no --kill-cmd")
    c = x.connect()
    bench_init(c, 1)
    c.query("CREATE TABLE ledger(w int, n int, pad text, PRIMARY KEY(w,n)); CREATE UNLOGGED TABLE gone(i int); INSERT INTO gone VALUES (1)")
    c.close()
    notes = []
    base = [0] * 4
    for rnd in range(a.kill_rounds):
        stop, acked, unsure = threading.Event(), list(base), [0] * 4

        def writer(w):
            r = random.Random(w)
            try:
                with x.connect() as s:
                    while not stop.is_set():
                        n = acked[w] + 1
                        unsure[w] = n
                        s.query(f"BEGIN; INSERT INTO ledger VALUES ({w},{2 * n},repeat('x',{r.randint(1, 3000)})); INSERT INTO ledger VALUES ({w},{2 * n + 1},''); COMMIT")
                        acked[w] = n
                        tpcb(s, 1, r)
            except (PgError, *GONE) as e:
                if isinstance(e, PgError) and e.fields.get("S") not in ("FATAL", "PANIC") and e.code != "57P02": raise
        t = threading.Thread(target=lambda: parallel(4, writer))
        t.start()
        time.sleep(a.kill_after)
        t0 = time.perf_counter()
        r = subprocess.run(a.kill_cmd, shell=True, capture_output=True, text=True, timeout=300)
        if r.returncode: stop.set(); raise AssertionError(f"--kill-cmd failed: {r.stderr[-300:]}")
        c = x.wait_up(a.recover_timeout)
        down = time.perf_counter() - t0
        stop.set(); t.join()
        assert sum(acked) > sum(base), "no commits before the kill"
        for w in range(4):
            got = sorted(int(v[0]) for v in c.query(f"SELECT n FROM ledger WHERE w={w}").rows)
            must = [k for n in range(1, acked[w] + 1) for k in (2 * n, 2 * n + 1)]
            may = must + [2 * unsure[w], 2 * unsure[w] + 1]
            lost = set(must) - set(got)
            assert not lost, f"writer {w}: {len(lost)} acknowledged rows lost, first {min(lost)}"
            assert got in (must, may), f"writer {w}: rows of a transaction that was never committed, or half of one"
            base[w] = max(acked[w], len(got) // 2)
        bench_books(c)
        for t_, k in (("ledger", "w"), ("pgbench_accounts", "aid")):
            c.query("SET enable_seqscan=off"); i = c.value(f"SELECT count(*) FROM (SELECT {k} FROM {t_} ORDER BY {k}) s")
            c.query("SET enable_seqscan=on; SET enable_indexscan=off; SET enable_indexonlyscan=off; SET enable_bitmapscan=off")
            eq(i, c.value(f"SELECT count(*) FROM {t_}"), f"{t_} by index and by heap"); c.query("RESET ALL")
        c.query("INSERT INTO gone VALUES (2)")
        c.close()
        notes.append(f"{sum(acked)} commits kept, back after {down * 1e3:.0f} ms")
    return "; ".join(notes)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--host", default="127.0.0.1"); ap.add_argument("--port", type=int, default=5432)
    ap.add_argument("--user", default="postgres"); ap.add_argument("--password", default=os.environ.get("PGPASSWORD")); ap.add_argument("--database", default="postgres")
    ap.add_argument("--timeout", type=float, default=120, help="seconds any single answer may take")
    ap.add_argument("--clients", type=int, default=20); ap.add_argument("--max-skew", type=float, default=2)
    ap.add_argument("--pgbench", help="path of pgbench; without it an equivalent built-in driver runs")
    ap.add_argument("--scale", type=int, default=1); ap.add_argument("--bench-seconds", type=float, default=5); ap.add_argument("--bench-clients", type=int, default=8)
    ap.add_argument("--idle", type=float, default=2); ap.add_argument("--idle-rounds", type=int, default=5)
    ap.add_argument("--kill-cmd"); ap.add_argument("--kill-after", type=float, default=2); ap.add_argument("--kill-rounds", type=int, default=2); ap.add_argument("--recover-timeout", type=float, default=60)
    ap.add_argument("--only", help="comma-separated test names"); ap.add_argument("--list", action="store_true"); ap.add_argument("--json"); ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    if a.pgbench: a.bench_seconds = max(1, int(a.bench_seconds))
    if a.list:
        for t in TESTS: print(f"{t.__name__:22} {t.__doc__}")
        return 0
    chosen = [t for t in TESTS if not a.only or t.__name__ in a.only.split(",")]
    admin, db = Ctx(a, a.database), f"snowglob_acceptance_{os.getpid()}"
    with admin.connect() as c: c.query(f"CREATE DATABASE {db}")
    results = []
    try:
        for t in chosen:
            t0 = time.perf_counter()
            try:
                status, note = "PASS", t(Ctx(a, db)) or ""
            except Skip as e:
                status, note = "SKIP", str(e)
            except Exception as e:
                status, note = "FAIL", f"{type(e).__name__}: {e}"
                if a.v: traceback.print_exc()
            dt = time.perf_counter() - t0
            results.append(dict(test=t.__name__, status=status, seconds=round(dt, 3), note=note))
            print(f"{status}  {t.__name__:22} {dt:7.2f} s  {note}", flush=True)
    finally:
        try:
            with admin.wait_up(a.recover_timeout) as c: c.query(f"DROP DATABASE IF EXISTS {db} WITH (FORCE)")
        except Exception as e:
            print(f"could not drop {db}: {e}")
    n = {s: sum(r["status"] == s for r in results) for s in ("PASS", "FAIL", "SKIP")}
    print(f"{n['PASS']} passed, {n['FAIL']} failed, {n['SKIP']} skipped")
    if a.json: json.dump(results, open(a.json, "w"), indent=1)
    return 1 if n["FAIL"] else 0


if __name__ == "__main__":
    sys.exit(main())
