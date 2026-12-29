#!/usr/bin/env python3
"""load.py run BACKEND... [-n 4,8,16] [--seconds 150] [--rounds 3] [--out DIR] | load.py score [DIR]: how many sessions of `real` does this host finish per hour?

N sessions run all the time and never wait for a model. When one ends, the next starts, in an order that is the same for every backend and follows the weights
of `real`. After the time is up nobody starts another call. Most sessions are unfinished then. So the time of an average
session is put together from what each of its calls took under this load, and N divided by it gives the sessions per hour. Slow backends run longer, so that they
get beyond the beginning of the sessions. Every output is checked. Memory is read four times a second; above --max-gb the run
ends and says so, so that the machine survives. --perf records where the whole machine spent its CPU time (stacks.py reads it).

--think: as agents do, every session waits before each call for as long as a model takes (real.pauses). Sessions start spread over the first minute, which is not
counted. `score` then compares the light calls with the same calls of the same backend alone (--alone DIR: runs of real.py).
"""
import argparse, fcntl, glob, json, os, random, signal, statistics as st, subprocess, threading, time
from concurrent.futures import ThreadPoolExecutor

import agentbench
import real as X
import real_sessions as R


class Halt(Exception):
    pass


plain = X.normal
# A web server that is just being stopped may still take a connection and drop it. For the question "is it gone?" that is the same answer.
X.normal = lambda out: plain(out).replace("wget: error getting response: Connection reset by peer", "wget: can't connect to remote host (127.0.0.1): Connection refused")


def reference():
    """By session: every call's share of the time, how many calls are inside branches, native milliseconds and class of every call."""
    outer, inside, cls = {}, {}, {}
    for p in glob.glob(f"{X.HERE}/results/v2-real/r*/full-native.json"):
        for s in json.load(open(p))["sessions"]:
            outer.setdefault(s["session"], []).append([c[2] for c in s["calls"]])
            inside[s["session"]] = len(s.get("inside", []))
            cls[s["session"]] = [c[0] for c in s["calls"]]
    ms = {k: [st.median(x) for x in zip(*v)] for k, v in outer.items()}
    return {k: ([x / sum(v) for x in v], inside[k], v, cls[k]) for k, v in ms.items()}


def machine_s():
    """CPU seconds the whole machine has worked since it started, whoever caused them."""
    v = list(map(int, open("/proc/stat").readline().split()[1:9]))
    return (sum(v) - v[3] - v[4]) / os.sysconf("SC_CLK_TCK")


class Session(X.Session):
    clock, halt, light, wait, begin = None, None, None, None, 0

    def timed(self, cls, what, f, **q):
        if self.wait:
            self.halt.wait(self.wait())
        if self.halt.is_set():
            raise Halt
        t = time.perf_counter()
        r = super().timed(cls, what, f, **q)
        now = time.perf_counter()
        self.rec["spans"].append([t, now])
        self.rec["class"].append(cls)
        if cls in X.LIGHT and t >= self.begin:
            self.light.append((now - t) * 1e3)
        return r

    def branch(self, n, f):
        names = [f"{self.name}-b{i}" for i in range(n)]
        self.timed("branch", f"{n} copies", self.a, op="branch", session=self.name, to=names)
        t, recs = time.perf_counter(), [{"calls": [], "spans": [], "class": [], "wrong": self.rec["wrong"]} for _ in names]
        self.rec["branches"] = [t, None, recs]

        def one(i):
            try:
                f(type(self)(self.a, names[i], f"{self.key} b{i}", self.expect, recs[i]), i)
            except Halt:
                return True
        with ThreadPoolExecutor(n) as p:
            halted = list(p.map(one, range(n)))
        for x in names:
            self.a("destroy", session=x)
        if any(halted):
            raise Halt
        self.rec["branches"] = None
        self.rec["calls"].append(["branches", "", 0])
        self.rec["spans"].append([t, time.perf_counter()])
        self.rec["class"].append("branches")


