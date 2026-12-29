#!/usr/bin/env python3
"""tools_score.py [DIR]: medians over the rounds r1, r2, ... of a set run in alternation, against native on all CPUs and on one."""
import glob, json, math, statistics as st, sys

d = sys.argv[1] if len(sys.argv) > 1 else "results/tools"
t, run = {}, {}  # run: without checkpoints, rewinds and branches
for p in glob.glob(f"{d}/r*/*.json"):
    j, one = json.load(open(p)), p.split("/")[-2].endswith("-1cpu")
    for s in j["sessions"]:
        assert not s.get("wrong") and not s.get("error"), (p, s["session"])
        name, state = j["backend"] + (", 1 CPU" if one else ""), sum(c[2] for c in s["calls"] if c[0] in ("checkpoint", "rewind", "branch"))
        t.setdefault(name, {}).setdefault(s["session"], []).append(s["tool_ms"] / 1e3)
        run.setdefault(name, {}).setdefault(s["session"], []).append((s["tool_ms"] - state) / 1e3)
ks = [k for k in ("fix", "long", "data", "app", "search", "grep", "web", "go") if k in t["native"]]
W = {"fix": .4, "long": .2, "data": .15, "app": .15, "search": .1}
mean = lambda r: math.exp(sum(W.get(k, 1 / 3) * math.log(r[k]) for k in ks) / sum(W.get(k, 1 / 3) for k in ks))
print("| backend | mean | worst | " + " | ".join(ks) + " | rounds |\n|" + "---|" * (len(ks) + 4))
for b, v in sorted(t.items(), key=lambda x: x[0] != "native"):
    m = {k: st.median(v[k]) for k in ks}
    r = {k: m[k] / st.median(t["native"][k]) for k in ks}
    print(f"| {b} | {mean(r):.2f}x | {max(r.values()):.2f}x | " + " | ".join(f"{m[k]:.2f} s ({min(v[k]):.2f} to {max(v[k]):.2f}), {r[k]:.2f}x" for k in ks) + f" | {len(v[ks[0]])} |")
    if run[b] != t[b] and b != "native":
        r = {k: st.median(run[b][k]) / st.median(run["native"][k]) for k in ks}
        print(f"| ... without checkpoint, rewind, branch | {mean(r):.2f}x | {max(r.values()):.2f}x | " + " | ".join(f"{r[k]:.2f}x" for k in ks) + " | |")
    if "native, 1 CPU" in t and b not in ("native", "native, 1 CPU"):
        r = {k: m[k] / st.median(t["native, 1 CPU"][k]) for k in ks}
        print(f"| ... against native on 1 CPU | {mean(r):.2f}x | {max(r.values()):.2f}x | " + " | ".join(f"{r[k]:.2f}x" for k in ks) + " | |")
