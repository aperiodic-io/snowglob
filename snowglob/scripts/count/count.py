#!/usr/bin/env python3
"""Instructions instead of time: the same programs under two builds of `pk`, counted by the processor.

  count.py OLD NEW ROOT        OLD and NEW are directories with a built `pk`, ROOT the folder of the machine (the container xcc's
                               root, arch/faults/roots.sh xcc). Compares every case, exits 1 if one costs more on NEW.
  --rounds N (3)               each round runs every case on both sides; who begins alternates (counts.yml: 5)
  --limit P (2)                WORSE above P percent more instructions, better below P percent fewer
  --cases a,b                  only these: short compile search pipe
  --same                       OLD and NEW are the same program (CI says so): every verdict but "same" is noise, is called so, and
                               fails nothing; only a wrong answer does
  count.py rule-test           the verdicts of the rule on numbers measured on the runners, and at its edges; no counters needed
  count.py self-test           the counter itself: a loop counted directly, and the same loop in a process that outlives the program
                               it was started by, must come out alike (count.c waits for it); no pk needed
  count.py plant TREE          the control: puts a loop into the dispatch of every system call of TREE (a checkout's snowglob folder), so
                               that a NEW built from it must be WORSE in every case that makes system calls

Counted are the instructions in user space of `pk` and of every process and thread it starts, the guest's own included, from exec to
the end (scripts/count/count.c, which needs hardware counters and perf_event_paranoid <= 2: CI's runners have both). Counts don't
depend on how busy the machine is, so a round needs no quiet machine and 3 rounds are enough where time needs 5 and more. What they
don't see: time spent waiting (locks, sleeps, the disk), the host kernel's share (system calls, page faults, signals that pk causes:
a change that trades instructions of ours for system calls can read as better), and the cost of an instruction (a cache that misses
more often costs time at the same count). The timed scripts/perf-gate.sh keeps watching those, at night.

Of the rounds of a side the smallest count is taken: what varies is added work (a retry, a thread that runs once more), not taken
away. The ratio of the medians is shown next to it, so that a smallest count that was lucky on one side shows. The spread of a side is
how far its rounds lie apart (max - min, of min). The ratio, widened by the larger spread both ways, must lie wholly above the limit
for WORSE, wholly below it for better, and wholly within it for same; otherwise the case is "unclear": nothing is decided, which is
never success. Until 28 December 2026 a spread above half the limit was unclear whatever the ratio: on the runners pipe's rounds are
up to 1.4% apart, so half the runs with the same program on both sides, and the control at 40% more, came out unclear
(`count.py rule-test` has those numbers). Every count is printed ("rounds CASE: ...").
Every program's answer is checked; a wrong one fails. Exit status: 1 for WORSE or a wrong answer, 77 if a case is unclear or could
not be counted, 0 only if every case was counted and is same or better.
"""
import argparse, os, re, statistics, subprocess, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
COUNT = HERE / "count"


def sh_case(script, cpus, want):
    def case(pk, root):
        return [str(pk), "run", str(root), str(cpus), "--", "sh", "-c", script], want
    return case


# Each case: (pk, root) -> (command, a regular expression its output must match).
CASES = {
    # Starting programs: fork, exec, loading, the end of a process.
    "short": sh_case("i=0; while [ $i -lt 300 ]; do /bin/true || exit 1; i=$((i+1)); done; echo made $i", 1, r"^made 300$"),
    # The compiler: memory, files, one process that computes.
    "compile": sh_case(
        "cd /tmp; i=0; { while [ $i -lt 150 ]; do echo \"int f$i(int n){int t=0;for(int k=0;k<n;k++)t+=k*$i^(t>>3);return t;}\"; i=$((i+1)); done; "
        "echo 'int main(void){return f7(3)==0;}'; } > c.c; gcc -O1 -o c c.c && ./c; echo made $?",
        1,
        r"^made 0$",
    ),
    # Many small files: open, stat, read, the directory cache.
    "search": sh_case("for i in 1 2; do grep -rl 'define _POSIX' /usr/include | sort | md5sum; done | uniq | wc -l", 1, r"^1$"),
    # Two processes on two cores and a pipe between them: waking up, copying, futexes.
    "pipe": sh_case("yes abcdefgh | head -n 300000 | wc -l", 2, r"^300000$"),
}