def queue(seed):
    """Kinds of session by their weights, shuffled in blocks of 20; the first five are all different."""
    r = random.Random(seed)
    first = list(R.WEIGHTS)
    r.shuffle(first)
    yield from first
    while True:
        block = [k for k, w in R.WEIGHTS.items() for _ in range(round(w * 20))]
        r.shuffle(block)
        yield from block


def load(name, n, seconds, seed, max_gb, ref, expect, log, think=False, perf=None):
    warm = 60 if think else 0
    seconds += warm
    agentbench.reset()
    a = X.Adapter(name, log)
    halt, light, recs, q, lock = threading.Event(), [], [], queue(seed), threading.Lock()
    pause, start = X.pauses(seed), time.perf_counter()
    S = type("S", (Session,), {"halt": halt, "light": light, "begin": start + warm, "wait": staticmethod(pause) if think else None})
    s0, t0 = a("stats"), time.perf_counter()
    m0, rec_p = machine_s(), None
    if perf:
        rec_p = subprocess.Popen(["/usr/lib/linux-tools/6.8.0-163-generic/perf", "record", "-q", "-a", "-e", "cpu-clock", "-F", "99", "-g", "-o", perf], stderr=subprocess.DEVNULL)
    peak, why, end, base = [], ["time"], [t0 + seconds, None, None], []

    def watch():
        while not halt.is_set():
            x = a("stats")
            if warm and not base and time.perf_counter() >= t0 + warm:
                base.extend([x["cpu_s"], machine_s()])
            peak.append(x["memory_bytes"])
            if x["memory_bytes"] > max_gb * 2**30:
                why[0], end[0] = "memory", time.perf_counter()
            if time.perf_counter() >= end[0]:
                end[1], end[2] = x, machine_s()
                halt.set()
                if rec_p:
                    rec_p.send_signal(signal.SIGINT)
            time.sleep(.25)

    def slot(j):
        if think:
            halt.wait(warm * j / n)
        while not halt.is_set():
            with lock:
                k, i = next(q), len(recs)
                rec = {"session": k, "calls": [], "spans": [], "class": [], "wrong": [], "from": time.perf_counter()}
                recs.append(rec)
            sid = f"{k}-l{i}"
            try:
                a("create", session=sid)
                R.FULL[k](S(a, sid, k, expect, rec))
            except Halt:
                pass
            except X.Failed as e:
                rec["failed"] = str(e)[-600:]
            rec["to"] = time.perf_counter()
            try:
                a("destroy", session=sid)
            except X.Failed as e:
                rec.setdefault("failed", str(e)[-600:])
    w = threading.Thread(target=watch)
    w.start()
    with ThreadPoolExecutor(n) as p:
        list(p.map(slot, range(n)))
    w.join()
    a.close()
    if rec_p:
        rec_p.wait()
    t1 = end[0]
    if think:
        for r in recs:  # the same light calls, to be compared with themselves alone
            r["seen"] = [[r["session"], i, round((y - x) * 1e3, 2)] for i, (c, (x, y)) in enumerate(zip(r["class"], r["spans"])) if c in X.LIGHT and t0 + warm <= x < t1]
    calls = {k: {} for k in R.WEIGHTS}  # session -> position of the call -> [class, seconds...]; only calls that began before the end
    for r in recs:
        for i, (c, (x, y)) in enumerate(zip(r["class"], r["spans"])):
            if x < t1:
                calls[r["session"]].setdefault(i, [c]).append(round(y - x, 5))
        if r.get("branches"):  # cut off inside the branches: what they did, set against the number of their calls
            done = sum(s[1] <= t1 for b in r["branches"][2] for s in b["spans"]) / ref[r["session"]][1]
            if done > .2:
                calls[r["session"]].setdefault(len(r["spans"]), ["branches"]).append(round((min(r["to"], t1) - r["branches"][0]) / done, 5))
    t0 += warm
    cpu, mach = end[1]["cpu_s"] - (base or [s0["cpu_s"]])[0], end[2] - (base or [0, m0])[1]
    v = sorted(light)
    return {"backend": X.base(name), "n": n, "seconds": t1 - t0, "ended_by": why[0], "calls_s": calls, "cpu_s": cpu, "machine_cpu_s": mach, "seen": [x for r in recs for x in r.get("seen", [])], "memory_start": s0["memory_bytes"],
            "memory_peak": max(peak), "memory_median": st.median(peak), "light_ms": [round(x, 2) for x in v], "started": len(recs),
            "finished": sum("to" in r and len(r["spans"]) == len(ref[r["session"]][0]) for r in recs),
            "calls": sum(len(r["calls"]) for r in recs), "wrong": [w for r in recs for w in r["wrong"]], "failed": [r["failed"] for r in recs if "failed" in r], "host": X.host()}


