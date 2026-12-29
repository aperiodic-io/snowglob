#!/usr/bin/env python3
"""callcount.py native|PATH_OF_COUNTING_ADAPTER [--out FILE]: which system calls do Go, tsc and Jest make, with which results?

Natively with strace from outside; in the native-execution prototype with an adapter built with a counter in its kernel, which prints and
clears its table (lines `HIST number resumed result count ns`) when a guest makes call 500. Every step is also timed without counting.
"""
import argparse, collections, fcntl, json, os, re, signal, subprocess, sys, time

os.environ["BENCH_ROOT"] = "tools"
import agentbench, backends as B, real as X
from tools_sessions import GO

CLEAN = "rm -rf /root/.cache/go-build /tmp/app; "
STEPS = {
    "go build, empty cache": (GO + CLEAN + "{e} go build -o /tmp/app ./cmd/app; echo $?", "0"),
    "go test ./store": (GO + "{e} go test -count=1 ./store > /dev/null 2>&1; echo $?", "1"),
    "tsc": ("cd /web && {e} npm run -s build; echo $?", "0"),
    "jest": ("cd /web && {e} npm run -s test > /dev/null 2>&1; echo $?", "1"),
}
VARIANTS = {"as is": "", "GOMAXPROCS=1": "GOMAXPROCS=1", "asyncpreemptoff": "GODEBUG=asyncpreemptoff=1"}
DUMP = "python3 -c 'import ctypes; ctypes.CDLL(None).syscall(500)'"
LINE = re.compile(r"^(?:\[pid +\d+\] |\d+ +)?(?:<\.\.\. (\w+) resumed>|(\w+)\().*?(?:= (-?\d+|0x[0-9a-f]+|\?)(?: (E\w+))?.*)?$")


def stracing(pid, run):
    f = f"{B.TMP}/strace.txt"
    p = subprocess.Popen(["strace", "-f", "-qq", "-s", "0", "-e", "signal=none", "-o", f, "-p", str(pid)], stderr=subprocess.DEVNULL)
    time.sleep(.5)
    run()
    p.send_signal(signal.SIGINT)
    p.wait()
    n = collections.Counter()
    for line in open(f, errors="replace"):
        m = LINE.match(line)
        if m and not line.rstrip().endswith("<unfinished ...>"):
            n[m[1] or m[2], m[4] or "ok"] += 1
    os.unlink(f)
    return [[k, r, c] for (k, r), c in n.most_common()]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("backend")
    p.add_argument("--out", required=True)
    o = p.parse_args()
    lock = open("/tmp/agentbench.lock", "w")
    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    agentbench.reset()
    log = o.out + ".log"
    a = X.Adapter(o.backend, log)
    native, rows = o.backend == "native", []
    a("create", session="s")
    ex = lambda c: a("exec", session="s", command=c, timeout_s=600)["output"].strip()
    ex("cd /web && npm ci --offline --cache /srv/npm --no-audit --no-fund > /dev/null 2>&1; npm run -s build")
    pid = int(subprocess.run(["pgrep", "-xo", "execd"], capture_output=True, text=True).stdout or 0) if native else 0
    for cpus in (["0-3", "2"] if native else [None]):
        if cpus:
            subprocess.run(["taskset", "-acp", cpus, str(pid)], check=True, stdout=subprocess.DEVNULL)
        for step, (cmd, want) in STEPS.items():
            for v, e in VARIANTS.items():
                # On one CPU GOMAXPROCS is 1 anyway.
                if v != "as is" and (not step.startswith("go") or cpus == "2" or os.environ.get("BK_CPUS") == "1"):
                    continue
                c, ms, cpu = cmd.format(e=e and "env " + e), [], []
                for _ in range(2):
                    c0, t = a("stats")["cpu_s"], time.perf_counter()
                    got = ex(c)
                    ms.append((time.perf_counter() - t) * 1e3)
                    cpu.append(a("stats")["cpu_s"] - c0)
                    assert got == want, (step, v, got)
                row = {"cpus": cpus, "step": step, "variant": v, "ms": ms, "cpu_s": cpu}
                if native:
                    row["calls"] = stracing(pid, lambda: ex(c))
                else:
                    ex(DUMP)
                    at = os.path.getsize(log)
                    ex(c)
                    ex(DUMP)
                    time.sleep(.3)
                    row["calls"] = [list(map(int, x.split()[1:])) for x in open(log).read()[at:].splitlines() if re.match(r"HIST \d", x)]
                rows.append(row)
                print(cpus, step, v, [round(x) for x in ms], "ms, cpu", [round(x, 1) for x in cpu], "calls", sum(r[2 if native else 3] for r in row["calls"]), flush=True)
                json.dump(rows, open(o.out, "w"), separators=(",", ":"))
    a.close()


main()