def counted(cmd, want):
    """Instructions, or the reason there are none. Wrong output raises ValueError."""
    p = subprocess.run([str(COUNT), *cmd], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, errors="replace", timeout=600,
                       env={**os.environ, "PK_SECS": "300"})
    if p.returncode == 125:
        return None, p.stderr.strip()[-300:]
    n = re.findall(r"^instructions (\d+)$", p.stderr, re.M)
    if p.returncode or not n or not re.search(want, p.stdout, re.M):
        raise ValueError(f"exit {p.returncode}, output {p.stdout.strip()[-300:]!r}, {p.stderr.strip()[-300:]!r}")
    return int(n[-1]), ""


PLANT = "    // The control of scripts/count: work that every system call pays.\n    for i in 0..3000u64 {\n        std::hint::black_box(i);\n    }\n"


def plant(tree):
    """Into the one function `pub fn dispatch(&mut self, nr: u64` under TREE/crates, wherever it has moved. None or more than one:
    77, the control can't be put in. That the build changed is checked by the workflow (the two programs must differ)."""
    sig = re.compile(r"^(\s*)pub fn dispatch\(&mut self, nr: u64[^\n]*\{\n", re.M)
    hits = [(f, m) for f in sorted(Path(tree, "crates").rglob("*.rs")) for m in sig.finditer(f.read_text())]
    if len(hits) != 1:
        print(f"count.py plant: {len(hits)} functions `pub fn dispatch(&mut self, nr: u64` under crates/, not one: no control", file=sys.stderr)
        return 77
    f, m = hits[0]
    s = f.read_text()
    f.write_text(s[: m.end()] + PLANT + s[m.end():])
    print(f"planted into {f}")
    return 0


LOOP = "i=0; while [ $i -lt 300000 ]; do i=$((i+1)); done"


def self_test():
    """The same loop, once in the program and once in a process that the program leaves behind."""
    got = []
    for script in (LOOP, f"({LOOP}) & exit 0"):
        n, why = counted(["sh", "-c", script], r"")
        if n is None:
            print(f"self-test: not counted: {why}")
            return 77
        got.append(n)
    q = got[1] / got[0]
    print(f"self-test: loop {got[0]:,}, the same loop left behind {got[1]:,}, ratio {q:.4f}")
    return 0 if 0.9 < q < 1.1 else 1


def judge(q, spread, lim):
    """The verdict for a ratio new/old of the smallest counts, the spreads of the two sides and the limit (0.02 for 2%). The ratio is
    widened by the larger spread on both sides; a verdict stands only if all of that lies on one side of the limit, so that noise can't
    have made it."""
    lo, hi = q * (1 - max(spread)), q * (1 + max(spread))
    return "WORSE" if lo > 1 + lim else "better" if hi < 1 - lim else "same" if 1 - lim <= lo and hi <= 1 + lim else "unclear"


# (new/old, spreads of old and new, verdict): from counts.yml's runs of 28 December 2026 on the runners, and the edges of the limit.
RULE = [
    (0.9972, (0.006115, 0.010565), "same"),  # pipe, the same program on both sides (run 52260827658)
    (0.9972, (0.013639, 0.005618), "same"),  # pipe, the same program (52263201055)
    (1.0014, (0.003066, 0.004286), "same"),  # short, the same program
    (1.4037, (0.002999, 0.012779), "WORSE"),  # pipe, planted (52264590486)
    (1.0294, (0.000213, 0.000154), "WORSE"),  # compile, planted: the smallest loss the control makes
    (1.0300, (0.005, 0.005), "WORSE"),
    (1.0150, (0.010, 0.010), "unclear"),  # the noise reaches over the limit
    (1.0250, (0.010, 0.010), "unclear"),
    (0.9700, (0.001, 0.001), "better"),
    (1.0000, (0.030, 0.001), "unclear"),  # a side so noisy that it says nothing
]


