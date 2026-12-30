#!/usr/bin/env python3
"""Does this version go on with what another one has stored? upgrade.py OLD NEW DIR [JIT]

OLD and NEW are `snowglob` programs, DIR is for data; an image store of earlier runs in DIR/blobs is used again. The old one stores a session
with a Python that remembers a number, files, a snapshot and a copy, and ends: in order, or killed. The new one has to know all of it, and
so does the old one afterwards, or it refuses what the new one wrote and changes no file (a kind of record it doesn't know). JIT is a program from before the engines for RISC-V were taken out, built as was the default
then: the new one must refuse its directories without a change, and it must be able to go on with them itself."""
import hashlib, json, os, re, shutil, signal, socket, subprocess, sys, time, urllib.error, urllib.request

OLD, NEW, ROOT, JIT = (sys.argv[1:] + [None])[:4]
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def files(d):
    """All that a server keeps, but not what it only writes to say that it runs, nor the images."""
    out = {}
    for at, dirs, names in os.walk(d):
        dirs[:] = [x for x in dirs if x != "blobs"]
        for n in names:
            if n not in ("lock", "out", "keys.json"):
                p = os.path.join(at, n)
                out[os.path.relpath(p, d)] = hashlib.sha256(open(p, "rb").read()).hexdigest()
    return out


class Server:
    def __init__(self, program, d, args):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        self.key = re.search(r"mote_\w+", subprocess.run([program, "keys", "add", "t", "--data", d], check=True, capture_output=True, text=True).stdout)[0]
        self.log = open(d + ".log", "w+")
        self.p = subprocess.Popen([program, "serve", "--listen", f"127.0.0.1:{self.port}", "--data", d, *args], stdout=self.log, stderr=self.log)

    def text(self):
        return open(self.log.name).read()

    def ready(self):
        end = time.time() + 300
        while True:
            if self.p.poll() is not None:
                raise SystemExit("the server ended: " + self.text())
            try:
                if self.api("GET", "/templates/default")["template"]["status"] == "ready":
                    return self
            except urllib.error.HTTPError as e:
                if e.code != 503:
                    raise
            except (urllib.error.URLError, ConnectionError):
                pass
            if time.time() > end:
                raise SystemExit("no template: " + self.text())
            time.sleep(0.1)

    def api(self, m, path, body=None):
        q = urllib.request.Request(f"http://127.0.0.1:{self.port}/v1{path}", method=m, data=None if body is None else json.dumps(body).encode(), headers={"Authorization": "Bearer " + self.key})
        with opener.open(q, timeout=120) as r:
            return json.loads(r.read())

    def py(self, s, code):
        r = self.api("POST", f"/sessions/{s}/rpc", {"code": code})["result"]
        assert r["exit_code"] == 0, r
        return r["output"].strip()

    def sh(self, s, cmd):
        r = self.api("POST", f"/sessions/{s}/exec", {"command": cmd})["result"]
        assert r["exit_code"] == 0, r
        return r["output"].strip()

    def end(self, how):
        self.p.send_signal(how)
        self.p.wait(120)


def wait_end(s, patience=60):
    """Whether the server ends by itself before it is ready: it refused the directory."""
    end = time.time() + patience
    while time.time() < end:
        if s.p.poll() is not None:
            return True
        try:
            if s.api("GET", "/templates/default")["template"]["status"] == "ready":
                return False
        except (urllib.error.URLError, ConnectionError):
            pass
        time.sleep(0.1)
    return False


def make(s):
    s.api("POST", "/sessions", {"session_id": "a"})
    s.py("a", "import builtins, os; builtins.n = 41; open('/work/f', 'w').write('one'); r, w = os.pipe(); builtins.p = (r, w); os.write(w, b'in the pipe')")
    s.sh("a", "sleep 1000 & echo $! > /work/pid; mkdir -p d && ln -s ../f d/l && dd if=/dev/urandom of=big bs=1M count=3 2>/dev/null; md5sum big > sum")
    s.api("POST", "/sessions/a/branch", {"name": "before"})
    s.py("a", "import builtins; builtins.n += 1; open('/work/f', 'a').write(' two')")
    s.api("POST", "/sessions/a/fork", {"session_id": "b"})
    s.sh("b", "printf ' copy' >> f")


