#!/usr/bin/env python3
"""Representative agent sessions on Django; see docs/lab/agent-workload.md and PROTOCOL.md.

  real.py expect [--quick]                      record the outputs of the native run
  real.py run BACKEND... [--quick] [-s fix,app] [--rounds N] [--out DIR]    BACKEND: native bwrap gvisor snowglob snowglob-nolog, or ./my_adapter
  real.py fleet BACKEND... [-n 100] [--out DIR] many `fix` sessions with the model's pauses, then all idle
  real.py score DIR                             the score table
"""
import argparse, fcntl, itertools, json, math, os, random, re, subprocess, sys, threading, time
from concurrent.futures import ThreadPoolExecutor

import backends as B
if os.environ.get("BENCH_ROOT") == "tools":  # BENCH_ROOT=tools ./real.py ...: other programs, not part of the score
    import tools_sessions as R
else:
    import real_sessions as R

HERE = os.path.dirname(os.path.abspath(__file__))
OURS = ("native", "bwrap", "gvisor", "snowglob", "snowglob-nolog", "mote-interp")
ENV = {"PATH": "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "HOME": "/root", "LANG": "en_US.utf8", "PYTHONPATH": "/work", "PYTHONHASHSEED": "0",
       "PGDATA": "/var/lib/postgresql/data", "PGUSER": "postgres", "PGDATABASE": "app"}
LIGHT = ("read", "edit", "git", "search", "list")
HEAVY = ("test", "python", "pip")
STATE = ("checkpoint", "rewind", "branch")


class Failed(Exception):
    pass


def join_group():
    """A foreign adapter and all it starts are measured in one cgroup, the same way as ours."""
    for d in (B.CPU, B.MEM):
        with open(f"{d}/adapter/cgroup.procs", "w") as f:
            f.write(str(os.getpid()))


class Adapter:
    def __init__(self, name, log):
        B.group("adapter")
        argv = [sys.executable, f"{HERE}/adapter.py", name] if name in OURS else [os.path.abspath(name)]
        self.p = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(log, "w"), text=True, cwd=HERE,
                                  preexec_fn=None if name in OURS else join_group)
        self.foreign = name not in OURS
        self.lock, self.wait, self.ids = threading.Lock(), {}, itertools.count(1)
        threading.Thread(target=self.reader, daemon=True).start()
        self.hello = self("hello", root_x86_64=f"{HERE}/.cache/{B.ROOTS}-x86_64", root_riscv64=f"{HERE}/.cache/real-riscv64", env=ENV, limit=1800)

    def reader(self):
        for line in self.p.stdout:
            a = json.loads(line)
            w = self.wait.pop(a["id"])
            w[1] = a
            w[0].set()
        for w in list(self.wait.values()):
            w[0].set()

    def __call__(self, op, limit=900, **q):
        i, w = next(self.ids), [threading.Event(), None]
        self.wait[i] = w
        with self.lock:
            self.p.stdin.write(json.dumps({"id": i, "op": op, **q}) + "\n")
            self.p.stdin.flush()
        if not w[0].wait(limit) or w[1] is None:
            raise Failed(f"{op}: no answer" + (f" (adapter ended with {self.p.poll()})" if self.p.poll() is not None else ""))
        if not w[1]["ok"]:
            raise Failed(f"{op}: {w[1].get('error')}")
        if op == "stats" and self.foreign:  # what it does not know itself
            for k, f in (("cpu_s", lambda: B.cpu_ns() / 1e9), ("memory_bytes", B.mem_bytes)):
                w[1][k] = f() + w[1].get("outside", {}).get(k, 0) if w[1].get(k) is None else w[1][k]
        return w[1]

    def close(self):
        self.p.stdin.close()
        self.p.wait(120)


def normal(out):
    """Elapsed times, dates written now, object ids and temporary names differ between correct runs."""
    for a, b in [(r"in \d+\.\d+s", "in _s"), (r"0x[0-9a-f]+", "0x_"), (r"\b[0-9a-f]{7,40}\.\.[0-9a-f]{7,40}\b", "_.._")]:
        out = re.sub(a, b, out)
    return out.strip()


