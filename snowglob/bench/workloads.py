"""What is measured, and the right answer for each measurement."""
import dataclasses, re, subprocess
import adapters as A
from adapters import Guest

K, PY = "/bench/kern", "/usr/local/bin/python3"
SQL = "with recursive c(x) as (select 1 union all select x+1 from c where x<1000) select sum(x*x) from c;"


@dataclasses.dataclass
class Workload:
    name: str
    group: str
    guest: Guest
    expect: object           # str: exact stdout; compiled regex: must match; callable(record, output) -> bool
    metric: str = "first"    # which field of the record is the headline number
    n: int = 100             # samples wanted
    budget: float = 8        # seconds of measuring per competitor, spread over the rounds
    timeout: float = 60
    mark: str = None
    about: str = ""


def lazy(*args):
    """Defer a reference run until the workload is selected (the 10 s step takes 20 s to verify)."""
    return lambda: reference(*args)


def reference(*args):
    """The right answer, from the reference build of the kernels (another compiler, run directly on the host)."""
    return subprocess.run([A.C + "/guest/kern-ref", *map(str, args)], capture_output=True, text=True, check=True).stdout


def kernel(name, iters, about, **kw):
    return Workload("cpu-" + name, "cpu", Guest([K, name, str(iters)]), lazy(name, iters), "work", n=15, budget=15, timeout=120, about=about, **kw)


def fnv(data):
    h = 0xcbf29ce484222325
    for b in data:
        h = (h ^ b) * 0x100000001b3 & 0xffffffffffffffff
    return f"{h:016x}"


def calibrate():
    """Iterations of the mix kernel per microsecond of native work, so that a sweep step means "D of native work"."""
    native, best = A.Native(), None
    n = 20_000_000
    for _ in range(5):
        r = A.runner(native.launch(Guest([K, "mix", str(n)])))[0][0]
        t = (r["last"] - r["first"]) / 1000
        best = t if best is None else min(best, t)
    return n / best


SWEEP = [("10us", 10), ("100us", 100), ("1ms", 1e3), ("10ms", 1e4), ("100ms", 1e5), ("1s", 1e6), ("10s", 1e7)]


