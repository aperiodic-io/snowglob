#!/usr/bin/env python3
"""phases.py: where a migration spends its time inside snowglob, statement by statement, next to native Postgres 17.
Needs psycopg, perf and docker (for the riscv64 binaries' symbols). One client, one fork at a time, so that every host CPU
sample belongs to exactly one statement. Compiled guest code is found through SNOWGLOB_JIT_DUMP. Writes results/phases.json."""
import bisect, collections, glob, json, os, pathlib, re, signal, statistics as st, subprocess, sys, time
import psycopg
import lab

PERF = (glob.glob("/usr/lib/linux-tools*/*/perf") + ["perf"])[0]
HZ = 1999
PHASES = [("connect", "connect"), ("ADD COLUMN tier", "ALTER, no rewrite"), ("SET tier", "UPDATE"), ("tier_known", "ALTER, scan"), ("ADD COLUMN total", "ALTER, no rewrite"),
          ("SET total", "UPDATE"), ("ALTER COLUMN", "ALTER with rewrite"), ("INDEX", "CREATE INDEX"), ("total_positive", "ALTER, no rewrite"), ("CREATE TABLE", "CREATE TABLE, FUNCTION, TRIGGER"),
          ("CREATE FUNCTION", "CREATE TABLE, FUNCTION, TRIGGER"), ("CREATE TRIGGER", "CREATE TABLE, FUNCTION, TRIGGER"), ("INSERT INTO refunds", "INSERT with trigger"), ("--check", "scans")]


def statements():
    s = [x.strip() for x in (lab.HERE / "sql/migration.sql").read_text().split(";;\n") if x.strip()]
    s = ["\n".join(l for l in x.split("\n") if not l.startswith("-- ")) for x in s]
    # The bounded migration has no table rewrite, so one is added here.
    return s[:3] + ["ALTER TABLE customers ALTER COLUMN balance TYPE numeric(14,3)"] + s[3:]


def phase(s):
    return next(p for k, p in PHASES if k in s)


def one(port, db, stmts, log):
    t = time.monotonic()
    c = psycopg.connect(host="127.0.0.1", port=port, user="postgres", dbname=db, autocommit=True)
    log.append(("connect", t, time.monotonic()))
    for s in stmts:
        t = time.monotonic()
        c.execute(s, prepare=False)
        log.append((s, t, time.monotonic()))
    c.close()


def table(log):
    d = collections.OrderedDict()
    n = sum(1 for l in log if l[0] == "connect")
    for s, a, b in log:
        d[phase(s)] = d.get(phase(s), 0) + (b - a) * 1000 / n
    return d


def symbols(root, path):
    r = []
    for l in lab.sh("readelf", "-W", "--dyn-syms", root / path.lstrip("/")).splitlines():
        f = l.split()
        if len(f) >= 8 and f[3] == "FUNC" and f[6] != "UND":
            r.append((int(f[1], 16), f[7].split("@")[0], int(f[2], 0)))
    r.sort()
    load = [(int(f[2], 16), int(f[1], 16)) for f in (l.split() for l in lab.sh("readelf", "-W", "-l", root / path.lstrip("/")).splitlines()) if f[:1] == ["LOAD"]]
    return r, load


def kind(sym):
    s = sym.lower()
    for k, w in (("compile and verify", ("cranelift", "regalloc", "snowglob_verify", "mote_jit::region", "mote_jit::lower", "mote_jit::cache", "mote_jit::emit")), ("interpreter", ("snowglob_flurry", "interp")),
                 ("engine dispatch and TLB fills", ("mote_jit",)), ("emulated kernel", ("snowglob_crystal", "snowglob_fs", "snowglob_flake", "imbl"))):
        if any(x in s for x in w):
            return k
    return "server, host kernel, other"


