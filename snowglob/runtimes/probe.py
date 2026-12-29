"""Runs in a riscv64 guest (musl or glibc Python): tries single kernel features and prints "feature<TAB>result".

The result is "ok" or an errno name. Names are those of demand.py. Paths to test are the arguments.
usage: python3 -c "$(cat probe.py)" PATH...
"""
import ctypes, errno, os, socket, struct, sys
C = ctypes.CDLL(None, use_errno=True)
C.syscall.restype = ctypes.c_long
NULL = None


def show(name, f):
    try:
        r = f()
        print(name, r if isinstance(r, str) else "ok", sep="\t")
    except OSError as e:
        print(name, errno.errorcode.get(e.errno, e.errno), sep="\t")
    sys.stdout.flush()


def sc(nr, *a):
    ctypes.set_errno(0)
    r = C.syscall(ctypes.c_long(nr), *[ctypes.c_long(x) if isinstance(x, int) else x for x in a])
    if r < 0:
        raise OSError(ctypes.get_errno(), "")
    return r


buf = ctypes.create_string_buffer(65536)
B = ctypes.addressof(buf)
def mm(size=1 << 16, prot=3, fl=0x22, fd=-1, addr=0): return sc(222, addr, size, prot, fl, fd, 0)

for n, a in {"MADV_NORMAL": 0, "MADV_DONTNEED": 4, "MADV_FREE": 8, "MADV_DONTFORK": 10, "MADV_DOFORK": 11, "MADV_HUGEPAGE": 14, "MADV_NOHUGEPAGE": 15,
             "MADV_DONTDUMP": 16, "MADV_DODUMP": 17, "MADV_POPULATE_WRITE": 23, "0x66": 102, "0x67": 103}.items():
    show("madvise:" + n, lambda: sc(233, mm(), 1 << 16, a))
for n, a in {"MAP_NORESERVE": 0x4022, "MAP_STACK": 0x20022, "MAP_POPULATE": 0x8022, "MAP_DENYWRITE": 0x822, "MAP_HUGETLB": 0x40022, "MAP_SHARED": 0x21}.items():
    show("mmap:" + n, lambda: mm(1 << 21, fl=a))
p = mm()
show("mmap:MAP_FIXED", lambda: mm(4096, fl=0x32, addr=p))
show("mmap:MAP_FIXED_NOREPLACE", lambda: "ignored" if mm(4096, fl=0x100022, addr=p) >= 0 else "")
for g in (1, 4, 64, 255):
    show(f"reserve:{g}GiB", lambda: mm(g << 30, prot=0, fl=0x4022))
show("exec:anonymous RWX", lambda: mm(prot=7))
show("exec:mprotect to RWX", lambda: sc(226, mm(), 1 << 16, 7))
show("exec:mprotect to RX", lambda: sc(226, mm(), 1 << 16, 5))


def dual():
    fd = sc(279, ctypes.c_char_p(b"x"), 1)
    os.ftruncate(fd, 4096)
    w, x = mm(4096, 3, 1, fd), mm(4096, 5, 1, fd)
    ctypes.memmove(w, struct.pack("<II", 0x02A00513, 0x00008067), 8)  # li a0,42; ret
    sc(259, x, x + 8, 0)
    r = ctypes.CFUNCTYPE(ctypes.c_int)(x)()
    return "ok" if r == 42 else f"wrong result {r}"


show("exec:memfd dual mapping", dual)
for n, a in {"SET_NAME": (15, ctypes.c_char_p(b"x")), "GET_NAME": (16, B), "SET_DUMPABLE": (4, 1), "GET_DUMPABLE": (3,), "CAPBSET_READ": (23, 0), "SET_THP_DISABLE": (41, 1, 0, 0, 0),
             "SET_PDEATHSIG": (1, 0), "SET_CHILD_SUBREAPER": (36, 1), "SET_NO_NEW_PRIVS": (38, 1, 0, 0, 0), "SET_KEEPCAPS": (8, 1),
             "RISCV_V_GET_CONTROL": (70,), "SET_VMA": (0x53564D41, 0, p, 4096, ctypes.c_char_p(b"x"))}.items():
    show("prctl:" + n, lambda: sc(167, *a))
fd = os.open("/tmp/probe", os.O_RDWR | os.O_CREAT)
fl = struct.pack("hhqqi4x", 1, 0, 0, 0, 0)
for n, a in {"F_DUPFD": (0, 50), "F_DUPFD_CLOEXEC": (1030, 50), "F_GETFD": (1, 0), "F_SETFD": (2, 1), "F_GETFL": (3, 0), "F_SETFL": (4, 2048), "F_GETLK": (5, fl), "F_SETLK": (6, fl),
             "F_SETLKW": (7, fl), "F_OFD_SETLK": (37, fl), "F_SETOWN": (8, os.getpid())}.items():
    show("fcntl:" + n, lambda: sc(25, fd, a[0], ctypes.create_string_buffer(a[1]) if isinstance(a[1], bytes) else a[1]))
r, w = os.pipe()
show("fcntl:F_SETPIPE_SZ", lambda: sc(25, w, 1031, 1 << 20))
show("syscall:splice", lambda: (os.write(w, b"hi"), sc(76, r, 0, fd, 0, 2, 0)))
def seal():
    m = sc(279, ctypes.c_char_p(b"s"), 3)
    return sc(25, m, 1033, 1)
