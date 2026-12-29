#!/usr/bin/env python3
"""isolation.py [providers]: what one test can do to another that runs at the same time, by provider. Needs psycopg.
Test A does something, then test B looks. Prints a Markdown table and writes results/isolation.json."""
import json, os, signal, sys, threading, time
import psycopg
import lab

# Everything a careful user would switch on so that the checks can run at all; the same for all providers.
CONF = "wal_level = logical\nmax_wal_senders = 5\nmax_replication_slots = 5\nmax_prepared_transactions = 10\nmax_connections = 30\n"
ARGS = "-c wal_level=logical -c max_wal_senders=5 -c max_replication_slots=5 -c max_prepared_transactions=10 -c max_connections=30"


def connect(port, db, **k):
    # No check may hang: a statement that waits 20 s for another test counts as blocked.
    return psycopg.connect(options="-c statement_timeout=20s", host="127.0.0.1", port=port, user=k.pop("user", "postgres"), dbname=db, autocommit=True, connect_timeout=30, **k)


class Env:
    """Hands out pairs of isolated databases: (port, database, open connection)."""
    def __init__(self, kind):
        self.kind, self.n, self.live, self.lab = kind, 0, [], None
        if kind == "snowglob":
            self.lab = lab.Snowglob(port=18788).seed("10", ARGS)
        else:
            self.lab = lab.Cluster("ram", 5502, conf=CONF).seed("10")
            if kind == "datadir":
                self.lab.stop()

    def lease(self):
        self.n += 1
        n = self.n
        if self.kind == "template":
            with connect(5502, "postgres") as c:
                c.execute(f"CREATE DATABASE i{n} TEMPLATE seed STRATEGY FILE_COPY")
            p, d = 5502, f"i{n}"
        elif self.kind == "rollback":
            p, d = 5502, "seed"
        elif self.kind == "datadir":
            p, d, w = 5600 + n, "seed", lab.WORK / f"ram/i{n}"
            lab.sh("cp", "-a", self.lab.dir, w)
            proc = lab.subprocess.Popen([f"{lab.PG[17]}/postgres", "-D", w, "-p", str(p)], user=lab.USER.pw_uid, group=lab.USER.pw_gid, extra_groups=[],
                                        cwd="/", stdin=lab.subprocess.DEVNULL, stdout=lab.subprocess.DEVNULL, stderr=lab.subprocess.DEVNULL)
            lab.wait(p)
            self.live.append((proc, w))
        else:
            self.lab.call("POST", "/v1/sessions/seed/fork", {"session_id": f"i{n}"})
            p, d = self.lab.port(f"i{n}"), "seed"
            self.live.append(f"i{n}")
        c = connect(p, d)
        if self.kind == "rollback":
            c.execute("BEGIN")
        return p, d, c

    def end(self, *leases):
        for p, d, c in leases:
            try:
                if self.kind == "rollback":
                    c.execute("ROLLBACK")
                c.close()
            except psycopg.Error:
                pass
        if self.kind == "template":
            for _, d, _ in leases:
                with connect(5502, "postgres") as c:
                    c.execute(f"DROP DATABASE IF EXISTS {d} WITH (FORCE)")
        for x in self.live:
            if self.kind == "datadir":
                x[0].send_signal(signal.SIGQUIT)
                x[0].wait()
                lab.shutil.rmtree(x[1])
            else:
                self.lab.call("DELETE", f"/v1/sessions/{x}")
        self.live = []


def control(ok):
    """A's own action must have worked, or B's calm proves nothing."""
    if not ok:
        raise RuntimeError("control failed: the action had no effect on A itself")


class Skip(Exception):
    pass


def one(c, q):
    return c.execute(q).fetchone()[0]


def committed(e, l, q):
    """Run where the test itself would: inside its transaction for `rollback`, plainly otherwise."""
    l[2].execute(q)


def both(e, a, b, q):
    """Both tests do the same at the same time, as two copies of one test would."""
    committed(e, a, q)
    b[2].execute("SET lock_timeout = '2s'")
    committed(e, b, q)
    return "ok"


def rows(e, a, b):
    committed(e, a, "INSERT INTO customers(email, name, country, created) VALUES ('iso@x', 'x', 'DE', now())")
    assert one(b[2], "SELECT count(*) FROM customers WHERE email = 'iso@x'") == 0, "B sees A's row"


def same_row(e, a, b):
    both(e, a, b, "INSERT INTO customers(email, name, country, created) VALUES ('same@x', 'x', 'DE', now())")


def ddl(e, a, b):
    both(e, a, b, "ALTER TABLE orders ADD COLUMN extra int")


def role(e, a, b):
    both(e, a, b, "CREATE ROLE app LOGIN PASSWORD 'x'")


def database(e, a, b):
    both(e, a, b, "CREATE DATABASE scratch")


