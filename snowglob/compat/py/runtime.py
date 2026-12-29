"""interpreter behaviour: exceptions, gc, recursion, signals, exit codes, stdin, encodings, ctypes, select, resource"""
import ctypes, faulthandler, gc, io, os, platform, resource, select, signal, socket, subprocess as sp, sys, time, traceback, venv, weakref
py = lambda c, **k: sp.run([sys.executable, "-c", c], capture_output=True, text=True, **k)
for c in ("import sys; sys.exit(3)", "raise SystemExit('msg')", "1/0", "import os; os.abort()", "import os, signal; os.kill(os.getpid(), signal.SIGINT)", "print(input()[::-1])", "import atexit; atexit.register(print, 'atexit'); print('main')", "import ctypes; ctypes.string_at(0)", "def f(): f()\nf()", "import sys; sys.stdout.write('no newline')", "x = 'a' * (1 << 28); print(len(x))"):
    r = py(c, input="abc\n"); print(r.returncode, repr(r.stdout), r.stderr.strip().split("\n")[-1][:80])
print(platform.machine(), platform.system(), platform.libc_ver(), sys.byteorder, sys.maxsize, sys.getfilesystemencoding(), sys.executable, os.uname().nodename)
class A: pass
a = A(); a.me = a; w = weakref.ref(a); del a; gc.collect(); print(w())
c = ctypes.CDLL(None, use_errno=True); print(c.strlen(b"four"), c.open(b"/missing", 0), ctypes.get_errno(), ctypes.sizeof(ctypes.c_long)); CMP = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int)); arr = (ctypes.c_int * 5)(5, 3, 1, 4, 2); c.qsort(arr, 5, 4, CMP(lambda x, y: x[0] - y[0])); print(list(arr))
x, y = socket.socketpair(); print(select.select([x], [y], [], 0)[1] == [y]); ep = select.epoll(); ep.register(x, select.EPOLLIN); print(ep.poll(0.01)); y.send(b"1"); print(ep.poll(1)[0][1]); po = select.poll(); po.register(x); print(po.poll(0)[0][1])
r = resource.getrlimit(resource.RLIMIT_NOFILE); print(r[0] >= 256, resource.getrusage(resource.RUSAGE_SELF).ru_maxrss > 1000, os.cpu_count() >= 1, os.getloadavg()[0] >= 0, len(os.urandom(5)), os.get_terminal_size.__name__)
try: raise ValueError("a") from KeyError("b")
except ValueError: print(traceback.format_exc().count("\n"))
resource.setrlimit(resource.RLIMIT_NOFILE, (30, 30)); fs = []
try:
    while True: fs.append(open("/dev/null"))
except OSError as e: print(e, len(fs) > 15)
[f.close() for f in fs]
open("m.py", "w").write("X = 1\nif __name__ == '__main__': print('run as main')\n"); print(sp.run([sys.executable, "m.py"], capture_output=True).stdout, sp.run([sys.executable, "-m", "m"], capture_output=True).stdout); sp.run([sys.executable, "-m", "compileall", "-q", "."], env={**os.environ, "PYTHONDONTWRITEBYTECODE": ""}); print(os.listdir("__pycache__")); venv.create("v", symlinks=True); print(sp.run(["v/bin/python", "-c", "import sys; print(sys.prefix != sys.base_prefix)"], capture_output=True).stdout)
