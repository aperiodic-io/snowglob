"""analyze.py <mc file> <marks> [native trace dir]: write the tables of syscalls.md to stdout.

Counts come from the plugin (exact, one event per syscall); the names and flag decoding below are the
riscv64 generic ABI. Native strace output of the same script is used only as a cross-check."""
import collections, glob, os, re, struct, sys
import mc

NR = {}
for line in open(os.environ.get("UNISTD", "/usr/riscv64-linux-gnu/include/asm-generic/unistd.h")):
    m = re.match(r"#define __NR(?:3264)?_(\w+)\s+(\d+)\s*$", line)
    if m:
        NR[int(m[2])] = m[1]
NR.update({222: "mmap", 62: "lseek", 79: "newfstatat", 80: "fstat", 25: "fcntl", 71: "sendfile", 43: "statfs",
           44: "fstatfs", 45: "truncate", 46: "ftruncate", 223: "fadvise64", 259: "riscv_flush_icache", 258: "riscv_hwprobe"})
SIG = "0 HUP INT QUIT ILL TRAP ABRT BUS FPE KILL USR1 SEGV USR2 PIPE ALRM TERM STKFLT CHLD CONT STOP TSTP TTIN TTOU URG XCPU XFSZ VTALRM PROF WINCH IO PWR SYS".split()
ERR = {-1: "EPERM", -2: "ENOENT", -4: "EINTR", -9: "EBADF", -10: "ECHILD", -11: "EAGAIN", -13: "EACCES", -17: "EEXIST", -22: "EINVAL",
       -25: "ENOTTY", -32: "EPIPE", -38: "ENOSYS", -92: "ENOPROTOOPT", -95: "EOPNOTSUPP", -104: "ECONNRESET", -115: "EINPROGRESS", -110: "ETIMEDOUT",
       -29: "ESPIPE", -3: "ESRCH", -20: "ENOTDIR", -39: "ENOTEMPTY", -6: "ENXIO", -19: "ENODEV", -111: "ECONNREFUSED", -512: "ERESTARTSYS", -513: "sigreturn", -97: "EAFNOSUPPORT"}


def flags(v, table):
    out = [n for b, n in table if v & b]
    rest = v & ~sum(b for b, _ in table)
    return "|".join(out + ([hex(rest)] if rest else [])) or "0"


O = [(0x800, "NONBLOCK"), (0x400, "APPEND"), (0x40, "CREAT"), (0x80, "EXCL"), (0x200, "TRUNC"), (0x80000, "CLOEXEC"), (0x4000, "DIRECTORY?arm"),
     (0x10000, "DIRECTORY"), (0x20000, "NOFOLLOW"), (0x8000, "LARGEFILE"), (0x1000, "DSYNC"), (0x100000, "__SYNC"), (0x200000, "PATH")]
PROT = [(1, "R"), (2, "W"), (4, "X")]
MAP = [(1, "SHARED"), (2, "PRIVATE"), (0x10, "FIXED"), (0x20, "ANON"), (0x20000, "STACK"), (0x40000, "HUGETLB"), (0x100000, "FIXED_NOREPLACE"), (0x4000, "NORESERVE")]
CLONE = [(0x100, "VM"), (0x200, "FS"), (0x400, "FILES"), (0x800, "SIGHAND"), (0x4000, "VFORK"), (0x10000, "THREAD"), (0x40000, "SYSVSEM"),
         (0x80000, "SETTLS"), (0x100000, "PARENT_SETTID"), (0x200000, "CHILD_CLEARTID"), (0x400000, "DETACHED"), (0x1000000, "CHILD_SETTID")]
FCNTL = {0: "DUPFD", 1: "GETFD", 2: "SETFD", 3: "GETFL", 4: "SETFL", 5: "GETLK", 6: "SETLK", 7: "SETLKW", 1030: "DUPFD_CLOEXEC", 1031: "SETPIPE_SZ", 1032: "GETPIPE_SZ"}
SOCKOPT = {(1, 2): "SOL_SOCKET SO_REUSEADDR", (1, 3): "SOL_SOCKET SO_TYPE", (1, 4): "SOL_SOCKET SO_ERROR", (1, 7): "SOL_SOCKET SO_SNDBUF", (1, 8): "SOL_SOCKET SO_RCVBUF", (1, 9): "SOL_SOCKET SO_KEEPALIVE",
           (1, 17): "SOL_SOCKET SO_PEERCRED", (6, 1): "TCP_NODELAY", (6, 4): "TCP_KEEPIDLE", (6, 5): "TCP_KEEPINTVL", (6, 6): "TCP_KEEPCNT", (6, 18): "TCP_USER_TIMEOUT", (41, 26): "IPV6_V6ONLY"}
