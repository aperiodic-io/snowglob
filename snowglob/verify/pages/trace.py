#!/usr/bin/env python3
"""Has the model go the way of a real run (Trace.tla).

  trace.py FILE [--pages N] [--sections N] [--show]     FILE: what PK_PAGES=FILE wrote (crates/flurry/src/trace.rs), of a hostile build of pk

First, for all pages and the whole run and without the model: does anybody remember an old place? Then the model, for the first N
sections in which something happened to pages. Of the pages that hold private memory without a file all the time and are never moved, the N with the most changes are followed, in
the first process and all that come from it by fork. Exit status 0: accepted. 1: the model can't do what the code did, or a
line is unknown. 77: no TLC.
"""
import importlib.util
import re
import shutil
import subprocess
import sys
import tempfile
import time
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("run", HERE / "run.py")
run = importlib.util.module_from_spec(spec)
sys.dont_write_bytecode = True
spec.loader.exec_module(run)
NO = (-1, False)
# Where the lines have names of address spaces.
NAMES = {a: (2,) for a in "BCMVWZkx"} | {"K": (2, 3)}


def sections(path, most):
    """The lines, up to the end of that many sections in which something happened to pages."""
    n, out, busy, first, had = 0, [], False, {}, set()
    for line in open(path):
        e = line.split()
        e = [int(e[0]), e[1], *(int(x) if x.isdigit() else x for x in e[2:])]
        # An address space gets another name with its first process (`Slots::bind`). Here it keeps the one that it was made with: a child
        # that is lost with its old name never ends for the model, and its parent's pages stay shared there.
        if e[1] == "n":
            if e[2] in had:
                raise SystemExit(f"WRONG an address space that had a process gets another name; not in the model: {line.strip()}")
            first[e[3]] = first.get(e[2], e[2])
            continue
        if e[1] == "c":
            raise SystemExit(f"WRONG two machines divide an address space; not in the model: {line.strip()}")
        if e[1] in "BK":              # A process of its own, or a child.
            had.add(e[2])
        for i in NAMES.get(e[1], ()):
            e[i] = first.get(e[i], e[i])
        out.append(e)
        busy |= e[1] in "WPFUMKZ"
        if e[1] == "N":
            n, busy = n + busy, False
            if n >= most:
                break
    return out


def family(ev):
    """The address spaces that come from the first one by fork, the first being that in which most happens."""
    n = Counter(e[2] for e in ev if e[1] == "W")
    up = {e[3]: e[2] for e in ev if e[1] == "K"}
    s = n.most_common(1)[0][0]
    while s in up:
        s = up[s]
    mine = {s}
    for e in ev:
        if e[1] == "K" and e[2] in mine:
            mine.add(e[3])
    return s, mine


def choose(ev, mine, count):
    """The pages that were written most often after our kernel had read them: there it can remember an old place."""
    n, bad, where, read = Counter(), [], {}, set()
    for e in ev:
        if e[1] == "B":
            where[e[3]] = e[2]
        elif e[1] == "F" and where.get(e[2]) in mine:
            read.add((where[e[2]], e[3]))
        elif e[1] == "K" and e[2] in mine:
            n.update(p for s, p in read if s == e[2])
        if e[1] == "W" and e[2] in mine:
            n[e[3]] += 1 + 20 * ((e[2], e[3]) in read)
            read.discard((e[2], e[3]))
            if e[5] == "f":
                bad.append((e[3], e[3] + 1))
        elif e[1] == "x" and e[2] in mine:
            bad.append((e[3], e[4]))
        elif e[1] == "V" and e[2] in mine:
            bad += [(e[3], e[3] + e[5]), (e[4], e[4] + e[5])]
    good = [p for p, _ in n.most_common() if not any(a <= p < b for a, b in bad)]
    return good[:count]


