#!/usr/bin/env python3
"""TimeTravelContainer (https://github.com/NVlabs/TimeTravelContainer, a gVisor with live forks) behind PROTOCOL.md.

TTC_BIN: directory with `ttc` and `ttcd` (default .cache/ttc). TTC_CONF: more options for `ttc daemon start`.
A checkpoint is a paused fork; a rewind is a fork of that and the removal of the old branch. Commands go through guest/execd.c, started
once per branch with `ttc exec -i`, as with our other backends, so no command pays for the start of the client.
"""
import hashlib, io, json, os, re, shlex, shutil, subprocess, sys, tarfile, threading, time

import backends as B

BIN = os.environ.get("TTC_BIN", f"{B.CACHE}/ttc")
ROOT = f"{B.TMP}/ttc"
ENV = {**os.environ, "TTC_ROOT": ROOT}

START = "(cd /work; setsid sh -c {c} > /tmp/{n}.log 2>&1 < /dev/null & echo $! > /tmp/{n}.pid)"
STOP = "p=$(cat /tmp/{n}.pid); kill -- -$p 2>/dev/null; i=0; while kill -0 -- -$p 2>/dev/null && [ $i -lt 500 ]; do sleep 0.01; i=$((i+1)); done; kill -9 -- -$p 2>/dev/null; rm /tmp/{n}.pid"


def ttc(*a, check=True, **k):
    r = subprocess.run([f"{BIN}/ttc", *a], capture_output=True, text=True, env=ENV, **k)
    if check and r.returncode:
        raise RuntimeError(f"ttc {' '.join(a)[:120]}: {r.stderr.strip()[-600:]}")
    return r.stdout


def archive(root, env, to):
    """A `docker save` archive with one layer."""
    layer = f"{to}.layer"
    with tarfile.open(layer, "w") as t:
        t.add(root, arcname=".", filter=lambda i: None if i.name.startswith(("./dev/", "./proc/", "./sys/")) else i)
        t.add(B.EXECD, arcname="./bench/execd")
    with open(layer, "rb") as f:
        d = hashlib.file_digest(f, "sha256").hexdigest()
    conf = json.dumps({"architecture": "amd64", "os": "linux", "config": {"Env": [f"{k}={v}" for k, v in env.items()], "WorkingDir": "/work"},
                       "rootfs": {"type": "layers", "diff_ids": [f"sha256:{d}"]}}).encode()
    man = json.dumps([{"Config": "config.json", "RepoTags": ["bench:latest"], "Layers": ["layer.tar"]}]).encode()
    with tarfile.open(to, "w") as t:
        for n, b in (("config.json", conf), ("manifest.json", man)):
            i = tarfile.TarInfo(n)
            i.size = len(b)
            t.addfile(i, io.BytesIO(b))
        t.add(layer, arcname="layer.tar")
    os.unlink(layer)


def times(v, branch):
    """The *_ns fields that `ttc inspect` has on a fork, from the entry of this branch."""
    if isinstance(v, list):
        return {k: n for x in v for k, n in times(x, branch).items()}
    if not isinstance(v, dict):
        return {}
    if branch in (v.get("id"), v.get("name"), v.get("branch")) and "fork_total_ns" in v:
        return {k: v[k] for k in ("fork_total_ns", "source_downtime_ns", "kernel_fork_ns") if k in v}
    return {k: n for x in v.values() for k, n in times(x, branch).items()}