def look(s):
    for name, text in (("a", "one two"), ("b", "one two copy")):
        assert s.sh(name, "cat d/l; echo; md5sum -c sum; kill -0 $(cat pid) && echo alive") == text + "\nbig: OK\nalive", name
    # A copy starts a new interpreter; the machine it was made from keeps its own.
    assert s.py("a", "import builtins, os; print(builtins.n, os.read(builtins.p[0], 2).decode())").startswith("42 "), "memory"
    s.sh("a", "cat pid > /dev/null")


def case(name, args, how):
    d = os.path.join(ROOT, name)
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    if os.path.isdir(os.path.join(ROOT, "blobs")):
        subprocess.run(["cp", "-rl", os.path.join(ROOT, "blobs"), d + "/blobs"], check=True)
    s = Server(OLD, d, args).ready()
    make(s)
    s.end(how)
    return d


for store in ("files", "tree"):
    for how in (signal.SIGTERM, signal.SIGKILL):
        args = ["--store", store, "--durability", "delta"] + (["--store-mib", "2048"] if store == "tree" else [])
        d = case(f"up-{store}-{how.name}", args, how)
        wrote = []
        for who, program in (("new", NEW), ("old", OLD)):
            before = files(d)
            s = Server(program, d, args)
            if who == "old" and wait_end(s):
                # A log with records of a kind it doesn't know, such as the images of what changed (`rec::DELTA`) for an old one
                # from before them: refused, and nothing changed. Only that refusal: one for the state's name, say, still fails. The
                # versions of December 2026 give it in their words for a record of a kind they do not know (--durability replay).
                now = files(d)
                kind = "were kept with --durability replay" in s.text()
                assert kind and "Nothing was changed" in s.text(), s.text()
                assert now == before, [k for k in {**now, **before} if now.get(k) != before.get(k)]
                print(f"ok   {store}, {how.name}: the old one refuses what the new one wrote, and changes nothing:", s.text().strip().split("\n")[-1][:160], flush=True)
                continue
            s.ready()
            look(s)
            s.sh("a", f"echo {who} >> who")
            wrote.append(who)
            s.end(how)
        s = Server(NEW, d, args).ready()
        assert s.sh("a", "cat who") == "\n".join(wrote), "what one of the two wrote is missing"
        s.api("POST", "/sessions/a/checkout", {"name": "before"})
        assert s.sh("a", "cat f; ls who 2>/dev/null || echo; md5sum -c sum") == "one\nbig: OK", "the snapshot"
        assert s.py("a", "import builtins; print(builtins.n)") == "41", "the memory of the snapshot"
        s.end(signal.SIGKILL)
        then = "then the old one, " if "old" in wrote else ""
        print(f"ok   {store}, {how.name}: the new one goes on with it, {then}then the new one", flush=True)
        shutil.rmtree(d)
# A directory of the engines for RISC-V: refused by both ways to keep a session, however the server ended, and left as it was.
if JIT:
    OLD = JIT
    for kind in ("replay", "delta"):
        for how in (signal.SIGTERM, signal.SIGKILL):
            d = case(f"up-{kind}", ["--durability", kind], how)
            before = files(d)
            s = Server(NEW, d, [])
            assert s.p.wait(60) != 0 and "Nothing was changed" in s.text() and "RISC-V" in s.text(), s.text()
            now = files(d)
            assert now == before, [k for k in {**now, **before} if now.get(k) != before.get(k)]
            print(f"ok   RISC-V, {kind}, {how.name}: refused, and no file changed:", s.text().strip().split("\n")[-1][:200], flush=True)
            s = Server(JIT, d, ["--durability", kind]).ready()
            look(s)
            s.end(signal.SIGKILL)
            print(f"ok   RISC-V, {kind}, {how.name}: the old one goes on with it", flush=True)
            shutil.rmtree(d)