IOCTL = {0x5401: "TCGETS", 0x5402: "TCSETS", 0x5410: "TIOCSPGRP", 0x540F: "TIOCGPGRP", 0x5413: "TIOCGWINSZ", 0x5421: "FIONBIO", 0x541B: "FIONREAD", 0x5451: "FIOCLEX"}
FUTEX = ["WAIT", "WAKE", "FD", "REQUEUE", "CMP_REQUEUE", "WAKE_OP", "LOCK_PI", "UNLOCK_PI", "TRYLOCK_PI", "WAIT_BITSET", "WAKE_BITSET"]
s32 = lambda v: (v & 0xffffffff) - ((v & 0x80000000) << 1)


def detail(name, a, b, c):
    """The part of the arguments a kernel must dispatch on."""
    if name == "ioctl": return IOCTL.get(b & 0xffffffff, hex(b))
    if name == "fcntl":
        cmd = FCNTL.get(b, str(b))
        return cmd + (" " + flags(c, O) if cmd == "SETFL" else "")
    if name == "openat": return ["RDONLY", "WRONLY", "RDWR", "?"][c & 3] + " " + flags(c & ~3, O)
    if name == "mmap": return "prot=" + flags(c, PROT)
    if name == "mprotect": return flags(c, PROT)
    if name == "clone": return flags(a & ~0xff, CLONE) + " exit=SIG" + SIG[a & 0x7f]
    if name in ("setsockopt", "getsockopt"): return SOCKOPT.get((a and b & 0xffffffff, c), f"level {b} opt {c}")
    if name == "socket": return {1: "UNIX", 2: "INET", 10: "INET6", 16: "NETLINK"}.get(a, str(a)) + " " + {1: "STREAM", 2: "DGRAM", 3: "RAW"}.get(b & 15, "?") + (" CLOEXEC" if b & 0x80000 else "") + (" NONBLOCK" if b & 0x800 else "")
    if name == "futex": return FUTEX[b & 0x7f] + (" PRIVATE" if b & 128 else " shared")
    if name == "madvise": return {4: "DONTNEED", 8: "FREE", 14: "HUGEPAGE", 15: "NOHUGEPAGE"}.get(c, str(c))
    if name == "epoll_ctl": return {1: "ADD", 2: "DEL", 3: "MOD"}.get(b, str(b))
    if name in ("rt_sigaction",): return "SIG" + SIG[a] if a < 32 else f"SIG{a}"
    if name == "rt_sigprocmask": return ["BLOCK", "UNBLOCK", "SETMASK"][a] if a < 3 else str(a)
    if name in ("kill", "tkill"): return "SIG" + (SIG[b] if b < 32 else str(b)) + (" to group" if s32(a) < 0 else "")
    if name == "tgkill": return "SIG" + (SIG[c] if c < 32 else str(c))
    if name == "epoll_pwait": return "max=%d" % c
    if name == "epoll_create1": return "CLOEXEC" if a else "0"
    if name == "signalfd4": return "create" if s32(a) == -1 else "update"
    if name == "prctl": return {1: "SET_PDEATHSIG", 15: "SET_NAME", 16: "GET_NAME", 38: "SET_NO_NEW_PRIVS", 0x53564d41: "SET_VMA"}.get(a, str(a))
    if name == "setitimer": return ["REAL", "VIRTUAL", "PROF"][a]
    if name in ("prlimit64",): return {3: "STACK", 7: "NOFILE", 4: "CORE", 6: "NPROC"}.get(b, str(b))
    if name in ("clock_gettime", "clock_nanosleep", "clock_getres"): return {0: "REALTIME", 1: "MONOTONIC", 2: "PROCESS_CPUTIME", 4: "MONOTONIC_RAW", 5: "REALTIME_COARSE", 6: "MONOTONIC_COARSE", 7: "BOOTTIME"}.get(a, str(a))
    if name == "shmctl": return {0: "IPC_RMID", 1: "IPC_SET", 2: "IPC_STAT"}.get(b & 0xff, str(b))
    if name == "shmget": return "flags=" + oct(c & 0xffff)
    if name == "shutdown": return ["RD", "WR", "RDWR"][b] if b < 3 else str(b)
    if name == "lseek": return ["SET", "CUR", "END", "DATA", "HOLE"][c] if c < 5 else str(c)
    if name == "sync_file_range": return "sync_file_range"
    if name == "fadvise64": return ""
    if name == "wait4": return flags(c, [(1, "NOHANG"), (2, "UNTRACED"), (8, "CONTINUED")])
    if name == "getrandom": return "flags=%d" % c
    return ""


