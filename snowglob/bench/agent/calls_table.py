#!/usr/bin/env python3
"""calls_table.py [DIR]: the files of callcount.py side by side, thousands of calls. Results: ok, or the error; in the prototype also `waits` (had to sleep first)."""
import collections, errno, json, sys

d = sys.argv[1] if len(sys.argv) > 1 else "results/calls"
NAMES = {}
for line in open("/usr/include/x86_64-linux-gnu/asm/unistd_64.h"):
    w = line.split()
    if len(w) == 3 and w[1].startswith("__NR_"):
        NAMES[int(w[2])] = w[1][5:]


def native(row):
    c = collections.Counter()
    for k, r, n in row["calls"]:
        c[k, r] += n
    return c, {}


def ours(row):
    c, ns = collections.Counter(), collections.Counter()
    for nr, resumed, r, n, t in row["calls"]:
        k = NAMES.get(nr, str(nr))
        ns[k] += t
        if not resumed:  # one entry per call: what the first attempt gave
            c[k, "ok" if r in (0, 3) else "waits" if r in (1, 2) else errno.errorcode.get(r - 1000, str(r))] += n
    return c, ns


f = {"native, 4": ("native", "0-3"), "native, 1": ("native", "2"), "base, 4": ("base-4cpu", None), "base, 1": ("base-1cpu", None)}
rows = {n: {(r["step"], r["variant"]): r for r in json.load(open(f"{d}/{p}.json")) if r["cpus"] == c} for n, (p, c) in f.items()}
for step, v in rows["base, 4"] | rows["base, 1"]:
    got = {n: r[step, v] for n, r in rows.items() if (step, v) in r}
    print(f"\n### {step}{'' if v == 'as is' else ', ' + v}\n")
    print("| | " + " | ".join(got) + " |\n|" + "---|" * (len(got) + 1))
    print("| time without counting, s | " + " | ".join(f"{min(r['ms']) / 1e3:.2f}" for r in got.values()) + " |")
    print("| CPU, s | " + " | ".join(f"{min(r['cpu_s']):.1f}" for r in got.values()) + " |")
    c = {n: (ours if n.startswith("base") else native)(r) for n, r in got.items()}
    print("| **calls, thousands** | " + " | ".join(f"**{sum(x[0].values()) / 1e3:.0f}**" for x in c.values()) + " |")
    print("| inside our kernel, s | " + " | ".join(f"{sum(x[1].values()) / 1e9:.1f}" if x[1] else "" for x in c.values()) + " |")
    tot = collections.Counter()
    for x, _ in c.values():
        for (k, _r), n in x.items():
            tot[k] = max(tot[k], n)
    for k, _ in tot.most_common(12):
        cell = []
        for x, ns in c.values():
            v2 = sorted(((r, n) for (kk, r), n in x.items() if kk == k), key=lambda y: -y[1])
            cell.append(f"{sum(n for _, n in v2) / 1e3:.1f}" + "".join(f", {r} {n / 1e3:.1f}" for r, n in v2 if r != "ok" and n > 200) + (f" ({ns[k] / 1e9:.2f} s)" if ns.get(k, 0) > 2e8 else ""))
        print(f"| {k} | " + " | ".join(cell) + " |")
