#!/usr/bin/env python3
"""wake.py --root ROOTFS --data CLUSTER [--bin postgres] [--conf FILE] [-c k=v ...]

Boots a copy of a prepared cluster under qemu-riscv64 + motecount on ONE host CPU, waits until it is quiet
(= the state snowglob would seal and put to sleep) and measures what one client action costs, phase by phase."""
import argparse, collections, json, os, re, shutil, signal, subprocess, sys, time
here = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [here, here + "/../acceptance"]
import mc, pgwire

# RV64GC exactly, as snowglob implements it. The qemu default also has Zba/Zbb/... and OpenSSL would use them.
RV64GC = "rv64i,m=on,a=on,f=on,d=on,c=on,zicsr=on,zifencei=on"
PAGE_NS, SYSCALL_NS, SWITCH_NS, SLOWDOWN = 200, 50, 300, 2.5


class Server:
    def __init__(self, root, data, binary="/usr/local/bin/postgres", conf=None, opts=(), port=5497, flags=3, cpu="3", marks="/opt/qemu/marks", env=()):
        self.root, self.port = root, port
        self.data = f"{root}/lab{port}"
        shutil.rmtree(self.data, ignore_errors=True)
        subprocess.run(["cp", "-a", data, self.data], check=True)
        self.shared = f"{root}/dev/shm/mc{port}"
        self.c = mc.Counter(self.shared, create=True, flags=flags)
        self.marks = mc.marks(root + marks)
        args = ["-D", f"/lab{port}", "-p", str(port), "-c", "unix_socket_directories=", "-c", "listen_addresses=127.0.0.1"]
        if conf:
            shutil.copy(conf, self.data + "/lab.conf")
            with open(self.data + "/postgresql.conf", "a") as f:
                f.write("\ninclude 'lab.conf'\n")
        for o in opts:
            args += ["-c", o]
        e = {"PATH": "/usr/local/bin:/usr/bin:/bin", "LANG": "en_US.utf8", "QEMU_CPU": RV64GC, **dict(x.split("=", 1) for x in env),
             "QEMU_PLUGIN": f"/opt/qemu/motecount.so,out=/dev/shm/mc{port},marks={marks}"}
        self.log = open(f"{self.data}.log", "w")
        self.p = subprocess.Popen(["taskset", "-c", cpu, "chrt", "-b", "0", "/usr/sbin/chroot", "--userspec=70:70", root, binary, *args], env=e, stdout=self.log, stderr=self.log)
        for _ in range(600):
            if "ready to accept" in open(self.log.name).read(): break
            if self.p.poll() is not None: sys.exit(open(self.log.name).read()[-2000:])
            time.sleep(0.05)
        self.quiet()
        self.maps()

    def maps(self):
        self.regions = []
        for l in open(f"/proc/{self.p.pid}/maps"):
            a, perm, *_ = l.split()
            lo, hi = (int(x, 16) for x in a.split("-"))
            self.regions.append((lo, hi, perm, l.split()[-1] if len(l.split()) > 5 else ""))

    def total(self):
        return sum(n for _, n, _ in self.c.slots().values())

    def quiet(self, still=0.15, limit=30):
        end, last, t = time.time() + limit, -1, time.time()
        while time.time() < end:
            n = self.total()
            if n != last: last, t = n, time.time()
            elif time.time() - t >= still: return
            time.sleep(0.01)

    def region(self, page):
        va = page << 12
        for lo, hi, perm, name in self.regions:
            if lo <= va < hi:
                if perm[3] == "s": return "shared memory"
                if "ld-musl" in name: return "musl"
                if name.endswith("/postgres"): return "postgres image"
                if ".so" in name: return "libraries"
                return "private anon"
        return "private anon"

    def phase(self, name, fn):
        """Run fn (a client action); measure until the last byte the client needed had been sent."""
        if self.settle and "connect+" in name:
            time.sleep(self.settle)
            self.learn()
        self.quiet()
        before = self.c.slots()
        start = self.c.nevents
        self.c.epoch += 1
        epoch = self.c.epoch
        t = time.perf_counter()
        out = fn()
        ms = (time.perf_counter() - t) * 1e3
        end_seen = self.c.nevents
        self.quiet()
        evs = list(self.c.events(start))
        self.maps_children()
        cut = end_seen - start
        while cut and not (evs[cut - 1].type == mc.RET and evs[cut - 1].a == 206): cut -= 1
        return out, Phase(self, name, evs, cut or len(evs), before, epoch, ms)

    def maps_children(self): pass

    def role(self, slot, evs):
        for e in evs:
            if e.slot == slot and e.type == mc.MARK and self.marks[e.a].endswith("Main"): return self.marks[e.a][:-4]
        return self.known.get(slot, f"slot{slot}")
    known, settle = {}, 0

    def learn(self):
        """slot -> role, from every mark so far"""
        self.known = {0: "Postmaster"}
        for e in self.c.events():
            if e.type == mc.MARK and self.marks[e.a].endswith("Main") and self.marks[e.a] not in ("PostgresMain", "PostmasterMain"): self.known[e.slot] = self.marks[e.a][:-4]

    def stop(self, sig=signal.SIGINT):
        pid = int(open(self.data + "/postmaster.pid").readline()) if os.path.exists(self.data + "/postmaster.pid") else self.p.pid
        os.kill(pid, sig)
        self.p.wait()
        os.unlink(self.shared)