def build(rate, quick=False):
    w = [
        Workload("cold-static", "cold", Guest([K, "echo", "hi"]), "hi\n", n=300, about="60 KB static binary prints a line"),
        Workload("cold-sh", "cold", Guest(["/bin/sh", "-c", "echo hi"]), "hi\n", n=200, about="busybox `sh -c 'echo hi'`"),
        Workload("cold-python", "cold", Guest([PY, "-c", "print('hi')"]), "hi\n", n=100, budget=10, about="`python3 -c \"print('hi')\"`"),
        Workload("cold-sqlite", "cold", Guest(["/bench/sqlite3", "-batch", "-list", ":memory:", SQL]), re.compile(r"(^|\n)333833500\n$"), "last", n=100,
                 about="static sqlite3 shell, one query over 1,000 generated rows"),
        Workload("cold-postgres", "cold", Guest(["/bin/sh", "-c", "exec postgres --single -D /pgdata template1 < /bench/pg.sql"], "pg", 70),
                 re.compile("answer=500500"), "mark", n=40, budget=10, mark="answer=500500", about="single-user Postgres 19.0 on an existing data directory, first answer"),
        Workload("teardown-256m", "teardown", Guest([K, "variant", "256", "1", "0"]), lazy("variant", 256, 1, 0), "teardown", n=15, budget=12,
                 about="exit of an instance that has written 256 MiB"),
        kernel("int", 150_000_000, "add, shift, xor, multiply"),
        kernel("chase", 1_500_000, "dependent loads over 8 MiB"),
        kernel("branchy", 25_000_000, "toy bytecode interpreter: indirect jumps, unpredictable branches"),
        kernel("float", 20_000_000, "double add, multiply, divide, square root"),
        kernel("memcpy", 60_000, "memcpy of 64 KiB blocks (16-byte moves on x86-64, 8-byte on riscv64)"),
        kernel("syscall", 500_000, "lseek on a bad descriptor (a host call under WASI)"),
        kernel("fork", 200, "fork + exit + wait"),
        kernel("pipe", 5_000, "one-byte ping-pong between two processes"),
        Workload("real-python", "real", Guest([PY, "/bench/pybench.py"]), None, "last", n=10, budget=20, timeout=120,
                 about="pyperformance nbody, richards, spectral_norm, json_dumps, hexiom; one loop each"),
        Workload("real-sqlite", "real", Guest(["/bench/speedtest1", "--size", "5", "--verify", "--memdb"]),
                 re.compile(r"Verification Hash: 1235255 446bc256109febab75a5efc5558b33506464d18cabd8d34d"), "last", n=10, budget=20, timeout=120,
                 about="sqlite speedtest1 --size 5, in memory, result hash checked"),
        Workload("real-gzip", "real", Guest(["/bin/gzip", "-nc6", "/bench/corpus.txt"]), None, "last", n=10, budget=15, about="GNU gzip -6 of 4 MiB of text"),
        Workload("real-shbuild", "real", Guest(["/bin/sh", "/bench/shbuild.sh"]), "start\n2681055531 436\ndone\n", "last", n=10, budget=20,
                 about="shell build loop: about 160 short processes, small files, pipes"),
    ]
    for label, us in SWEEP:
        it = max(1, round(rate * us))
        w.append(Workload("work-" + label, "sweep", Guest([K, "mix", str(it)]), lazy("mix", it), "exit",
                          n=60 if us < 1e5 else 10 if us < 1e6 else 5 if us < 1e7 else 2, budget=6 if us < 1e6 else 15 if us < 1e7 else 60,
                          timeout=150, about=f"start, {label} of native-equivalent work, exit"))
    if quick:
        for x in w:
            x.n, x.budget = max(2, x.n // 10), x.budget / 5
        w = [x for x in w if x.name != "work-10s"]
    return {x.name: x for x in w}


def finish(ws):
    """Compute the right answers of the selected workloads."""
    for w in ws.values():
        if callable(w.expect):
            w.expect = w.expect()
        elif w.expect is None:
            w.expect = {"real-gzip": gzip_answer, "real-python": python_answer}[w.name](w)
    return ws


def gzip_answer(gz):
    """Reference output, checked by decompressing it; compared by length and hash."""
    root = A.C + "/rootfs/x86_64"
    data = subprocess.run(["chroot", root, *gz.guest.argv], capture_output=True, check=True).stdout
    assert subprocess.run(["gunzip"], input=data, capture_output=True, check=True).stdout == open(root + "/bench/corpus.txt", "rb").read()
    want = (len(data), fnv(data))
    return lambda rec, out: (rec["len"], rec["fnv"]) == want


def python_answer(_):
    # json_dumps, richards and hexiom assert or digest their results; the digests below were computed by CPython 3.13 on the host
    host = subprocess.run(["python3", "-c", "import runpy,sys;p=sys.argv[1];sys.path.insert(0,p+'/pyshim')\nfor b in sys.argv[2:]:\n sys.argv=[b];runpy.run_path(f'{p}/pyperformance/bm_{b}.py',run_name='__main__')",
                           A.C + "/guest/bench", "nbody", "richards", "spectral_norm", "json_dumps", "hexiom"], capture_output=True, text=True, check=True,
                          env={**A.ENV, "PATH": "/usr/local/bin:/usr/bin:/bin"}).stdout
    return "start\n" + host + "done\n"


def value(rec, metric):
    """One number (ns) from a runner record; None when the record does not have it."""
    if metric == "work":
        v = rec["last"] - rec["first"]
    elif metric == "teardown":
        v = rec.get("gone", rec["exit"]) - rec["last"]
    else:
        v = rec[metric]
    return v if v >= 0 else None


def correct(w, rec, out):
    e = w.expect
    return e(rec, out) if callable(e) else bool(e.search(out)) if isinstance(e, re.Pattern) else out == e
