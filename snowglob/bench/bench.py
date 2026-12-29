#!/usr/bin/env python3
"""snowglob comparison benchmarks: run a competitor x workload matrix, write JSON, render Markdown.

  ./bench.py list                         competitors (and why one is unavailable) and workloads
  ./bench.py run                          the full matrix -> results/<name>.json, results/<name>.md
  ./bench.py run --quick                  a few minutes, few samples: a smoke test, not for publication
  ./bench.py run -c native,snowglob -w cold   a subset; -w takes workload or group names
  ./bench.py report results/<name>.json   render the tables again; --into RESULTS.md also refreshes the generated blocks there

Groups: cold teardown cpu real sweep | branch density load energy
"""
import argparse, json, os, platform, random, shutil, signal, subprocess, sys, time
import adapters as A, report, workloads as W
from adapters import Guest

GROUPS = ["cold", "teardown", "cpu", "real", "sweep", "branch", "density", "load", "energy"]
FIELDS = ("first", "mark", "last", "exit", "gone", "cpu")


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, file=sys.stderr, flush=True)


def read(path):
    try:
        return open(path).read().strip()
    except OSError:
        return None


def mem_floor():
    """MemAvailable (KiB) at which to stop adding instances: 1.5 GB before the machine or our memory cgroup is full. Getting closer
    does not fail cleanly, it thrashes for an hour."""
    limit = 1 << 62
    for line in (read("/proc/self/cgroup") or "").splitlines():
        _, ctl, path = line.split(":", 2)
        for f in ([f"/sys/fs/cgroup/memory{path}/memory.limit_in_bytes"] if ctl == "memory" else [f"/sys/fs/cgroup{path}/memory.max"] if not ctl else []):
            v = (read(f) or "max").strip()
            limit = min(limit, int(v) if v.isdigit() else limit)
    return 1_500_000 + max(0, mem("MemTotal") - limit // 1024)


def ticks():
    """(busy, steal) seconds of all CPUs since boot, from /proc/stat."""
    v = list(map(int, open("/proc/stat").readline().split()[1:]))
    hz = os.sysconf("SC_CLK_TCK")
    return (v[0] + v[1] + v[2] + v[5] + v[6]) / hz, v[7] / hz


def mem(key="MemAvailable"):
    return next(int(l.split()[1]) for l in open("/proc/meminfo") if l.startswith(key))


def host_info():
    cpu = dict(l.split(":", 1) for l in read("/proc/cpuinfo").split("\n\n")[0].splitlines() if ":" in l)
    cpu = {k.strip(): v.strip() for k, v in cpu.items()}
    b0, s0 = ticks()
    time.sleep(2)
    b1, s1 = ticks()
    git = lambda *a: A.sh("git", "-C", A.HERE, *a)
    return {
        "date": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "kernel": platform.release(), "cpu": cpu.get("model name"), "cpus": os.cpu_count(),
        "mhz": cpu.get("cpu MHz"), "mem_kib": mem("MemTotal"), "hypervisor": "hypervisor" in cpu.get("flags", ""), "kvm": os.path.exists("/dev/kvm"),
        "thp": read("/sys/kernel/mm/transparent_hugepage/enabled"), "clocksource": read("/sys/devices/system/clocksource/clocksource0/current_clocksource"),
        "mitigations": {f: read("/sys/devices/system/cpu/vulnerabilities/" + f) for f in ("spectre_v2", "meltdown", "mds")},
        "os": next((l.split("=")[1].strip('"') for l in read("/etc/os-release").splitlines() if l.startswith("PRETTY")), ""),
        "idle_busy_cpus": round((b1 - b0) / 2, 3), "idle_steal_cpus": round((s1 - s0) / 2, 3), "loadavg": read("/proc/loadavg"),
        "commit": git("rev-parse", "HEAD"), "dirty": bool(git("status", "--porcelain", ".")),
        "images": {d: json.load(open(f"{A.C}/{d}.image.json")) for d in ("rootfs/x86_64", "rootfs/riscv64", "pg/x86_64", "pg/riscv64") if os.path.exists(f"{A.C}/{d}.image.json")},
    }


class Run:
    def __init__(self, args):
        self.args, self.rng = args, random.Random(args.seed)
        os.makedirs(A.RUN, exist_ok=True)
        os.makedirs(A.HERE + "/results", exist_ok=True)
        self.path = f"{A.HERE}/results/{args.name}.json"
        self.doc = {"schema": 1, "args": vars(args), "host": host_info(), "competitors": {}, "workloads": {}, "cells": {}, "branch": {}, "density": {}, "load": {}, "energy": {}}
        if self.doc["host"]["idle_busy_cpus"] > 0.2:
            log("WARNING: the machine is not idle:", self.doc["host"]["idle_busy_cpus"], "CPUs busy")

    def save(self):
        self.doc["finished"] = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
        with open(self.path + ".tmp", "w") as f:
            json.dump(self.doc, f, separators=(",", ":"))
        os.rename(self.path + ".tmp", self.path)

    def setup(self):
        want = self.args.competitors.split(",") if self.args.competitors else None
        self.ads = []
        for a in A.ALL:
            if want and a.name not in want:
                continue
            c = self.doc["competitors"][a.name] = {"isa": a.isa, "kind": a.kind, "start": a.start}
            try:
                c["unavailable"] = a.check()
                if c["unavailable"]:
                    continue
                c["version"], t = a.version(), time.time()
                a.prepare()
                c["prepare_s"] = round(time.time() - t, 3)
                self.ads.append(a)
            except Exception as e:
                c["unavailable"] = f"prepare failed: {type(e).__name__}: {e}"[:400]
            log(a.name, c.get("unavailable") or f"ready ({c['prepare_s']} s)")
        rate = W.calibrate()
        self.doc["mix_iterations_per_us"] = rate
        self.ws = W.build(rate, self.args.quick)
        sel = self.args.workloads.split(",") if self.args.workloads else GROUPS
        self.groups = [g for g in GROUPS if g in sel]
        self.ws = {k: w for k, w in self.ws.items() if k in sel or w.group in sel}
        W.finish(self.ws)
        self.doc["workloads"] = {k: {"group": w.group, "metric": w.metric, "about": w.about, "argv": w.guest.argv} for k, w in self.ws.items()}

    # ---- the closed-loop matrix
    def matrix(self):
        cells = []
        for a in self.ads:
            for w in self.ws.values():
                cell = self.doc["cells"].setdefault(w.name, {})[a.name] = {"n": 0, "failed": 0, **{f: [] for f in FIELDS}}
                try:
                    cells.append([a, w, cell, a.launch(w.guest), 0.0])
                except A.Unsupported as e:
                    cell["unsupported"] = str(e)
        rounds = 2 if self.args.quick else self.args.rounds
        # touch everything once so that no competitor pays for a cold page cache; these runs are discarded
        for a, w, cell, l, _ in cells:
            if w.group in ("cold", "teardown") or w.name in ("work-10us", "real-python"):
                try:
                    A.runner(l, timeout=60)
                except Exception:
                    pass
        for r in range(rounds):
            self.rng.shuffle(cells)
            log(f"round {r + 1}/{rounds}: {len(cells)} cells")
            for c in cells:
                a, w, cell, launch, spent = c
                budget = w.budget * (a.patience if w.group == "cold" else 1)
                want = -(-w.n * (r + 1) // rounds) - cell["n"]
                if want <= 0 or cell.get("stopped") or (spent >= budget and cell["n"]):
                    continue
                if w.name == "work-10s":  # do not spend 150 s to learn that it takes longer than that
                    one = self.doc["cells"].get("work-1s", {}).get(a.name, {}).get("exit")
                    if one and min(one) * 9 > w.timeout * 1e6:
                        cell["stopped"] = f"not run: 1 s of work took {min(one) / 1e6:.1f} s, so this would exceed the {w.timeout:.0f} s limit"
                        continue
                    if not one and r < rounds - 1:
                        continue  # wait until the 1 s step has run
                t = time.time()
                try:
                    extra = ["--mark", w.mark] if w.mark else []
                    recs, err = A.runner(launch, "--n", want, "--seconds", max(0.05, budget / rounds), *extra, timeout=w.timeout)
                except Exception as e:
                    recs, err = [], ""
                    cell["failed"] += 1
                    cell["reason"] = f"{type(e).__name__}: {e}"[:300]
                    cell["stopped"] = cell["reason"]
                c[4] += time.time() - t
                if time.time() - t > 20:
                    log(f"  {w.name} on {a.name}: {time.time() - t:.0f} s for {len(recs)} samples")
                self.record(a, w, cell, recs, err)
            self.save()

    @staticmethod
    def record(a, w, cell, recs, err):
        for rec in recs:
            try:
                out = a.output(rec)
            except Exception as e:
                out = f"unreadable reply: {e}"
            if rec["timeout"] or rec["status"] or not W.correct(w, rec, out) or W.value(rec, w.metric) is None:
                cell["failed"] += 1
                why = f"timeout after {w.timeout:.0f} s" if rec["timeout"] else f"exit status {rec['status']}" if rec["status"] else "wrong output"
                cell["reason"] = f"{why}; stdout {out[-160:]!r}; stderr {err.strip()[-200:]!r}"
                if cell["failed"] >= 3 and cell["failed"] > cell["n"] or rec["timeout"]:
                    cell["stopped"] = cell["reason"]
                continue
            cell["n"] += 1
            for f in FIELDS:
                if rec.get(f, -1) >= 0:
                    cell[f].append(round(rec[f] / 1000, 1))  # microseconds

    # ---- branch and explore
    def branch(self):
        mib, touch = 64, 16
        n = 4 if self.args.quick else 20
        self.doc["branch"] = {"mib": mib, "touch": touch, "n": n, "competitors": {}}
        want = [W.reference("variant", mib, v, touch) for v in range(n)]
        order = list(self.ads)
        self.rng.shuffle(order)
        for a in order:
            if not a.branches:
                continue
            log("branch", a.name)
            try:
                rows = []
                for _ in range(1 if self.args.quick else 3):
                    got = a.branch(mib, touch, n)
                    bad = [r["v"] for r in got if r["out"] != want[r["v"]]]
                    if bad:
                        raise RuntimeError(f"wrong output for variants {bad[:5]}: {got[bad[0]]['out'][:100]!r}")
                    rows += got
                self.doc["branch"]["competitors"][a.name] = {k: [round(r[k] / 1000, 1) for r in rows] for k in ("clone", "first", "full") if k in rows[0]} | {"extra": getattr(a, "extra", None)}
            except A.Unsupported as e:
                self.doc["branch"]["competitors"][a.name] = {"unsupported": str(e)}
            except Exception as e:
                self.doc["branch"]["competitors"][a.name] = {"reason": f"{type(e).__name__}: {e}"[:300]}
        self.save()

    # ---- density
    def pss(self, root):
        """Sum of PSS (KiB) over the process tree below `root`, and the number of processes."""
        kids, total, count = {}, 0, 0
        for p in filter(str.isdigit, os.listdir("/proc")):
            s = read(f"/proc/{p}/stat")
            if s:
                kids.setdefault(int(s.rsplit(")", 1)[1].split()[1]), []).append(int(p))
        todo = list(kids.get(root, []))
        while todo:
            p = todo.pop()
            todo += kids.get(p, [])
            for l in (read(f"/proc/{p}/smaps_rollup") or "").splitlines():
                if l.startswith("Pss:"):
                    total, count = total + int(l.split()[1]), count + 1
        return total, count

    def density(self):
        idle_py = "import json,re,sys,time;sys.stdout.write('ready\\n');sys.stdout.flush();time.sleep(100000)"
        kinds = {"static": Guest([W.K, "idle"]), "python": Guest([W.PY, "-c", idle_py])}
        order = [(k, a) for k in kinds for a in self.ads]
        self.rng.shuffle(order)
        for kind, a in order:
            res = self.doc["density"].setdefault(kind, {}).setdefault(a.name, [])
            for n in (10,) if self.args.quick else (10, 100, 1000):
                try:
                    launch = a.launch(kinds[kind])
                except A.Unsupported as e:
                    res.append({"unsupported": str(e)})
                    break
                log("density", kind, a.name, n)
                subprocess.run(["sync"])
                open("/proc/sys/vm/drop_caches", "w").write("2")  # dentries and inodes only: keeps the page cache warm
                time.sleep(0.5)
                m0, s0 = mem(), mem("Shmem")
                cmd = [A.C + "/bin/runner", "--hold", str(n), "--par", str(A.NCPU), "--timeout", "90", "--mem-floor", str(mem_floor()), *launch.options()]
                p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=launch.env or A.ENV)
                try:
                    up = json.loads(p.stdout.readline())
                    time.sleep(0.5)
                    b0, _ = ticks()
                    m1 = mem()
                    pss, procs = self.pss(p.pid)
                    if isinstance(a, A.ForkWarm):
                        pss, procs = self.pss(os.getpid())
                    t0 = time.time()
                    b0, _ = ticks()
                    time.sleep(1)
                    b1, _ = ticks()
                    idle_cpu = (b1 - b0) / (time.time() - t0)
                    p.stdin.write("\n"), p.stdin.flush()
                    down = json.loads(p.stdout.readline())
                    p.wait(timeout=120)
                    row = {"n": n, "up": up["up"], "why": up["why"], "wall_ms": round(up["wall"] / 1e6, 2), "host_kib": m0 - m1, "pss_kib": pss, "procs": procs,
                           "idle_cpus": round(idle_cpu, 3), "teardown_ms": round(down["teardown"] / 1e6, 2)}
                except Exception as e:
                    row = {"n": n, "up": 0, "why": f"{type(e).__name__}: {e}"[:200]}
                finally:  # closing stdin makes the runner kill its instances; killing the runner first would orphan them
                    p.stdin.close()
                    try:
                        p.wait(120)
                    except subprocess.TimeoutExpired:
                        p.kill(), p.wait()
                res.append(row)
                if row["up"] < n:
                    break
            self.save()

    # ---- open loop and noisy neighbours
    def load(self):
        w = W.Workload("load", "load", Guest([W.K, "echo", "hi"]), "hi\n")
        secs = 2 if self.args.quick else 6
        rates = (20, 100, 400)
        plan = [(a, r, noisy) for a in self.ads for r, noisy in [(x, False) for x in rates] + [(20, True), (100, True)]]
        self.rng.shuffle(plan)
        plan.sort(key=lambda p: p[2])  # all quiet runs first, then start the neighbours once
        noise = []
        root = A.C + "/guest/x86_64/kern"
        try:
            for a, rate, noisy in plan:
                res = self.doc["load"].setdefault(a.name, {})
                key = f"{rate}/s" + (" noisy" if noisy else "")
                try:
                    launch = a.launch(w.guest)
                except A.Unsupported as e:
                    res["unsupported"] = str(e)
                    continue
                if noisy and not noise:
                    log("starting neighbours: 4 CPU hogs, 2 memory streams")
                    noise = [subprocess.Popen([root, k], stdout=subprocess.PIPE) for k in ["hog"] * A.NCPU + ["stream"] * 2]
                    [p.stdout.readline() for p in noise]
                try:
                    if key.split()[0] == "20/s" or "cpu_ms" not in res:
                        solo, _ = A.runner(launch, "--n", 3)
                        res["cpu_ms"] = round(min(max(r["cpu"], r["exit"] * (launch.connect is not None)) for r in solo) / 1e6, 3)
                    cap = A.NCPU * 1000 / max(res["cpu_ms"], 0.01)
                    if rate > cap * 1.2:
                        res[key] = {"reason": f"not run: one start costs {res['cpu_ms']:.0f} ms of CPU, so {A.NCPU} CPUs sustain at most {cap:.0f}/s"}
                        continue
                    log("load", a.name, key)
                    recs, _ = A.runner(launch, "--open", rate, "--n", int(rate * secs), "--seed", self.args.seed, "--max-inflight", 256, timeout=30, wait=300)
                    tail = recs.pop()
                    good = [r for r in recs if not r["timeout"] and r["status"] == 0 and W.correct(w, r, a.output(r))]
                    res[key] = {"n": len(good), "failed": len(recs) - len(good), "shed": tail["shed"], "wall_ms": round(tail["wall"] / 1e6, 1),
                                "latency": [round((r["late"] + r["first"]) / 1000, 1) for r in good]}
                except Exception as e:
                    res[key] = {"reason": f"{type(e).__name__}: {e}"[:300]}
        finally:
            for p in noise:
                p.kill(), p.wait()
        self.save()

    # ---- energy proxy
    def energy(self):
        it = max(1, round(self.doc["mix_iterations_per_us"] * 1e5))
        tasks = {"echo": Guest([W.K, "echo", "hi"]), "python": Guest([W.PY, "-c", "print('hi')"]), "work-100ms": Guest([W.K, "mix", str(it)])}
        want = {"echo": "hi\n", "python": "hi\n", "work-100ms": W.reference("mix", it)}
        b0, _ = ticks()
        time.sleep(3)
        idle = (ticks()[0] - b0) / 3
        self.doc["energy"] = {"idle_busy_cpus": idle, "tasks": {}}
        plan = [(t, a) for t in tasks for a in self.ads]
        self.rng.shuffle(plan)
        for t, a in plan:
            res = self.doc["energy"]["tasks"].setdefault(t, {})
            try:
                launch = a.launch(tasks[t])
                log("energy", t, a.name)
                w = W.Workload(t, "energy", tasks[t], want[t])
                time.sleep(0.2)
                t0, (b0, _) = time.time(), ticks()
                recs, err = A.runner(launch, "--n", 100000, "--seconds", 1 if self.args.quick else 4)
                wall, busy = time.time() - t0, ticks()[0] - b0
                bad = [r for r in recs if r["status"] or r["timeout"] or not W.correct(w, r, a.output(r))]
                if bad:
                    raise RuntimeError(f"{len(bad)} of {len(recs)} runs failed: {a.output(bad[0])[:80]!r} {err[-100:]}")
                res[a.name] = {"n": len(recs), "busy_ms": round((busy - idle * wall) / len(recs) * 1000, 4), "wall_ms": round(wall / len(recs) * 1000, 4),
                               "tree_cpu_ms": round(sum(r["cpu"] for r in recs) / len(recs) / 1e6, 4) if not launch.connect else None}
            except A.Unsupported as e:
                res[a.name] = {"unsupported": str(e)}
            except Exception as e:
                res[a.name] = {"reason": f"{type(e).__name__}: {e}"[:300]}
        self.save()

    def go(self):
        t = time.time()
        try:
            self.setup()
            if self.ws:
                self.matrix()
            for g in ("branch", "density", "load", "energy"):
                if g in self.groups:
                    getattr(self, g)()
        finally:
            for a in A.ALL:
                try:
                    a.close()
                except Exception as e:
                    log("close", a.name, e)
            self.doc["elapsed_s"] = round(time.time() - t)
            self.doc["steal_s"] = ticks()[1]
            self.save()
        md = self.path[:-5] + ".md"
        open(md, "w").write(report.full(self.doc))
        log("wrote", self.path, "and", md, f"after {self.doc['elapsed_s']} s")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("list")
    r = sub.add_parser("run")
    r.add_argument("-c", "--competitors"), r.add_argument("-w", "--workloads")
    r.add_argument("--name", default=time.strftime("%Y%m%d-%H%M", time.gmtime())), r.add_argument("--seed", type=int, default=1)
    r.add_argument("--rounds", type=int, default=5), r.add_argument("--quick", action="store_true")
    q = sub.add_parser("report")
    q.add_argument("json", nargs="+", help="later files replace the branch, density, load and energy groups of the first"), q.add_argument("--into")
    a = p.parse_args()
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    if a.cmd == "list":
        for x in A.ALL:
            print(f"{x.name:22} {x.isa:8} {x.start:5} {x.kind:52} {x.check() or 'ok'}")
        print("\nworkloads:", " ".join(W.build(100)), "\ngroups:", *GROUPS)
    elif a.cmd == "run":
        if os.geteuid():
            sys.exit("run as root (chroot, runc, CRIU)")
        # crun refuses a hybrid cgroup v1/v2 hierarchy. Hide the v2 half from this process tree only; the host keeps its mounts.
        if os.path.exists("/sys/fs/cgroup/unified/cgroup.procs"):
            os.unshare(os.CLONE_NEWNS)
            subprocess.run(["mount", "--make-rprivate", "/"], check=True)
            subprocess.run(["umount", "/sys/fs/cgroup/unified"], check=True)
        Run(a).go()
    else:
        doc = json.load(open(a.json[0]))
        for extra in a.json[1:]:
            e = json.load(open(extra))
            took = [g for g in ("branch", "density", "load", "energy") if e[g]]
            doc.update({g: e[g] for g in took})
            doc.setdefault("merged", []).append(f"{', '.join(took)}: from {os.path.basename(extra)}, {e['host']['date']}, commit {e['host']['commit'][:10]}, CPUs busy before it: {e['host']['idle_busy_cpus']}")
        open(a.json[0][:-5] + ".md", "w").write(report.full(doc))
        if a.into:
            report.refresh(a.into, doc)


if __name__ == "__main__":
    main()
