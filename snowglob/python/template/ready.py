"""Prepare an interpreter and freeze it. `launch freeze python python3 ready.py [MODULE...]`

Every `python` started through the launcher continues below at `thawed()`. What it cannot do exactly
as a new interpreter would, it leaves to the real one: `real()`.
"""
import sys

BASELINE = set(sys.modules) - {"__main__"}  # what a new interpreter has as well

# Only what is in BASELINE, until `record` is watching.
import _frozen_importlib as boot
import builtins
import os

ModuleSpec = boot.ModuleSpec
PathFinder = sys.modules["_frozen_importlib_external"].PathFinder
os_environ = os.environb
REAL = os.path.realpath(sys.executable)
BIN = os.path.dirname(sys.executable)
MODULES = """
pytest _pytest._argcomplete _pytest.unittest _pytest.faulthandler _pytest.tracemalloc _pytest.pytester _pytest.subtests
unittest unittest.mock doctest pdb difflib json re argparse subprocess pathlib datetime collections itertools functools
dataclasses typing tempfile shutil hashlib csv math random string textwrap time uuid base64 copy decimal fractions
statistics enum contextlib inspect logging threading queue concurrent.futures asyncio sqlite3 socket urllib.request
urllib.parse http.client glob fnmatch io traceback importlib.metadata xml.etree.ElementTree zipfile configparser
platform operator bisect heapq secrets struct pprint pygments.lexers.python pygments.formatters.terminal runpy
"""
NEVER = {"readline"}  # looks at the terminal when it is imported


# ---- modules that wait to be imported ----

edges = {}
stash = {}  # name -> (module, spec, file, its stamp, parent to put it into)
closed = {}


def record():
    """Import MODULES and note which module imports which."""
    stack = ["__main__"]
    load, imp = boot._find_and_load, builtins.__import__

    def find_and_load(name, import_):
        edges.setdefault(stack[-1], set()).add(name)
        stack.append(name)
        try:
            return load(name, import_)
        finally:
            stack.pop()

    def __import__(name, globals=None, locals=None, fromlist=(), level=0):
        r = imp(name, globals, locals, fromlist, level)
        # Imports inside functions happen again when the function runs.
        if globals and locals is globals:
            full = name
            if level:
                full = boot._resolve_name(name, globals.get("__package__") or globals["__name__"].rpartition(".")[0], level)
            mine = edges.setdefault(globals.get("__name__"), set())
            mine.add(full)
            mine.update(f"{full}.{x}" for x in fromlist or () if f"{full}.{x}" in sys.modules)
        return r

    boot._find_and_load, builtins.__import__ = find_and_load, __import__
    try:
        for m in ["gc", "signal", *(sys.argv[1:] or MODULES.split())]:
            try:
                boot._gcd_import(m)
            except ImportError as e:
                print(f"ready: {m}: {e}", file=sys.stderr)
    finally:
        boot._find_and_load, builtins.__import__ = load, imp


def stamp(file):
    s = os.stat(file)
    return s.st_mtime_ns, s.st_size, s.st_ino


def put_away():
    old = {id(sys.modules[n]) for n in BASELINE}
    for name in [n for n in sys.modules if n not in BASELINE and n != "__main__"]:
        m = sys.modules[name]
        spec = getattr(m, "__spec__", None)
        parent, _, last = name.rpartition(".")
        if id(m) in old and parent in sys.modules:
            # A second name for something every interpreter has, like importlib._bootstrap. Its package set it.
            stash[name] = (m, spec, None, None, None)
            edges.setdefault(parent, set()).add(name)
            edges[name] = set()
            continue
        # Modules that put something else in their place are left to a normal import.
        if spec is None or spec.name != name or name in NEVER:
            del sys.modules[name]
            continue
        file = spec.origin if spec.has_location else None
        up = sys.modules.get(parent) if parent else None
        if up is None or up.__dict__.get(last) is not m:
            up = None
        stash[name] = (m, spec, file, file and stamp(file), up)
    for name, (m, _, _, _, up) in stash.items():
        del sys.modules[name]
        if up is not None:
            delattr(up, name.rpartition(".")[2])


def startup_files():
    """What `site` runs or adds to sys.path when an interpreter starts, for example after `pip install -e`."""
    found = {}
    for d in site_dirs:
        try:
            for n in os.listdir(d):
                if n.endswith(".pth") or n in ("sitecustomize.py", "usercustomize.py"):
                    found[d + "/" + n] = stamp(d + "/" + n)
        except OSError:
            pass
    return found


def closure(name):
    """Everything that importing `name` imports, itself last."""
    if name not in closed:
        seen, todo = {name}, [name]
        while todo:
            n = todo.pop()
            parents = {n.rpartition(".")[0]} - {""}
            for d in edges.get(n, set()) | parents:
                if d in stash and d not in seen:
                    seen.add(d)
                    todo.append(d)
        seen.discard(name)
        closed[name] = [*sorted(seen), name]
    return closed[name]


