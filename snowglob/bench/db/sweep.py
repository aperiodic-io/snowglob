#!/usr/bin/env python3
"""sweep.py [sizes]: break-even by length of test. The same small transaction is repeated 1..100 times per test, so that
time per test = copy + k x work. Fits both for every contender and prints where the lines cross. Writes results/sweep.json."""
import json, os, sys
import lab

REPEAT = [1, 3, 10, 30]
N = 24


def fit(p):
    n = len(p); mx = sum(x for x, _ in p) / n; my = sum(y for _, y in p) / n
    b = sum((x - mx) * (y - my) for x, y in p) / sum((x - mx) ** 2 for x, _ in p)
    return my - b * mx, b


def main():
    sizes = sys.argv[1].split(",") if len(sys.argv) > 1 else ["10", "100"]
    lab.mounts()
    path = lab.HERE / "results/sweep.json"
    res = json.loads(path.read_text()) if path.exists() else {}
    res["host"] = lab.machine()
    for size in sizes:
        r = res[size] = {}
        def runs(name, **k):
            first, pts = 1, []
            for rep in range(3):
                for q in REPEAT:
                    x = lab.drive(script="light", n=N, workers=4, repeat=q, first=first, **k)
                    assert not x["error_count"], x["errors"]
                    first += N
                    # The first round warms the code cache and is not counted.
                    if rep:
                        pts.append((q, x["wall_s"] / N * 1000, x["cpu_s"] / N * 1000))
            a, b = fit([(p[0], p[1]) for p in pts])
            r[name] = {"points": pts, "fixed_ms": round(a, 2), "per_repeat_ms": round(b, 2)}
            print(size, name, f"{a:.1f} ms + {b:.2f} ms x repeats", flush=True)
        for name, cl, k in (("template-file-ram", dict(where="ram"), dict(strategy="FILE_COPY")),
                            ("template-clone-xfs18", dict(where="xfs", version=18, conf="file_copy_method = clone"), dict(strategy="FILE_COPY"))):
            c = lab.Cluster(port=5507, **cl).seed(size)
            try:
                runs(name, provider="template", port=5507, version=cl.get("version", 17), **k)
            finally:
                c.remove()
        c = lab.Cluster("xfs", 5508).seed(size)
        c.stop()
        try:
            runs("datadir-reflink", provider="datadir", work=lab.WORK / "xfs", reflink="always", seeddir=c.dir)
        finally:
            c.remove()
        for name, b in (("snowglob", None), ("snowglob-netfix", os.environ.get("SNOWGLOB_NETFIX_BIN"))):
            if name == "snowglob" or b:
                m = lab.Snowglob(bin=b).seed(size)
                try:
                    runs(name, provider="snowglob", snowglob=m.addr, key=m.key, parent="seed")
                finally:
                    m.remove()
        for m in ("snowglob", "snowglob-netfix"):
            for o in r:
                if m in r and not o.startswith("snowglob"):
                    d, s = r[o]["fixed_ms"] - r[m]["fixed_ms"], r[m]["per_repeat_ms"] - r[o]["per_repeat_ms"]
                    r[m].setdefault("breaks_even_with", {})[o] = round(d / s, 2) if d > 0 else 0
            if m in r:
                print(size, m, "breaks even at this many repeats:", r[m]["breaks_even_with"], flush=True)
        path.write_text(json.dumps(res, indent=1) + "\n")


main()
