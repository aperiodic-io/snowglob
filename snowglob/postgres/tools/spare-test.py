#!/usr/bin/env python3
"""spare-test.py BINDIR WORKDIR: what `make check` does not cover of spare_backends and quiet_when_idle.

Starts its own server (as the calling, non-root user) from a build with patches/. Needs about 60 s."""
import os, re, shutil, signal, socket, struct, subprocess, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../acceptance"))
from pgwire import Conn, Disconnected, PgError, cstr
bindir, work, port = sys.argv[1], sys.argv[2], 5799
data = work + "/spare-test"
run = lambda *a: subprocess.run([f"{bindir}/{a[0]}", *a[1:]], check=True, stdout=subprocess.DEVNULL)
shutil.rmtree(data, ignore_errors=True)
run("initdb", "-D", data, "-A", "trust", "-N", "-U", "postgres")
with open(data + "/postgresql.conf", "a") as f:
    f.write(f"port={port}\nunix_socket_directories=''\nfsync=off\nspare_backends=1\nspare_backend_tables=1000\nquiet_when_idle=on\nlog_min_messages=debug1\nmax_connections=20\nautovacuum_naptime=1s\n")
start = lambda: run("pg_ctl", "-D", data, "-l", data + ".log", "-w", "start")
stop = lambda m: run("pg_ctl", "-D", data, "-m", m, "-w", "-t", "20", "stop")
took = lambda: open(data + ".log").read().count("spare backend took a client")
pm = lambda: int(open(data + "/postmaster.pid").readline())
conn = lambda db="postgres", **k: Conn(port=port, user="postgres", database=db, timeout=20, **k)


def spares():
    out = subprocess.run(["pgrep", "-P", str(pm()), "-f", "postgres: spare"], capture_output=True, text=True).stdout.split()
    return [int(p) for p in out]


def ready(n=1):
    """wait until n spares have finished their preparation (they then sleep in epoll)"""
    end = time.time() + 15
    while time.time() < end:
        s = spares()
        if len(s) == n: time.sleep(0.4); return s
        time.sleep(0.05)
    raise AssertionError(f"{len(spares())} spares, expected {n}")


def check(name, ok):
    print(("PASS  " if ok else "FAIL  ") + name, flush=True)
    global bad
    bad += not ok