importing = boot._find_and_load_unlocked.__code__


class Kept:
    """Finder and loader. Declines, and so leaves the import to Python, unless the same files would be found."""

    ok = {}
    path = None
    used = set()  # a second import, after deletion from sys.modules, makes a new module

    @classmethod
    def fresh(cls, name):
        if sys.path != cls.path:
            cls.path = sys.path[:]
            cls.ok = {n: v for n, v in cls.ok.items() if "." in n}
        if name not in cls.ok:
            cls.ok[name] = cls.look(name)
        return cls.ok[name]

    @classmethod
    def look(cls, name):
        m, spec, file, was, _ = stash[name]
        try:
            if file and stamp(file) != was:
                return False
        except OSError:
            return False
        if "." in name:
            return True
        if not file:
            return spec.loader is not None
        s = PathFinder.find_spec(name)
        return s is not None and s.origin == spec.origin

    @classmethod
    def find_spec(cls, name, path=None, target=None):
        # Only for imports. Who asks for a spec, or reloads, gets the usual one.
        if name not in stash or sys._getframe(2).f_code is not importing:
            return None
        for n in closure(name):
            have = sys.modules.get(n)
            if have is not stash[n][0] and (have is not None or n in cls.used or not cls.fresh(n)):
                if debug:
                    print(f"ready: {name} is imported anew because of {n}", file=sys.stderr)
                return None
        return ModuleSpec(name, cls, origin=stash[name][1].origin)

    @staticmethod
    def create_module(spec):
        return stash[spec.name][0]

    @staticmethod
    def exec_module(module):
        me = module.__spec__.name
        for n in closure(me):
            m, spec, _, _, up = stash[n]
            m.__spec__ = spec
            sys.modules[n] = m
            Kept.used.add(n)
            if up is not None:
                setattr(up, n.rpartition(".")[2], m)


def fill_caches():
    """What a long-running program would have in its caches, where a stale entry does no harm."""
    inspect = sys.modules.get("inspect")
    if inspect:
        inspect.getmodule(compile("", "/nowhere", "exec"))


# ---- in the new process ----


def real(args, env):
    os.execve(BIN + "/" + (os.path.basename(args[0]) or b"python").decode(), args, env)


def stream(fd, name, mode):
    try:
        os.fstat(fd)
    except OSError:
        return None
    now = mode == "w" and frozen[fd][2]
    b = open(fd, mode + "b", 0 if now else -1, closefd=False)
    raw = b if now else b.raw
    raw.name = name
    tty = raw.isatty()
    old = frozen[fd]
    import io

    t = io.TextIOWrapper(b, old[0], old[1], "\n" if fd else None, line_buffering=not now and (fd == 2 or bool(fd and tty)), write_through=bool(now))
    t.mode = mode
    return t


def interpreter_env(env):
    """Variables that a new interpreter would look at. PYTHON_VERSION and the like are not among them."""
    return {k: v for k, v in env.items() if k[:6] == b"PYTHON" and k[6:7] not in (b"_", b"") or k[:3] == b"LC_" or k in (b"LANG", b"LANGUAGE")}


debug = False


