#!/usr/bin/env python3
"""Scripted agent sessions on snowglob and on what one would use instead. See README.md.

  agentbench.py expect                              record the right answers from the native run
  agentbench.py run BACKEND... [-n 1,10,100] [--think S] [--rounds R] [--out DIR]
  agentbench.py cross BACKEND... [--reps R] [--out DIR]   how long steps take as they grow, for the break-even points
"""
import argparse, fcntl, json, os, platform, random, shutil, subprocess, sys, threading, time, traceback
from concurrent.futures import ThreadPoolExecutor

import backends as B
import scenario as S

ms = lambda t: (time.perf_counter() - t) * 1e3
EXPECT = f"{B.HERE}/expected.json"


def reset():
    """Remove what an interrupted run left: only processes in our cgroups, only mounts and files under our directory."""
    for d in (os.listdir(B.CPU) if os.path.exists(B.CPU) else []):
        if os.path.isdir(f"{B.CPU}/{d}"):
            B.kill_group(d)
    box = f"{B.TMP}/box"
    for d in (os.listdir(box) if os.path.exists(box) else []):
        B.libc.umount2(f"{box}/{d}/root".encode(), 2)
        shutil.rmtree(f"{box}/{d}", ignore_errors=True)
    shutil.rmtree(f"{B.TMP}/runsc", ignore_errors=True)
    shutil.rmtree(f"{B.TMP}/runc", ignore_errors=True)