def rule_test():
    bad = [(q, s, want, judge(q, s, 0.02)) for q, s, want in RULE if judge(q, s, 0.02) != want]
    for q, s, want, got in bad:
        print(f"rule-test: new/old {q}, spreads {s}: {got}, should be {want}")
    print(f"rule-test: {len(RULE) - len(bad)} of {len(RULE)} as they should be")
    return 1 if bad else 0


def build():
    if not COUNT.exists():
        subprocess.run(["cc", "-O2", "-Wall", "-o", str(COUNT), str(HERE / "count.c")], check=True)


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "plant":
        return plant(sys.argv[2])
    if len(sys.argv) == 2 and sys.argv[1] == "rule-test":
        return rule_test()
    if len(sys.argv) == 2 and sys.argv[1] == "self-test":
        build()
        return self_test()
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("old", type=Path), ap.add_argument("new", type=Path), ap.add_argument("root", type=Path)
    ap.add_argument("--rounds", type=int, default=3), ap.add_argument("--limit", type=float, default=2.0)
    ap.add_argument("--cases", default=",".join(CASES)), ap.add_argument("--same", action="store_true")
    a = ap.parse_args()
    build()
    cases = a.cases.split(",")
    for c in cases:
        if c not in CASES:
            sys.exit(f"no case {c}: {', '.join(CASES)}")
    got = {c: {"old": [], "new": []} for c in cases}
    status, missing, wrong = 0, 0, 0
    for r in range(a.rounds):
        for c in cases:
            if got[c] is None:
                continue
            for side in (("old", "new") if r % 2 == 0 else ("new", "old")):
                pk = (a.old if side == "old" else a.new) / "pk"
                try:
                    n, why = counted(*CASES[c](pk, a.root))
                except (ValueError, subprocess.TimeoutExpired) as e:
                    print(f"{c}: WRONG on {side}: {e}")
                    status, wrong, got[c] = 1, 1, None
                    break
                if n is None:
                    print(f"{c}: not counted: {why}")
                    missing, got[c] = missing + 1, None
                    break
                got[c][side].append(n)
    lim = a.limit / 100
    print(f"{'case':10} {'old':>15} {'new':>15} {'new/old':>9} {'medians':>9}  spread old, new   ({a.rounds} rounds, the smallest count of each side)")
    for c in cases:
        if got[c] is None:
            continue
        o, n = min(got[c]["old"]), min(got[c]["new"])
        mq = statistics.median(got[c]["new"]) / statistics.median(got[c]["old"])
        spread = [(max(v) - min(v)) / min(v) for v in (got[c]["old"], got[c]["new"])]
        q = n / o
        verdict = judge(q, spread, lim)
        if verdict == "WORSE":
            status = 1
        elif verdict == "unclear":
            missing += 1
        note = "  (both sides are the same program: this is noise)" if a.same and verdict != "same" else ""
        print(f"{c:10} {o:>15,} {n:>15,} {q:>9.4f} {mq:>9.4f}  {spread[0]:.4%}, {spread[1]:.4%}  {verdict}{note}")
    # Every count, smallest first, so that what a rule of the spread would say can be worked out from the log.
    for c in cases:
        if got[c] is not None:
            print(f"rounds {c}: old {sorted(got[c]['old'])}, new {sorted(got[c]['new'])}")
    # The same program can't cost more: what differs is noise, and only a wrong answer counts.
    if a.same:
        return wrong
    return status or (77 if missing else 0)


if __name__ == "__main__":
    sys.exit(main())