def thawed():
    with open("/proc/self/cmdline", "rb", 0) as f:
        args = f.read().split(b"\0")[:-1]
    with open("/proc/self/environ", "rb", 0) as f:
        pairs = [e.split(b"=", 1) for e in f.read().split(b"\0")[:-1] if b"=" in e[1:]]
    env = dict(reversed(pairs))
    argv = [os.fsdecode(a) for a in args]
    prog = os.path.basename(argv[0])
    if prog.startswith("pytest") or prog.startswith("py.test"):
        # The script that pip made, started the way its first line says.
        argv[:1] = [BIN + "/python3", BIN + "/" + prog]
    what = argv[1] if len(argv) > 1 else ""
    path = env.pop(b"PYTHONPATH", None)
    same = interpreter_env(env) == start_env
    if path is not None:
        env[b"PYTHONPATH"] = path
    what = what or "-"
    if not same or (what[0] == "-" and what not in ("-c", "-m", "-")) or (what in ("-c", "-m") and len(argv) < 3):
        real(args, env)
    if what == "-" and os.isatty(0):
        real(args, env)
    if what[0] != "-" and not os.path.isfile(what):
        real(args, env)
    if startup_files() != start_files:
        real(args, env)
    if b"HOME" in env and os.path.isdir(os.fsdecode(env[b"HOME"]) + user_site):
        real(args, env)

    for k in [k for k in os_environ if k not in env]:
        del os_environ[k]
    for k, v in env.items():
        if os_environ.get(k) != v:
            os_environ[k] = v
    with open("/proc/self/status", "rb", 0) as f:
        ignored = int(f.read().split(b"SigIgn:")[1].split(None, 1)[0], 16)
    for n in range(1, 65):
        if ignored >> n - 1 & 1 and n not in (signal.SIGKILL, signal.SIGSTOP, 32, 33):
            signal.signal(n, signal.SIG_IGN)
    signal.signal(signal.SIGPIPE, signal.SIG_IGN)
    signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
    if not ignored >> signal.SIGINT - 1 & 1:
        signal.signal(signal.SIGINT, signal.default_int_handler)
    global debug
    debug = b"SNOWGLOB_READY_DEBUG" in env
    if b"TZ" in env:
        import time

        time.tzset()

    sys.stdin, sys.stdout, sys.stderr = stream(0, "<stdin>", "r"), stream(1, "<stdout>", "w"), stream(2, "<stderr>", "w")
    sys.__stdin__, sys.__stdout__, sys.__stderr__ = sys.stdin, sys.stdout, sys.stderr
    sys.orig_argv = argv[:]
    sys.executable = BIN + "/" + (prog if prog.startswith("python") else "python3")
    sys._base_executable = sys.executable
    site = sys.modules.get("site")
    if site is not None:
        site.USER_BASE = site.USER_SITE = None
        site.getusersitepackages()
    main = type(sys)("__main__")
    main.__annotations__ = {}
    main.__builtins__ = builtins
    sys.modules["__main__"] = main
    sys.path[:0] = [os.path.abspath(p) if p else os.getcwd() for p in os.fsdecode(path).split(":")] if path else []
    argv0 = sys.argv = argv[1:]
    del argv[:2]
    if what == "-m":
        sys.argv[0] = "-m"
        name = argv.pop(0)
        sys.argv = ["-m", *argv]
        sys.path.insert(0, os.getcwd())
        import runpy

        return compile("_run_module_as_main(name)", "<call>", "eval"), {"name": name, "_run_module_as_main": runpy._run_module_as_main}, False
    if what == "-c":
        text = argv.pop(0)
        sys.argv = ["-c", *argv]
        sys.path.insert(0, "")
        main.__loader__ = boot.BuiltinImporter
        return (lambda: compile(text + "\n", "<string>", "exec", dont_inherit=True)), main.__dict__, False
    if what == "-":
        sys.argv = argv0 or [""]
        sys.path.insert(0, "")
        main.__loader__ = boot.BuiltinImporter
        main.__file__, main.__cached__ = "<stdin>", None
        parts = []
        while part := os.read(0, 1 << 20):
            parts.append(part)
        return (lambda: compile(b"".join(parts), "<stdin>", "exec", dont_inherit=True)), main.__dict__, True
    SourceFileLoader = sys.modules["_frozen_importlib_external"].SourceFileLoader
    sys.path.insert(0, os.path.dirname(os.path.realpath(what)))
    main.__file__ = file = what if what[0] == "/" else os.getcwd() + "/" + what
    main.__cached__ = None
    main.__loader__ = SourceFileLoader("__main__", file)

    with open(what, "rb") as f:
        text = f.read()
    return (lambda: compile(text, file, "exec", dont_inherit=True)), main.__dict__, True


record()
gc, signal = sys.modules["gc"], sys.modules["signal"]
frozen = {i: (s.encoding, s.errors, i > 0 and s.write_through) for i, s in enumerate((sys.stdin, sys.stdout, sys.stderr))}
start_env = interpreter_env(dict(os.environb))
user_site = "/.local/lib/python%d.%d/site-packages" % sys.version_info[:2]
site_dirs = [p for p in sys.path[1:] if os.path.isdir(p)]
start_files = startup_files()
fill_caches()
put_away()
for name in stash:
    closure(name)
sys.path.pop(0)
sys.meta_path.insert(0, Kept)
for n in (signal.SIGINT, signal.SIGPIPE, signal.SIGXFSZ):
    signal.signal(n, signal.SIG_DFL)
for n in [n for n in sys.path_importer_cache if not n.startswith(sys.prefix)]:
    del sys.path_importer_cache[n]
gc.collect()
gc.freeze()
if os.fork():
    print(f"ready: {len(stash)} modules")
    sys.stdout.flush()
    os._exit(0)
run, space, flush = thawed()
try:
    if callable(run):
        run = run()
    # At the lowest level, so that programs see one stack frame that is not theirs, and not more.
    exec(run, space)
    if flush:
        for f in (sys.stderr, sys.stdout):
            f is None or f.flush()
except SystemExit:
    raise
except BaseException as e:
    if flush:
        for f in (sys.stderr, sys.stdout):
            f is None or f.flush()
    tb = e.__traceback__
    while tb is not None and tb.tb_frame.f_code.co_filename in (__file__, "<call>"):
        tb = tb.tb_next
    sys.excepthook(type(e), e.with_traceback(tb), tb)
    sys.excepthook = lambda *a: None
    raise
