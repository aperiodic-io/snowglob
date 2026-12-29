#!/usr/bin/env python3
"""fork_bench.py BACKEND... [--out DIR]: copy a sandbox with live processes in it; when does the copy give its first right answer?

python: an interpreter that has Django loaded and holds 100 MiB of random bytes; the copy must know them.
app:    Postgres and a Django web server; the copy must go on counting in the web server's memory and find the rows.
Every copy then changes something, and neither the original nor another copy may see it. For backends that copy processes (PROTOCOL.md).
"""
import argparse, fcntl, json, os, statistics as st, time
from concurrent.futures import ThreadPoolExecutor

import agentbench
import backends as B
import real as X
from real_sessions import POSTGRES, WAIT_PG, WAIT_WEB, WEB, get

CELL = "cat > /tmp/c.py <<'EOF'\n%s\nEOF\necho /tmp/c.py > /tmp/repl.in; cat /tmp/repl.out"
LOAD = ("import os, zlib, django\nfrom django.conf import settings\nsettings.configure()\ndjango.setup()\nimport django.db.models, django.test\n"
        "big = bytearray(os.urandom(100 << 20)); c = zlib.crc32(big); n = 41; print('up')")


def python(a, s):
    a("start", session=s, name="repl", command="exec python3 /bench/real/repl.py")
    assert run(a, s, "until [ -p /tmp/repl.out ]; do sleep 0.02; done; " + CELL % LOAD) == "up"


def app(a, s):
    a("start", session=s, name="postgres", command=POSTGRES)
    run(a, s, WAIT_PG)
    a("start", session=s, name="web", command=WEB)
    run(a, s, WAIT_WEB)
    assert [run(a, s, get("hit")) for _ in range(3)][-1] == '{"hits": 3}'


def run(a, s, c):
    r = a("exec", session=s, command=c, timeout_s=120)
    return r["output"].strip()


CASES = {  # start, first question, its answer, a change with a check, the original's answer afterwards
    "python": (python, CELL % "n += 1; print(n)", "42", (CELL % "big[0] ^= 1; n += 100; print(n, zlib.crc32(big) != c, len(big))", "142 True 104857600"),
               (CELL % "print(n, zlib.crc32(big) == c)", "41 True")),
    "app": (app, get("hit"), '{"hits": 4}', ("psql -XAtq -d app -c 'delete from shop_order' -c 'select count(*) from shop_order'", "0"),
            (get("hit") + "; echo; psql -XAt -d app -c 'select count(*) > 0 from shop_order'", None)),
}


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("backend", nargs="+")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--out", default=f"{X.HERE}/results/fork")
    o = p.parse_args()
    lock = open("/tmp/agentbench.lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    os.makedirs(o.out, exist_ok=True)
    os.environ["TTC_TIMES"] = "1"
    med = lambda v: f"{st.median(v):.1f} ({min(v):.1f} to {max(v):.1f})"
    print("| backend | case | copies | copying, ms | until the first copy's right answer, ms | until all have answered, ms | MiB per copy, untouched | after the answer | after its change |\n|" + "---|" * 9)
    for name in o.backend:
        agentbench.reset()
        a = X.Adapter(name, f"{o.out}/{X.base(name)}.log")
        out = {"backend": X.base(name), "host": X.host(), "rows": []}

        def mem():
            """Our prototype keeps free pages and uses them again, so the host sees no growth: there, count the pages in use."""
            x = a("stats")
            return (x.get("live_bytes") or x["memory_bytes"]) / 2**20
        for case, (start, ask, answer, (change, changed), (after, want)) in CASES.items():
            a("create", session="s")
            start(a, "s")
            hits = 3
            for n in (1, 8):
                row = {"case": case, "copies": n, "branch": [], "first": [], "all": [], "mem": [], "own": []}
                for i in range(o.rounds):
                    names = [f"{case}{n}x{i}x{j}" for j in range(n)]
                    time.sleep(.3)
                    m0, t = mem(), time.perf_counter()
                    a("branch", session="s", to=names)
                    row["branch"].append((time.perf_counter() - t) * 1e3)

                    def first(s):
                        r = run(a, s, ask)
                        return r, (time.perf_counter() - t) * 1e3
                    m1 = mem() if i % 2 else None  # reading the counters takes time: only in rounds whose times do not count
                    with ThreadPoolExecutor(n) as p:
                        got = list(p.map(first, names))
                    want1 = answer if case == "python" else '{"hits": %d}' % (hits + 1)
                    assert all(g[0] == want1 for g in got), got
                    if m1 is None:
                        row["first"].append(min(g[1] for g in got))
                        row["all"].append(max(g[1] for g in got))
                    m2 = mem()
                    for s in names:
                        r = run(a, s, change)
                        assert r == changed, r
                    if m1 is not None:
                        row["mem"].append([(m - m0) / n for m in (m1, m2, mem())])
                    r = run(a, "s", after)
                    if case == "app":
                        hits += 1
                        assert r.split() == ['{"hits":', "%d}" % hits, "t"], r
                    else:
                        assert r == want, r
                    for s in names:
                        d = a("destroy", session=s)
                        row["own"].append({k: v for k, v in d.items() if k.endswith("_ns")})
                out["rows"].append(row)
                m = [st.median(x[k] for x in row["mem"]) for k in range(3)]
                print(f"| {out['backend']} | {case} | {n} | {med(row['branch'])} | {med(row['first'])} | {med(row['all'])} | {m[0]:.1f} | {m[1]:.1f} | {m[2]:.1f} |", flush=True)
                json.dump(out, open(f"{o.out}/{out['backend']}.json", "w"), separators=(",", ":"))
            a("destroy", session="s")
        a.close()


if __name__ == "__main__":
    main()
