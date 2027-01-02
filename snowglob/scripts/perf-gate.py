#!/usr/bin/env python3
"""The performance gate: the same programs on two commits, in turns.

  perf-gate.sh --against REV   build REV and this tree, compare them
  --bin OLD NEW       compare two directories with built `pk` and `snowglob` instead
  --off NAME=VALUE    what a shortcut is worth: this tree on both sides, the new one with NAME set, which turns the shortcut off. WORSE means that
                      it brings more than 5%. "same" means that a gain of 5% is excluded: such a shortcut can go
  --rounds N (5)      each round runs every case on both sides; who begins alternates
  --cases a,b         only these: short make pg go output copies tsc wake search git pytest server
  --plant P           the control: both sides are the same program, and the new one is stopped P% of the time. It must be found.
  --json FILE         keep all numbers

For each number: the ratio new/old of every round, their geometric mean, and its 95% interval (Student's t, on logarithms). More is worse.
  WORSE    the whole interval lies above 1.05
  better   the whole interval lies below 1/1.05
  same     the whole interval lies below 1.05: a loss of 5% is excluded
  unclear  neither: more --rounds, or a quieter machine
Every program's answer is checked. Exit status: 1 for WORSE or a wrong answer; 77 if nothing is worse but a case could not run or the machine
is busy. `unclear` alone is 0, and is said. There are some 14 numbers, so now and then one is off by chance: run that case again before
you believe it. With --plant: 0 if every case found it (WORSE), 1 if one says there is none (same or better), else 77.

Needs Docker and the containers of tests/native/guest/setup.sh (xcc, xpg, xpy), xnode with /t (tests/native/npm.sh, then tsc.sh); xgo is made here.
`server` needs the registry once, for its template. About 2 minutes a round.
"""
import argparse, json, math, os, re, shutil, signal, statistics as st, subprocess, sys, threading, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GATE = ROOT / "target/gate/native"
GUEST = ROOT / "tests/native/guest"
LOSS = 1.05
T95 = [0, 12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086]


def sh(*cmd, **kw):
    return subprocess.run([str(c) for c in cmd], check=True, stdout=subprocess.PIPE, text=True, **kw).stdout.strip()


def build(rev):
    """A directory with `pk` and `snowglob` of this tree, or of another commit. Each side has a target directory of its own: cargo takes what
    another worktree has built there for its own, and both sides would be the same program."""
    side = "this" if rev is None else "against"
    tree, target, out = ROOT, GATE / f"build-{side}", GATE / side
    if rev:
        commit, wt = sh("git", "rev-parse", "--short=12", rev + "^{commit}", cwd=ROOT), GATE / "src"
        out = GATE / commit
        if (out / "snowglob").exists():
            return out
        if not wt.exists():
            sh("git", "worktree", "add", "--detach", wt, commit, cwd=ROOT)
        sh("git", "-C", wt, "checkout", "-q", "--force", "--detach", commit)
        tree = wt / "snowglob"
    env = {**os.environ, "CARGO_TARGET_DIR": str(target)}
    for p in (["-p", "pk", "--features", "native"], ["-p", "snowglob-base-server", "--no-default-features", "--features", "native", "--bins"]):
        if subprocess.run(["cargo", "build", "--locked", "--release", "-q", *p], cwd=tree, env=env).returncode:
            sys.exit(f"cannot build {side}")
    out.mkdir(parents=True, exist_ok=True)
    for f in ("pk", "snowglob"):
        shutil.copy(target / "release" / f, out / f)
    return out


class Plant(threading.Thread):
    """Stops a whole process group for 1 ms, again and again, so that it needs `percent` more time."""

    def __init__(self, pid, percent):
        super().__init__(daemon=True)
        self.pid, self.every, self.over = pid, 0.1 / percent, threading.Event()
        self.start()

    def run(self):
        try:
            while not self.over.wait(self.every):
                os.killpg(self.pid, signal.SIGSTOP)
                time.sleep(0.001)
                os.killpg(self.pid, signal.SIGCONT)
        except ProcessLookupError:
            pass


