#!/usr/bin/env python3
"""back_bench.py BACKEND... [--rounds 6] [--out DIR]: go back to a checkpoint of a sandbox with live processes; when does it give its first right answer?

The same two cases as fork_bench.py. Between checkpoint and return the memory, the files and the rows change; afterwards all must be as before.
"""
import argparse, fcntl, json, os, statistics as st, time

import agentbench
import real as X
from fork_bench import CASES, run

p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("backend", nargs="+")
p.add_argument("--rounds", type=int, default=6)
p.add_argument("--out", default=f"{X.HERE}/results/back")
o = p.parse_args()
lock = open("/tmp/agentbench.lock", "w")
fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
os.makedirs(o.out, exist_ok=True)
med = lambda v: f"{st.median(v):.1f} ({min(v):.1f} to {max(v):.1f})"
print("| backend | case | checkpoint, ms | going back, ms | until the right answer, ms | a plain question, ms |\n|" + "---|" * 6)
for name in o.backend:
    agentbench.reset()
    a = X.Adapter(name, f"{o.out}/{X.base(name)}.log")
    out = {"backend": X.base(name), "host": X.host(), "rows": []}
    for case, (start, ask, answer, (change, changed), (after, _)) in CASES.items():
        a("create", session="s")
        start(a, "s")
        row = {"case": case, "checkpoint": [], "back": [], "answer": [], "plain": []}
        for i in range(o.rounds):
            time.sleep(.3)
            t = time.perf_counter()
            a("checkpoint", session="s", checkpoint=f"c{i}")
            row["checkpoint"].append((time.perf_counter() - t) * 1e3)
            assert run(a, "s", ask) == answer
            t = time.perf_counter()
            assert run(a, "s", ask) != answer  # it counts
            row["plain"].append((time.perf_counter() - t) * 1e3)
            r = run(a, "s", change + "; echo; echo gone > /tmp/note")
            assert r == changed if case == "app" else r.endswith("True 104857600"), r
            time.sleep(.3)
            t = time.perf_counter()
            a("rewind", session="s", checkpoint=f"c{i}")
            row["back"].append((time.perf_counter() - t) * 1e3)
            r = run(a, "s", ask)
            row["answer"].append((time.perf_counter() - t) * 1e3)
            assert r == answer, r
            r = run(a, "s", after + "; ls /tmp/note 2>/dev/null")
            assert r.endswith("t") if case == "app" else r == "42 True", r
            a("rewind", session="s", checkpoint=f"c{i}")  # as at the start, for the next round
        a("destroy", session="s")
        out["rows"].append(row)
        print(f"| {out['backend']} | {case} | " + " | ".join(med(row[k]) for k in ("checkpoint", "back", "answer", "plain")) + " |", flush=True)
        json.dump(out, open(f"{o.out}/{out['backend']}.json", "w"), separators=(",", ":"))
    a.close()