class Session:
    """Runs one script, times every call, and compares every output."""

    def __init__(self, a, name, key, expect, rec, think=None):
        self.a, self.name, self.key, self.expect, self.rec, self.think = a, name, key, expect, rec, think
        self.n = 0

    def timed(self, cls, what, f, **q):
        if self.think:
            time.sleep(self.think())
        t = time.perf_counter()
        r = f(**q)
        self.rec["calls"].append([cls, what[:60], round((time.perf_counter() - t) * 1e3, 3)])
        return r

    def x(self, cls, command, memory=False):
        r = self.timed(cls, command, self.a, op="exec", session=self.name, command=command, timeout_s=850)
        self.n += 1
        k, got = f"{self.key} {self.n}", [r["code"], normal(r["output"])]
        if memory:  # not an error when lost, but reported
            self.rec["memory_back"] = '"hits": 4' in got[1]
        elif isinstance(self.expect, dict) and self.expect.get("record"):
            self.expect["answers"][k] = got
        elif self.expect["answers"].get(k) != got:
            self.rec["wrong"].append([k, command[:200], got[0], got[1][-600:], self.expect["answers"].get(k)])

    def start(self, name, command):
        self.timed("service", "start " + name, self.a, op="start", session=self.name, name=name, command=command)

    def stop(self, name):
        self.timed("service", "stop " + name, self.a, op="stop", session=self.name, name=name)

    def checkpoint(self, name, needs):
        self.timed("checkpoint", name, self.a, op="checkpoint", session=self.name, checkpoint=name, needs=needs)

    def rewind(self, name):
        self.timed("rewind", name, self.a, op="rewind", session=self.name, checkpoint=name)

    def branch(self, n, f):
        """Counted in the session's time from the request until the last branch has finished; the calls inside are marked."""
        names = [f"{self.name}-b{i}" for i in range(n)]
        t = time.perf_counter()
        self.timed("branch", f"{n} copies", self.a, op="branch", session=self.name, to=names)

        def one(i):
            rec = {"calls": [], "wrong": self.rec["wrong"]}
            f(Session(self.a, names[i], f"{self.key} b{i}", self.expect, rec), i)
            return rec["calls"]
        with ThreadPoolExecutor(n) as p:
            inside = list(p.map(one, range(n)))
        self.rec["calls"].append(["branches", f"work in {n} branches", round((time.perf_counter() - t) * 1e3 - self.rec["calls"][-1][2], 3)])
        self.rec["inside"] = [c for l in inside for c in l]
        for x in names:
            self.a("destroy", session=x)


def one(a, name, f, expect, tag, think=None, keep=False):
    rec = {"session": name, "calls": [], "wrong": []}
    sid = f"{name}-{tag}"
    s0 = a("stats")
    t = time.perf_counter()
    try:
        a("create", session=sid)
        rec["create_ms"] = round((time.perf_counter() - t) * 1e3, 3)
        f(Session(a, sid, name, expect, rec, think))
    except Failed as e:
        rec["failed"] = str(e)[-600:]
    rec["tool_ms"] = round(sum(c[2] for c in rec["calls"]), 3)
    s1 = a("stats")
    for k in ("cpu_s", "written_bytes"):
        rec[k] = None if s0[k] is None or s1[k] is None else s1[k] - s0[k]
    rec["memory_bytes"] = s1["memory_bytes"]
    if not keep:
        try:
            a("destroy", session=sid)
        except Failed as e:
            rec.setdefault("failed", str(e))
    return rec


