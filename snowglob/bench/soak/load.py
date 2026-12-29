"""The load of soak.py: what each kind of user does, again and again. Every answer is compared with a known one.

A worker is a function of (w, rng, box): `box` makes a machine that is deleted after the round, whatever happens. What it does in
one round takes seconds to a minute; then it is asked whether to go on."""
import hashlib, json, random, re, socket, threading, time

from client import Box, Gone, Pg, Refused, Wrong, http_get

XML_TESTS = "python3 -m unittest tests.test_dicttoxml tests.test_xmltodict 2>&1 | tail -1"
XML_BREAK = "sed -i 's/ik.startswith(attr_prefix)/ik.endswith(attr_prefix)/;s/key.startswith(attr_prefix)/key.endswith(attr_prefix)/' xmltodict.py"
XML_FIX = "sed -i 's/ik.endswith(attr_prefix)/ik.startswith(attr_prefix)/' xmltodict.py"
GO_BREAK = "sed -i 's/return Version(uuid\\[6\\] >> 4)/return Version(uuid[6] >> 5)/' uuid.go"
GO_FIX = "sed -i 's/return Version(uuid\\[6\\] >> 5)/return Version(uuid[6] >> 4)/' uuid.go"
GO_FAIL = "DCE New RandomUUID RandomUUID_Pooled UUID Version1 Version6 Version7 Version7_pooled"
GO_TESTS = 42  # top-level tests and fuzz targets of the uuid project that run; TestClockSeqRace skips itself
# google/uuid's own order check of NewV6 fails natively too, about 6 in 10,000 rounds: counted and reported, not a wrong answer.
# How often it happens in the guest is ours to look at (a clock that goes back), so the soak reports the rate.
GO_FLAKE = ("Version6", re.compile(r"\S+_test\.go:\d+: time reversed"))
SUMS = "find . -type f ! -path './.git/*' ! -name '*.pyc' | sort | xargs sha256sum | sha256sum"
FRESH = "orders 0 n 0 who - stock 100000 sold"


def sha(b):
    return hashlib.sha256(b).hexdigest()


def go_verdict(out, want_fail):
    """`go test -v .` of the uuid project judged: (the failed tests, whether one was the known flake, what is wrong or None).
    Right is exactly `want_fail` failing, or that and the known flake with its one line; every test reported, the end not cut."""
    state, msgs, cur = {}, {}, None
    for line in out.splitlines():
        m = re.match(r"=== RUN   (\S+)$", line)
        if m:
            if "/" not in m[1]:
                cur = m[1].removeprefix("Test")
                msgs[cur] = []
            continue
        m = re.match(r"--- (PASS|FAIL|SKIP): (\S+) \(", line)
        if m:
            state[m[2].removeprefix("Test")], cur = m[1], None
        elif cur and line.startswith("    "):
            msgs[cur].append(line.strip())
    failed = {n for n, s in state.items() if s == "FAIL"}
    name, line = GO_FLAKE
    flake = name in failed - want_fail and len(msgs.get(name, [])) == 1 and bool(line.fullmatch(msgs[name][0]))
    other, missing = failed - want_fail - ({name} if flake else set()), want_fail - failed
    ran = sum(s != "SKIP" for s in state.values())
    end = out.rstrip().splitlines()[-2:]
    wrong = []
    if other or missing:
        wrong.append(f"failed {sorted(failed)}, wanted {sorted(want_fail)}: " + "; ".join(f"{n}: {' | '.join(msgs.get(n, []))[:300]}" for n in sorted(other)))
    if ran != GO_TESTS or {n for n, s in state.items() if s == "SKIP"} != {"ClockSeqRace"}:
        wrong.append(f"{ran} tests ran, wanted {GO_TESTS}, skipped {sorted(n for n, s in state.items() if s == 'SKIP')}")
    if not any(e.startswith(("FAIL\t" if failed else "ok  \t") + "github.com/google/uuid\t") for e in end):
        wrong.append(f"the end is {end!r:.200}")
    return failed, flake, "; ".join(wrong) or None