ROLES = {"CheckpointerMain": "checkpointer", "BackgroundWriterMain": "bgwriter", "WalWriterMain": "walwriter", "AutoVacLauncherMain": "av launcher",
         "AutoVacWorkerMain": "av worker", "ApplyLauncherMain": "lr launcher", "BackgroundWorkerMain": "parallel worker", "StartupProcessMain": "startup",
         "BackendMain": "backend", "PostmasterMain": "postmaster", "BootstrapModeMain": "initdb", "PostgresSingleUserMain": "initdb"}
COLS = ["entrypoint", "initdb", "postmaster", "startup", "backend", "checkpointer", "bgwriter", "walwriter", "av launcher", "av worker", "lr launcher", "parallel worker", "psql", "pgbench"]


def load(path, marks):
    c, names = mc.Counter(path), mc.marks(marks)
    role, parent, exe = {}, {}, {}
    evs = []
    for e in c.events():
        if e.type in (mc.FORK, mc.START):
            if e.type == mc.FORK:
                parent[e.slot] = e.a; exe[e.slot] = exe.get(e.a, "?")
                r = role.get(e.a, "entrypoint")
                role[e.slot] = "postmaster child" if r == "postmaster" else r
        elif e.type == mc.EXE:
            n = struct.pack("4Q", e.a, e.b, e.c, e.d).rstrip(b"\0").decode()
            exe[e.slot] = n
            role[e.slot] = {"psql": "psql", "pgbench": "pgbench", "initdb": "initdb"}.get(n, "initdb" if n == "postgres" else "entrypoint")
        elif e.type == mc.MARK:
            n = names[e.a]
            if n in ROLES and not (n == "BackgroundWorkerMain" and role.get(e.slot) == "lr launcher"): role[e.slot] = ROLES[n]
            if n == "ApplyLauncherMain": role[e.slot] = "lr launcher"
        elif e.type in (mc.SYS, mc.RET):
            evs.append(e)
    if c.nevents > mc.EVENTS: print("event log overflowed", file=sys.stderr)
    return role, exe, evs, c


def main():
    role, exe, evs, c = load(sys.argv[1], sys.argv[2])
    fix = lambda s: {"postmaster child": "postmaster"}.get(role.get(s, "entrypoint"), role.get(s, "entrypoint"))
    count, det, errs, last = collections.Counter(), collections.defaultdict(collections.Counter), collections.defaultdict(collections.Counter), {}
    for e in evs:
        n = NR.get(e.a, str(e.a))
        if e.type == mc.SYS:
            count[(n, fix(e.slot))] += 1
            if n == "rt_sigaction" and e.c == 0: d = "query " + detail(n, e.b, e.c, e.d)
            else: d = detail(n, e.b, e.c, e.d)
            if d: det[n][d] += 1
            if n == "epoll_pwait": last[e.slot] = None
        else:
            r = e.b - (1 << 64) if e.b >> 63 else e.b
            if -4096 < r < 0: errs[n][ERR.get(r, str(r))] += 1
    names = sorted({n for n, _ in count}, key=lambda n: -sum(count[(n, r)] for r in COLS))
    print("| syscall | total | " + " | ".join(COLS) + " | errors seen |\n|---|--:|" + "--:|" * len(COLS) + "---|")
    for n in names:
        print(f"| `{n}` | {sum(count[(n, r)] for r in COLS)} | " + " | ".join(str(count[(n, r)] or "") for r in COLS) + " | " + ", ".join(f"{k} {v}" for k, v in errs[n].most_common(5)) + " |")
    print("\n| call | variants seen (count) |\n|---|---|")
    for n in names:
        if det[n]: print(f"| `{n}` | " + ", ".join(f"{k} ({v})" for k, v in det[n].most_common(40)) + " |")
    print("\nProgram images: " + ", ".join(f"{k} {v}" for k, v in collections.Counter(exe.values()).most_common()))
    if len(sys.argv) > 3:
        nat = collections.Counter()
        for f in glob.glob(sys.argv[3] + "/s*"):
            for line in open(f, errors="replace"):
                m = re.match(r"(\w+)\(", line)
                if m: nat[m[1]] += 1
        print("\nnative only:", {k: v for k, v in nat.most_common() if k not in names})
        print("\nriscv only:", {n: sum(count[(n, r)] for r in COLS) for n in names if n not in nat})


if __name__ == "__main__":
    main()