def host():
    r = lambda *c: subprocess.run(c, capture_output=True, text=True).stdout.strip()
    return {"cpu": next(l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "cpus": os.cpu_count(), "load": os.getloadavg(),
            "commit": r("git", "-C", HERE, "rev-parse", "HEAD"), "building": bool(r("pgrep", "-x", "rustc|cc1|cargo")), "at": time.strftime("%FT%TZ", time.gmtime()),
            "snowglob_binary_built": time.strftime("%FT%TZ", time.gmtime(os.path.getmtime(B.SNOWGLOB))) if os.path.exists(B.SNOWGLOB) else None}


def expect_file():
    return f"{HERE}/real_expected.json"


def base(name):
    return os.path.basename(name).rsplit(".", 1)[0]


def run(args):
    todo = R.QUICK if args.quick else R.FULL
    todo = {k: v for k, v in todo.items() if not args.sessions or k in args.sessions.split(",")}
    known = json.load(open(expect_file())) if os.path.exists(expect_file()) else {}
    kind = B.ROOTS if B.ROOTS != "real" else "quick" if args.quick else "full"
    if args.cmd == "expect":
        args.backend, args.rounds = ["native"], 1
    os.makedirs(args.out, exist_ok=True)
    for name in args.backend:
        h = host()
        a = Adapter(name, f"{args.out}/{base(name)}.log")
        out = {"backend": a.hello["name"], "kind": kind, "rewinds": a.hello.get("rewinds"), "tricks": a.hello.get("tricks"), "host": h, "sessions": []}
        exp = {"record": True, "answers": {}} if args.cmd == "expect" else {"answers": known.get(kind, {})}
        for r in range(args.rounds):
            for k, f in todo.items():
                rec = one(a, k, f, exp, f"r{r}")
                rec["round"] = r
                out["sessions"].append(rec)
                print(f"{out['backend']:12} {k:7} tools {rec['tool_ms'] / 1e3:7.1f} s  cpu {rec['cpu_s'] or 0:6.1f} s  create {rec.get('create_ms', 0):6.0f} ms"
                      f"  {'FAILED ' + rec['failed'] if 'failed' in rec else str(len(rec['wrong'])) + ' wrong' if rec['wrong'] else 'all outputs right' if args.cmd == 'run' else ''}", flush=True)
                for w in rec["wrong"][:args.show]:
                    print("    ", json.dumps(w)[:1500], flush=True)
        a.close()
        if args.cmd == "expect":
            known[kind] = {**known.get(kind, {}), **exp["answers"]}
            json.dump(known, open(expect_file(), "w"), indent=0, sort_keys=True)
        json.dump(out, open(f"{args.out}/{kind}-{out['backend']}.json", "w"), separators=(",", ":"))
    if args.cmd == "run":
        score(args)


def pauses(seed):
    """Model time between two calls: log-normal through the measured median 4.9 s and p90 20.2 s."""
    r, sigma = random.Random(seed), math.log(20.2 / 4.9) / 1.2816
    return lambda: min(120, r.lognormvariate(math.log(4.9), sigma))


def fleet(args):
    exp = {"answers": json.load(open(expect_file()))["quick"]}
    os.makedirs(args.out, exist_ok=True)
    for name in args.backend:
        h = host()
        a = Adapter(name, f"{args.out}/fleet-{base(name)}.log")
        m0, t = a("stats"), time.perf_counter()
        with ThreadPoolExecutor(args.n) as p:
            recs = list(p.map(lambda i: one(a, "fix", R.fix, exp, f"f{i}", pauses(i), keep=True), range(args.n)))
        wall, m1 = time.perf_counter() - t, a("stats")
        time.sleep(10)
        m2 = a("stats")
        time.sleep(10)
        m3 = a("stats")
        d = lambda x, y, k: None if x[k] is None or y[k] is None else y[k] - x[k]
        out = {"backend": a.hello["name"], "kind": "fleet", "n": args.n, "host": h, "wall_s": wall, "cpu_s": d(m0, m1, "cpu_s"), "written_bytes": d(m0, m1, "written_bytes"),
               "idle_memory_bytes": d(m0, m2, "memory_bytes"), "idle_cpu_share": (d(m2, m3, "cpu_s") or 0) / 10, "sessions": recs}
        a.close()
        json.dump(out, open(f"{args.out}/fleet-{out['backend']}.json", "w"), separators=(",", ":"))
        bad = sum(bool(r["wrong"] or "failed" in r) for r in recs)
        print(f"{out['backend']}: {args.n} sessions in {wall:.0f} s, {(out['cpu_s'] or 0) / args.n:.1f} CPU s each, {(out['idle_memory_bytes'] or 0) / args.n / 2**20:.1f} MiB each when idle, {bad} bad", flush=True)
    score(args)


def q(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, max(0, math.ceil(len(v) * p / 100) - 1))] if v else None


def f(x, d=None):
    return "–" if x is None else f"{x:.{d}f}" if d is not None else f"{x:.0f}" if abs(x) >= 100 else f"{x:.1f}" if abs(x) >= 10 else f"{x:.2f}"