def run(cmd, plant=0, env=None, limit=150):
    """Output, seconds. In a process group of its own, which is gone afterwards."""
    t = time.perf_counter()
    p = subprocess.Popen([str(c) for c in cmd], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True, env={**os.environ, "PK_SECS": "120", **(env or {})})
    slow = Plant(p.pid, plant) if plant else None
    try:
        out = p.communicate(timeout=limit)[0]
        took = time.perf_counter() - t
    except subprocess.TimeoutExpired:
        out, took = b"", 0
    finally:
        if slow:
            slow.over.set()
            slow.join()
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        p.wait()
    return out.decode(errors="replace"), took


class Missing(Exception):
    pass


def root(box, make=None):
    r = subprocess.run(["docker", "inspect", "-f", "{{.State.Pid}}", box], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    if r.returncode or r.stdout.strip() == "0":
        if not make:
            raise Missing(f"container {box} does not run")
        subprocess.run(["docker", "rm", "-f", box], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if subprocess.run(["docker", "run", "-d", "--name", box, make, "sleep", "1000000"], stdout=subprocess.DEVNULL).returncode:
            raise Missing(f"no image {make}")
        return root(box)
    return f"/proc/{r.stdout.strip()}/root"


def need(ok, out):
    if not ok:
        raise ValueError(out.strip()[-300:] or "no output")


def shell(b, box, script, plant, make=None, **env):
    return run([b / "pk", "run", root(box, make), "4", "--", "sh", "-c", script], plant, env)


# Each case: (directory, percent to plant) -> {name: how long, or anything of which more is worse}. A wrong answer raises ValueError.
def short(b, p):
    out, s = shell(b, "xcc", "i=0; while [ $i -lt 1000 ]; do /bin/true || exit 1; i=$((i+1)); done; echo made $i", p)
    need("made 1000" in out, out)
    return {"1,000 short programs, ms": s * 1e3}


def make(b, p):
    out, s = shell(b, "xcc", "cp -r /work /tmp/w; cd /tmp/w; for i in 1 2 3; do make clean >/dev/null 2>&1; rm -f *.o prog; make -j4 >/dev/null || exit 1; done; ./prog >/dev/null; echo made $?", p)
    need("made 0" in out, out)
    return {"make -j4, ms": s * 1e3}


def pg(b, p):
    r = root("xpg")
    sh("docker", "cp", "-q", GUEST / "bank.sh", "xpg:/bank.sh")
    out, s = run([b / "pk", "run", r, "4", "--", "sh", "/bank.sh", "4", "4", "4", "128MB"], p, {"PK_UID": "70"})
    m = re.search(r"read (\d+) write (\d+) right t", out)
    need(m and int(m[1]) and int(m[2]), out)
    # Two runs of 4 s are in the wall time whatever we do; what is left is initdb, the start, filling and the end.
    return {"Postgres read, us": 4e6 / int(m[1]), "Postgres write, us": 4e6 / int(m[2]), "Postgres set up and end, ms": (s - 8) * 1e3}


def go(b, p):
    out, s = shell(b, "xgo", "export GOCACHE=/tmp/c GOTOOLCHAIN=local HOME=/tmp PATH=/usr/local/go/bin:$PATH; go build -o /tmp/f cmd/gofmt && printf 'package  a\\n' | /tmp/f", p, "golang:1.23-alpine")
    need(re.search(r"^package a$", out, re.M), out)
    return {"Go build, ms": s * 1e3}


def output(b, p):
    n = 200_000
    out, s = shell(b, "xcc", f"bytes many {n}; echo; echo end $?", p)
    row = max(out.splitlines(), key=len, default="")
    need(len(row) == n and all(c == chr(97 + i % 26) for i, c in enumerate(row)), f"{len(row)} of {n} letters, or in another order: {out[-200:]}")
    return {"200,000 writes of a byte, ms": s * 1e3}


def copies(b, p):
    out, _ = run([b / "pk", "copies", root("xcc"), "4", "100", "8"], p)
    m = re.search(r"8 copies of 100 MB: first answer [\d.]+ ms, all ([\d.]+)", out)
    need(m, out)
    return {"8 copies of 100 MB answer, ms": float(m[1])}


def tsc(b, p):
    r = root("xnode")
    if not os.path.exists(r + "/t/node_modules/typescript"):
        raise Missing("xnode has no /t: tests/native/npm.sh, then tsc.sh 1 PK")
    out, s = shell(b, "xnode", "cd /t; rm -rf out; node node_modules/typescript/lib/tsc.js --strict --outDir out --module commonjs src/*.ts && cat out/*.js | md5sum", p)
    m = re.search(r"^([0-9a-f]{32})  -", out, re.M)
    need(m, out)
    SUMS.add(m[1])
    need(len(SUMS) == 1, f"different output: {SUMS}")
    return {"tsc on Alpine, ms": s * 1e3}


SUMS = set()


def wake(b, p):
    r = root("xcc")
    if not os.path.exists(r + "/usr/local/bin/wake"):
        (GATE / "wake").parent.mkdir(parents=True, exist_ok=True)
        sh("gcc", "-O2", "-static", GUEST / "wake.c", "-o", GATE / "wake")
        sh("docker", "cp", "-q", GATE / "wake", "xcc:/usr/local/bin/wake")
    out, _ = run([b / "pk", "run", r, "4", "--", "wake", "50000"], p)
    m = re.search(r"wake (\d+) ns, 0 wrong", out)
    need(m, out)
    return {"poll and socket, there and back, us": int(m[1]) / 1e3}


def search(b, p):
    # Twice in one machine: the first round reads what the second finds in memory, as in a session of an agent.
    out, s = shell(b, "xcc", "cd /usr; for i in 1 2 3 4 5; do grep -rl 'define _POSIX' include | sort | md5sum; done; echo end", p)
    sums = re.findall(r"^[0-9a-f]{32}", out, re.M)
    need(len(sums) == 5 and len(set(sums)) == 1 and "end" in out, out)
    return {"grep -r over /usr/include, 5x, ms": s * 1e3}


def git(b, p):
    script = "export HOME=/tmp; cp -r /usr/include /tmp/g; cd /tmp/g; git init -q; git add -A 2>/dev/null; git -c user.name=t -c user.email=t@t commit -qm t; "
    out, s = shell(b, "xcc", script + "for i in $(seq 10); do echo $i >> stdio.h; git status --short; git diff --stat | tail -1; done; git ls-files | wc -l", p)
    need(out.count(" M stdio.h") == 10 and "1 file changed, 10 insertions" in out, out)
    return {"git add, 10x status and diff, ms": s * 1e3}


def pytest(b, p):
    out, s = shell(b, "xpy", "cd /work && python -m pytest -q -p no:cacheprovider 2>&1 | tail -1", p)
    need(re.search(r"^\d+ passed", out, re.M), out)
    return {"pytest, 8 files, ms": s * 1e3}


def server(b, p):
    data = b / "data"
    data.mkdir(exist_ok=True)
    out, _ = run([sys.executable, "-I", ROOT / "tests/native/returns.py", b / "snowglob", data, "8741", "4", "20"], p)
    need(re.search(r"^ok returns", out, re.M), out)
    big = out[out.index("100 MB held"):]
    get = lambda what: float(re.search(rf"^ +{what} +([\d.]+)", big, re.M)[1])
    return {"checkout, 100 MB, ms": get("the checkout itself"), "undo, 100 MB, ms": get("the undo itself"), "first answer after a checkout, ms": get("the first answer after it")}


CASES = {f.__name__: f for f in (short, make, pg, go, output, copies, tsc, wake, search, git, pytest, server)}


def verdict(ratios):
    """Mean, interval and word for the ratios of the rounds."""
    v = [math.log(r) for r in ratios]
    n, m = len(v), st.mean(v)
    half = (T95[n - 1] if n <= len(T95) else 1.96) * st.stdev(v) / math.sqrt(n)
    a, b = math.exp(m - half), math.exp(m + half)
    return math.exp(m), a, b, "WORSE" if a > LOSS else "better" if b < 1 / LOSS else "same" if b < LOSS else "unclear"


def quiet(patience=300):
    """Whether the load falls below 0.7 within `patience` s. Right after building both trees, as the night's job does, the load of a
    machine with 4 CPUs is about 4, and its 1-minute average falls by e in a minute, so from 4 to 0.7 over an idle load of 0.3 takes
    ln(3.7 / 0.4) = 2.2 minutes, from 8 three: 120 s were too few (night run 53235206888, load 0.87 after them)."""
    end = time.time() + patience
    while os.getloadavg()[0] > 0.7:
        if time.time() > end:
            return False
        time.sleep(3)
    return True


def main():
    ap = argparse.ArgumentParser(formatter_class=argparse.RawDescriptionHelpFormatter, description=__doc__)
    ap.add_argument("--against", default=os.environ.get("SNOWGLOB_PERF_AGAINST")), ap.add_argument("--bin", nargs=2, type=Path), ap.add_argument("--rounds", type=int, default=5)
    ap.add_argument("--cases", default=",".join(CASES)), ap.add_argument("--plant", type=float, default=0), ap.add_argument("--json", type=Path)
    ap.add_argument("--off")
    a = ap.parse_args()
    if a.rounds < 3:
        ap.error("fewer than 3 rounds say nothing about noise")
    if a.off and (a.plant or a.against or "=" not in a.off):
        ap.error("--off NAME=VALUE, of one tree")
    if a.off:
        old = new = a.bin[1].resolve() if a.bin else build(None)
    elif a.bin:
        old, new = (b.resolve() for b in a.bin)
    elif a.against or a.plant:
        new = build(None)
        old = build(a.against) if a.against and not a.plant else new
    else:
        print("--against REV, or SNOWGLOB_PERF_AGAINST=REV, says with what to compare: nothing was measured")
        return 77
    if a.off:
        print(f"old: with the shortcut, new: with {a.off}")
    elif a.plant:
        old = new
    elif (old / "pk").read_bytes() == (new / "pk").read_bytes():
        print("NOTE: both sides are the same program")
    if not quiet():
        print(f"the machine is busy (load {os.getloadavg()[0]}): no numbers")
        return 77
    rows, wrong, missing = {}, [], {}
    began = time.time()
    for r in range(a.rounds):
        for case in a.cases.split(","):
            got = {}
            for side in ("old", "new") if r % 2 == 0 else ("new", "old"):
                name, value = (a.off or "PERF_GATE=1").split("=", 1)
                os.environ.pop(name, None)
                if side == "new":
                    os.environ[name] = value
                try:
                    got[side] = CASES[case](old if side == "old" else new, a.plant if side == "new" else 0)
                except Missing as e:
                    missing[case] = str(e)
                except ValueError as e:
                    wrong.append(f"round {r + 1}, {case}, {side}: {e}")
            for k in got.get("old", {}).keys() & got.get("new", {}).keys():
                rows.setdefault(k, []).append((got["old"][k], got["new"][k]))
    print(f"native engine, {os.cpu_count()} cores, {a.rounds} rounds in {time.time() - began:.0f} s, load {os.getloadavg()[0]:.2f} at the end\n")
    print(f"| {'':36} | {'old':>9} | {'new':>9} | {'new/old':>7} | {'95% interval':14} | |\n|---|--:|--:|--:|---|---|")
    said = {}
    for k, v in rows.items():
        if len(v) < 3:
            missing[k] = f"only {len(v)} rounds"
            continue
        m, lo, hi, word = verdict([n / o for o, n in v])
        said[k] = word
        print(f"| {k:36} | {st.median(o for o, _ in v):9,.1f} | {st.median(n for _, n in v):9,.1f} | {m:7.3f} | {lo:.3f} to {hi:.3f} | {word} |")
    print("\nMedians of the rounds; the ratio is the mean of the rounds' ratios.")
    for w in wrong:
        print("WRONG:", w)
    for k, w in missing.items():
        print(f"SKIPPED: {k}: {w}")
    if a.json:
        a.json.write_text(json.dumps({"rounds": rows, "said": said, "wrong": wrong, "missing": missing}, indent=1) + "\n")
    words = list(said.values())
    if a.plant:
        print(f"planted {a.plant:g}%: found in {words.count('WORSE')} of {len(words)}, unclear in {words.count('unclear')}")
        return 1 if wrong or "same" in words or "better" in words else 77 if missing or not words or "unclear" in words else 0
    return 1 if wrong or "WORSE" in words else 77 if missing or not words else 0


if __name__ == "__main__":
    sys.exit(main())
