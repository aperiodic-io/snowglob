#!/usr/bin/env python3
"""Turn the logs of `smoke.py --tasks --trace DIR` and `smoke.py --tasks --cpu max --isa FILE` into the demand matrix.

usage: demand.py TRACES [--isa FILE] [--mote MOTE.json] [--dispatch dispatch.rs] --out PREFIX

Writes PREFIX.json (features with counts per software, and how mote treats them), PREFIX.csv (feature x software) and
ranking.csv (the groups of features.toml that mote lacks). "mote" is
  yes      works, or fails in the same way under qemu-user on the reference host (probe.tsv)
  partial  a stub: always the same number or error
  no       missing
  ?        not checked
"""
import argparse, collections, csv, json, pathlib, re, tomllib

HERE = pathlib.Path(__file__).resolve().parent
# qemu 8.2 has no names for these in its log
UNNAMED = {258: "riscv_hwprobe", 287: "pwritev2", 286: "preadv2", 293: "rseq", 425: "io_uring_setup", 426: "io_uring_enter",
           427: "io_uring_register", 435: "clone3", 436: "close_range", 437: "openat2", 439: "faccessat2", 441: "epoll_pwait2",
           452: "fchmodat2", 278: "getrandom", 259: "riscv_flush_icache", 283: "membarrier", 434: "pidfd_open", 438: "pidfd_getfd",
           424: "pidfd_send_signal", 279: "memfd_create", 444: "landlock_create_ruleset", 26: "inotify_init1", 27: "inotify_add_watch",
           28: "inotify_rm_watch", 277: "seccomp", 280: "bpf", 282: "userfaultfd", 276: "renameat2", 285: "copy_file_range",
           236: "get_mempolicy", 235: "mbind", 237: "set_mempolicy", 288: "pkey_mprotect", 289: "pkey_alloc", 332: "statx"}
SOCKOPT = {(1, 2): "SO_REUSEADDR", (1, 3): "SO_TYPE", (1, 4): "SO_ERROR", (1, 6): "SO_BROADCAST", (1, 7): "SO_SNDBUF", (1, 8): "SO_RCVBUF",
           (1, 9): "SO_KEEPALIVE", (1, 13): "SO_LINGER", (1, 15): "SO_REUSEPORT", (1, 16): "SO_PASSCRED", (1, 17): "SO_PEERCRED",
           (1, 20): "SO_RCVTIMEO", (1, 21): "SO_SNDTIMEO", (1, 30): "SO_ACCEPTCONN", (1, 38): "SO_PROTOCOL", (1, 39): "SO_DOMAIN",
           (1, 46): "SO_BUSY_POLL", (6, 1): "TCP_NODELAY", (6, 3): "TCP_CORK", (6, 4): "TCP_KEEPIDLE", (6, 5): "TCP_KEEPINTVL", (6, 6): "TCP_KEEPCNT",
           (6, 9): "TCP_DEFER_ACCEPT", (6, 11): "TCP_INFO", (6, 12): "TCP_QUICKACK", (6, 18): "TCP_USER_TIMEOUT", (6, 23): "TCP_FASTOPEN",
           (6, 30): "TCP_FASTOPEN_CONNECT", (41, 26): "IPV6_V6ONLY", (0, 11): "IP_RECVERR", (0, 10): "IP_MTU_DISCOVER", (41, 25): "IPV6_RECVERR"}
PRCTL = {1: "SET_PDEATHSIG", 3: "GET_DUMPABLE", 4: "SET_DUMPABLE", 8: "SET_KEEPCAPS", 15: "SET_NAME", 16: "GET_NAME", 22: "SET_SECCOMP", 23: "CAPBSET_READ",
         24: "CAPBSET_DROP", 36: "SET_CHILD_SUBREAPER", 38: "SET_NO_NEW_PRIVS", 39: "GET_NO_NEW_PRIVS", 41: "SET_THP_DISABLE", 42: "GET_THP_DISABLE",
         47: "CAP_AMBIENT", 53: "SET_SPECULATION_CTRL", 69: "RISCV_V_SET_CONTROL", 70: "RISCV_V_GET_CONTROL", 0x53564D41: "SET_VMA", 0x59616D61: "SET_PTRACER"}
