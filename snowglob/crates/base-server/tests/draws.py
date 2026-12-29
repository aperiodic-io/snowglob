"""Programs that draw random numbers without a pause in 4 threads while the machine is copied: draws.py URL KEY COPIES PROGRAM...

All values of all copies and of the parent go into one table. One that is in there twice, from two different draws, is a finding. What was drawn
or begun before the copy was made is in every copy, and no finding: each record carries the notice (/dev/sysgenid) as it was before
the draw, and the number of the draw. Each moment has a file stop.N of its own: a thread that looks once in a millisecond could
miss that one file was gone for a while, and then waited for ever. With WANT_REPEATS="kind kind" exactly these have to repeat: the control, on a server with PK_SAMEID=all
or with the module for Node left out (NO_MODULE=1)."""
import collections, gzip, json, os, struct, subprocess, sys, tempfile, time, urllib.error, urllib.request

URL, KEY, COPIES = sys.argv[1], sys.argv[2], int(sys.argv[3])
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
HERE = os.path.dirname(os.path.abspath(__file__))
AT_ONCE, AFTER, RING = 10, 600, 32768

PYTHON = """
import os, secrets, ssl, struct, threading, time, uuid
RING, AFTER, fd = 32768, 600, os.open('/dev/sysgenid', os.O_RDONLY)
notice = lambda: struct.unpack('<I', os.pread(fd, 4, 0))[0]
draws = [lambda: os.urandom(16), lambda: secrets.token_bytes(16), lambda: ssl.RAND_bytes(16), lambda: uuid.uuid4().bytes]
def dump(what, t, l):
    open(f'/work/tmp.{t}', 'wb').write(b''.join(l)); os.rename(f'/work/tmp.{t}', f'/work/{what}.{t}')
def run(t):
    mine, ring, after, n, stop = notice(), [bytes(16)] * RING, [], 0, 0
    while True:
        g = notice(); r = struct.pack('<II', g, n) + draws[n % 4]()[:8]
        if g == mine:
            ring[n % RING] = r
            if n % 256 == 0 and os.path.exists(f'/work/stop.{stop}'):
                dump('parent', t, ring)
                while os.path.exists(f'/work/stop.{stop}') and notice() == mine: time.sleep(0.001)
                stop += 1
        else:
            if not after: after = [ring[(n - i) % RING] for i in range(8, 0, -1)]
            after.append(r)
            if len(after) == AFTER + 8:
                dump('copy', t, after); time.sleep(1e6)
        n += 1
for t in range(4): threading.Thread(target=run, args=(t,)).start()
"""
JS = """
const fs = require('fs'), c = require('crypto'), {Worker, isMainThread, workerData: t} = require('worker_threads');
if (isMainThread) { for (let i = 0; i < 4; i++) new Worker(__filename, {workerData: i}); setInterval(() => {}, 1e6); }
else {
    const RING = 32768, AFTER = 600, fd = fs.openSync('/dev/sysgenid'), g = Buffer.alloc(4), ring = Buffer.alloc(RING * 16), after = Buffer.alloc((AFTER + 8) * 16);
    const notice = () => (fs.readSync(fd, g, 0, 4, 0), g.readUInt32LE()), uuid = u => Buffer.from(u.replaceAll('-', ''), 'hex');
    const web = globalThis.crypto || c.webcrypto, sleep = ms => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
    const draws = [() => c.randomBytes(16), () => uuid(c.randomUUID()), () => Buffer.from(web.getRandomValues(new Uint8Array(16))), () => uuid(web.randomUUID())];
    const dump = (what, b) => { fs.writeFileSync('/work/tmp.' + t, b); fs.renameSync('/work/tmp.' + t, '/work/' + what + '.' + t); };
    const mine = notice();
    for (let n = 0, k = 0, stop = 0;; n++) {
        const now = notice(), v = draws[n % 4](), put = (b, i) => { b.writeUInt32LE(now, i * 16); b.writeUInt32LE(n, i * 16 + 4); v.copy(b, i * 16 + 8, 0, 8); };
        if (now === mine) {
            put(ring, n % RING);
            if (n % 256 === 0 && fs.existsSync('/work/stop.' + stop)) {
                dump('parent', ring);
                while (fs.existsSync('/work/stop.' + stop) && notice() === mine) sleep(1);
                stop++;
            }
        } else {
            if (!k) for (let i = 8; i; i--) ring.copy(after, 16 * k++, (n - i) % RING * 16, (n - i) % RING * 16 + 16);
            put(after, k++);
            if (k === AFTER + 8) { dump('copy', after); for (;;) sleep(1e6); }
        }
    }
}
"""
C = open(HERE + "/draws.c").read()
JS_KINDS = ["randomBytes", "randomUUID", "web.getRandomValues", "web.randomUUID"]
PROGRAMS = {
    "python": ("python:3.12-alpine", "p.py", PYTHON, "python3 p.py", ["urandom", "secrets", "openssl", "uuid4"]),
    # Compiled here against OpenSSL 3; the image brings the library.
    "c": ("python:3.12-slim", "p.c", C, "./p", ["getrandom", "RAND_bytes", "RAND_priv_bytes", "/dev/urandom"]),
    "node": ("node:22-alpine", "p.js", JS, "node p.js", JS_KINDS),
    "bun": ("oven/bun:1-alpine", "p.js", JS, "bun p.js", JS_KINDS),
}