def rate(runs, ref=None):
    """Sessions per hour with N at once: N / (time in a slot of an average session).

    That time is the sum over all calls of a session of what the call took on average here. A call nobody got to is taken as slow, against native,
    as the calls of its class that were reached; the share of such calls is returned too."""
    ref = ref or reference()
    seen = {}
    for r in runs:
        for k, v in r["calls_s"].items():
            for i, x in v.items():
                seen.setdefault((k, int(i)), []).extend(x[1:])
    slow = {}
    for (k, i), v in seen.items():
        slow.setdefault(ref[k][3][i], []).append((sum(v), len(v) * ref[k][2][i] / 1e3))
    slow = {c: sum(a for a, _ in v) / sum(b for _, b in v) for c, v in slow.items()}
    known = guessed = 0
    for k, w in R.WEIGHTS.items():
        for i, ms in enumerate(ref[k][2]):
            if (k, i) in seen:
                known += w * st.mean(seen[k, i])
            else:
                guessed += w * ms / 1e3 * slow.get(ref[k][3][i], st.mean(slow.values()))
    return runs[0]["n"] / (known + guessed) * 3600, guessed / (known + guessed)


def harmless(w):
    """`sort | head`: whether sort still writes when head has gone is a matter of timing. The answer itself must be right."""
    line = "sort: standard output: Broken pipe"
    return line in w[3] and w[4] and w[2] == w[4][0] and w[4][1].endswith(w[3].replace(line, "").strip()[-400:])


def score(d):
    runs, ref = {}, reference()
    for p in sorted(glob.glob(f"{d}/*.json")):
        r = json.load(open(p))
        runs.setdefault((r["n"], r["backend"]), []).append(r)
    print("| at once | backend | sessions per hour | of it estimated | CPU s per session | busy CPUs | light call p50 / p99, ms | peak memory, GiB | runs | ended early by memory | wrong or failed |\n|" + "---|" * 11)
    for (n, b), v in sorted(runs.items()):
        (h, g0), each, q = rate(v, ref), [rate([r], ref)[0] for r in v], sorted(x for r in v for x in r["light_ms"])
        c, own = [r for r in v if r["cpu_s"] is not None], lambda r: r.get("machine_cpu_s", r["cpu_s"])  # newer runs know what the whole machine worked
        busy = sum(map(own, c)) / sum(r["seconds"] for r in c)
        g = [r["memory_peak"] / 2**30 for r in v]
        print(f"| {n} | {b} | " + f"{h:.0f} ({min(each):.0f} to {max(each):.0f}) | {g0 * 100:.0f}% | {busy * 3600 / h:.0f}" + f" | {busy:.1f} | {X.f(X.q(q, 50))} / {X.f(X.q(q, 99))} | {st.median(g):.1f} (to {max(g):.1f})"
              f" | {len(v)} | {sum(r['ended_by'] == 'memory' for r in v)} | {sum(sum(not harmless(w) for w in r['wrong']) + len(r['failed']) for r in v)} |")


