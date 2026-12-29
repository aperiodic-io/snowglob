#!/usr/bin/env python3
"""adapter.py native|bwrap|gvisor|snowglob|snowglob-nolog: our own backends behind the interface of PROTOCOL.md."""
import json, os, shlex, subprocess, sys, threading, time, uuid
from concurrent.futures import ThreadPoolExecutor

import backends as B

NAME = sys.argv[1]
START = "(cd /work; setsid sh -c {c} > /tmp/{n}.log 2>&1 < /dev/null & echo $! > /tmp/{n}.pid)"
STOP = "p=$(cat /tmp/{n}.pid); kill -- -$p 2>/dev/null; i=0; while kill -0 -- -$p 2>/dev/null && [ $i -lt 500 ]; do sleep 0.01; i=$((i+1)); done; kill -9 -- -$p 2>/dev/null; rm /tmp/{n}.pid"


class Base:
    def __init__(self):
        self.box = {}

    def exec(self, q):
        code, out = self.box[q["session"]].run(q["command"])
        return {"code": code, "output": out}

    def must(self, s, cmd):
        code, out = self.box[s].run(cmd)
        if code:
            raise RuntimeError(f"{cmd[:80]}: {code}: {out[-300:]}")

    def start(self, q):
        self.must(q["session"], START.format(c=shlex.quote(q["command"]), n=q["name"]))

    def stop(self, q):
        self.must(q["session"], STOP.format(n=q["name"]) + "; true")

    def destroy(self, q):
        self.box.pop(q["session"]).destroy()

    def stats(self, q):
        return {"cpu_s": B.cpu_ns() / 1e9, "memory_bytes": B.mem_bytes(), "written_bytes": self.k.written()}


class ByHand(Base):
    """native and bwrap: copies of /work, template databases, and restarted processes."""
    rewinds = ["files", "rows"]

    def __init__(self, kind):
        super().__init__()
        self.k, self.procs, self.ran = kind, {}, {}
        kind.boot = "true"

    def create(self, q):
        self.box[q["session"]] = self.k.create(q["session"])
        self.procs[q["session"]] = {}

    def start(self, q):
        super().start(q)
        self.procs[q["session"]][q["name"]] = q["command"]

    def stop(self, q):
        super().stop(q)
        del self.procs[q["session"]][q["name"]]

    def checkpoint(self, q):
        c = f"rm -rf /ckpt/{q['checkpoint']}; mkdir -p /ckpt; cp -a /work /ckpt/{q['checkpoint']}"
        if "rows" in q["needs"]:
            c += f" && psql -Xq -d postgres -c 'create database ckpt_{q['checkpoint']} template app'"
        self.must(q["session"], c)
        self.ran[q["session"], q["checkpoint"]] = dict(self.procs[q["session"]])

    def rewind(self, q):
        s, c = q["session"], q["checkpoint"]
        rows = f"[ -e /tmp/postgres.pid ] && psql -XAtq -d postgres -c \"select 1 from pg_database where datname = 'ckpt_{c}'\" | grep -q 1"
        for n in [n for n in self.procs[s] if n != "postgres"]:
            self.stop({"session": s, "name": n})
        self.must(s, f"cd /; rm -rf /work && cp -a /ckpt/{c} /work; if {rows}; then psql -Xq -d postgres -c 'drop database app with (force)' "
                     f"-c 'create database app template ckpt_{c}'; fi")
        for n, x in self.ran[s, c].items():
            if n not in self.procs[s]:
                self.start({"session": s, "name": n, "command": x})

    def branch(self, q):
        """A new sandbox each, with a copy of /work. The database is not copied: no session branches with one."""
        src = f"{B.TMP}/box/{q['session']}/root/work"

        def one(t):
            self.create({"session": t})
            # In the new sandbox's own groups, so that its CPU time and memory count as native's.
            B.sh(B.LAUNCH, B.group(t), "--", "sh", "-c", 'rm -rf "$2" && cp -a "$1" "$2"', "sh", src, f"{B.TMP}/box/{t}/root/work")
        with ThreadPoolExecutor(4) as p:
            list(p.map(one, q["to"]))


class Gvisor(Base):
    rewinds = ["files", "rows", "processes", "memory"]

    def __init__(self):
        super().__init__()
        self.k, self.img, self.n = B.GvisorCkpt(), {}, 0
        self.k.boot = "true"

    def create(self, q):
        self.box[q["session"]] = self.k.create(q["session"])

    def save(self, box):
        p = f"{B.TMP}/img/{uuid.uuid4().hex[:10]}"
        box.checkpoint(p)
        box.img = None
        return p

    def checkpoint(self, q):
        self.img[q["session"], q["checkpoint"]] = self.save(self.box[q["session"]])

    def rewind(self, q):
        self.n += 1
        old = self.box[q["session"]]
        old.destroy()
        self.box[q["session"]] = self.k.restore(f"{q['session']}-{self.n}", self.img[q["session"], q["checkpoint"]])

    def branch(self, q):
        p = self.save(self.box[q["session"]])
        with ThreadPoolExecutor(4) as t:
            self.box.update(zip(q["to"], t.map(lambda n: self.k.restore(n, p), q["to"])))
        B.shutil.rmtree(p)

    def destroy(self, q):
        super().destroy(q)
        for k in [k for k in self.img if k[0] == q["session"]]:
            B.shutil.rmtree(self.img.pop(k))


class Snowglob(Base):
    rewinds = ["files", "rows", "processes", "memory"]

    def __init__(self, kind):
        super().__init__()
        self.k = kind

    def post(self, s, what, **body):
        return self.k.call("POST", f"/v1/sessions/{s}/{what}", body)

    def create(self, q):
        self.box[q["session"]] = self.k.create(q["session"])

    def checkpoint(self, q):
        self.post(q["session"], "branch", name=q["checkpoint"])

    def rewind(self, q):
        self.post(q["session"], "checkout", name=q["checkpoint"])

    def branch(self, q):
        with ThreadPoolExecutor(8) as p:
            list(p.map(lambda t: self.post(q["session"], "fork", session_id=t), q["to"]))
        self.box.update((t, B.SnowglobBox(self.k, t)) for t in q["to"])


def make():
    if NAME in ("native", "bwrap"):
        return ByHand(B.ALL[NAME]())
    return Gvisor() if NAME == "gvisor" else Snowglob(B.ALL[NAME]())


def main():
    out, lock = os.fdopen(os.dup(1), "w"), threading.Lock()
    os.dup2(2, 1)
    a = make()

    def answer(q):
        try:
            if q["op"] == "hello":
                B.use_real_root()
                a.k.prepare()
                r = {"name": NAME, "rewinds": a.rewinds}
            else:
                r = getattr(a, q["op"])(q) or {}
            r = {"id": q["id"], "ok": True, **r}
        except Exception as e:
            r = {"id": q["id"], "ok": False, "error": f"{type(e).__name__}: {e}"}
        with lock:
            print(json.dumps(r), file=out, flush=True)

    for line in sys.stdin:
        threading.Thread(target=answer, args=(json.loads(line),)).start()
    for b in list(a.box.values()):
        try:
            b.destroy()
        except Exception as e:
            print("destroy:", e, file=sys.stderr)
    a.k.close()


if __name__ == "__main__":
    main()