def call(m, path, body=None, want=(200, 201, 202)):
    d = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    r = urllib.request.Request(URL + "/v1" + path, method=m, data=d, headers={"Authorization": f"Bearer {KEY}"})
    try:
        with opener.open(r, timeout=120) as f:
            st, b = f.status, f.read()
    except urllib.error.HTTPError as e:
        st, b = e.code, e.read()
    assert st in want, (m, path, st, b[:300])
    return st, b


def sh(s, c):
    r = json.loads(call("POST", f"/sessions/{s}/exec", {"command": c, "timeout_ms": 60000})[1])["result"]
    assert r["exit_code"] == 0, (s, c, r)
    return r["output"]


def fetch(s, what):
    """The records of the 4 threads, as soon as they are written."""
    out, end = [], time.time() + 120
    for t in range(4):
        while True:
            st, b = call("GET", f"/sessions/{s}/files?path=/work/{what}.{t}", want=(200, 404))
            if st == 200:
                break
            assert time.time() < end, f"{s}: no {what}.{t}: " + sh(s, "cat /work/log; ls -la /work")
            time.sleep(0.005)
        out.append(b)
    return out


def test(name):
    image, file, text, run, kinds = PROGRAMS[name]
    while call("POST", "/templates", {"name": name, "image": image}, (200, 201, 202, 429))[0] == 429:
        time.sleep(1)
    while (t := json.loads(call("GET", f"/templates/{name}")[1])["template"])["status"] != "ready":
        assert t["status"] == "building", t
        time.sleep(0.3)
    call("POST", "/sessions", {"session_id": name, "template": name})
    if file == "p.c":
        with tempfile.TemporaryDirectory() as d:
            subprocess.run(["cc", "-O2", "-o", d + "/p", HERE + "/draws.c", "-lcrypto", "-lpthread"], check=True)
            call("PUT", f"/sessions/{name}/files?path=/work/p.gz", gzip.compress(open(d + "/p", "rb").read()))
        sh(name, "cd /work; python3 -c 'import gzip; open(\"p\", \"wb\").write(gzip.open(\"p.gz\").read())'; chmod +x p")
    else:
        call("PUT", f"/sessions/{name}/files?path=/work/{file}", text.encode())
    off = "NODE_OPTIONS= BUN_OPTIONS= " if os.environ.get("NO_MODULE") else ""
    sh(name, f"cd /work; ({off}{run} > log 2>&1 &); sleep 1.5")
    # Value -> the draw it came from: the machine it ran in is told by the notice.
    seen, twice, drawn, copies = {}, collections.Counter(), 0, 0
    while copies < COPIES:
        l = [f["session_id"] for f in json.loads(call("POST", f"/sessions/{name}/fork", {"session_id": f"{name}-{copies}", "count": AT_ONCE})[1])["sessions"]]
        sh(name, f": > /work/stop.{copies // AT_ONCE}")
        parent = fetch(name, "parent")
        begun = []
        for s in l:
            old = set()
            for t, b in enumerate(fetch(s, "copy")):
                rs = list(struct.iter_unpack("<II8s", b))
                new = [r for r in rs if r[0] != rs[0][0]]
                assert len(new) == AFTER and len(rs) == AFTER + 8, (len(rs), len(new))
                assert len({r[0] for r in new}) == 1, "the notice changed again"
                old.add((t, rs[7][1]))
                drawn += AFTER
                for g, n, v in rs:
                    if seen.setdefault(v, (g, t, n)) != (g, t, n):
                        twice[kinds[n % 4]] += 1
            begun.append(old)
        for t, b in enumerate(parent):
            rs = [r for r in struct.iter_unpack("<II8s", b) if r[0]]
            first = min(r[1] for r in rs)
            # Or the parent went on for so long that what it drew right after the copy is gone.
            assert all(first <= n for old in begun for at, n in old if at == t), "the parent's list is too short"
            last = {n for old in begun for at, n in old if at == t}
            for g, n, v in rs:
                if n >= min(last):
                    drawn += 1
                    if seen.setdefault(v, (g, t, n)) != (g, t, n):
                        twice[kinds[n % 4]] += 1
        copies += len(l)
        for s in l:
            call("DELETE", f"/sessions/{s}")
        sh(name, f"rm -f /work/parent.*; rm /work/stop.{copies // AT_ONCE - 1}; sleep 0.03")
    call("DELETE", f"/sessions/{name}")
    print(f"{name}: {copies} copies at {copies // AT_ONCE} moments, {drawn} numbers drawn after a copy; twice: {dict(twice) or 'none'}", flush=True)
    return {f"{name}:{k}" for k in twice}


bad = set().union(*(test(n) for n in sys.argv[4:]))
want = set(os.environ.get("WANT_REPEATS", "").split())
assert bad == want, f"repeated: {sorted(bad)}, expected: {sorted(want)}"