EXT = [("V", r"v[a-z0-9]+(\.[a-z0-9]+)*$"), ("Zba", r"sh[123]add(\.uw)?$|add\.uw$|slli\.uw$"),
       ("Zbb", r"(andn|orn|xnor|clz|ctz|cpop|min|minu|max|maxu|sext\.[bh]|zext\.h|rol|ror|rori|orc\.b|rev8)w?$"),
       ("Zbs", r"b(set|clr|inv|ext)i?$"), ("Zbc", r"clmul[hr]?$"), ("Zfa", r"fli\.|froundnx|fround\.|fcvtmod|fmaxm|fminm|fleq|fltq"),
       ("Zfh", r"(flh|fsh|f[a-z]+\.h(\.|$)|fcvt\.\w+\.h$)"), ("Zicond", r"czero\."), ("Zicboz", r"cbo\.zero"), ("Zicbom", r"cbo\.(clean|flush|inval)"),
       ("Zawrs", r"wrs\."), ("Zacas", r"amocas"), ("Zihintpause", r"pause$"), ("Zcb", r"c\.(lbu|lhu?|sb|sh|zext|sext|not|mul)"), ("Zbkb/crypto", r"(aes|sha|sm[34]|brev8|pack|zip|unzip|xperm)")]
EXT = [(n, re.compile("(?:" + p + ")")) for n, p in EXT]


def norm(p):
    p = re.sub(r"^/proc/\d+", "/proc/PID", p)
    p = re.sub(r"/task/\d+", "/task/TID", p)
    p = re.sub(r"/fd(info)?/\d+", r"/fd\1/N", p)
    p = re.sub(r"(/sys/fs/cgroup(?:/memory|/cpu[^/]*)?)/.*?([^/]+\.[^/]+)$", r"\1/.../\2", p)  # the host's own groups
    return re.sub(r"(cpu|node|pts/|block/)\d+", r"\1N", p)


def flags(s):
    return {f for f in s.split("|") if re.match(r"[A-Z]", f)}


