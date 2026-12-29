"""One seeded Postgres, forked 50 ways: forks.py URL KEY PID_FILE RESTART_COMMAND...

Every fork gets its own migration over TCP, all at the same time. Uses only what a client would have."""
import json, os, signal, subprocess, sys, threading, time, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from concurrent.futures import ThreadPoolExecutor
from postgres import PG

URL, KEY, PIDS, RESTART = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
N = int(os.environ.get("FORKS", "50"))
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def api(m, path, body=None, want=(200, 202)):
    q = urllib.request.Request(URL + "/v1" + path, method=m, data=None if body is None else json.dumps(body).encode(), headers={"Authorization": "Bearer " + KEY})
    try:
        with opener.open(q, timeout=120) as r:
            st, j = r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        st, j = e.code, json.loads(e.read())
    assert st in want, (m, path, st, j)
    return j


def sh(s, cmd, **kw):
    r = api("POST", f"/sessions/{s}/exec", {"command": cmd, **kw})["result"]
    assert r["exit_code"] == 0, r
    return r["output"]


def port(s):
    return next((v["tap_port"] for v in api("GET", f"/sessions/{s}/services")["services"] if v["port"] == 5432), 0)


def eventually(what, f, limit=120):
    end = time.time() + limit
    while True:
        try:
            v = f()
            if v:
                return v
        except Exception as e:
            v = e
        if time.time() > end:
            raise SystemExit(f"{what}: {v!r}")
        time.sleep(0.05)


def ms(t):
    return f"{(time.perf_counter() - t) * 1e3:.0f} ms"


def pct(v):
    v = sorted(v)
    return f"p50 {v[len(v) // 2] * 1e3:.1f} ms, max {v[-1] * 1e3:.1f} ms"


api("POST", "/templates", {"name": "pg", "image": "postgres:17-alpine"})
eventually("template", lambda: api("GET", "/templates/pg")["template"]["status"] == "ready", 300)
api("POST", "/sessions", {"session_id": "seed", "template": "pg"})
t = time.perf_counter()
sh("seed", "docker-entrypoint.sh postgres > /tmp/log 2>&1 &", env={"POSTGRES_PASSWORD": "x"})
eventually("postgres", lambda: PG(port("seed")))
print("postgres started in", ms(t), flush=True)
db = PG(port("seed"))
db.q("create table users(id serial primary key, name text); insert into users(name) select 'user ' || g from generate_series(1, 1000) g")
db.q("create table a(i int); create table b(i int)")

# A client commits pairs all the time and another has an open transaction, to see where the copy is taken.
stop, wrote = threading.Event(), [0]
def writer():
    c = PG(port("seed"))
    while not stop.is_set():
        c.q(f"begin; insert into a values({wrote[0]}); insert into b values({wrote[0]}); commit")
        wrote[0] += 1
# A daemon, or a check that fails below leaves this script waiting for it for ever.
w = threading.Thread(target=writer, daemon=True); w.start()
db.q("begin"); db.q("insert into users(name) values('never committed')")
eventually("writer", lambda: wrote[0] > 20)

before, t = wrote[0], time.perf_counter()
forks = api("POST", "/sessions/seed/fork", {"session_id": "f", "count": N})["sessions"]
print(f"{N} forks in", ms(t), flush=True)
after = wrote[0]
assert [f["session_id"] for f in forks] == [f"f-{i}" for i in range(1, N + 1)]
assert not any(f["shared_secrets"] for f in forks)
ports = [next(v["tap_port"] for v in f["services"] if v["port"] == 5432) for f in forks]
assert len(set(ports)) == N and 0 not in ports
first, whole = [], []

def migrate(i):
    t = time.perf_counter()
    c = PG(ports[i])
    seen = c.q("select count(*) from users")[0][0], c.q("select count(*), max(i) from a"), c.q("select count(*), max(i) from b")
    first.append(time.perf_counter() - t)
    c.q(f"begin; alter table users add column c{i} int default {i}; create table only_{i}(x int); insert into only_{i} select generate_series(1, {i + 1}); update users set name = 'fork {i}' where id = 1; commit")
    r = seen, c.q("select gen_random_uuid()")[0][0], c.key
    whole.append(time.perf_counter() - t)
    return r

t = time.perf_counter()
with ThreadPoolExecutor(N) as pool:
    got = list(pool.map(migrate, range(N)))
