#!/usr/bin/env python3
"""gvisor.py SRC DEPS OUT [-j N] [NAME...]: builds gVisor's system call tests (Apache 2.0, github.com/google/gvisor) from a source tree
SRC into OUT/bin, linked statically, without Bazel. DEPS is a prefix where abseil, googletest and google/benchmark are
installed, at the versions of SRC/MODULE.bazel (cmake, C++17: -DCMAKE_INSTALL_PREFIX=DEPS). What does not build is
listed in OUT/unbuilt.txt with its first error. NAME: build only these.SRC must be a checkout you trust: its BUILD files are run as Python.
"""
import argparse, concurrent.futures, pathlib, re, subprocess, sys
p = argparse.ArgumentParser(); p.add_argument("src"); p.add_argument("deps"); p.add_argument("out"); p.add_argument("name", nargs="*"); p.add_argument("-j", type=int, default=4)
a = p.parse_args()
SRC, DEPS, OUT = (pathlib.Path(x).resolve() for x in (a.src, a.deps, a.out))
TESTS, LIBS = {}, {}

def read(pkg):
    """The rules of a BUILD file: it is run as Python, with rules that only note their sources and what they need."""
    def rule(kind):
        def f(*_, name="", srcs=(), deps=(), **__):
            label = f"//{pkg}:{name}"
            LIBS[label] = ([SRC / pkg / s for s in srcs if not s.startswith((":", "/")) and s.endswith(".cc")],
                           [d if d.startswith(("//", "@")) else f"//{pkg}:{d.lstrip(':')}" for d in list(deps) if isinstance(d, str)])
            if kind == "cc_binary" and pkg == "test/syscalls/linux" and name.endswith("_test"): TESTS[name[:-5]] = label
            return []  # helpers such as coreutil() stand in sums of dependencies
        return f
    class Any(dict):
        def __missing__(self, k):
            if k == "select_gtest": return lambda **_: []
            if k == "select_system": return lambda *a, **_: []
            if k == "select": return lambda d: d.get("//conditions:default", [])
            return rule(k)
    exec(compile((SRC / pkg / "BUILD").read_text(), pkg, "exec"), Any({"__builtins__": {"glob": lambda *a, **k: [], "True": True, "False": False}}))

read("test/util"); read("test/syscalls/linux")

def closure(label, seen):
    if label in seen or label not in LIBS: return
    seen[label] = True
    for d in LIBS[label][1]: closure(d, seen)

FLAGS = ["-std=c++17", "-O1", "-w", "-pthread", f"-I{SRC}", f"-I{DEPS}/include"]
def obj(cc):
    o = OUT / "obj" / (str(cc.relative_to(SRC)).replace("/", "_")[:-3] + ".o")
    if not o.exists():
        r = subprocess.run(["g++", *FLAGS, "-c", str(cc), "-o", str(o) + ".new"], capture_output=True, text=True)
        if r.returncode: return next((l for l in r.stderr.splitlines() if "error" in l), r.stderr[:200])
        pathlib.Path(str(o) + ".new").rename(o)
    return o

(OUT / "obj").mkdir(parents=True, exist_ok=True); (OUT / "bin").mkdir(exist_ok=True)
# Bazel puts a test's data files where its "runfiles" library finds them. Here a path is taken as it is.
RUNFILES = OUT / "obj/runfiles.o"
(OUT / "obj/runfiles.cc").write_text('#include <string>\nnamespace gvisor { namespace testing { std::string RunfilePath(std::string p) { return p; } } }\n')
subprocess.run(["g++", *FLAGS, "-c", str(OUT / "obj/runfiles.cc"), "-o", str(RUNFILES)], check=True)
names = a.name or sorted(TESTS)
need = {}
for n in names:
    seen = {}; closure(TESTS[n], seen)
    need[n] = [s for label in seen for s in LIBS[label][0] if s.name != "test_util_runfiles.cc"]
with concurrent.futures.ThreadPoolExecutor(a.j) as ex:
    built = dict(zip(*(lambda s: (s, ex.map(obj, s)))(sorted({c for v in need.values() for c in v}))))
LIB = sorted(DEPS.glob("lib*/libabsl_*.a")) + [next(DEPS.glob(f"lib*/lib{n}.a")) for n in ("gmock", "gtest", "benchmark")]
def link(n):
    bad = next((built[c] for c in need[n] if isinstance(built[c], str)), None)
    if bad: return bad
    r = subprocess.run(["g++", "-static", "-s", "-pthread", "-o", str(OUT / "bin" / n), *(str(built[c]) for c in need[n]), str(RUNFILES),
                        "-Wl,--start-group", *map(str, LIB), "-lrt", "-Wl,--end-group"], capture_output=True, text=True)
    return "" if not r.returncode else next((l for l in r.stderr.splitlines() if "undefined" in l or "error" in l), r.stderr[:200])
with concurrent.futures.ThreadPoolExecutor(a.j) as ex: errors = {n: e for n, e in zip(names, ex.map(link, names)) if e}
(OUT / "unbuilt.txt").write_text("".join(f"{n}: {e}\n" for n, e in sorted(errors.items())))
print(f"{len(names) - len(errors)} of {len(names)} built in {OUT}/bin, {len(errors)} not: {OUT}/unbuilt.txt")
