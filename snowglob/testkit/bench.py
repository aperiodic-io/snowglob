"""Both backends doing the same: fork, connect, one UPDATE with its commit, drop.

    TESTKIT_PG_URL=... SNOWGLOB_URL=... SNOWGLOB_API_KEY=... python bench.py [rows ...]

Prints the median and the 90th percentile in ms of each step, for one process and for four at once. The seed is a table with an
index and that many rows. Compare on a quiet machine; for plain Postgres, say whether it has fsync and where its files are."""
import multiprocessing
import os
import statistics
import sys
import tempfile
import time
from pathlib import Path

import psycopg

from snowglob_testkit import Testkit, load

STEPS = ("fork", "connect", "update", "drop", "all")
N = 24


def work(dir, backend, rows, out=None):
    kit = Testkit(load(dir, backend=backend))
    kit.seed()
    times = []
    for i in range(N + 2):
        t = [time.perf_counter()]
        f = kit.fork()
        t.append(time.perf_counter())
        with psycopg.connect(f.url) as c:
            t.append(time.perf_counter())
            c.execute("update t set v = 'x' where id = %s", (rows // 2,))
            c.commit()
            t.append(time.perf_counter())
        u = time.perf_counter()
        kit.drop(f)
        e = time.perf_counter()
        if i >= 2:  # the first ones fill caches
            times.append([t[1] - t[0], t[2] - t[1], t[3] - t[2], e - u, e - t[0]])
    kit.close()
    if out:
        out.put(times)
    return times


def show(label, times):
    cells = []
    for column in zip(*times):
        v = sorted(x * 1e3 for x in column)
        cells.append(f"{statistics.median(v):.1f} ({v[int(len(v) * 0.9)]:.1f})")
    print(f"| {label} | " + " | ".join(cells) + " |", flush=True)


if __name__ == "__main__":
    os.environ.pop("TESTKIT_BACKEND", None)
    print("| | " + " | ".join(STEPS) + " |\n|---|" + "--:|" * len(STEPS))
    for rows in [int(a) for a in sys.argv[1:]] or [10_000, 1_000_000]:
        with tempfile.TemporaryDirectory() as d:
            Path(d, "s.sql").write_text(f"create table t as select g id, md5(g::text) v from generate_series(1, {rows}) g; "
                                        "alter table t add primary key (id); vacuum analyze t")
            Path(d, "snowglob-testkit.json").write_text('{"seed": "psql -Xqv ON_ERROR_STOP=1 -f s.sql", "inputs": ["s.sql"], "project": "bench"}')
            for backend in ("template", "snowglob"):
                t = time.perf_counter()
                kit = Testkit(load(d, backend=backend))
                kit.seed()
                kit.close()
                seeded = time.perf_counter() - t
                show(f"{rows:,} rows, {backend} (seed {seeded:.1f} s)", work(d, backend, rows))
                ctx = multiprocessing.get_context("spawn")
                out = ctx.Queue()
                ps = [ctx.Process(target=work, args=(d, backend, rows, out)) for _ in range(4)]
                [p.start() for p in ps]
                times = [x for _ in ps for x in out.get()]
                [p.join() for p in ps]
                show("the same, 4 at once", times)
                kit = Testkit(load(d, backend=backend))
                kit.clean()
                kit.close()