class Phase:
    """Costs up to the answer (`cut`), plus what the machine still does before it is quiet again."""
    def __init__(self, srv, name, evs, cut, before, epoch, ms):
        self.srv, self.name, self.evs, self.cut, self.epoch, self.ms = srv, name, evs, cut, epoch, ms
        self.answer = self.cost(evs[:cut], before)
        self.whole = self.cost(evs, before, srv.c.slots())
        self.before = before

    def cost(self, evs, before, after=None):
        r = dict(insns=0, syscalls=0, switches=0, dirty=0, touched=0, forks=0)
        last, prev, regions, seen_w, seen_r = {}, None, collections.Counter(), set(), set()
        by, calls = collections.Counter(), collections.Counter()
        for e in evs:
            last[e.slot] = e.icount
            if e.type in (mc.SYS, mc.RET):
                if e.type == mc.SYS: r["syscalls"] += 1; calls[e.a] += 1
                if prev is not None and prev != e.slot: r["switches"] += 1
                prev = e.slot
            elif e.type == mc.FORK: r["forks"] += 1
            elif e.type in (mc.READ, mc.WRITE, mc.EXEC):
                reg = self.srv.region(e.a)
                key = e.a if reg == "shared memory" else (e.slot, e.a)
                if e.type == mc.WRITE and key not in seen_w:
                    seen_w.add(key); regions[reg] += 1; r["dirty"] += 1
                seen_r.add((e.slot, e.a))
        r["touched"] = len(seen_r)
        for s, ic in last.items():
            n = (after[s][1] if after else ic) - (before[s][1] if s in before else 0)
            by[s] += n; r["insns"] += n
        r["by"], r["regions"], r["calls"] = dict(by), dict(regions), dict(calls)
        return r


def bound(r, native_ns_per_insn):
    """Lower bound in us: pages, syscalls, switches and CPU, with DESIGN.md's prices."""
    parts = dict(pages=r["dirty"] * PAGE_NS / 1e3, syscalls=r["syscalls"] * SYSCALL_NS / 1e3, switches=r["switches"] * SWITCH_NS / 1e3,
                 cpu=r["insns"] * native_ns_per_insn * SLOWDOWN / 1e3)
    return sum(parts.values()), parts


def scenarios(s, scram_user="postgres"):
    """The standard sequence. The first connection after start is `first`; later ones find warm shared buffers."""
    port, out = s.port, []
    def add(name, fn):
        v, p = s.phase(name, fn); out.append(p); return v
    q = lambda c, sql: c.query(sql)
    def connect(user, **kw): return pgwire.Conn(port=port, user=user, password="secret", database="postgres", timeout=120, **kw)
    def full(user):
        c = connect(user); assert c.query("SELECT 1").rows == [[b"1"]]; return c
    c = add("first connect+auth(trust)+SELECT 1", lambda: full("trusty"))
    add("disconnect", lambda: c.close())
    c = add("connect+auth(trust)", lambda: connect("trusty"))
    add("SELECT 1, new backend", lambda: q(c, "SELECT 1"))
    add("SELECT 1, warm backend", lambda: q(c, "SELECT 1"))
    c.close()
    c = add("connect+auth(trust)+SELECT 1", lambda: full("trusty"))
    add("disconnect (steady state)", lambda: c.close())
    c = add("connect+auth(scram)+SELECT 1", lambda: full(scram_user))
    for i in range(3): q(c, f"UPDATE kv SET v=v+1 WHERE id={i+5}"); q(c, "SELECT v FROM kv WHERE id=77")
    add("SELECT 1, warm backend (2)", lambda: q(c, "SELECT 1"))
    add("SELECT by primary key, warm", lambda: q(c, "SELECT v FROM kv WHERE id=78"))
    add("UPDATE one row + commit, warm", lambda: q(c, "UPDATE kv SET v=v+1 WHERE id=9"))
    c.close()
    return out