def main():
    rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 25
    lab.mounts()
    S = statements()
    res = {"host": lab.machine(), "rounds": rounds}
    n = lab.Cluster("ram", 5509).seed("10")
    try:
        log = []
        for i in range(rounds + 3):
            lab.psql(5509, "postgres", f"CREATE DATABASE p{i} TEMPLATE seed STRATEGY FILE_COPY")
            l = []
            one(5509, f"p{i}", S, l)
            if i >= 3:
                log += l
            lab.psql(5509, "postgres", f"DROP DATABASE p{i} WITH (FORCE)")
        native = table(log)
    finally:
        n.remove()
    dump = lab.WORK / "ram/dump"
    lab.shutil.rmtree(dump, ignore_errors=True)
    dump.mkdir()
    os.environ["SNOWGLOB_JIT_DUMP"] = str(dump)
    os.environ["SNOWGLOB_JIT_LOG"] = "1"
    (lab.WORK / "snowglob.log").unlink(missing_ok=True)
    m = lab.Snowglob(port=18791).seed("10")
    data = lab.WORK / "ram/perf.data"
    try:
        def go(name, l):
            m.call("POST", "/v1/sessions/seed/fork", {"session_id": name})
            one(m.port(name), "seed", S, l)
            m.call("DELETE", f"/v1/sessions/{name}")
        cold, warm, log = [], [], []
        go("cold", cold)
        for i in range(25):
            go(f"w{i}", warm)
        for i in range(rounds):
            go(f"q{i}", log)
        quiet = table(log)
        log = []
        p = subprocess.Popen([PERF, "record", "-q", "-k", "CLOCK_MONOTONIC", "-e", "cpu-clock", "-F", str(HZ), "-p", str(m.p.pid), "-o", str(data)], stderr=subprocess.DEVNULL)
        time.sleep(1)
        for i in range(rounds):
            go(f"t{i}", log)
        p.send_signal(signal.SIGINT)
        p.wait()
        maps = [l.split() for l in m.sh("seed", "cat /proc/$(head -1 $PGDATA/postmaster.pid)/maps").splitlines()]
        script = lab.sh(PERF, "script", "-i", data, "-F", "comm,time,ip,sym")
    finally:
        m.remove()
    # Guest address -> function.
    root = lab.WORK / "riscv"
    if not root.exists():
        x = lab.sh("docker", "create", "--platform", "linux/riscv64", "postgres:17-alpine").strip()
        root.mkdir()
        subprocess.run(f"docker export {x} | tar -x -C {root} usr/local/bin/postgres usr/local/lib lib/ld-musl-riscv64.so.1", shell=True, check=True)
        lab.sh("docker", "rm", x)
    segs, cache = [], {}
    for f in maps:
        if len(f) >= 6 and "x" in f[1] and (root / f[5].lstrip("/")).exists():
            a, b = (int(v, 16) for v in f[0].split("-"))
            segs.append((a, b, int(f[2], 16), f[5]))
            cache.setdefault(f[5], symbols(root, f[5]))
    def guest(pc):
        for a, b, off, path in segs:
            if a <= pc < b:
                syms, load = cache[path]
                fo = pc - a + off
                va = next((v + fo - o for v, o in load if o <= fo and v + fo - o >= v), fo)
                va = max((v + fo - o for v, o in load if o <= fo), default=fo) if len(load) > 1 else va
                i = bisect.bisect_right(syms, (va, "\xff", 0)) - 1
                if i < 0 or va >= syms[i][0] + max(syms[i][2], 1):
                    # The binaries are stripped: a static function has only an address (as linked).
                    n = f"static {va & ~0xff:#x}.. after {syms[i][1] if i >= 0 else '?'}"
                    return n + ("" if path.endswith("postgres") else " [" + path.rsplit("/", 1)[1] + "]")
                return syms[i][1] + ("" if path.endswith("postgres") else " [" + path.rsplit("/", 1)[1] + "]")
        return "other guest code"
    regions = sorted((int(at, 16), f.stat().st_size, int(pc, 16)) for f in dump.iterdir() for pc, at in [f.stem.split("-")])
    starts = [r[0] for r in regions]
    log.sort(key=lambda l: l[1])
    begin = [l[1] for l in log]
    cats, funcs, host, allf, total = collections.defaultdict(collections.Counter), collections.defaultdict(collections.Counter), collections.Counter(), collections.Counter(), collections.Counter()
    for l in script.splitlines():
        g = re.match(r"\s*(.*?)\s+([\d.]+):\s+([0-9a-f]+)\s+(.*)$", l)
        if not g:
            continue
        t, ip, sym = float(g[2]), int(g[3], 16), g[4]
        i = bisect.bisect_right(begin, t) - 1
        ph = phase(log[i][0]) if i >= 0 and t <= log[i][2] else "between statements"
        j = bisect.bisect_right(starts, ip) - 1
        if j >= 0 and ip < regions[j][0] + regions[j][1]:
            k, f = "compiled guest code", guest(regions[j][2])
            funcs[ph][f] += 1; allf[f] += 1
        else:
            k = "compiled guest code (stubs)" if "[unknown]" in sym and ip < 1 << 47 else kind(sym)
            host[re.sub(r"::h[0-9a-f]{16}|\+0x.*", "", sym)[:110]] += 1
        cats[ph][k] += 1; total[k] += 1
    each = 1000 / HZ / rounds
    ms = lambda c, n=None: {k: round(v * each, 2) for k, v in c.most_common(n)}
    res["phases"] = {ph: {"native_ms": round(native[ph], 2), "snowglob_ms": round(quiet[ph], 2), "snowglob_first_run_ms": round(table(cold)[ph], 2), "ratio": round(quiet[ph] / native[ph], 1),
                          "snowglob_cpu_ms": ms(cats[ph]), "top_functions_cpu_ms": ms(funcs[ph], 12)} for ph in native}
    res["total"] = {"native_ms": round(sum(native.values()), 1), "snowglob_ms": round(sum(quiet.values()), 1), "snowglob_first_run_ms": round(sum(table(cold).values()), 1), "snowglob_under_perf_ms": round(sum(table(log).values()), 1),
                    "snowglob_cpu_ms": ms(total), "top_functions_cpu_ms": ms(allf, 40), "top_host_functions_cpu_ms": ms(host, 25), "between_statements_cpu_ms": ms(cats["between statements"])}
    (lab.HERE / "results/phases.json").write_text(json.dumps(res, indent=1) + "\n")
    print(f"{'phase':34}{'native':>8}{'snowglob':>8}{'ratio':>7}{'1st run':>9}   CPU ms in snowglob")
    for ph, r in res["phases"].items():
        print(f"{ph:34}{r['native_ms']:8}{r['snowglob_ms']:8}{r['ratio']:7}{r['snowglob_first_run_ms']:9}   {r['snowglob_cpu_ms']}\n{'':14}{r['top_functions_cpu_ms']}")
    print(json.dumps(res["total"]["top_functions_cpu_ms"], indent=1))
    lab.shutil.rmtree(dump, ignore_errors=True)
    data.unlink(missing_ok=True)


main()