show("fcntl:F_ADD_SEALS", seal)
import pty
a, t = pty.openpty()
s = socket.socket()
for n, (f, c) in {"TCGETS": (t, 0x5401), "0x802c542a": (t, 0x802C542A), "TIOCGWINSZ": (t, 0x5413), "TIOCGPGRP": (t, 0x540F), "FIONREAD": (t, 0x541B), "FIONBIO": (s.fileno(), 0x5421), "FIOASYNC": (s.fileno(), 0x5452),
                  "FIOCLEX": (fd, 0x5451), "FICLONE": (fd, 0x40049409), "0x8004f50c": (fd, 0x8004F50C)}.items():
    show("ioctl:" + n, lambda: sc(29, f, c, B if n != "FICLONE" else fd))
OPT = {"SO_REUSEADDR": (1, 2), "SO_KEEPALIVE": (1, 9), "SO_RCVBUF": (1, 8), "SO_SNDBUF": (1, 7), "SO_REUSEPORT": (1, 15), "1/33": (1, 33), "TCP_NODELAY": (6, 1), "TCP_CORK": (6, 3),
       "TCP_KEEPIDLE": (6, 4), "TCP_KEEPINTVL": (6, 5), "TCP_KEEPCNT": (6, 6), "TCP_DEFER_ACCEPT": (6, 9), "TCP_QUICKACK": (6, 12), "TCP_USER_TIMEOUT": (6, 18)}
for n, (l, o) in OPT.items():
    show("setsockopt:" + n, lambda: s.setsockopt(l, o, 1))
for n, (l, o) in (OPT | {"SO_ERROR": (1, 4), "SO_TYPE": (1, 3), "SO_PROTOCOL": (1, 38), "SO_DOMAIN": (1, 39), "1/56": (1, 56), "TCP_INFO": (6, 11), "SO_PEERCRED": (1, 17)}).items():
    show("getsockopt:" + n, lambda: s.getsockopt(l, o, 4) and "ok")
u = socket.socketpair()
show("setsockopt:SO_PASSCRED", lambda: u[0].setsockopt(1, 16, 1))
show("getsockopt:SO_PASSCRED", lambda: u[0].getsockopt(1, 16) and "ok")
show("setsockopt:1/26", lambda: s.setsockopt(1, 26, struct.pack("HxxxxxxQ", 1, ctypes.addressof(ctypes.create_string_buffer(struct.pack("HBBI", 6, 0, 0, 0xFFFF)))))) 
d = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
show("setsockopt:IP_RECVERR", lambda: d.setsockopt(0, 11, 1))
for n, a in {"PF_INET/SOCK_STREAM": (2, 1, 0), "PF_INET/SOCK_DGRAM": (2, 2, 0), "PF_INET6/SOCK_STREAM": (10, 1, 0), "PF_INET6/SOCK_DGRAM": (10, 2, 0), "PF_UNIX/SOCK_STREAM": (1, 1, 0), "PF_UNIX/SOCK_DGRAM": (1, 2, 0),
             "PF_UNIX/SOCK_SEQPACKET": (1, 5, 0), "PF_NETLINK/SOCK_RAW:NETLINK_ROUTE": (16, 3, 0), "PF_NETLINK/SOCK_RAW:NETLINK_KOBJECT_UEVENT": (16, 3, 15)}.items():
    show("socket:" + n, lambda: socket.socket(*a).close())
w32 = ctypes.c_uint32(0)
W = ctypes.addressof(w32)
past = ctypes.create_string_buffer(struct.pack("qq", 1, 0))
def wait(*a):
    try:
        sc(98, W, *a)
    except OSError as e:
        if e.errno == errno.ETIMEDOUT:
            return "ok"
        raise
show("futex:FUTEX_WAKE", lambda: sc(98, W, 1, 1))
show("futex:FUTEX_WAIT", lambda: wait(0, 0, ctypes.create_string_buffer(struct.pack("qq", 0, 1000))))
show("futex:FUTEX_WAIT_BITSET", lambda: wait(9, 0, past, 0, 0xFFFFFFFF))
show("futex:FUTEX_CLOCK_REALTIME|FUTEX_WAIT_BITSET", lambda: wait(9 | 256, 0, past, 0, 0xFFFFFFFF))
show("futex:FUTEX_REQUEUE", lambda: sc(98, W, 3, 1, 1, ctypes.addressof(past), 0))
show("futex:FUTEX_LOCK_PI", lambda: sc(98, W, 6, 0, 0))
for n, r in {"RLIMIT_NOFILE": 7, "RLIMIT_STACK": 3, "RLIMIT_CORE": 4}.items():
    show("setrlimit:" + n, lambda: sc(261, 0, r, ctypes.create_string_buffer(struct.pack("QQ", 1024, 1024)), 0))
def pidfd():
    x = ctypes.c_int(-1)
    child = sc(220, 0x1000 | 17, 0, ctypes.addressof(x), 0, 0)
    if child == 0:
        os._exit(0)
    os.waitpid(child, 0)
    return "ok" if x.value >= 0 else "ignored"
show("clone:CLONE_PIDFD", pidfd)
for f in sys.argv[1:]:
    me = str(os.getpid())
    real = f.replace("PID", me).replace("TID", me).replace("/fd/N", "/fd/0").replace("cpuN", "cpu0").replace("nodeN", "node0")
    def look(f=real):
        if os.path.isdir(f):
            os.listdir(f)
        else:
            h = os.open(f, os.O_RDONLY | os.O_NONBLOCK)
            os.close(h)
    show("path:" + f, look)