def remembers(ev):
    """Without the model, for all pages of all spaces: at the end of each section, does what our kernel remembers of the space it
    was in agree with the page map? Section, page and what differs."""
    where, here, own, conf, maps, bad, n, dirty = {}, {}, defaultdict(dict), defaultdict(dict), defaultdict(dict), [], 0, False
    for c, a, *x in ev:
        if a == "B":
            for k in [k for k, v in where.items() if v == x[0]]:
                del where[k]
            where[x[1]] = x[0]
        elif a == "C":
            here[c] = x[0]
        elif a == "W":
            maps[x[0]][x[1]], dirty = x[2], True
        elif a == "K":
            maps[x[1]] = dict(maps[x[0]])
        elif a == "M":
            for p in [p for p in maps[x[0]] if x[1] <= p < x[2]]:
                del maps[x[0]][p]
        elif a == "V":
            d = maps[x[0]]
            d.update({p - x[1] + x[2]: d.pop(p) for p in list(d) if x[1] <= p < x[1] + x[3]})
        elif a == "Z":
            for d in (maps, own, conf):
                d.pop(x[0], None)
        elif a == "N":
            n += 1
            s = here.get(c)
            if dirty and s in maps:
                for name, d in (("our kernel", own[s]), ("the confined process", conf[s])):
                    bad += [(n, s, p, name, f, maps[s][p]) for p, f in d.items() if maps[s].get(p, f) != f]
            dirty = False
        elif a in "FPIUJEX":
            s = where.get(x[0])
            d = (own if a in "FIJ" else conf)[s]
            if a in "FP":
                if a == "F":          # One place for 64 pages, see `TLB_SIZE`.
                    for q in [q for q in d if q % 64 == x[1] % 64]:
                        del d[q]
                d[x[1]] = x[2]
            elif a in "JEX":
                d.clear()
            else:
                for p in [p for p in d if x[1] <= p < (x[2] if a == "U" else x[1] + 1)]:
                    del d[p]
    return n, bad


class Names:
    """Small numbers for what comes and goes."""

    def __init__(self, first=1):
        self.of, self.free, self.next, self.first = {}, [], first, first

    def get(self, x):
        if x not in self.of:
            self.of[x] = self.free.pop(0) if self.free else self.next
            self.next = max(self.next, self.of[x] + 1)
        return self.of[x]

    def drop(self, x):
        self.free.append(self.of.pop(x))