def go_test(w, b, pre="", want_fail=frozenset(), timeout_ms=300_000):
    """Run the uuid project's tests; keep the whole output of a round that went otherwise than all passed or `want_fail` failed."""
    out = b.ex(f"{pre}go test -v . 2>&1; true", timeout_ms=timeout_ms)
    failed, flake, wrong = go_verdict(out, want_fail)
    w.stats["go test rounds"] += 1
    if flake:
        w.stats["go test: the known flake of TestVersion6"] += 1
    if flake or wrong:
        with w.m:
            with open(w.a.out + "/go-test.jsonl", "a") as f:
                f.write(json.dumps({"t": round(time.time() - w.t0, 1), "who": b.name, "failed": sorted(failed), "flake": flake, "wrong": wrong, "output": out}) + "\n")
    if wrong:
        raise Wrong(f"{b.name}: go test: {wrong}")


# ---- machines that others are copied from ----

def prepare(w):
    """`base-xml`, `base-go` with a warm build cache, `base-app` with Postgres, Redis and the app running."""
    b = Box(w.c, "base-xml")
    b.put("p.tgz", w.input("xml.tar.gz"))
    b.ex("tar xzf p.tgz && rm p.tgz && " + XML_TESTS, "OK")
    w.sums["xml"] = b.ex("find . -name '__pycache__' | xargs rm -rf; " + SUMS)
    b = Box(w.c, "base-go", template="go")
    b.put("p.tgz", w.input("uuid.tar.gz"))
    b.ex("tar xzf p.tgz && rm p.tgz && go vet .", timeout_ms=400_000)
    go_test(w, b, timeout_ms=400_000)
    w.sums["go"] = b.ex(SUMS)
    b = Box(w.c, "base-app", template="pg")
    b.put("redis.tgz", w.input("redis.tar.gz"))
    b.put("shop", w.input("shop"))
    b.ex("tar xzf redis.tgz -C / && rm redis.tgz && chmod +x shop && mkdir -p /data/pg && chown -R postgres /data")
    b.ex("su postgres -c 'initdb -A trust -D /data/pg && echo host all all all trust >> /data/pg/pg_hba.conf && pg_ctl -D /data/pg -o \"-c shared_buffers=32MB -c listen_addresses=*\" -l /data/log -w start' >/dev/null 2>&1")
    b.ex("(LD_LIBRARY_PATH=/opt/redis/lib setsid /opt/redis/redis-server --save '' --bind 0.0.0.0 --protected-mode no </dev/null >/data/redis.log 2>&1 &)")
    b.ex("psql -U postgres -qc \"create table items(id int primary key, name text, stock int); create table orders(id serial primary key, item int references items, n int, who text);"
         " insert into items select g, 'item ' || g, 100 from generate_series(1, 1000) g\"", "")
    b.ex("(setsid ./shop </dev/null >/data/shop.log 2>&1 &); sleep 1; wget -qO- http://127.0.0.1:8080/state", FRESH)


# ---- agents ----