bad = 0
start()
try:
    s = ready(); n = took()
    c = conn()
    check("a connection is served by the spare", c.pid == s[0] and took() == n + 1)
    check("the session is complete", c.value("SELECT current_user||current_database()||pg_backend_pid()") == f"postgrespostgres{s[0]}")
    c.send(b"Q" + struct.pack("!I", 25) + b"SELECT pg_sleep(100)\0"); time.sleep(0.2); c.cancel()
    try: c.collect(); check("cancel", False)
    except PgError as e: check("cancel", e.code == "57014")
    c2 = conn(); check("a second client at once gets a normal backend", c2.pid != s[0] and c2.value("SELECT 1") == "1"); c2.close(); c.close()

    s = ready(); c = conn("template1"); check("another database is refused, the client is served", c.value("SELECT current_database()") == "template1" and c.pid != s[0]); c.close()
    check("and the spare stays", ready() == s)
    c = conn(application_name="x", options="-c work_mem=1MB"); check("startup options apply", c.value("SHOW work_mem") == "1MB" and c.pid == s[0]); c.close()
    s = ready()
    try: conn(replication="true").close(); r = True
    except PgError: r = False
    check("replication connections are refused by the spare", r and ready() == s)
    k = socket.create_connection(("127.0.0.1", port)); k.sendall(struct.pack("!I", 50) + b"\0\3"); time.sleep(0.3)
    c = conn(); check("half a startup packet does not block anyone", c.value("SELECT 1") == "1"); c.close(); k.close()
    s = ready(); k = socket.create_connection(("127.0.0.1", port)); time.sleep(0.2)
    c = conn(); check("nor does a silent client", c.value("SELECT 1") == "1"); c.close()
    body = struct.pack("!I", 196608) + cstr("user") + cstr("postgres") + b"\0"; k.sendall(struct.pack("!I", len(body) + 4) + body)
    check("which is served when it speaks", k.recv(1) == b"R"); k.close()

    # a spare has loaded table definitions; other sessions change them
    c0 = conn(); c0.query("CREATE TABLE d(a int PRIMARY KEY, b text); INSERT INTO d VALUES (1,'x'); CREATE TABLE e(i int)"); s = ready()
    os.kill(s[0], signal.SIGTERM); time.sleep(0.3); os.kill(pm(), signal.SIGHUP); s = ready()
    c0.query("ALTER TABLE d ADD c int DEFAULT 7; ALTER TABLE d DROP CONSTRAINT d_pkey; CREATE INDEX dc ON d(c); DROP TABLE e; CREATE TABLE e(j text)")
    c = conn(); check("a spare sees changed tables", c.pid == s[0] and c.value("SELECT c FROM d WHERE a=1") == "7" and c.value("SELECT count(j) FROM e") == "0"); c.close()
    s = ready(); c0.query("ALTER ROLE postgres SET work_mem='3MB'"); c = conn(); check("and new settings of its role", c.pid == s[0] and c.value("SHOW work_mem") == "3MB"); c.close()
    s = ready(); c0.query("ALTER ROLE postgres RESET ALL"); c0.query("VACUUM FULL pg_db_role_setting"); c = conn(); check("and their removal", c.pid == s[0] and c.value("SHOW work_mem") == "4MB"); c.close()
    ready(); c0.query("BEGIN; LOCK TABLE d"); os.kill(spares()[0], signal.SIGTERM); time.sleep(0.3); os.kill(pm(), signal.SIGHUP)
    s = ready(); c = conn(); check("a locked table does not hold up a spare", c.pid == s[0] and c.value("SELECT 1") == "1"); c0.query("COMMIT"); check("and is found later", c.value("SELECT c FROM d") == "7"); c.close()
    ready(); t = time.time(); c0.query("DROP TABLE e"); check(f"nor does a spare hold up DROP TABLE ({time.time() - t:.2f} s)", time.time() - t < 0.5)
    c0.query("CREATE FUNCTION f(int) RETURNS int IMMUTABLE LANGUAGE plpgsql AS $$BEGIN RAISE LOG 'f was called'; RETURN $1; END$$; CREATE INDEX ON d((a + f(1)))")
    calls = lambda: open(data + ".log").read().count("f was called"); n = calls(); os.kill(ready()[0], signal.SIGTERM); time.sleep(0.3); os.kill(pm(), signal.SIGHUP); ready()
    check(f"spares do not run functions of users ({n} calls before, {calls()} after)", calls() == n > 0); c0.query("DROP TABLE d"); c0.close()

    s = ready(); c = conn("template1"); m = c.value("SELECT count(*) FROM pg_stat_activity WHERE pid=%d" % s[0]); check("idle spares are not in pg_stat_activity", m == "0")
    for q in ("CREATE DATABASE copy TEMPLATE postgres", "ALTER DATABASE postgres RENAME TO other", "DROP DATABASE other"):
        t = time.time(); c.query(q); check(f"{q} ({time.time() - t:.1f} s)", True)
    c.close(); time.sleep(1.5)
    try: conn(); check("the dropped database is gone", False)
    except PgError as e: check("the dropped database is gone", e.code == "3D000")
    c = conn("template1"); c.query("ALTER DATABASE copy RENAME TO postgres"); c.close(); os.kill(pm(), signal.SIGHUP)
    s = ready(); os.kill(s[0], signal.SIGTERM); time.sleep(0.1); c = conn(); check("a terminated spare is no loss", c.value("SELECT 1") == "1"); c.close()

    s = ready(); os.kill(s[0], signal.SIGSTOP); k = socket.create_connection(("127.0.0.1", port)); k.settimeout(10); k.sendall(struct.pack("!I", len(body) + 4) + body); time.sleep(0.2)
    os.kill(s[0], signal.SIGTERM); os.kill(s[0], signal.SIGCONT); check("a client given to a spare that exits is still served", k.recv(1) == b"R"); k.close()

    ready(); hba = open(data + "/pg_hba.conf").read(); open(data + "/pg_hba.conf", "w").write("host all all 127.0.0.1/32 reject\n"); os.kill(pm(), signal.SIGHUP); time.sleep(0.3)
    ready(); n = took()
    try: conn(); check("a changed pg_hba.conf applies to spares", False)
    except PgError as e: check("a changed pg_hba.conf applies to spares", e.code == "28000" and took() == n + 1)
    open(data + "/pg_hba.conf", "w").write(hba); os.kill(pm(), signal.SIGHUP); time.sleep(0.3)

    s = ready(); c = conn("template1"); c.query("CREATE TABLE t(i int)"); s = ready(); os.kill(s[0], signal.SIGKILL); time.sleep(0.3)
    for _ in range(100):
        try: c = conn("template1"); break
        except (PgError, Disconnected, OSError): time.sleep(0.1)
    check("kill -9 of a spare: crash recovery, as for any backend", c.value("SELECT count(*) FROM t") == "0"); c.close()
    s = ready(); c = conn(); check("spares return after it", c.pid == s[0])

    # the autovacuum launcher rests without clients, and works again when one writes
    c.query("CREATE TABLE v(i int) WITH (autovacuum_vacuum_threshold=10)"); c.close(); time.sleep(8)
    lp = subprocess.run(["pgrep", "-P", str(pm()), "-f", "autovacuum launcher"], capture_output=True, text=True).stdout.strip()
    sw = lambda: int(re.search(r"voluntary_ctxt_switches:\s*(\d+)", open(f"/proc/{lp}/status").read()).group(1))
    a = sw(); time.sleep(4); b = sw(); check(f"the autovacuum launcher rests while idle ({b - a} wake-ups in 4 s, naptime 1 s)", b == a)
    c = conn(); c.query("INSERT INTO v SELECT generate_series(1,1000); DELETE FROM v"); t = time.time(); n = "0"
    while n == "0" and time.time() < t + 15: time.sleep(0.5); n = c.value("SELECT coalesce(autovacuum_count,0) FROM pg_stat_user_tables WHERE relname='v'")
    check(f"and vacuums again once a client writes (after {time.time() - t:.1f} s)", n != "0"); c.close()
    for mode in ("smart", "fast"):
        ready(); t = time.time(); stop(mode); check(f"{mode} shutdown with an idle spare ({time.time() - t:.1f} s)", True); start()
    log = open(data + ".log").read()
    check("no assertion failures, no panics", "TRAP" not in log and "PANIC" not in log)
finally:
    stop("immediate")
print("failed" if bad else "all passed"); sys.exit(bool(bad))