class Ttc:
    def __init__(self):
        self.at, self.x, self.saved, self.n, self.lock = {}, {}, {}, 0, threading.Lock()
        self.cpu = {}  # nanoseconds by container, also of those that are gone

    def fresh(self):
        with self.lock:
            self.n += 1
            return f"b{self.n}"

    def open(self, s, sel):
        """A command runner in this branch. The copy of the old one in the branch has lost its client."""
        self.at[s] = sel
        self.x[s] = B.Execd([f"{BIN}/ttc", "exec", "-i", sel, "/bench/execd"], env=ENV)

    def clean(self):
        """The daemon leaves a mounted network namespace behind when it is killed."""
        B.libc.umount2(f"{ROOT}/runtime/runsc/null-netns".encode(), 2)
        shutil.rmtree(ROOT, ignore_errors=True)

    def hello(self, q):
        self.clean()
        os.makedirs(ROOT, 0o700)
        os.chmod(ROOT, 0o700)  # the daemon insists
        ttc("daemon", "start", *shlex.split(os.environ.get("TTC_CONF", "")))
        archive(q["root_x86_64"], q["env"], f"{ROOT}.tar")
        print(ttc("load", "-i", f"{ROOT}.tar"), ttc("daemon", "status"), file=sys.stderr, flush=True)
        os.unlink(f"{ROOT}.tar")
        return {"name": "ttc", "rewinds": ["files", "rows", "processes", "memory"]}

    def create(self, q):
        s = q["session"]
        ttc("run", "-d", "--pull", "never", "--name", s, "bench:latest", "sleep", "1000000")
        self.open(s, f"{s}@main")

    def exec(self, q):
        code, out = self.x[q["session"]].run(q["command"], q.get("timeout_s", 300))
        return {"code": code, "output": out}

    def must(self, s, cmd):
        code, out = self.x[s].run(cmd)
        if code:
            raise RuntimeError(f"{cmd[:80]}: {code}: {out[-300:]}")

    def start(self, q):
        self.must(q["session"], START.format(c=shlex.quote(q["command"]), n=q["name"]))

    def stop(self, q):
        self.must(q["session"], STOP.format(n=q["name"]) + "; true")

    def checkpoint(self, q):
        sel = self.at[q["session"]]
        new = self.fresh()
        ttc("fork", "--paused", sel, new)
        self.saved[q["session"], q["checkpoint"]] = f"{sel.split('@')[0]}@{new}"

    def rewind(self, q):
        s, old, src = q["session"], self.at[q["session"]], self.saved[q["session"], q["checkpoint"]]
        new = self.fresh()
        ttc("fork", src, new)
        x = self.x[s]
        self.open(s, f"{src.split('@')[0]}@{new}")
        ttc("rm", "-f", old)
        x.p.kill()
        ttc("resume", self.at[s], check=False)  # a child of a paused branch may be paused too
        self.must(s, "true")

    def branch(self, q):
        sel = self.at[q["session"]]
        new = [self.fresh() for _ in q["to"]]
        ttc("fork", sel, *new)
        for t, n in zip(q["to"], new):
            self.open(t, f"{sel.split('@')[0]}@{n}")

    def destroy(self, q):
        s = q["session"]
        for k in [k for k in self.saved if k[0] == s]:
            ttc("rm", "-f", self.saved.pop(k))
        # What the daemon itself measured for the fork, without the start of a client; asked for by fork_bench.py only.
        own = times(json.loads(ttc("inspect", self.at[s].split("@")[0])), self.at[s].split("@")[1]) if os.environ.get("TTC_TIMES") else {}
        self.families()
        ttc("rm", "-f", self.at.pop(s))
        self.x.pop(s).p.kill()
        return own

    def stats(self, q):
        """A family's processes are in a control group of their own, named after the container and outside ours."""
        mem = 0
        for i in self.families():
            try:
                s = dict(l.split() for l in open(f"/sys/fs/cgroup/memory/{i}/memory.stat"))
                mem += int(open(f"/sys/fs/cgroup/memory/{i}/memory.usage_in_bytes").read()) - int(s["total_inactive_file"]) - int(s["total_active_file"])
            except FileNotFoundError:
                pass  # just removed
        return {"cpu_s": None, "memory_bytes": None, "written_bytes": 0, "outside": {"cpu_s": sum(self.cpu.values()) / 1e9, "memory_bytes": mem}}

    def families(self):
        """All of them, after noting their CPU time so far: it is gone from the host's files when a container is removed."""
        ids = os.listdir(f"{ROOT}/containers") if os.path.isdir(f"{ROOT}/containers") else []
        for i in ids:
            try:
                self.cpu[i] = max(self.cpu.get(i, 0), int(open(f"/sys/fs/cgroup/cpuacct/{i}/cpuacct.usage").read()))
            except FileNotFoundError:
                pass
        return ids

    def close(self):
        ttc("daemon", "stop", check=False)
        time.sleep(.5)
        self.clean()


def main():
    out, lock = os.fdopen(os.dup(1), "w"), threading.Lock()
    os.dup2(2, 1)
    a = Ttc()

    def answer(q):
        try:
            r = {"id": q["id"], "ok": True, **(getattr(a, q["op"])(q) or {})}
        except Exception as e:
            r = {"id": q["id"], "ok": False, "error": f"{type(e).__name__}: {e}"}
        with lock:
            print(json.dumps(r), file=out, flush=True)
    for line in sys.stdin:
        threading.Thread(target=answer, args=(json.loads(line),)).start()
    a.close()


if __name__ == "__main__":
    main()