def agent_xml(w, r, box):
    """Look around, break something, see the tests fail, try two repairs in copies, keep the right one, lose files and go back."""
    if r.random() < 0.5:
        b = box()
        b.put("p.tgz", w.input("xml.tar.gz"))
        b.ex("tar xzf p.tgz && rm p.tgz")
    else:
        b = box(fork="base-xml")[0]
        b.learn()
    b.ex(SUMS, w.sums["xml"])
    b.ex("ls; grep -c 'def ' xmltodict.py", "LICENSE\ntests\nxmltodict.py\n17")
    w.think(r)
    b.ex(XML_TESTS, "OK")
    n = b.branch("good")
    b.ex(XML_BREAK)
    b.ex(XML_TESTS, "FAILED (failures=3, errors=3)")
    w.think(r)
    wrong, right = box(fork=b.name, count=2)
    for k in wrong, right:
        k.n, k.hist, k.unknown = b.n, [], False
    wrong.ex("sed -i 's/attr_prefix=.@./attr_prefix=\"#\"/' xmltodict.py")
    wrong.ex(XML_TESTS, lambda o: o.startswith("FAILED"))
    right.ex(XML_FIX + "; sed -i 's/key.endswith(attr_prefix)/key.startswith(attr_prefix)/' xmltodict.py")
    right.ex(XML_TESTS, "OK")
    right.ex("find . -name '__pycache__' | xargs rm -rf; " + SUMS, w.sums["xml"])
    b.ex(XML_TESTS, "FAILED (failures=3, errors=3)")
    b.checkout("good", n)
    b.hist = []
    b.ex(SUMS, w.sums["xml"])
    w.think(r)
    data = r.randbytes(r.randrange(1, 3 << 20))
    b.put("data.bin", data)
    b.ex("rm -rf tests xmltodict.py data.bin; ls LICENSE; ls -d tests 2>&1 | wc -l", "LICENSE\n1")
    b.undo()
    b.ex("sha256sum < data.bin; ls -d tests; wc -c < data.bin", f"{sha(data)}  -\ntests\n{len(data)}")
    small = r.randbytes(r.randrange(0, 100_000))
    b.put("small.bin", small)
    b.get("small.bin", small)


def agent_go(w, r, box):
    """Break, build and repair the Go project; its compiler starts many processes."""
    b = box(fork="base-go")[0]
    b.learn()
    b.ex(SUMS, w.sums["go"])
    go_test(w, b)
    b.ex(GO_BREAK)
    n = b.branch("broken")
    go_test(w, b, "go build ./... && ", frozenset(GO_FAIL.split()))
    w.think(r)
    b.ex(GO_FIX)
    b.ex("go vet .", timeout_ms=300_000)
    go_test(w, b)
    b.ex(SUMS, w.sums["go"])
    x = r.randrange(1 << 30)
    b.ex(f"mkdir -p /tmp/m && cd /tmp/m && printf 'package main\\nfunc main() {{ s := {x}; for i := 0; i < 1000; i++ {{ s += i }}; println(s) }}\\n' > m.go && go run m.go 2>&1", str(x + 499500), timeout_ms=300_000)
    b.checkout("broken", n)
    b.ex("grep -c 'uuid.6. >> 5' uuid.go", "1")


# ---- test suites on copies of the app ----