print(f"{N} migrations at once in {ms(t)}; login and first queries {pct(first)}; all {pct(whole)}", flush=True)
stop.set(); w.join()
assert len({str(g[0]) for g in got}) == 1, "all forks show the same moment"
users, a, b = got[0][0]
assert users == "1000" and a == b and int(a[0][0]) == int(a[0][1]) + 1, got[0]
assert before <= int(a[0][0]) <= after + 1, (before, a, after)
assert len({g[1] for g in got}) == N, "forks repeat each other's random numbers"
assert len({g[2] for g in got}) == N, "forks share cancel keys"

# Forks of the same moment and of a fork; and exact ones, which do repeat their secrets, to show that the check works.
def keys(parent, n, **kw):
    l = api("POST", f"/sessions/{parent}/fork", {"count": n, **kw})["sessions"]
    assert {f["shared_secrets"] for f in l} == {bool(kw)}
    r = [PG(f["services"][0]["tap_port"]).key for f in l]
    for f in l:
        api("DELETE", "/sessions/" + f["session_id"])
    return r
assert len(set(keys("f-2", 3) + keys("f-2", 3) + keys("f-3", 2))) == 8, "forks share cancel keys"
# With real processors the programs in two equal machines don't always draw in the same order, so two of eight have to agree.
same = keys("f-2", 8, exact=True)
assert len(set(same)) < 8, "exact forks are expected to share them"
now = PG(ports[1]).q("select extract(epoch from now())::float8")[0][0]
assert abs(float(now) - time.time()) < 5 and abs(float(db.q("select extract(epoch from clock_timestamp())::float8")[0][0]) - time.time()) < 5
print("cancel keys differ; OpenSSL:", sh("f-2", "strings /usr/lib/libcrypto.so.3 2>/dev/null | grep -m1 '^OpenSSL 3' || ls /usr/lib/libcrypto*").strip(), flush=True)

def check(i, p):
    try:
        check_fork(i, p)
    except Exception as e:
        # Whatever broke is only known inside the machine and to the server.
        print(f"FAILED in f-{i + 1}: {e!r}", flush=True)
        for what in [lambda: api("GET", f"/sessions/f-{i + 1}"), lambda: sh(f"f-{i + 1}", "tail -n 40 /tmp/log; cat /proc/meminfo | head -3; ls /proc | grep -c '^[0-9]'"), lambda: api("GET", "/stats")]:
            try:
                print(what(), flush=True)
            except BaseException as e2:
                print(repr(e2)[:1000], flush=True)
        raise


def check_fork(i, p):
    c = PG(p)
    assert c.q("select column_name from information_schema.columns where table_name = 'users' and column_name ~ '^c[0-9]'") == [[f"c{i}"]]
    assert c.q("select tablename from pg_tables where tablename like 'only%'") == [[f"only_{i}"]]
    assert c.q(f"select count(*) from only_{i}") == [[str(i + 1)]] and c.q("select name from users where id = 1") == [[f"fork {i}"]]

with ThreadPoolExecutor(N) as pool:
    list(pool.map(check, range(N), ports))
db.q("commit")
assert db.q("select count(*) from users") == [["1001"]] and db.q("select name from users where id = 1") == [["user 1"]]
assert db.q("select count(*) from pg_tables where tablename like 'only%'") == [["0"]], "the original is untouched"
print("isolated", flush=True)

# Going back in time with Postgres running and clients connected.
api("POST", "/sessions/f-1/branch", {"name": "good"})
c = PG(ports[0]); c.q("drop table users cascade"); c.q("checkpoint")
api("POST", "/sessions/f-1/checkout", {"name": "good"})
try:
    c.q("select 1")
    raise SystemExit("a connection survived the checkout")
except (ConnectionError, OSError):
    pass
check(0, port("f-1"))
q = "psql -U postgres -Atqc"
sh("f-1", f"{q} 'delete from users'")
assert sh("f-1", f"{q} 'select count(*) from users'") == "0\n"
api("POST", "/sessions/f-1/undo"); api("POST", "/sessions/f-1/undo")
check(0, port("f-1"))
print("rewound", flush=True)

api("DELETE", "/sessions/seed")
os.kill(int(open(PIDS).read()), signal.SIGKILL)
time.sleep(0.5)
t = time.perf_counter()
subprocess.Popen(RESTART, start_new_session=True, stdout=subprocess.DEVNULL)
eventually("restart", lambda: api("GET", "/sessions"))
api("GET", "/sessions/seed", want=(404,))
with ThreadPoolExecutor(8) as pool:
    list(pool.map(lambda i: check(i, port(f"f-{i + 1}")), range(N)))
print(f"all {N} there {ms(t)} after a crash", flush=True)
for i in range(N):
    api("DELETE", f"/sessions/f-{i + 1}")
print("done")