def role_setting(e, a, b):
    committed(e, a, "ALTER ROLE postgres SET work_mem = '77MB'")
    try:
        if e.kind != "rollback":
            with connect(a[0], a[1]) as c:
                control(one(c, "SHOW work_mem") == "77MB")
        with connect(b[0], b[1]) as c:
            assert one(c, "SHOW work_mem") != "77MB", "new sessions of B have A's setting"
    finally:
        a[2].execute("ALTER ROLE postgres RESET work_mem")


def system(e, a, b):
    committed(e, a, "ALTER SYSTEM SET work_mem = '99MB'")
    committed(e, a, "SELECT pg_reload_conf()")
    time.sleep(0.5)
    try:
        control(one(a[2], "SHOW work_mem") == "99MB")
        assert one(b[2], "SHOW work_mem") != "99MB", "B runs with A's setting"
    finally:
        a[2].execute("ALTER SYSTEM RESET ALL")
        a[2].execute("SELECT pg_reload_conf()")
        time.sleep(0.3)


def extension(e, a, b):
    committed(e, a, "CREATE EXTENSION pg_trgm")
    assert one(b[2], "SELECT count(*) FROM pg_extension WHERE extname = 'pg_trgm'") == 0, "B sees it"
    b[2].execute("SET lock_timeout = '2s'")
    committed(e, b, "CREATE EXTENSION pg_trgm")


def sequence(e, a, b):
    before = one(b[2], "SELECT last_value FROM orders_id_seq")
    committed(e, a, "SELECT nextval('orders_id_seq') FROM generate_series(1, 5)")
    assert one(b[2], "SELECT last_value FROM orders_id_seq") == before, "B's next id moved by 5"


def advisory(e, a, b):
    committed(e, a, "SELECT pg_advisory_lock(42)")
    assert one(b[2], "SELECT pg_try_advisory_lock(42)"), "A holds B's lock"


def slot(e, a, b):
    q = "SELECT pg_create_physical_replication_slot('s')"
    try:
        both(e, a, b, q)
    finally:
        if e.kind in ("template", "rollback"):
            with connect(5502, "postgres") as c:
                c.execute("SELECT pg_drop_replication_slot(slot_name) FROM pg_replication_slots")


def prepared(e, a, b):
    try:
        for k, x in enumerate((a, b)):
            if e.kind != "rollback":
                x[2].execute("BEGIN")
            x[2].execute("INSERT INTO products(sku, title, price, stock, attrs) VALUES ('p%d', 'p%d', 1, 1, '{}')" % (k, k))
            x[2].execute("PREPARE TRANSACTION 'gid'")
    finally:
        for x in (a, b) if e.kind not in ("template", "rollback") else (a,):
            with connect(x[0], x[1]) as c:
                for (g,) in c.execute("SELECT gid FROM pg_prepared_xacts").fetchall():
                    c.execute(f"ROLLBACK PREPARED '{g}'")


def connections(e, a, b):
    l = []
    try:
        while len(l) < 40:
            l.append(connect(a[0], a[1]))
    except psycopg.Error:
        pass
    try:
        connect(b[0], b[1]).close()
    finally:
        for c in l:
            c.close()
        time.sleep(0.3)


def activity(e, a, b):
    q = "SELECT count(*) FROM pg_stat_activity WHERE backend_type = 'client backend' AND pid <> pg_backend_pid()"
    assert one(b[2], q) == 0, "B sees A's sessions"


def workers(e, a, b):
    """The pool of background workers (max_worker_processes = 8) belongs to the server."""
    par = "SET max_parallel_workers_per_gather = 8; SET parallel_setup_cost = 0; SET parallel_tuple_cost = 0; SET min_parallel_table_scan_size = 0; SET debug_parallel_query = on"
    busy = "SELECT count(*) FROM orders a, orders b, generate_series(1, 9) WHERE a.id + b.id > 0"
    for x in (a, b):
        x[2].execute(par)
    def hog():
        try:
            a[2].execute("SET statement_timeout = '8s'; " + busy)
        except psycopg.Error:
            pass
    if e.kind == "rollback":
        # The setting is part of the shared seed here, or its lock would hide the question.
        for x in (a, b):
            x[2].execute("COMMIT")
    for x in (a, b) if e.kind != "rollback" else (a,):
        x[2].execute("ALTER TABLE orders SET (parallel_workers = 8)")
    if e.kind == "rollback":
        for x in (a, b):
            x[2].execute("BEGIN")
    t = threading.Thread(target=hog)
    t.start()
    q = "SELECT count(*) FROM pg_stat_activity WHERE backend_type = 'parallel worker'"
    with connect(a[0], a[1]) as c:
        t0 = time.time()
        while (busy_workers := one(c, q)) < 7 and time.time() - t0 < 6:
            time.sleep(0.02)
    plan = "\n".join(r[0] for r in b[2].execute("EXPLAIN (ANALYZE, COSTS off, TIMING off) SELECT count(*) FROM orders").fetchall())
    t.join()
    control(busy_workers >= 7)
    if "Launched: 0" in plan:
        raise AssertionError("A's query used up the workers; B's got none")
    assert "Launched" in plan, "no parallel plan"


