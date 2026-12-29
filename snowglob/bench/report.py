"""Markdown from a result file. Every number in the tables comes from the JSON; nothing is typed in by hand."""
import re

GROUP_TITLES = [("cold", "Start to first useful output"), ("teardown", "Teardown after writing 256 MiB"), ("cpu", "CPU kernels, start-up excluded"),
                ("real", "Real programs, start to last output"), ("sweep", "Total time for D of native-equivalent work")]


def pct(v, p):
    """Nearest-rank percentile."""
    v = sorted(v)
    return v[min(len(v) - 1, max(0, -(-len(v) * p // 100) - 1))]


def us(x):
    if x is None:
        return "–"
    for unit, div in (("s", 1e6), ("ms", 1e3)):
        if x >= div:
            v = x / div
            return f"{v:.0f} {unit}" if v >= 100 else f"{v:.1f} {unit}" if v >= 10 else f"{v:.2f} {unit}"
    return f"{x:.0f} µs" if x >= 10 else f"{x:.1f} µs"


def kib(x):
    return f"{x / 1048576:.2f} GiB" if x >= 1048576 else f"{x / 1024:.1f} MiB" if x >= 1024 else f"{x:.0f} KiB"


def table(head, rows, left=1):
    out = ["| " + " | ".join(head) + " |", "|" + "|".join(["---"] * left + ["---:"] * (len(head) - left)) + "|"]
    return "\n".join(out + ["| " + " | ".join(map(str, r)) + " |" for r in rows])


def samples(cell, metric):
    if metric == "work":
        return [l - f for l, f in zip(cell["last"], cell["first"])]
    if metric == "teardown":
        return [(g if cell["gone"] else e) - l for g, e, l in zip(cell["gone"] or cell["exit"], cell["exit"], cell["last"])]
    return cell[metric]


def clean(s, n=150):
    s = re.sub(r"\s+", " ", re.sub(r"/[^ '\"]*/\.cache/", "", s or "")).replace("|", "\\|")
    return s if len(s) <= n else s[:n] + "…"


def dist(doc, name):
    """Full distribution table of one workload, fastest median first, with failures and the unsupported listed."""
    metric, rows, bad = doc["workloads"][name]["metric"], [], []
    na = [a for a, c in doc["cells"][name].items() if "unsupported" in c]
    for a, c in doc["cells"][name].items():
        if a in na:
            continue
        v = samples(c, metric)
        if v:
            tail = "" if len(v) >= 100 else "*"
            info = doc["competitors"][a]
            rows.append((pct(v, 50), [a + (" (warm)" if info["start"] == "warm" else ""), us(min(v)), us(pct(v, 50)), us(pct(v, 95)), us(pct(v, 99)) + tail, len(v),
                                      us(pct(c["exit"], 50)), us(pct(c["cpu"], 50)) if c["cpu"] and info["start"] == "cold" or "restore" in a and c["cpu"] else "–", c["failed"] or ""]))
        if c.get("stopped") or not v:
            bad.append((a, c.get("stopped") or c.get("reason") or "no samples"))
    t = table(["competitor", "min", "p50", "p95", "p99", "n", "exit p50", "CPU p50", "failed"], [r for _, r in sorted(rows, key=lambda r: r[0])])
    t += "\n\nFailed or not run: " + "; ".join(f"**{a}** ({clean(why)})" for a, why in bad) + "." if bad else ""
    return t + ("\n\nNot applicable: " + ", ".join(na) + "." if na else "")


def support(doc):
    """What each competitor cannot run, and why."""
    rows = []
    for a in doc["competitors"]:
        why = {}
        for n, cells in doc["cells"].items():
            if "unsupported" in cells.get(a, {}):
                why.setdefault(cells[a]["unsupported"], []).append(n)
        rows += [[a, ", ".join(ns), clean(w, 300)] for w, ns in why.items()]
    return table(["competitor", "not applicable to", "reason"], rows, 3)


def matrix(doc, group):
    """p50 per competitor and workload, with the ratio to native."""
    names = [n for n, w in doc["workloads"].items() if w["group"] == group]
    p50 = {n: {a: pct(v, 50) for a, c in doc["cells"][n].items() if (v := samples(c, doc["workloads"][n]["metric"]))} for n in names}
    rows = []
    for a in doc["competitors"]:
        if any(a in p50[n] for n in names):
            r = [a]
            for n in names:
                v, base = p50[n].get(a), p50[n].get("native")
                r.append("–" if v is None else us(v) + (f" ({v / base:.1f}x)" if base and a != "native" else ""))
            rows.append(r)
    return table(["competitor"] + [n.split("-", 1)[1] for n in names], rows)


def crossover(doc):
    """For each pair with native-speed work on one side: the amount of native work at which total time is equal, interpolated
    on the measured p50 curve (log-log)."""
    import math
    names = [n for n, w in doc["workloads"].items() if w["group"] == "sweep"]
    size = {"10us": 10, "100us": 100, "1ms": 1e3, "10ms": 1e4, "100ms": 1e5, "1s": 1e6, "10s": 1e7}
    curve = {}
    for n in names:
        for a, c in doc["cells"][n].items():
            if c["exit"]:
                curve.setdefault(a, {})[size[n[5:]]] = pct(c["exit"], 50)
    winners = []
    iso = [a for a in curve if a not in ("native", "fork-warm", "blink", "qemu-user")]
    for n in names:
        s = size[n[5:]]
        ranked = sorted((curve[a][s], a) for a in iso if s in curve[a])
        winners.append([n[5:], *(f"{a} {us(t)}" for t, a in ranked[:3])] + [""] * (3 - len(ranked)))
    rows = []
    slow = [a for a in curve if doc["competitors"][a]["isa"] != "x86-64" or a in ("blink",) or a.startswith("tcg")]
    fast = [a for a in ("bubblewrap", "crun", "runc", "gvisor") if a in curve]
    for a in slow:
        r = [a]
        for b in fast:
            pts = sorted(set(curve[a]) & set(curve[b]))
            d = [math.log(curve[a][s] / curve[b][s]) for s in pts]
            if not d:
                r.append("–")
            elif d[0] >= 0:
                r.append("always slower")
            elif all(x < 0 for x in d):
                r.append(f"faster up to {us(pts[-1])}")
            else:
                i = next(i for i, x in enumerate(d) if x >= 0)
                f = -d[i - 1] / (d[i] - d[i - 1])
                r.append("≈ " + us(math.exp(math.log(pts[i - 1]) + f * (math.log(pts[i]) - math.log(pts[i - 1])))))
        rows.append(r)
    return (table(["native work", "fastest isolated", "second", "third"], winners, 4) + "\n\nAmount of native work up to which the row beats the column (total time, start and exit included):\n\n"
            + table(["competitor"] + fast, rows))


def branch(doc):
    b = doc["branch"]
    if not b:
        return ""
    rows, bad = [], []
    for a, r in b["competitors"].items():
        if "first" not in r:
            bad.append(f"**{a}** ({clean(r.get('unsupported') or r.get('reason'))})")
            continue
        f = r["first"]
        how = "rebuild" if a in ("native", "qemu-user") else "clone"
        rows.append((pct(f, 50), [a, how, us(min(f)), us(pct(f, 50)), us(pct(f, 95)), us(pct(f, 99)) + ("" if len(f) >= 100 else "*"), len(f), us(pct(r["full"], 50))]))
    return (f"State {b['mib']} MiB, {b['touch']} pages changed per variant, {b['n']} variants per state.\n\n"
            + table(["competitor", "method", "min", "p50", "p95", "p99", "n", "whole state read, p50"], [r for _, r in sorted(rows)], 2) + ("\n\nNo number: " + "; ".join(bad) + "." if bad else ""))


def density(doc):
    out = []
    for kind, d in doc["density"].items():
        rows, bad = [], []
        for a in doc["competitors"]:
            for r in d.get(a, []):
                if "unsupported" in r:
                    bad.append(f"**{a}** ({clean(r['unsupported'])})")
                elif not r["up"] or "host_kib" not in r:
                    bad.append(f"**{a}** at {r['n']} ({clean(r['why'])})")
                else:
                    rows.append([a, r["n"], r["up"], kib(max(0, r["host_kib"]) / r["up"]), kib(r["pss_kib"] / r["up"]), us(r["wall_ms"] * 1000 / r["up"]), "–" if a == "fork-warm" else us(r["teardown_ms"] * 1000 / r["up"]), r["idle_cpus"], clean(r["why"])])
        out.append(f"Idle {'static program' if kind == 'static' else 'Python interpreter (json, re imported)'}, per instance:\n\n"
                   + table(["competitor", "asked", "running", "host memory", "PSS", "start (4 at a time)", "teardown", "CPUs busy while idle", "note"], rows) + ("\n\nNo number: " + "; ".join(bad) + "." if bad else ""))
    return "\n\n".join(out)


def load(doc):
    rows, why = [], []
    for a, d in doc["load"].items():
        if "unsupported" in d:
            continue
        r = [a]
        for k in ("20/s", "100/s", "400/s", "20/s noisy", "100/s noisy"):
            c = d.get(k, {})
            v = c.get("latency")
            if v:
                r.append(f"{us(pct(v, 50))} / {us(pct(v, 99))}" + (f" ({c['failed'] + c['shed']} lost)" if c["failed"] + c["shed"] else ""))
            else:
                r.append("–")
                if c.get("reason"):
                    why.append(f"**{a}** {k} ({clean(c['reason'])})")
        rows.append(r)
    order = {a: i for i, a in enumerate(doc["competitors"])}
    rows.sort(key=lambda r: order[r[0]])
    return table(["competitor", "20/s", "100/s", "400/s", "20/s noisy", "100/s noisy"], rows) + ("\n\nNo number: " + "; ".join(why) + "." if why else "")


def energy(doc):
    e = doc["energy"].get("tasks", {})
    rows, bad = [], []
    for a in doc["competitors"]:
        r = [a]
        for t in ("echo", "python", "work-100ms"):
            c = e.get(t, {}).get(a, {})
            r.append(f"{us(c['busy_ms'] * 1000)} (n={c['n']})" if "busy_ms" in c else "–")
            if "reason" in c:
                bad.append(f"**{a}** {t} ({clean(c['reason'])})")
        if set(r[1:]) != {"–"}:
            rows.append(r)
    return table(["competitor", "echo", "python print", "100 ms of work"], rows) + ("\n\nNo number: " + "; ".join(bad) + "." if bad else "")


def cold(doc):
    names = [n for n, w in doc["workloads"].items() if w["group"] == "cold"]
    return "\n\n".join(f"**{n}**: {doc['workloads'][n]['about']}\n\n{dist(doc, n)}" for n in names)


def host(doc):
    h = doc["host"]
    lines = [f"{h['cpu']}, {h['cpus']} vCPUs, {h['mem_kib'] / 1048576:.1f} GiB, itself a virtual machine: {'yes' if h['hypervisor'] else 'no'}, KVM: {'yes' if h['kvm'] else 'no'}. "
             f"{h['os']}, Linux {h['kernel']}. CPUs busy before the run: {h['idle_busy_cpus']}. Run of {h['date']}, {doc.get('elapsed_s', 0) / 60:.0f} minutes, seed {doc['args']['seed']}, commit {h['commit'][:10]}{' + local changes' if h['dirty'] else ''}."]
    rows = [[a, c["isa"], c["start"], c["kind"], clean(c.get("version") or "", 90), f"{c['prepare_s']} s" if c.get("prepare_s", 0) >= 0.05 else "", clean(c.get("unavailable") or "yes")] for a, c in doc["competitors"].items()]
    lines[0] += "".join(f" Second run for {m}." for m in doc.get("merged", []))
    return lines[0] + "\n\n" + table(["competitor", "guest ISA", "start", "isolation", "version", "one-time preparation", "available"], rows, 7)


BLOCKS = {"host": host, "support": support, "cold": cold, "teardown": lambda d: dist(d, "teardown-256m"), "cpu": lambda d: matrix(d, "cpu"), "real": lambda d: matrix(d, "real"),
          "sweep": lambda d: matrix(d, "sweep"), "crossover": crossover, "branch": branch, "density": density, "load": load, "energy": energy}


def full(doc):
    out = ["<!-- Generated by bench.py from the JSON file of the same name. Do not edit. -->", "# Benchmark run " + doc["args"]["name"], host(doc),
           "Times are host wall-clock. p99 marked * comes from fewer than 100 samples and is close to the maximum. `exit p50`: until the process was gone. `CPU p50`: user + system time of all its processes."]
    out += ["## What does not apply", support(doc)]
    for g, title in GROUP_TITLES:
        names = [n for n, w in doc["workloads"].items() if w["group"] == g]
        if names:
            out.append(f"## {title}")
            if len(names) > 1 and g != "cold":
                out.append(matrix(doc, g))
            if g == "sweep":
                out.append(crossover(doc))
            for n in names:
                out.append(f"### {n}\n\n{doc['workloads'][n]['about']}\n\n{dist(doc, n)}")
    for g, title, f in (("branch", "Branch and explore", branch), ("density", "Density", density), ("load", "Open-loop latency, p50 / p99", load), ("energy", "CPU time per task, whole host", energy)):
        if doc[g]:
            out += [f"## {title}", f(doc)]
    return "\n\n".join(out) + "\n"


def block(f, doc):
    try:
        return f(doc)
    except KeyError:  # a run limited with -w lacks some workloads
        return ""


def refresh(path, doc):
    s = open(path).read()
    for k, f in BLOCKS.items():
        s = re.sub(rf"(<!-- gen:{k} -->).*?(<!-- /gen:{k} -->)", lambda m: m[1] + "\n\n" + (block(f, doc) or "_Not part of this run._") + "\n\n" + m[2], s, flags=re.S)
    open(path, "w").write(s)