def host():
    git = lambda *a: B.sh("git", "-C", B.HERE, *a).strip()
    cpu = next(l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name"))
    first = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout.splitlines()[0]
    return {"cpu": cpu, "cpus": os.cpu_count(), "kernel": platform.release(), "mem_limit_mib": int(open(f"{B.MEM}/../memory.limit_in_bytes").read()) >> 20,
            "commit": git("rev-parse", "HEAD"), "crates_changed": git("status", "--porcelain", "--", "../../crates") != "",
            "snowglob_binary_built": time.strftime("%FT%TZ", time.gmtime(os.path.getmtime(B.SNOWGLOB))),
            "load_before": os.getloadavg(), "at": time.strftime("%FT%TZ", time.gmtime()), "building": bool(subprocess.run(["pgrep", "-x", "rustc|cc1|cargo"], capture_output=True).stdout),
            "runsc": first(B.RUNSC[0], "--version"), "runc": first("runc", "--version"), "bwrap": first("bwrap", "--version"),
            "image": B.IMAGE, "apk": [l.split("Installing ")[1] for l in open(f"{B.CACHE}/apk-x86_64.log") if "Installing" in l]}


class Session:
    def __init__(self, box, seed, think, expect):
        self.box, self.rng, self.think, self.expect, self.rec, self.bad = box, random.Random(seed), think, expect, [], []

    def pause(self):
        time.sleep(self.think * self.rng.uniform(.5, 1.5))

    def timed(self, name, cls, f, *a):
        t = time.perf_counter()
        r = f(*a)
        self.rec.append([name, cls, round(ms(t), 3)])
        return r

    def step(self, box, s, key=None):
        self.pause()
        name, cls, cmd = s
        code, out = self.timed(name, cls, box.run, cmd)
        got = [code, S.normal(out)]
        key = key or name
        if self.expect is None:
            self.box_answers[key] = got
        elif self.expect[key] != got:
            self.bad.append([key, got[0], got[1][-300:]])

    def go(self):
        t = time.perf_counter()
        for i, s in enumerate(S.BEFORE):
            self.step(self.box, s, f"before {i}")
        # The alternatives have to know in advance that a step is risky. snowglob can undo any step.
        self.timed("checkpoint", "op", self.box.checkpoint)
        for i, s in enumerate(S.MISTAKE):
            self.step(self.box, s, f"mistake {i}")
        self.timed("rewind", "op", self.box.rewind, len(S.MISTAKE))
        self.step(self.box, S.VERIFY, "verify")
        parts = self.timed("branch x3", "op", self.box.branch, len(S.BRANCHES))
        def explore():
            with ThreadPoolExecutor(len(parts)) as p:
                list(p.map(lambda i: [self.step(parts[i], s, f"branch {i} {j}") for j, s in enumerate(S.BRANCHES[i])], range(len(parts))))
        self.timed("explore 3 branches", "phase", explore)
        self.box = self.timed("keep one", "op", self.box.keep, parts, len(S.BRANCHES) - 1)
        for i, s in enumerate(S.AFTER):
            self.step(self.box, s, f"after {i}")
        self.wall = ms(t)


def batch(kind, n, think, expect, seed, only=False):
    out = {"n": n, "failed": [], "samples": [], "wall_ms": []}
    idle0, mem0, w0 = B.cpu_ns(), B.mem_bytes(), kind.written()
    creates, firsts, boxes = [None] * n, [None] * n, [None] * n
    gate = threading.Barrier(n)

    def make(i):
        gate.wait()
        t = time.perf_counter()
        boxes[i] = kind.create(f"s{seed}-{i}")
        creates[i] = round(ms(t), 3)
        assert boxes[i].run("echo ok") == (0, "ok\n")
        firsts[i] = round(ms(t), 3)

    t = time.perf_counter()
    with ThreadPoolExecutor(n) as p:
        list(p.map(make, range(n)))
    out["create_written_mib"] = (kind.written() - w0) / n / 2**20
    out.update(create_ms=creates, first_ms=firsts, create_wall_ms=ms(t), create_cpu_ms=(B.cpu_ns() - idle0) / 1e6 / n)
    time.sleep(3)
    out["mem_idle_mib"] = (B.mem_bytes() - mem0) / n / 2**20
    c, t = B.cpu_ns(), time.perf_counter()
    time.sleep(3)
    out["idle_cpu_percent"] = (B.cpu_ns() - c) / 1e4 / ms(t) / n
    if only:
        list(map(lambda b: b.destroy(), boxes))
        return out
    w0 = kind.written()
    ses = [Session(b, seed * 1000 + i, think, expect) for i, b in enumerate(boxes)]

    def go(s):
        try:
            s.pause()
            s.go()
        except Exception as e:
            s.bad.append(["exception", 0, "".join(traceback.format_exception(e))[-800:]])

    c, t, h = B.cpu_ns(), time.perf_counter(), time.process_time()
    with ThreadPoolExecutor(n) as p:
        list(p.map(go, ses))
    out["written_mib"] = (kind.written() - w0) / n / 2**20
    out.update(sessions_wall_ms=ms(t), cpu_ms=(B.cpu_ns() - c) / 1e6 / n, harness_cpu_ms=(time.process_time() - h) * 1e3 / n)
    time.sleep(1)
    out["mem_after_mib"] = (B.mem_bytes() - mem0) / n / 2**20
    for s in ses:
        out["samples"] += s.rec
        out["failed"] += s.bad
        if hasattr(s, "wall"):
            out["wall_ms"].append(round(s.wall, 1))
    d = []
    for s in ses:
        t = time.perf_counter()
        s.box.destroy()
        d.append(round(ms(t), 3))
    out["destroy_ms"] = d
    return out


def expect():
    k = B.Native()
    k.prepare()
    b = k.create("expect")
    s = Session(b, 0, 0, None)
    s.box_answers = {}
    s.go()
    s.box.destroy()
    json.dump(s.box_answers, open(EXPECT, "w"), indent=1, sort_keys=True)
    for k, v in sorted(s.box_answers.items()):
        print(f"{k:12} {v[0]} {v[1][-150:]!r}")


def save(out, name, d):
    os.makedirs(out, exist_ok=True)
    json.dump(d, open(f"{out}/{name}.json", "w"), indent=None, separators=(",", ":"))


def run(a):
    exp = json.load(open(EXPECT))
    for name in a.backend:
        for n in [int(x) for x in a.n.split(",")]:
            reset()
            k = B.ALL[name]()
            h = host()
            k.prepare()
            res = {"kind": "run", "backend": name, "n": n, "think_s": a.think, "host": h, "batches": []}
            try:
                if a.warm:
                    res["first"] = batch(k, 1, .02, exp, 9000)
                rounds = a.rounds or (10 if n == 1 else 3 if n <= 10 else 1)
                for r in range(rounds):
                    res["batches"].append(batch(k, n, a.think, exp, r + 1, a.create_only))
            except Exception as e:
                res["error"] = "".join(traceback.format_exception(e))[-1500:]
            res["load_after"] = os.getloadavg()
            k.close()
            save(a.out, f"{'create' if a.create_only else 'run'}-{name}-{n}", res)
            v = sorted(x[2] for b in res["batches"] for x in b["samples"] if x[1] not in ("op", "phase"))
            bad = [f for b in res["batches"] for f in b["failed"]]
            q = lambda p: v[min(len(v) - 1, int(len(v) * p))] if v else 0
            print(f"{name:12} n={n:<4} steps {len(v)} p50 {q(.5):.1f} p95 {q(.95):.1f} p99 {q(.99):.1f} ms  failed {len(bad)}  {res.get('error', '')[-300:]}", flush=True)
            for f in bad[:3]:
                print("   ", f, flush=True)


# (kind, how to run it, sizes)
GROW = [
    ("python loop", "python3 tools/cpu.py {n}", [0, 1000, 3000, 10_000, 30_000, 100_000, 300_000, 1_000_000]),
    ("sort + gzip", "head -n {n} data/access.log | sort -k3 | gzip -6 | wc -c", [1, 600, 2000, 6000, 20_000, 60_000]),
    ("sql aggregate", "psql -XAtc 'select sum(sqrt(i)::numeric(20,6)) from generate_series(1, {n}) i'", [1, 1000, 10_000, 100_000, 300_000]),
    ("start processes", "i=0; while [ $i -lt {n} ]; do /bin/busybox true; i=$((i+1)); done", [1, 10, 100, 1000]),
    ("small files", "mkdir -p /tmp/f && cd /tmp/f && i=0; while [ $i -lt {n} ]; do echo $i > f$i; i=$((i+1)); done; cat f* | md5sum; rm -r /tmp/f", [1, 10, 100, 1000]),
]
FIXED = [("look around", S.BEFORE[0][2]), ("read files", S.BEFORE[2][2]), ("python -c", S.BEFORE[6][2]), ("python report", S.BEFORE[7][2]),
         ("sql query", S.BEFORE[4][2]), ("pytest", S.PYTEST), ("git status + diff", "echo >> shop/orders.py; git status --short; git diff --stat"),
         ("nothing", ":")]


def cross(a):
    for name in a.backend:
        reset()
        k = B.ALL[name]()
        h = host()
        k.prepare()
        res = {"kind": "cross", "backend": name, "host": h, "grow": {}, "fixed": {}, "answers": {}}
        first = []
        for i in range(12):  # create to first result, one at a time
            t = time.perf_counter()
            b = k.create(f"c{i}")
            c = ms(t)
            b.run("echo ok")
            first.append([round(c, 3), round(ms(t), 3)])
            b.destroy()
        res["create"] = first
        b = k.create("cross")
        b.run("rm -f shop/extra.py")

        def rep(cmd, key):
            v = []
            for i in range(a.reps + 1):
                t = time.perf_counter()
                code, out = b.run(cmd)
                v.append(round(ms(t), 3))
                res["answers"][key] = [code, S.normal(out)[-200:]]
            return v  # the first one is the first run ever of that size

        for g, cmd, sizes in GROW:
            res["grow"][g] = [[n, rep(cmd.format(n=n), f"{g} {n}")] for n in sizes]
        for f, cmd in FIXED:
            res["fixed"][f] = rep(cmd, f)
        b.destroy()
        res["load_after"] = os.getloadavg()
        k.close()
        save(a.out, f"cross-{name}", res)
        med = lambda v: sorted(v[1:])[len(v[1:]) // 2]
        print(name, "create", sorted(first)[6], {g: [round(med(v), 1) for _, v in l] for g, l in res["grow"].items()}, {f: round(med(v), 1) for f, v in res["fixed"].items()}, flush=True)


p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("cmd", choices=["expect", "run", "cross"])
p.add_argument("backend", nargs="*", choices=[*B.ALL, []])
p.add_argument("-n", default="1,10,100")
p.add_argument("--think", type=float, default=1.0)
p.add_argument("--rounds", type=int)
p.add_argument("--reps", type=int, default=5)
p.add_argument("--create-only", action="store_true", help="make the sandboxes, measure them, delete them")
p.add_argument("--no-warm", dest="warm", action="store_false")
p.add_argument("--out", default=f"{B.HERE}/results")
if __name__ == "__main__":
    a = p.parse_args()
    lock = open("/tmp/agentbench.lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)  # two runs at once would measure, and kill, each other
    {"expect": lambda: (reset(), expect()), "run": lambda: run(a), "cross": lambda: cross(a)}[a.cmd]()
