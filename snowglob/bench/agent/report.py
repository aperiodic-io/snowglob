#!/usr/bin/env python3
"""report.py DIR... : the JSON of one or more passes to Markdown. Every number in a table comes from the JSON."""
import glob, json, os, sys

ORDER = ["native", "bwrap", "runc", "gvisor", "gvisor-ckpt", "snowglob", "snowglob-nolog", "mote-interp"]
OPS = ("op", "phase")
runs, crosses, creates = {}, {}, {}
for d in sys.argv[1:]:
    for f in sorted(glob.glob(f"{d}/*.json")):
        r = json.load(open(f))
        if r["kind"] == "cross":
            crosses.setdefault(r["backend"], []).append(r)
        else:
            (creates if os.path.basename(f).startswith("create") else runs).setdefault((r["backend"], r["n"]), []).append(r)


def q(v, p):
    """Nearest rank."""
    v = sorted(v)
    return v[min(len(v) - 1, max(0, -(-len(v) * p // 100) - 1))] if v else None


def f(x):
    if x is None:
        return "–"
    return f"{x:.0f}" if abs(x) >= 100 else f"{x:.1f}" if abs(x) >= 10 else f"{x:.2f}"


def table(head, rows):
    print("| " + " | ".join(head) + " |\n|" + "---|" * len(head))
    for r in rows:
        print("| " + " | ".join(str(c) for c in r) + " |")
    print()


def bat(b, n, src=runs):
    return [x for r in src.get((b, n), []) for x in r["batches"]]


def samples(b, n, keep):
    return [s[2] for x in bat(b, n) for s in x["samples"] if keep(s)]


mean = lambda v: sum(v) / len(v) if v else None
some = [b for b in ORDER if any(k[0] == b for k in runs)]
ns = sorted({k[1] for k in runs})

h = [r["host"] for l in [*runs.values(), *crosses.values()] for r in l]
print("## Host\n")
print(f"{h[0]['cpu']}, {h[0]['cpus']} vCPUs, kernel {h[0]['kernel']}, memory limit {h[0]['mem_limit_mib']} MiB. Commit `{h[0]['commit'][:12]}`"
      f"{', crates changed' if any(x['crates_changed'] for x in h) else ', crates unchanged'}. {h[0]['runsc']}, {h[0]['runc']}, {h[0]['bwrap']}. "
      f"1-minute load before each run {min(x['load_before'][0] for x in h):.1f}-{max(x['load_before'][0] for x in h):.1f} (left over from the run before). "
      f"Compilers running: {'yes' if any(x['building'] for x in h) else 'none'}.\n")

print("## Create a sandbox, ms\n")
rows = []
for b in some:
    c = [x for r in crosses.get(b, []) for x in r["create"]]
    row = [b, f(q([x[0] for x in c], 50)), f(q([x[1] for x in c], 50)), f(max([x[1] for x in c], default=None))]
    for n in ns[1:]:
        x = bat(b, n) or bat(b, n, creates)
        v = [t for y in x for t in y["first_ms"]]
        row += [f"{f(q(v, 50))} / {f(q(v, 99))}"]
    rows.append(row + [f(mean([y["create_cpu_ms"] for y in bat(b, 1)])), f(mean([y.get("create_written_mib") for y in bat(b, 1)]))])
table(["backend", "alone: create p50", "to first command's answer p50", "max", *[f"{n} at once, to first answer p50 / p99" for n in ns[1:]], "CPU ms each", "MiB written each"], rows)

for n in ns:
    print(f"## Commands with {n} sandbox{'es' if n > 1 else ''}, ms\n")
    rows = []
    for b in some:
        if not bat(b, n):
            continue
        row = [b]
        for c in ("files", "git", "python", "sql", "tests", "cpu"):
            row.append(f(q(samples(b, n, lambda s: s[1] == c), 50)))
        a = samples(b, n, lambda s: s[1] not in OPS)
        bad = sum(len(x["failed"]) for x in bat(b, n))
        rows.append(row + [f"{f(q(a, 50))} / {f(q(a, 95))} / {f(q(a, 99))}", len(a), bad])
    table(["backend", "files p50", "git p50", "python p50", "sql p50", "tests p50", "cpu p50", "all p50 / p95 / p99", "commands", "wrong or failed"], rows)
    rows = []
    for b in some:
        if bat(b, n):
            g = lambda name: samples(b, n, lambda s: s[0] == name)
            rows.append([b, *[f"{f(q(g(x), 50))} / {f(q(g(x), 99))}" for x in ("checkpoint", "rewind", "branch x3", "explore 3 branches", "keep one")]])
    table(["backend", "checkpoint p50 / p99", "rewind", "make 3 branches", "work in the 3 branches", "keep one"], rows)

print("## CPU and memory per sandbox\n")
rows = []
for b in some:
    row = [b]
    for key in ("cpu_ms", "mem_idle_mib", "mem_after_mib"):
        for n in ns:
            v = [x[key] for x in bat(b, n) if key in x]
            row.append(f(mean(v) / (1000 if key == "cpu_ms" else 1)) if v else "–")
    v = [x["idle_cpu_percent"] for x in bat(b, ns[-1])]
    rows.append(row + [f(mean(v)), f(mean([x["written_mib"] for x in bat(b, ns[0]) if "written_mib" in x]))])
table(["backend", *[f"CPU s per session, {n}" for n in ns], *[f"MiB idle, {n}" for n in ns], *[f"MiB after work, {n}" for n in ns], f"idle CPU % each, {ns[-1]}", "MiB written per session"], rows)

print("## Each command alone, one sandbox, p50 ms\n")
names = []
for x in bat("native", 1):
    for s in x["samples"]:
        if s[0] not in names and s[1] not in OPS:
            names.append(s[0])
table(["command", *some], [[m, *[f(q(samples(b, 1, lambda s: s[0] == m), 50)) for b in some]] for m in names])

if crosses:
    med = lambda v: q(v[1:], 50)
    get = lambda b, g: [(n, mean([med(dict((k, v) for k, v in r["grow"][g])[n]) for r in crosses[b]])) for n, _ in crosses[b][0]["grow"][g]]
    first = lambda b: q([x[1] for r in crosses[b] for x in r["create"]], 50)
    kinds = list(crosses["native"][0]["grow"])
    bs = [b for b in some if b in crosses]
    print("## How steps grow, p50 ms\n")
    rows = []
    for g in kinds:
        for i, (n, t) in enumerate(get("native", g)):
            rows.append([g, n, *[f(get(b, g)[i][1]) for b in bs]])
    for g in crosses["native"][0]["fixed"]:
        rows.append([g, "", *[f(mean([med(r["fixed"][g]) for r in crosses[b]])) for b in bs]])
    table(["step", "size", *bs], rows)
    print("## Slope: ms on the backend per ms of native work\n")
    slope = lambda b, g: (get(b, g)[-1][1] - get(b, g)[0][1]) / (get("native", g)[-1][1] - get("native", g)[0][1])
    table(["step", *bs], [[g, *[f(slope(b, g)) for b in bs]] for g in kinds])

    print("## Break-even: how much native work uses up the head start\n")
    print("Create a sandbox, get one answer, then one step. The number is the length of the step, in native ms, at which the rival has caught up.\n")
    # A microVM is modelled: published restore time, native speed for the step. It was not run.
    rivals = [("Firecracker restore, 24.5 ms (published), native speed", "native", 24.5), ("gVisor restore (measured)", "gvisor-ckpt", None),
              ("runc, cold with Postgres (measured)", "runc", None), ("sandbox start of 1 s, native speed", "native", 1000.0)]
    for m in ("snowglob-nolog", "snowglob"):
        if m not in crosses:
            continue
        rows = []
        for g in kinds:
            row = [g]
            for _, b, start in rivals:
                lead = (start if start is not None else first(b)) - first(m)
                nat, me, it = get("native", g), get(m, g), get(b, g)
                gap = [(nat[i][1], me[i][1] - it[i][1] - lead) for i in range(len(nat))]
                if gap[0][1] >= 0:
                    row.append("behind from the start")
                    continue
                at = None
                for (x0, y0), (x1, y1) in zip(gap, gap[1:]):
                    if y0 < 0 <= y1:
                        at = x0 + (x1 - x0) * -y0 / (y1 - y0)
                        break
                row.append(f"{f(at)}" if at is not None else f"ahead beyond {f(gap[-1][0])}")
            rows.append(row)
        print(f"**{m}** (first answer after {f(first(m))} ms)\n")
        table(["step", *[r[0] for r in rivals]], rows)