def convert(ev, first, mine, pages):
    page = {p: k + 1 for k, p in enumerate(pages)}
    spaces, frames, workers, cpus = Names(), Names(), Names(), Names()
    spaces.get(first)
    T, count = [], Counter()
    where = {}                        # address of a shadow -> stamp
    m = {first: {}}                   # what the code has: page map, shadow and own table of each space, of our pages only
    sh, tl = defaultdict(dict), defaultdict(dict)
    slots = defaultdict(dict)         # the own table is direct mapped: which page is in a slot
    here, model_cur, runs = {}, {}, {}
    alive = {first}
    pend, waits, held, entered, open_, late = {}, set(), None, None, set(), []

    def out(a, c, *rest):
        T.append((a, cpus.get(c), *rest))
        count[a] += 1

    def frame(f):
        return 0 if f == zero else frames.get(f)

    zero = next((e[2] for e in ev if e[1] == "0"), None)      # read by everybody and in no map

    def use(c, s):
        if model_cur.get(c, first) != s:
            out("use", c, spaces.get(s))
            model_cur[c] = s

    def stored(c, keys):
        for k in [k for k in pend if k in keys]:
            out("store", c, spaces.get(k[0]), page[k[1]], frame(pend.pop(k)))

    def same(c, s):
        if s in alive:
            for p in pages:
                e = [NO if x is None else (frame(x[0]), x[1]) for x in (sh[s].get(p), tl[s].get(p))]
                out("same", c, spaces.get(s), page[p], frame(m[s][p]) if p in m[s] else 0, *e)

    begin = 0
    for e in ev:
        c, a, *x = e
        if a in "st":
            if c in cpus.of:
                out("settling" if a == "s" else "settled", c)
                if a == "t":
                    # The line of a write is written after our kernel looked whether the page is shared. A CPU that gave up its frames
                    # between the two may have been too late for it, so the model has until the end of this section.
                    if held is not None and held != c:
                        late.append(T.pop())
                    open_.discard(c)
                    if runs.get(c) is None:
                        model_cur[c] = first
            continue
        if a == "L":
            held, entered, begin = c, None, len(T)
            waits.clear()
            if c in open_:            # It only looked, and kept nothing: such a section has no `settle`.
                out("settling", c)
                out("settled", c)
                model_cur[c] = first if runs.get(c) is None else model_cur.get(c, first)
            out("lock", c)
            runs[c] = None
            continue
        if held is None or c != held:
            if a == "w":              # `empty_idle`, for an idle process
                continue
            raise SystemExit(f"WRONG a line of CPU {c} while {held} holds the lock: {e}")
        if a == "N":
            stored(c, list(pend))
            T.extend(late)
            late.clear()
        if a == "C":
            stored(c, list(pend))
            s = here.get(c)
            here[c] = x[0]
            if x[0] in alive:
                use(c, x[0])
        elif a == "B":
            s, at = x
            for k in [k for k, v in where.items() if v == s]:
                del where[k]
            where[at] = s
        elif a == "D":
            pass
        elif a == "W":
            s, p, f, _ = x
            if s in alive and p in page:
                stored(c, [(s, p)])
                pend[(s, p)] = f
                m[s][p] = f
        elif a in "PF":
            s = where.get(x[0])
            _, p, f, w = x
            if a == "F" and s in alive:
                o = slots[s].get(p % 64)
                if o in page and o != p and o in tl[s]:
                    del tl[s][o]
                    out("forget", c, spaces.get(s), page[o], True, False)
                slots[s][p % 64] = p
            if s not in alive or p not in page:
                continue
            use(c, s)
            t = tl if a == "F" else sh
            if a == "F":
                out("forget", c, spaces.get(s), page[p], True, False)
                if p in sh[s] and sh[s][p][0] != f:
                    raise SystemExit(f"WRONG the confined process keeps {sh[s][p]} where our kernel sees {f}: {e}")
            wrote = pend.pop((s, p), None) == f
            out(("write" if wrote else "read") if a == "P" else ("put" if wrote else "get"), c, page[p], frame(f))
            if not w:
                out("weaken", c, spaces.get(s), page[p], a == "F", a == "P")
            t[s][p] = (f, bool(w))
        elif a in "IJURAOE":
            s = where.get(x[0])
            if s not in alive:
                continue
            t = tl if a in "IJO" else sh
            hit = [p for p in list(t[s]) if (a in "JAOE" or (p == x[1] if a == "I" else x[1] <= p < x[2]))]
            for p in hit:
                if a in "RAO":
                    t[s][p] = (t[s][p][0], False)
                else:
                    del t[s][p]
                stored(c, [(s, p)])
                out("weaken" if a in "RAO" else "forget", c, spaces.get(s), page[p], t is tl, t is sh)
            if a == "J":
                slots[s].clear()
        elif a == "X":
            s = where.pop(x[0], None)
            if s in alive and x[1]:
                raise SystemExit(f"WRONG a confined process is taken from a space that lives; not in the model: {e}")
            slots.pop(s, None)
        elif a == "M":
            if x[0] in alive:
                for p in [p for p in pages if x[1] <= p < x[2] and p in m[x[0]]]:
                    stored(c, [(x[0], p)])
                    use(c, x[0])
                    out("unmap", c, page[p])
                    # The model drops the translations with the page; ours go before or after, in the same section.
                    del m[x[0]][p]
        elif a == "K":
            s, t = x
            if s in alive:
                stored(c, list(pend))
                use(c, s)
                m[t] = dict(m[s])
                out("fork", c, spaces.get(t))
        elif a == "k":
            if x[0] in m:
                alive.add(x[0])
                out("forked", c)
        elif a == "Z":
            if x[0] in alive:
                stored(c, list(pend))
                use(c, x[0])
                same_at = here.get(c)
                out("exit", c)
                alive.discard(x[0])
                spaces.drop(x[0])
                for d in (m, sh, tl, slots):
                    d.pop(x[0], None)
                here[c] = same_at
        elif a == "G":
            entered = (where.get(x[0]), x[1])
        elif a == "w":
            if x[1]:
                waits.add(x[0])
        elif a == "N":
            stored(c, list(pend))
            s = model_cur.get(c, first)
            if len(T) > begin + 1:
                same(c, s)
            w = frozenset(waits)
            if entered and entered[0] in alive:
                use(c, entered[0])
                runs[c] = entered[1]
                out("enter", c, ("w", workers.get(entered[1])), frozenset(("w", workers.get(q)) for q in w | {entered[1]}))
            else:
                runs[c] = None
                out("rest", c, 0, frozenset(("w", workers.get(q)) for q in w))
            held = None
            open_.add(c)
        elif a not in "xV0":
            raise SystemExit(f"WRONG a line that nobody explained: {e}")
    return T, count, dict(CPU=cpus.next - 1, Space=spaces.next - 1, Frame=frames.next - 1, Worker=max(workers.next - 1, 1), Page=len(pages))


def quiet(T):
    """Leave out sections in which nothing happened and after which the CPU runs what it ran before: the model is where it was."""
    out, last, k = [], {}, 0
    while k < len(T):
        a, c = T[k][:2]
        if a == "lock" and k + 1 < len(T) and T[k + 1][0] == "enter" and T[k + 1][1] == c and last.get(c) == T[k + 1][2] and T[k + 1][3] == {T[k + 1][2]}:
            j = k + 2
            tail = []
            while j < len(T) and len(tail) < 2:
                if T[j][1] == c:
                    tail.append(j)
                j += 1
            if len(tail) == 2 and T[tail[0]][0] == "settling" and T[tail[1]][0] == "settled" and tail[1] == k + 3:
                k += 4
                continue
        if a == "enter":
            last[c] = T[k][2]
        elif a == "rest":
            last[c] = None
        out.append(T[k])
        k += 1
    return out