def analyse(d):
    """Feature -> count for one task's directory of per-process or per-thread logs."""
    c = collections.Counter()
    threads, live, peak = collections.Counter(), 0, 0
    for f in sorted(d.glob("*.log")):
        writable, shared, jit = set(), {}, collections.Counter()
        for l in f.open(errors="replace"):
            for u in re.finditer(r"Unknown syscall (\d+)", l):
                c["syscall:" + UNNAMED.get(int(u[1]), u[1])] += 1
            m = re.match(r"(?:.*?)(\d+) ([a-z_][a-z0-9_]*)\((.*)", l)
            if not m:
                continue
            pid, name, rest = m[1], m[2], m[3]
            args = rest.split(")", 1)[0].split(",")
            c["syscall:" + name] += 1
            err = re.search(r"= -1 errno=(\d+)", l)
            if name in ("openat", "newfstatat", "faccessat", "faccessat2", "readlinkat", "statx", "execve", "statfs", "inotify_add_watch"):
                q = re.search(r'"(/(?:proc|sys|dev)(?:/[^"]*)?)"', rest)
                if q:
                    c["path:" + norm(q[1])] += 1
            if name == "ioctl" and len(args) > 1:
                c["ioctl:" + args[1]] += 1
            elif name in ("setsockopt", "getsockopt") and len(args) > 2:
                try:
                    k = (int(args[1], 0), int(args[2], 0))
                    c[f"{name}:" + SOCKOPT.get(k, f"{k[0]}/{k[1]}")] += 1
                except ValueError:
                    c[f"{name}:{args[1]}/{args[2]}"] += 1
            elif name == "socket" and len(args) > 2:
                fam = {"10": "PF_INET6", "1": "PF_UNIX", "17": "PF_PACKET"}.get(args[0], args[0])
                c[f"socket:{fam}/{args[1].split('|')[0]}" + ("" if fam != "PF_NETLINK" else ":" + args[2])] += 1
            elif name == "clone":
                fl = flags(args[0])
                if "CLONE_THREAD" in fl:
                    c["clone:thread"] += 1
                    threads[f.name] += 1
                elif "CLONE_VFORK" in fl:
                    c["clone:vfork"] += 1
                else:
                    c["clone:fork"] += 1
                for x in fl & {"CLONE_PIDFD", "CLONE_NEWUSER", "CLONE_NEWPID", "CLONE_NEWNS", "CLONE_NEWNET", "CLONE_DETACHED"}:
                    c["clone:" + x] += 1
            elif name in ("unshare", "clone3") and args[0]:
                c[f"{name}:{args[0]}"] += 1
            elif name == "futex" and len(args) > 1:
                c["futex:" + "|".join(sorted(flags(args[1]) - {"FUTEX_PRIVATE_FLAG"}))] += 1
            elif name == "fcntl" and len(args) > 1:
                c["fcntl:" + args[1].strip()] += 1
            elif name == "madvise" and len(args) > 2:
                c["madvise:" + args[2]] += 1
            elif name == "prctl":
                try:
                    n = int(args[0], 0)
                    c["prctl:" + PRCTL.get(n, str(n))] += 1
                except ValueError:
                    c["prctl:" + args[0]] += 1
            elif name in ("rt_sigaction",) and len(args) > 1 and args[1] != "NULL":
                c["handles:" + args[0]] += 1
            elif name in ("kill", "tkill", "tgkill"):
                c["sends:" + args[-1]] += 1
            elif name == "prlimit64" and len(args) > 2:
                c[("setrlimit:" if args[2] != "NULL" else "getrlimit:") + args[1]] += 1
            elif name == "mmap" and len(args) > 5:
                prot, fl = flags(args[2]), flags(args[3])
                try:
                    size = int(args[1], 0)
                except ValueError:
                    continue
                for x in fl - {"MAP_PRIVATE", "MAP_ANONYMOUS"}:
                    c["mmap:" + x] += 1
                if size >= 1 << 30:
                    c["reserve:>=" + next(n for b, n in ((1 << 38, "256GiB"), (1 << 36, "64GiB"), (1 << 32, "4GiB"), (1 << 30, "1GiB")) if size >= b)] += 1
                if "PROT_EXEC" in prot and "MAP_ANONYMOUS" in fl:
                    c["exec:anonymous RWX" if "PROT_WRITE" in prot else "exec:anonymous RX"] += 1
                if "MAP_SHARED" in fl and "PROT_EXEC" in prot:
                    c["exec:shared mapping"] += 1
                r = re.search(r"\) = (0x[0-9a-f]+)", l)
                if r and "PROT_WRITE" in prot:
                    writable.add(int(r[1], 16) >> 12)
            elif name == "mprotect" and len(args) > 2:
                prot = flags(args[2])
                try:
                    a = int(args[0], 0)
                except ValueError:
                    continue
                if "PROT_EXEC" in prot:
                    c["exec:mprotect to RWX" if "PROT_WRITE" in prot else "exec:mprotect to RX"] += 1
                elif "PROT_WRITE" in prot:
                    c["mprotect:RW"] += 1
            if err and err[1] == "38":
                c["enosys:" + name] += 1
    c["threads:created"] = sum(threads.values())
    return c


def isa(mnemonics):
    c = collections.Counter()
    for m, n in mnemonics.items():
        for name, p in EXT:
            if p.match(m):
                c["isa:" + name] += n
                break
    return c