def alone(d):
    """backend -> (session, position) -> median milliseconds with nothing else on the machine."""
    out = {}
    for p in glob.glob(f"{d}/**/full-*.json", recursive=True):
        r = json.load(open(p))
        b = r["host"].get("adapter") or r["backend"]
        for s in r["sessions"]:
            for i, c in enumerate(s["calls"]):
                out.setdefault(b, {}).setdefault((s["session"], i), []).append(c[2])
    return {b: {k: st.median(x) for k, x in v.items()} for b, v in out.items()}


def score_think(d, ref):
    runs = {}
    for p in sorted(glob.glob(f"{d}/*.json")):
        r = json.load(open(p))
        runs.setdefault((r["backend"], r["n"]), []).append(r)
    print("| backend | sessions | light call p50 / p99, ms | the same calls alone | p99 against alone | busy CPUs | memory median / peak, GiB | wrong or failed |\n|" + "---|" * 8)
    for (b, n), v in sorted(runs.items()):
        ref.setdefault(b, ref.get("native-base", {}))  # real.py calls every version of ours that
        x = [(ms, ref[b][k, i]) for r in v for k, i, ms in r["seen"] if (k, i) in ref[b]]
        got, was = sorted(a for a, _ in x), sorted(a for _, a in x)
        print(f"| {b} | {n} | {X.f(X.q(got, 50))} / {X.f(X.q(got, 99))} | {X.f(X.q(was, 50))} / {X.f(X.q(was, 99))} | {X.q(got, 99) / X.q(was, 99):.2f}x | {sum(r['machine_cpu_s'] for r in v) / sum(r['seconds'] for r in v):.1f}"
              f" | {st.median(r['memory_median'] for r in v) / 2**30:.1f} / {max(r['memory_peak'] for r in v) / 2**30:.1f}{' (stopped)' if any(r['ended_by'] == 'memory' for r in v) else ''}"
              f" | {sum(sum(not harmless(w) for w in r['wrong']) + len(r['failed']) for r in v)} |")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("cmd", choices=["run", "score"])
    p.add_argument("backend", nargs="*")
    p.add_argument("-n", default="4,8,16")
    p.add_argument("--seconds", type=float, default=150)
    p.add_argument("--slow", type=float, default=300, help="seconds for the backends that are not native and not ours")
    p.add_argument("--rounds", type=int, default=3)
    p.add_argument("--max-gb", type=float, default=11)
    p.add_argument("--out", default=f"{X.HERE}/results/load")
    p.add_argument("--think", action="store_true")
    p.add_argument("--alone", help="score: directory of real.py runs, for --think")
    p.add_argument("--perf", action="store_true")
    o = p.parse_args()
    if o.cmd == "score" and o.think:
        score_think(o.backend[0], alone(o.alone))
        raise SystemExit
    if o.cmd == "score":
        score(o.backend[0] if o.backend else o.out)
        raise SystemExit
    lock = open("/tmp/agentbench.lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    os.makedirs(o.out, exist_ok=True)
    os.environ["BENCH_NETNS"] = "1"
    ref, expect = reference(), {"answers": json.load(open(X.expect_file()))["full"]}
    for i in range(o.rounds):
        for n in map(int, o.n.split(",")):
            for b in o.backend:
                r = load(b, n, o.seconds if b == "native" or "bk-" in b else o.slow, i, o.max_gb, ref, expect, f"{o.out}/{X.base(b)}.log",
                         o.think, f"{o.out}/r{i + 1}-{n}-{X.base(b)}.data" if o.perf else None)
                json.dump(r, open(f"{o.out}/r{i + 1}-{n}-{r['backend']}.json", "w"), separators=(",", ":"))
                h = rate([r], ref)[0]
                print(f"round {i + 1}, {n} at once, {r['backend']}: {h:.0f} per hour, {r['finished']} of {r['started']} finished, peak {r['memory_peak'] / 2**30:.1f} GiB, "
                      f"ended by {r['ended_by']}, {len(r['wrong'])} wrong, {len(r['failed'])} failed {(r['failed'] or r['wrong'] or [''])[0]}"[:500], flush=True)