def crash(e, a, b):
    pid = one(a[2], "SELECT pg_backend_pid()")
    if e.kind == "snowglob":
        # The guest's process ids are the machine's own.
        e.lab.sh(e.live[-2], f"kill -9 {pid}")
    else:
        os.kill(pid, signal.SIGKILL)
    time.sleep(1)
    try:
        one(b[2], "SELECT 1")
    except psycopg.Error:
        raise AssertionError("B lost its connection: the whole server restarted")


def no_tx(e, a, b):
    committed(e, a, "CREATE INDEX CONCURRENTLY nt ON orders(note)")
    committed(e, a, "VACUUM orders")


def source_in_use(e, a, b):
    """Copying while somebody is connected to the source."""
    if e.kind == "rollback":
        raise Skip()
    if e.kind == "snowglob":
        c = connect(e.lab.port("seed"), "seed")
    elif e.kind == "datadir":
        # The source runs and a client has an open transaction: pg_basebackup copies what is committed.
        src, w = e.lab, lab.WORK / "ram/live"
        src.start()
        try:
            c = connect(src.port, "seed")
            c.execute("BEGIN")
            c.execute("UPDATE products SET stock = 5 WHERE id = 1")
            lab.sh(f"{lab.PG[17]}/pg_basebackup", "-h", "127.0.0.1", "-p", src.port, "-U", "postgres", "-D", w, "-c", "fast", "-X", "stream", "--no-sync")
            lab.sh("chown", "-R", "postgres:postgres", w)
            p = lab.Cluster.__new__(lab.Cluster)
            p.dir, p.port, p.v = w, 5599, 17
            p.start()
            try:
                with connect(5599, "seed") as d:
                    assert one(d, "SELECT stock FROM products WHERE id = 1") == 1000000
            finally:
                p.remove()
            c.execute("COMMIT")
            c.close()
        finally:
            src.stop()
        return
    else:
        c = connect(5502, "seed")
    try:
        x = e.lease()
        assert one(x[2], "SELECT count(*) > 0 FROM orders")
        e.end(x)
    finally:
        c.close()


CHECKS = [("Rows", rows), ("The same unique key in two tests at once", same_row), ("The same `ALTER TABLE` at once", ddl),
          ("Sequences", sequence), ("Advisory locks", advisory), ("Extensions (`CREATE EXTENSION`)", extension),
          ("Statements that refuse a transaction (`CREATE INDEX CONCURRENTLY`, `VACUUM`)", no_tx),
          ("`CREATE ROLE` with the same name", role), ("`ALTER ROLE ... SET`", role_setting), ("`ALTER SYSTEM` and reload", system),
          ("`CREATE DATABASE` with the same name", database), ("Replication slots", slot), ("Two-phase commit, same name", prepared),
          ("Sessions in `pg_stat_activity`", activity), ("Background (parallel) workers", workers), ("Connection slots", connections),
          ("A backend is killed", crash), ("Copy while a client is connected to the source", source_in_use)]


def main():
    kinds = sys.argv[1].split(",") if len(sys.argv) > 1 else ["rollback", "template", "datadir", "snowglob"]
    only = sys.argv[2].split(",") if len(sys.argv) > 2 else None
    lab.mounts()
    res = {}
    for k in kinds:
        e = Env(k)
        try:
            for name, f in CHECKS:
                if only and f.__name__ not in only:
                    continue
                a = b = None
                try:
                    a, b = e.lease(), e.lease()
                    f(e, a, b)
                    r = "isolated"
                except Skip:
                    r = "no copy"
                except RuntimeError as x:
                    r = f"CHECK INVALID: {x}"
                except AssertionError as x:
                    r = f"**shared**: {x}"
                except psycopg.Error as x:
                    r = f"**fails**: {str(x).splitlines()[0]}"
                finally:
                    e.end(*[x for x in (a, b) if x])
                res.setdefault(name, {})[k] = r
                print(f"{k:9} {name[:45]:45} {r}", flush=True)
        finally:
            e.lab.remove()
    if not only:
        (lab.HERE / "results/isolation.json").write_text(json.dumps(res, indent=1))
    print("| | " + " | ".join(kinds) + " |\n|---|" + "---|" * len(kinds))
    for n, r in res.items():
        print(f"| {n} | " + " | ".join(r.get(k, "") for k in kinds) + " |")


main()
