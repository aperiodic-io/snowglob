#!/usr/bin/env python3
"""fork_table.py DIR: medians over the separate runs DIR/r1, r2, ... of fork_bench.py; in brackets the lowest and highest median of a run."""
import glob, json, statistics as st, sys

rows = {}
for f in sorted(glob.glob(f"{sys.argv[1]}/r*/*.json")):
    d = json.load(open(f))
    for r in d["rows"]:
        rows.setdefault((r["case"], r["copies"], d["backend"]), []).append(r)


def cell(rs, k):
    v = [st.median(r[k]) for r in rs]
    return f"{st.median(v):.1f} ({min(v):.1f} to {max(v):.1f})"


print("| case | copies | backend | runs | copying, ms | first right answer, ms | all have answered, ms | MiB per copy untouched / after the answer / after its change |\n|" + "---|" * 8)
for (c, n, b), rs in sorted(rows.items()):
    m = " / ".join(f"{st.median(x[i] for r in rs for x in r['mem']):.1f}" for i in range(3))
    print(f"| {c} | {n} | {b} | {len(rs)} | {cell(rs, 'branch')} | {cell(rs, 'first')} | {cell(rs, 'all')} | {m} |")
    own = [x for r in rs for x in r.get("own", []) if x]
    for k in sorted({k for x in own for k in x}):
        v = [x[k] / 1e6 for x in own if k in x]
        print(f"|  |  | {b}, its own clock: {k[:-3]} | {len(v)} copies | {st.median(v):.1f} ({min(v):.1f} to {max(v):.1f}) | | | |")