def tla(x):
    if isinstance(x, bool):
        return "TRUE" if x else "FALSE"
    if isinstance(x, frozenset):
        return "{" + ", ".join(sorted(map(tla, x))) + "}"
    if isinstance(x, tuple) and x and x[0] == "w":
        return str(x[1])
    if isinstance(x, tuple) and len(x) == 2 and isinstance(x[1], bool):
        return f"[f |-> {x[0]}, w |-> {tla(x[1])}]"
    if isinstance(x, tuple):
        return "<<" + ", ".join(map(tla, x)) + ">>"
    return f'"{x}"' if isinstance(x, str) else str(x)


def check(T, size, limit):
    node = size["Space"] + size["CPU"] * 2 + 2
    cfg = "SPECIFICATION TSpec\nCONSTANTS\n" + "".join(f"  {k} = {{{', '.join(map(str, range(1, n + 1)))}}}\n" for k, n in (size | {"Node": node}).items()) \
        + "  Machine = {1}\n  Val = {0}\n  Faults = {}\n  Steps = 1000000\n  Queue = 1\n  Marks = FALSE\n  More = {}\nCHECK_DEADLOCK FALSE\n" \
        + f"CONSTRAINT Reached\nPOSTCONDITION Report\nINVARIANTS NotDone {run.HOLD}\n"
    with tempfile.TemporaryDirectory(prefix="trace.") as d:
        for f in ("Pages.tla", "Trace.tla"):
            shutil.copy(HERE / f, d)
        (Path(d) / "TraceData.tla").write_text("---- MODULE TraceData ----\nEXTENDS Integers, Sequences\nT == <<\n" + ",\n".join(map(tla, T)) + "\n>>\n====\n")
        (Path(d) / "Trace.cfg").write_text(cfg)
        cmd = ["java", "-Xmx4g", "-Xss64m", "-XX:+UseParallelGC", "-cp", f"{run.TOOLS}/tlc/classes:{run.TOOLS}/tlc/lib/*", "tlc2.TLC", "-nowarning", "-noGenerateSpecTE",
               "-difftrace", "-metadir", d + "/meta", "-workers", "1", "-config", "Trace.cfg", "Trace.tla"]
        try:
            return subprocess.run(cmd, cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=limit).stdout
        except subprocess.TimeoutExpired as e:
            return (e.stdout or b"").decode() + "\nTIMEOUT"


def main():
    a = sys.argv[1:]
    opt = {k: int(a[a.index(k) + 1]) if k in a else v for k, v in {"--pages": 4, "--sections": 600, "--limit": 900}.items()}
    if not shutil.which("java") or not (run.TOOLS / "tlc/classes/tlc2/TLC.class").exists():
        print("skipped: Java or TLC is missing, see verify/tools.sh")
        return 77
    n, old = remembers(sections(a[0], 1 << 60))
    ev = sections(a[0], opt["--sections"])
    first, mine = family(ev)
    print(f"{'WRONG' if old else 'ok   '} after {n} sections: {len({o[1:3] for o in old})} pages of which somebody remembers an old place" + "".join(f"\n  section {o[0]}, page {o[2]:x}: {o[3]} has {o[4]}, the page map {o[5]}" for o in old[:3]))
    pages = [p for p in dict.fromkeys(o[2] for o in old if o[1] in mine)] + choose(ev, mine, opt["--pages"])
    pages = list(dict.fromkeys(pages))[:opt["--pages"]]
    T, count, size = convert(ev, first, mine, pages)
    whole = len(T)
    T = quiet(T)
    print(f"{len(ev)} lines, {len(mine)} address spaces, {len(pages)} pages; {len(T)} steps of {whole}; {dict(count)}; {size}", flush=True)
    t = time.time()
    text = check(T, size, opt["--limit"])
    if "Invariant NotDone is violated" in text:
        print(f"ok    the model went the same way, {time.time() - t:.0f} s")
        return bool(old)
    if "--show" in a:
        print(text)
    bad = re.search(r"Invariant (\w+) is violated", text)
    at = re.search(r'"furthest",\s*(\d+)', text)
    if not bad and not at:
        # No verdict: TLC didn't run to an end. A control must not take this for "found", so the word WRONG isn't in it.
        print(f"BROKEN, nothing was compared: {text[-1500:].replace('WRONG', '')}")
        return 2
    print(f"WRONG {bad[0] if bad else 'the model cannot take the next step'}")
    if at:
        # The model may have stopped at any of the steps before, so the last ones are shown.
        for k in range(max(int(at[1]) - 12, 0), min(int(at[1]), len(T))):
            print(f"  {k + 1}: {tla(T[k])}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