def suite(w, r, box):
    """Tests that commit, change the schema or break the server, each in a copy of its own, some at the same time."""
    n = r.randrange(2, 5)
    copies = box(fork="base-app", count=n)
    tests = r.sample([t_buy, t_sql, t_schema, t_break, t_redis, t_shell], n)
    errors = []

    def one(b, t):
        try:
            t(w, r, b, b.fork_ports)
        except Exception as e:
            errors.append(e)

    ts = [threading.Thread(target=one, args=a) for a in zip(copies, tests)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    if errors:
        raise min(errors, key=lambda e: isinstance(e, (Gone, Refused)))
    # What they did is not in the original.
    s = http_get(Box.ports(w.base("base-app"))[8080], "/state")
    if s != (200, FRESH):
        raise Wrong(f"base-app after the suite {[t.__name__ for t in tests]}: {s}")


def want_http(port, path, want):
    got = http_get(port, path)
    if got != want:
        raise Wrong(f"service {path}: {got}, wanted {want}")


def t_buy(w, r, b, p):
    sold, left, who = 0, {}, f"w{r.randrange(10**6)}"
    for i in range(1, r.randrange(3, 20)):
        item, n = r.randrange(1, 1001), r.randrange(1, 9)
        left[item] = left.get(item, 100) - n
        sold += n
        want_http(p[8080], f"/buy?item={item}&n={n}&who={who}", (200, f"left {left[item]} sold {sold}"))
    want_http(p[8080], "/buy?item=5&n=1000&who=x", (200, "sold out"))
    want_http(p[8080], "/state", (200, f"orders {i} n {sold} who {who} stock {100000 - sold} sold {sold}"))


def t_sql(w, r, b, p):
    c, k, n = Pg(p[5432]), r.randrange(1, 1000), r.randrange(100, 3000)
    c.q("begin; update items set stock = 0; rollback", "")
    c.q("select sum(stock) from items", "100000")
    c.q(f"create table t as select g, md5((g + {k})::text) m from generate_series(1, {n}) g; create index on t(m)", "")
    c.q(f"select g from t where m = '{hashlib.md5(str(7 + k).encode()).hexdigest()}'", "7")
    c.q(f"insert into orders(item, n, who) select g, 1, 'sql' from generate_series(1, 50) g returning id", "\n".join(map(str, range(1, 51))))
    d = Pg(p[5432])
    d.q("select count(*) from orders", "50")
    want_http(p[8080], "/state", (200, "orders 50 n 50 who sql stock 100000 sold"))
    d.close()
    c.close()


def t_schema(w, r, b, p):
    c = Pg(p[5432])
    c.q("alter table items add column price numeric default 9.50; update items set price = id", "")
    c.q("vacuum analyze items", "")
    c.q("select sum(price), count(*) from items", "500500|1000")
    c.close()
    want_http(p[8080], "/buy?item=1&n=1&who=s", (200, "left 99 sold 1"))


def t_break(w, r, b, p):
    c = Pg(p[5432])
    c.q("drop table orders", "")
    s, t = http_get(p[8080], "/state")
    if s != 500 or "orders" not in t:
        raise Wrong(f"state without its table: {s} {t}")
    c.close()
    b.ex("su postgres -c 'pg_ctl -D /data/pg -m immediate -w stop' >/dev/null", "")
    s, t = http_get(p[8080], "/state")
    if s != 500:
        raise Wrong(f"state without Postgres: {s} {t}")
    b.ex("su postgres -c 'pg_ctl -D /data/pg -l /data/log -o \"-c listen_addresses=*\" -w start' >/dev/null; psql -U postgres -Atc 'select count(*) from items'", "1000")


def t_redis(w, r, b, p):
    v = r.randbytes(1000).hex()
    b.ex(f"export LD_LIBRARY_PATH=/opt/redis/lib; /opt/redis/redis-cli set k {v}; /opt/redis/redis-cli get k", f"OK\n{v}")
    b.ex("for i in $(seq 200); do echo \"incrby c $i\"; done | /opt/redis/redis-cli | tail -1; /opt/redis/redis-cli dbsize", "20100\n2")


def t_shell(w, r, b, p):
    b.ex("psql -U postgres -Atqc \"insert into orders(item, n, who) values (3, 4, 'sh') returning id\"", "1")
    b.ex("wget -qO- 'http://127.0.0.1:8080/buy?item=3&n=6&who=sh'", "left 94 sold 6")
    # Only rows: the dump also has two lines with a random key, which ends in "sh" once in 3844 times.
    b.ex("pg_dump -U postgres -t orders --data-only | grep -c '^[0-9].*sh$'", "2")


# ---- short commands ----

def short(w, r, box):
    b = box()
    for _ in range(40):
        x, y = r.randrange(10**6), r.randrange(10**6)
        k = r.randrange(10)
        if k < 3:
            b.ex(f"echo $(({x} * {y}))", str(x * y))
        elif k == 3:
            b.rpc(f"import hashlib; print(hashlib.sha256(b'{x}').hexdigest())", sha(str(x).encode()))
        elif k == 4:
            b.ex(f"python3 -c 'print(sum(range({x % 1000})))'", str(sum(range(x % 1000))))
        elif k == 5:
            code = x % 200 + 1
            b.ex(f"echo bye; (exit {code})", "bye", code=code)
        elif k == 6:
            j = w.c.ok("POST", "/v1/sessions/none/exec", {"command": f"echo {x} > /work/f; cat /work/f; ls /work", "ephemeral": True})
            if j["result"]["output"] != f"{x}\nf\n":
                raise Wrong(f"thrown away: {j}")
        elif k == 7:
            stream(w, b, f"for i in 1 2 3; do echo {x}-$i; done; echo e >&2; exit 3", f"{x}-1\n{x}-2\n{x}-3\n", "e\n", 3)
        elif k == 8:
            timeout(w, b)
        else:
            refused(w, b, r)
        w.think(r, 0.3)


def timeout(w, b):
    j = w.c.ok("POST", b.p + "/exec", {"command": "echo a; sleep 30; echo b", "timeout_ms": 300})
    if j["ok"] is not False or j["result"]["exit_code"] != 124 or j["result"]["output"] != "a\n":
        raise Wrong(f"timeout: {j}")
    b.hist.append(b.n)
    # Killed is not gone yet: on a busy host the next command can still see it, for a moment.
    if b.ex("ps | grep '[s]leep 30' && sleep 1; ps | grep '[s]leep 30' | sed 's/^/still /'", lambda o: "still" not in o):
        w.stats["killed command seen by the next"] += 1


def refused(w, b, r):
    for m, path, body, want in [
        ("POST", "/v1/sessions/nobody-here/exec", {"command": "true"}, 404),
        ("POST", b.p + "/exec", {"command": "true", "surprise": 1}, 400),
        ("POST", b.p + "/checkout", {"name": "none"}, 404),
        ("GET", b.p + "/files?path=/etc/passwd", None, None),
        ("GET", b.p + "/files?path=/work/none", None, 404),
        ("POST", b.p + "/fork", {"count": 0}, 400),
    ]:
        s, j = w.c.call(m, path, body)
        if want and s != want or s < 400:
            raise Wrong(f"{m} {path} {body}: {s} {j}, wanted {want}")


def stream(w, b, cmd, out, err, code):
    j = w.c.ok("POST", b.p + "/exec/stream", {"command": cmd})
    b.hist.append(b.n)
    ev = [json.loads(l) for l in j.split(b"\n") if l.strip()] if isinstance(j, bytes) else [j]
    got = tuple("".join(e["data"] for e in ev if e["type"] == t) for t in ("stdout", "stderr"))
    if got != (out, err) or ev[-1]["type"] != "exit" or ev[-1]["result"]["exit_code"] != code:
        raise Wrong(f"stream {cmd!r}: {ev}")


# ---- machines that wait ----

SLEEPER = """import socket, hashlib, random
b = bytearray(random.Random(%d).randbytes(%d))
s = socket.create_server(('0.0.0.0', 9000), backlog=16)
n = 0
while 1:
    c, _ = s.accept()
    n += 1
    b[n * 4096 %% len(b)] ^= 255
    try: c.sendall(f'{n} {hashlib.sha256(b).hexdigest()}\\n'.encode())
    except OSError: pass
    c.close()
"""
TICK = 20


class Sleeper:
    """A program with known memory that waits for a connection, and in every second one a timer that writes."""

    def __init__(self, w, r, name, wait):
        self.w, self.b, self.wait, self.r = w, Box(w.c, name, tolerant=w.tolerant), wait, r
        self.seed, self.size, self.n, self.ticks = r.randrange(1 << 30), r.randrange(1, 9) << 19, 0, r.random() < 0.5
        self.b.put("s.py", (SLEEPER % (self.seed, self.size)).encode())
        self.b.ex("(setsid python3 s.py </dev/null >/dev/null 2>&1 &)")
        self.t0 = time.time()
        if self.ticks:
            self.b.ex(f"(setsid sh -c 'while sleep {TICK}; do echo x >> /work/ticks; done' </dev/null >/dev/null 2>&1 &)")
        self.b.ex("for i in $(seq 100); do netstat -ltn | grep -q :9000 && break; sleep 0.1; done; netstat -ltn | grep -c :9000", "1")
        self.mem = bytearray(random.Random(self.seed).randbytes(self.size))
        self.want = {0: None}
        self.kills, self.tries = w.stats["crashes"], 0
        self.sleep()

    def sleep(self):
        self.due = time.time() + self.r.uniform(*self.wait)

    def expect(self, n):
        while max(self.want) < n:
            k = max(self.want) + 1
            self.mem[k * 4096 % self.size] ^= 255
            self.want[k] = sha(self.mem)
        return self.want[n]

    def check(self):
        # Only a crash excuses a loss, not a stop in order. A connection that broke may have been counted. Both hold until one succeeds.
        kills = self.w.stats["crashes"]
        crashed = kills != self.kills
        self.tries += 1
        port = self.b.ports()[9000]
        try:
            k = socket.create_connection(("127.0.0.1", port), timeout=60)
            k.settimeout(60)
            n, h = k.makefile().readline().split()
            k.close()
        except (OSError, ValueError) as e:
            raise Gone(f"{self.b.name}: waited, then {e!r}")
        n = int(n)
        # What a program told a client without sync may be taken back by a crash, as on Linux.
        if not (1 if crashed else self.n + 1) <= n <= self.n + self.tries:
            raise Wrong(f"{self.b.name}: {n} connections, wanted {self.n + 1}")
        if h != self.expect(n):
            raise Wrong(f"{self.b.name}: other memory after waiting, connection {n}, crashed {crashed}")
        self.n, self.tries, self.kills = n, 0, kills
        if self.ticks:
            got, most = int(self.b.ex("cat /work/ticks 2>/dev/null | wc -l")), (time.time() - self.t0) / TICK
            low = 0 if self.w.epoch else most * 0.95 - 2
            if not low <= got <= most + 1:
                raise Wrong(f"{self.b.name}: {got} ticks in {most * TICK:.0f} s")
        self.w.stats["slept"] += 1
        self.sleep()


# ---- clients that misbehave ----

def rude(w, r, box):
    b = box()
    b.ex("echo here > /work/f")
    head = f"Host: x\r\nAuthorization: Bearer {w.c.key}\r\n"
    k = r.randrange(9)
    w.stats[f"rude {k}"] += 1
    try:
        s = socket.create_connection(("127.0.0.1", w.c.port), timeout=90)
        if k == 0:  # half a head
            s.sendall(b"POST /v1/sessions HTTP/1.1\r\nHost: x\r\nAuthori")
            time.sleep(r.choice([0, 1, 15]))
        elif k == 1:  # half a body
            s.sendall(f"PUT {b.p}/files?path=/work/f HTTP/1.1\r\n{head}Content-Length: 500000\r\n\r\n".encode() + b"x" * r.randrange(250_000))
            time.sleep(r.choice([0, 1, 5]))
        elif k == 2:  # gone while a command runs; it goes on without its client
            body = json.dumps({"command": "sleep 1; echo done > /work/g"})
            s.sendall(f"POST {b.p}/exec HTTP/1.1\r\n{head}Content-Length: {len(body)}\r\n\r\n{body}".encode())
            time.sleep(0.3)
            s.close()
            b.ex("cat /work/g", "done")
        elif k in (3, 4):  # a stream that nobody reads, 3 with much output
            cmd = "yes 0123456789 | head -c 20000000; echo end" if k == 3 else "while :; do echo tick; sleep 0.01; done"
            body = json.dumps({"command": cmd, "timeout_ms": 600_000})
            s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
            s.sendall(f"POST {b.p}/exec/stream HTTP/1.1\r\n{head}Content-Length: {len(body)}\r\n\r\n{body}".encode())
            time.sleep(r.choice([1, 5, 40]))
        elif k == 5:  # not HTTP
            s.sendall(r.randbytes(r.randrange(1, 60_000)))
            time.sleep(0.2)
        elif k == 6:  # no key, a wrong key, broken JSON
            for h, body, want in [("Host: x\r\n", "{}", b"401"), ("Host: x\r\nAuthorization: Bearer nope\r\n", "{}", b"401"), (head, '{"command": ', b"400")]:
                with socket.create_connection(("127.0.0.1", w.c.port), timeout=60) as t:
                    t.sendall(f"POST {b.p}/exec HTTP/1.1\r\n{h}Content-Length: {len(body)}\r\n\r\n{body}".encode())
                    if t.recv(100)[9:12] != want:
                        raise Wrong(f"wanted {want} for {h!r} {body!r}")
        elif k == 7:  # connections that never say anything
            ss = [socket.create_connection(("127.0.0.1", w.c.port), timeout=60) for _ in range(20)]
            time.sleep(r.choice([0, 3, 14]))
            for t in ss:
                t.close()
        else:  # a service whose client sends and never reads
            b.ex("(setsid sh -c 'while :; do nc -l -p 7000 -e yes; done' </dev/null >/dev/null 2>&1 &); for i in $(seq 50); do netstat -ltn | grep -q :7000 && break; sleep 0.1; done")
            with socket.create_connection(("127.0.0.1", b.ports()[7000]), timeout=60) as t:
                t.sendall(b"x" * 1000)
                time.sleep(r.choice([0.5, 3, 20]))
        s.close()
    except OSError as e:
        if not w.crashing():
            w.stats["rude: connection refused or cut"] += 1
            if isinstance(e, ConnectionRefusedError):
                raise Gone(repr(e))
    # Whoever comes next notices nothing.
    b.ex("cat /work/f; pwd", "here\n/work", timeout_ms=60_000)


def killer(w, r, box):
    """Delete a machine while it works; the name is free afterwards and the next one is empty."""
    b = box()
    b.ex("echo old > /work/old")
    k, seen = r.randrange(4), []
    cmd = ["python3 -c 'while 1: pass'", "while :; do echo x; dd if=/dev/zero of=/work/z bs=1M count=20 2>/dev/null; done",
           "for i in $(seq 100000); do /bin/true; done", "sleep 100"][k]

    def go(path, body):
        try:
            seen.append(w.c.call("POST", b.p + path, body)[0])
        except (Gone, Wrong) as e:
            seen.append(e)

    ts = [threading.Thread(target=go, args=(r.choice(["/exec", "/exec/stream"]), {"command": cmd, "timeout_ms": 100_000}))]
    copy = f"{b.name}-c"
    if r.random() < 0.4:
        w.c.ledger.ask(copy)
        ts.append(threading.Thread(target=go, args=("/fork", {"session_id": copy})))
    for t in ts:
        t.start()
        time.sleep(r.uniform(0, 0.8))
    t0 = time.time()
    if b.delete() != 200:
        raise Wrong(f"{b.name} was not there to be deleted")
    if time.time() - t0 > 30 and not w.crashing():
        raise Wrong(f"deleting took {time.time() - t0:.1f} s")
    for t in ts:
        t.join(60)
        if t.is_alive():
            raise Wrong(f"{b.name} is deleted, but a request to it has had no answer for 60 s: {cmd}")
    for s in seen:
        if isinstance(s, Wrong):
            raise s
        w.stats[f"killed: {s if isinstance(s, int) else 'cut'}"] += 1
    # The copy exists or not; if it does, it is a machine like any other.
    if len(ts) > 1:
        s, _ = w.c.call("GET", f"/v1/sessions/{copy}")
        if s == 200:
            w.c.ok("POST", f"/v1/sessions/{copy}/interrupt")
            o = w.c.ok("POST", f"/v1/sessions/{copy}/exec", {"command": "cat /work/old"})["result"]["output"]
            if o != "old\n":
                raise Wrong(f"copy of a deleted machine: {o!r}")
        w.c.delete(copy)
    w.c.create(b.name)
    b.n, b.hist = 0, []
    b.ex("ls /work; ps | grep -c '[d]d if\\|[s]leep 100\\|[p]ython3 -c'", "0", code=1)


def filler(w, r, box):
    """Only with a store that has a limit: write until it is full, be refused, delete, go on."""
    b, n = box(), 0
    while n < 400:
        s, j = w.c.call("POST", b.p + "/exec", {"command": f"head -c 10000000 /dev/urandom > /work/f{n % 60}; echo {n}"})
        if s == 507:
            w.stats["store full"] += 1
            break
        if s != 200 or j["result"]["output"] != f"{n}\n":
            raise Refused(s, str(j)[:200])
        n += 1
        if n % 10 == 0:
            r.random() < 0.7 and box(fork=b.name)
    time.sleep(r.uniform(2, 10))


KINDS = {"agent_xml": agent_xml, "agent_go": agent_go, "suite": suite, "short": short, "rude": rude, "killer": killer, "filler": filler}