PROBE = {f: r for f, *r in (l.split("\t") for l in (HERE / "probe.tsv").read_text().splitlines()[1:])}
ALWAYS_OK = re.compile(r"^(getrlimit|sends|handles|enosys|clone:(thread|fork|vfork)|threads|mprotect|reserve:>=(1|4)GiB|exec:anon|exec:mprotect)")


def status(feat, dispatch, known):
    """yes / partial / no / "?", from mote's sources and the hand-checked table in features.toml."""
    if feat in known:
        return known[feat]
    if feat in PROBE:
        qemu, mote = PROBE[feat]
        return "yes" if mote in ("ok", qemu) else "no"
    if "/sys/fs/cgroup" in feat:
        return "no"
    kind, _, x = feat.partition(":")
    if kind == "syscall":
        m = re.search(rf"^\s+\d+ {re.escape(x)} => (.*)", dispatch, re.M)
        if not m:
            return "no"
        return "no" if "ENOSYS" in m[1] else "partial" if re.match(r"Err\(|Ok\(\d+\)", m[1]) else "yes"
    if ALWAYS_OK.match(feat):
        return "yes"
    return "?"


def rank(groups, features, tests):
    """Groups by smoke tests that cannot pass without them, then by programs that ask, then by calls."""
    rows = []
    for g in groups:
        by = collections.Counter()
        for f in g["features"]:
            for name, v in features.items():
                if re.fullmatch(f, name):
                    by.update(v["by"])
        for t in g.get("blocks", []):
            assert t in tests, t
        rows.append([g["name"], len(g.get("blocks", [])), len(by), sum(by.values()), " ".join(g.get("blocks", [])), ", ".join(by), g["note"]])
    return sorted(rows, key=lambda r: (-r[1], -r[2], -r[3]))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("traces", type=pathlib.Path)
    ap.add_argument("--isa", type=pathlib.Path, help="JSON file of smoke.py --isa")
    ap.add_argument("--mote", type=pathlib.Path)
    ap.add_argument("--dispatch", type=pathlib.Path, default=HERE / "../crates/crystal/src/dispatch.rs")
    ap.add_argument("--out", type=pathlib.Path, required=True)
    a = ap.parse_args()
    every = tomllib.loads((HERE / "smoke.toml").read_text())["test"]
    tests = [t for t in every if t.get("task") or t.get("net")]
    table = tomllib.loads((HERE / "features.toml").read_text())
    known = table["status"]
    disp = a.dispatch.read_text()
    mote = {r["id"]: r["status"] for r in json.loads(a.mote.read_text())} if a.mote else {}
    asm = json.loads(a.isa.read_text()) if a.isa else {}
    M = {}
    for t in tests:
        d = a.traces / t["id"]
        if d.exists():
            M[t["software"]] = analyse(d) + isa(asm.get(t["id"], {}))
    feats = sorted({f for c in M.values() for f, n in c.items() if n})
    out = {"software": {t["software"]: {"test": t["id"], "root": t["root"], "on_mote": mote.get(t["id"])} for t in tests if t["software"] in M},
           "features": {f: {"mote": status(f, disp, known), "by": {s: c[f] for s, c in M.items() if c[f]}} for f in feats}}
    a.out.with_suffix(".json").write_text(json.dumps(out, indent=1))
    with a.out.with_suffix(".csv").open("w", newline="") as fh:
        w = csv.writer(fh)
        w.writerow(["feature", "mote", *M])
        for f in feats:
            w.writerow([f, out["features"][f]["mote"], *(M[s][f] or "" for s in M)])
    with a.out.with_name("ranking.csv").open("w", newline="") as fh:
        w = csv.writer(fh)
        w.writerow(["rank", "feature", "tests_blocked", "programs_asking", "calls", "tests", "programs", "note"])
        for i, r in enumerate(rank(table["group"], out["features"], {t["id"] for t in every}), 1):
            w.writerow([i, *r])
    print(len(M), "programs,", len(feats), "features")


if __name__ == "__main__":
    main()