class Symbols:
    """Function names for guest addresses, from the ELF files mapped by the postmaster."""
    def __init__(self, srv):
        import bisect
        self.bisect, self.tab, base = bisect, [], {}
        for lo, hi, perm, name in srv.regions:
            if name.startswith("/") and ".so" in name or name.endswith("/postgres"):
                base.setdefault(name, lo)
        for name, lo in base.items():
            f = name if os.path.exists(name) else srv.root + name
            for dyn in ([], ["-D"]):
                o = subprocess.run(["riscv64-linux-gnu-nm", "--defined-only", *dyn, f], capture_output=True, text=True).stdout
                for l in o.splitlines():
                    va, k, sym = (l.split() + [""])[:3] if len(l.split()) >= 3 else (0, "", "")
                    if k in "tTwWi" and k and not sym.startswith("$"): self.tab.append((lo + int(va, 16), sym.split("@")[0], os.path.basename(name)))
                if o: break
        self.tab.sort()
        self.keys = [t[0] for t in self.tab]

    def __call__(self, pc):
        i = self.bisect.bisect_right(self.keys, pc) - 1
        return self.tab[i][1:] if i >= 0 else ("?", "?")


def explain(p, sym, top=25):
    """Where the instructions of a phase went: marks along the way, then self time by function."""
    srv = p.srv
    print(f"\n### {p.name}\n\n| process | at (k insns) | event |\n|---|--:|---|")
    base = {k: v[1] for k, v in p.before.items()}
    shown = collections.Counter()
    for e in p.evs:
        if e.type == mc.MARK:
            n = srv.marks[e.a]; shown[n, e.slot] += 1
            if shown[n, e.slot] <= 3 and n not in ("XLogInsert", "MemoryContextDelete"): print(f"| {srv.known.get(e.slot, e.slot)} | {(e.icount - base.get(e.slot, 0))/1e3:.0f} | {n} |")
    tot, lib = collections.Counter(), collections.Counter()
    for (slot, pc), n in srv.c.profile(p.epoch).items():
        f, l = sym(pc); tot[(f, l)] += n; lib[l] += n
    a = sum(tot.values()) or 1
    print("\nBy file (whole phase): " + ", ".join(f"{l} {n/a:.0%}" for l, n in lib.most_common(6)))
    print("\n| self k insns | % | function | file |\n|--:|--:|---|---|")
    for (f, l), n in tot.most_common(top): print(f"| {n/1e3:.0f} | {n/a:.1%} | {f} | {l} |")


def show(phases, nsi, md=True):
    print("| phase | insns (k) | syscalls | switches | forks | pages dirtied | pages touched | bound us | = pages + syscalls + switches + cpu | after the answer: insns (k) / syscalls / dirtied |\n|---|--:|--:|--:|--:|--:|--:|--:|---|---|")
    for p in phases:
        a, w = p.answer, p.whole
        b, d = bound(a, nsi)
        print(f"| {p.name} | {a['insns']/1e3:.0f} | {a['syscalls']} | {a['switches']} | {a['forks']} | {a['dirty']} | {a['touched']} | {b:.0f} | "
              f"{d['pages']:.0f} + {d['syscalls']:.0f} + {d['switches']:.0f} + {d['cpu']:.0f} | {(w['insns']-a['insns'])/1e3:.0f} / {w['syscalls']-a['syscalls']} / {w['dirty']-a['dirty']} |")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", required=True); ap.add_argument("--data", required=True)
    ap.add_argument("--bin", default="/usr/local/bin/postgres"); ap.add_argument("--marks", default="/opt/qemu/marks")
    ap.add_argument("--conf"); ap.add_argument("-c", action="append", default=[], dest="opts")
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--settle", type=float, default=0, help="seconds to wait before each connection (spare backends are replaced after 1 s)")
    ap.add_argument("--port", type=int, default=5497); ap.add_argument("--cpu", default="3")
    ap.add_argument("--ns-per-insn", type=float, default=0.35, help="native CPU ns per riscv64 instruction (measured by native.py)")
    ap.add_argument("--profile", action="append", type=int, default=[], help="explain phase number N (from 0)")
    ap.add_argument("--json"); ap.add_argument("--detail", action="store_true")
    a = ap.parse_args()
    s = Server(a.root, a.data, a.bin, a.conf, a.opts, a.port, flags=7 if a.profile else 3, cpu=a.cpu, marks=a.marks, env=a.env)
    s.settle = a.settle
    try:
        ph = scenarios(s)
        s.learn()
        show(ph, a.ns_per_insn)
        if a.detail:
            for p in ph:
                print(f"\n**{p.name}**: dirtied by region {p.answer['regions']}; instructions by process " +
                      str({s.known.get(k, k): v for k, v in p.answer['by'].items()}))
        if a.profile:
            sym = Symbols(s)
            for n in a.profile: explain(ph[n], sym)
        if a.json:
            json.dump([dict(name=p.name, ms=p.ms, answer=p.answer, whole=p.whole) for p in ph], open(a.json, "w"))
    finally:
        s.stop()


if __name__ == "__main__":
    main()