def score(args):
    """Markdown from the JSON files. A session with a wrong or missing answer has no time and spoils the mean."""
    import glob
    for kind in ("quick", "full", "tools"):
        b = {}
        for p in glob.glob(f"{args.out}/{kind}-*.json"):
            r = json.load(open(p))
            b[r["backend"]] = r
        if "native" not in b:
            continue
        order = ["native", *sorted(k for k in b if k != "native")]
        good = lambda r: not r["wrong"] and "failed" not in r
        names = [k for k in R.WEIGHTS if any(s["session"] == k for s in b["native"]["sessions"])]
        def tool(x, k):
            v = [s["tool_ms"] for s in b[x]["sessions"] if s["session"] == k]
            ok = [good(s) for s in b[x]["sessions"] if s["session"] == k]
            return q(v, 50) if v and all(ok) else None
        rows = []
        for x in order:
            ratio = {k: tool(x, k) / tool("native", k) if tool(x, k) and tool("native", k) else None for k in names}
            have = [k for k in names if ratio[k]]
            w = sum(R.WEIGHTS[k] for k in have)
            mean = math.exp(sum(R.WEIGHTS[k] * math.log(ratio[k]) for k in have) / w) if have else None
            worst = max(have, key=lambda k: ratio[k]) if have else None
            ss = [s for s in b[x]["sessions"]]
            c = lambda cls: [c[2] for s in ss if good(s) for c in s["calls"] if c[0] in cls]
            n = lambda cls: sum(c(cls)) / max(1, b[x]["sessions"][-1]["round"] + 1) / 1e3
            cpu = [s["cpu_s"] for s in ss if s["cpu_s"] is not None]
            wr = [s["written_bytes"] for s in ss if s["written_bytes"] is not None]
            mem = [s.get("memory_back") for s in ss if "memory_back" in s]
            rows.append([x, f(mean) + "x" + ("" if len(have) == len(names) else f" ({len(have)} of {len(names)})"), f"{f(ratio[worst])}x {worst}" if worst else "–", *[f"{f(ratio[k])}x" if ratio[k] else "wrong or failed" if any(s["session"] == k for s in ss) else "–" for k in names],
                         f"{f(q(c(LIGHT), 50))} / {f(q(c(LIGHT), 99))}", f(n(HEAVY)), *[f(q(c([k]), 50)) for k in STATE], "yes" if mem and all(mem) else "no" if mem else "–",
                         f(sum(cpu) / (ss[-1]["round"] + 1)) if cpu else "–", f(sum(wr) / (ss[-1]["round"] + 1) / 2**20, 0) if wr else "–"])
        print(f"\n### `{dict(quick='real --quick', full='real').get(kind, kind)}`: time in tools against native\n")
        head = ["backend", "**weighted mean**", "**worst session**", *names, "light calls p50 / p99 ms", "tests and Python, s", "checkpoint p50 ms", "rewind p50 ms", "branch ms", "process memory back", "CPU s", "MiB written"]
        print("| " + " | ".join(head) + " |\n|" + "---|" * len(head))
        for r in [r for r in rows if not b[r[0]].get("tricks")]:
            print("| " + " | ".join(r) + " |")
        if any(b[x].get("tricks") for x in order):
            print("\n**Not running the commands as given** (own table, not comparable line by line):\n\n| " + " | ".join(["trick", *head]) + " |\n|" + "---|" * (len(head) + 1))
            for r in [r for r in rows if b[r[0]].get("tricks")]:
                print("| " + " | ".join([", ".join(b[r[0]]["tricks"]), *r]) + " |")
        h = b["native"]["host"]
        print(f"\n{h['cpu']}, {h['cpus']} CPUs; load at each start {', '.join(f'{x} {b[x]['host']['load'][0]:.1f}' for x in order)}; commit {h['commit'][:12]}, rounds {b['native']['sessions'][-1]['round'] + 1}.")
    rows = []
    for p in sorted(glob.glob(f"{args.out}/fleet-*.json")):
        r = json.load(open(p))
        rows.append([r["backend"], str(r["n"]), f(r["wall_s"]), f((r["cpu_s"] or 0) / r["n"]), f((r["idle_memory_bytes"] or 0) / r["n"] / 2**20), f(r["idle_cpu_share"] * 100), str(sum(bool(s["wrong"] or "failed" in s) for s in r["sessions"])),
                     f(q([c[2] for s in r["sessions"] for c in s["calls"] if c[0] in LIGHT], 99))])
    if rows:
        head = ["backend", "sessions", "wall s", "CPU s per session", "MiB per idle session", "CPU % of all when idle", "wrong or failed", "light calls p99 ms"]
        print("\n### `fleet`\n\n| " + " | ".join(head) + " |\n|" + "---|" * len(head))
        for r in rows:
            print("| " + " | ".join(r) + " |")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("cmd", choices=["expect", "run", "fleet", "score"])
    p.add_argument("backend", nargs="*")
    p.add_argument("--quick", action="store_true")
    p.add_argument("-s", "--sessions")
    p.add_argument("-n", type=int, default=100)
    p.add_argument("--rounds", type=int, default=1)
    p.add_argument("--show", type=int, default=3, help="wrong answers to print per session")
    p.add_argument("--out", default=f"{HERE}/results/{B.ROOTS}")
    args = p.parse_args()
    if args.cmd == "score":
        args.out = args.backend[0] if args.backend else args.out
        score(args)
    else:
        lock = open("/tmp/agentbench.lock", "w")
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)  # two runs at once would measure, and kill, each other
        import agentbench
        agentbench.reset()
        fleet(args) if args.cmd == "fleet" else run(args)
