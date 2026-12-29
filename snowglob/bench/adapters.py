"""Competitor adapters.

An adapter turns "run this guest program" into something the C runner can time. To add a competitor, subclass Adapter,
implement `launch` (and optionally check/prepare/close/branch) and add an instance to ALL. Nothing else needs to change.

Guest programs are named by their path inside the guest root filesystem, e.g. /bench/kern or /bin/sh. The same
Alpine 3.25 root (python:3.14-alpine, or postgres:19-alpine for root="pg") is provided for x86-64 and riscv64.
"""
import dataclasses, glob, hashlib, json, os, shutil, signal, socket, subprocess, time, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
C = os.environ.get("SNOWGLOB_BENCH_CACHE", HERE + "/.cache")
RUN = C + "/run"
ENV = {"PATH": "/usr/local/bin:/usr/bin:/bin:/usr/local/sbin:/usr/sbin:/sbin", "HOME": "/root", "LC_ALL": "C",
       "PYTHONHASHSEED": "0", "PYTHONDONTWRITEBYTECODE": "1"}
STATIC = {"/bench/kern", "/bench/sqlite3", "/bench/speedtest1"}  # static executables: no loader, no file access needed
NCPU = os.cpu_count()


class Unsupported(Exception):
    """The competitor cannot run this workload by design. The message goes into the report."""


@dataclasses.dataclass
class Guest:
    argv: list
    root: str = "rootfs"   # "rootfs" or "pg"
    uid: int = 0


@dataclasses.dataclass
class Launch:
    """What the runner executes. Either argv (a fresh process per instance; "%i" becomes a unique number) or
    connect + request (one connection per instance; the reply is the output)."""
    argv: list = None
    chroot: str = None
    uid: int = None
    stdin: str = None
    connect: str = None
    request: bytes = None
    half_close: bool = True
    env: dict = None

    def options(self):
        o = []
        for k, v in (("--chroot", self.chroot), ("--uid", self.uid), ("--stdin", self.stdin), ("--connect", self.connect)):
            if v is not None:
                o += [k, str(v)]
        if self.connect:
            path = f"{RUN}/req-{hashlib.sha1(self.request).hexdigest()[:12]}"
            open(path, "wb").write(self.request)
            o += ["--request", path] + ([] if self.half_close else ["--no-half-close", "1"])
        return o + (["--"] + self.argv if self.argv else [])


def runner(launch, *opts, timeout=60, wait=None):
    """Run the C runner and return its JSON records."""
    cmd = [C + "/bin/runner", "--timeout", str(timeout), *map(str, opts), *launch.options()]
    p = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, env=launch.env or ENV, timeout=wait)
    recs = [json.loads(l, strict=False) for l in p.stdout.decode().splitlines()]
    if p.returncode:
        raise RuntimeError("runner: " + p.stderr.decode()[-300:])
    return recs, p.stderr.decode(errors="replace")


class Adapter:
    name = "?"
    isa = "x86-64"            # what the guest binaries are compiled for
    kind = ""                 # what separates the guest from the host, in a few words
    start = "cold"            # "cold": a new instance from nothing. "warm": a clone of prepared state
    patience = 1              # multiplies the time budget per cell, so that slow starters still get a usable sample count
    host_programs = ()        # must exist, else the competitor is reported as unavailable
    branches = False

    def check(self):
        """Return None when usable here, otherwise the reason."""
        for p in self.host_programs:
            if not shutil.which(p):
                return f"{os.path.basename(p)} is not installed (setup.sh failed or was not run)"

    def version(self):
        return ""

    def prepare(self):
        """One-time work that a deployment does ahead of time (compile, snapshot, start a server). Its time is recorded."""

    def launch(self, g):
        raise NotImplementedError

    def output(self, rec):
        """The guest's stdout, given the runner's record."""
        return rec["out"]

    def branch(self, mib, touch, n):
        """Return n dicts {v, first, full, out} (ns) for n variants of one state."""
        raise Unsupported("no way to clone a running instance")

    def close(self):
        pass


def sh(*a, **k):
    return subprocess.run(a, capture_output=True, text=True, **k).stdout.strip()


def rebuilt(adapter, mib, touch, n):
    """The alternative to forking: build the whole state again for each variant."""
    recs = []
    for v in range(n):
        r = runner(adapter.launch(Guest(["/bench/kern", "variant", str(mib), str(v), str(touch)])))[0][0]
        recs.append({"v": v, "first": r["first"], "full": r["last"], "out": adapter.output(r)})
    return recs


# ---------------------------------------------------------------- native ISA

class Native(Adapter):
    name, kind = "native", "none (chroot)"
    branches = True

    def launch(self, g):
        return Launch(g.argv, chroot=f"{C}/{g.root}/x86_64", uid=g.uid or None)

    def branch(self, mib, touch, n):
        return rebuilt(self, mib, touch, n)


class ForkWarm(Adapter):
    """fork() from a parent that is already initialised: the floor for "clone a warm process" on this kernel."""
    name, kind, start = "fork-warm", "none (address space)", "warm"
    branches = True

    def prepare(self):
        self.servers = {}
        self.serve("kern", ["/bench/kern", "serve"])
        self.serve("python", ["/usr/local/bin/python3", "/bench/pyserve.py"])

    def serve(self, key, argv, *extra):
        root = f"{C}/rootfs/x86_64"
        path = f"/run/bench-{key}.sock"
        if os.path.exists(root + path):
            os.unlink(root + path)
        p = subprocess.Popen(argv + [path, *extra], stdout=subprocess.PIPE, stdin=subprocess.DEVNULL, env=ENV, cwd="/",
                             preexec_fn=lambda: os.chroot(root))
        if p.stdout.readline() != b"ready\n":
            raise RuntimeError(f"{key} server did not start")
        self.servers[key] = (p, "unix:" + root + path)

    def launch(self, g):
        if g.argv[1:2] == ["variant"]:
            raise Unsupported("a warm parent already holds the state; see branch and explore")
        if g.argv[0] == "/bench/kern":
            return Launch(connect=self.servers["kern"][1], request=(" ".join(g.argv[1:]) + "\n").encode())
        if g.argv[0].endswith("python3") and g.argv[1] == "-c":
            return Launch(connect=self.servers["python"][1], request=g.argv[2].encode())
        raise Unsupported("the warm parent only holds the kernels and a Python interpreter")

    def branch(self, mib, touch, n):
        self.serve("state", ["/bench/kern", "serve"], str(mib))
        try:
            out = []
            for v in range(n):
                r = runner(Launch(connect=self.servers["state"][1], request=f"variant {v} {touch}\n".encode()))[0][0]
                out.append({"v": v, "first": r["first"], "full": r["last"], "out": r["out"]})
            return out
        finally:
            p, _ = self.servers.pop("state")
            p.kill(), p.wait()

    def close(self):
        for p, _ in getattr(self, "servers", {}).values():
            p.kill(), p.wait()


class Bwrap(Adapter):
    name, kind, host_programs = "bubblewrap", "namespaces, shared kernel", ("bwrap",)

    def version(self):
        return sh("bwrap", "--version")

    def launch(self, g):
        root = f"{C}/{g.root}/x86_64"
        a = ["bwrap", "--ro-bind", root, "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--unshare-all", "--die-with-parent"]
        if g.root == "pg":
            a += ["--bind", root + "/pgdata", "/pgdata"]
        return Launch(a + g.argv, uid=g.uid or None)  # with a uid: rootless, through a user namespace


def bundle(g, stdin_tty=False):
    """An OCI bundle; the same config.json for runc, crun and gVisor."""
    key = hashlib.sha1(json.dumps([g.argv, g.root, g.uid]).encode()).hexdigest()[:12]
    d = f"{RUN}/bundle-{key}"
    os.makedirs(d, exist_ok=True)
    if not os.path.exists(d + "/config.json"):
        subprocess.run(["runc", "spec"], cwd=d, check=True)
        c = json.load(open(d + "/config.json"))
        c["ociVersion"] = "1.0.2"
        c["root"] = {"path": f"{C}/{g.root}/x86_64", "readonly": True}
        c["process"].update(terminal=False, args=g.argv, env=[f"{k}={v}" for k, v in ENV.items()], user={"uid": g.uid, "gid": g.uid})
        c["mounts"].append({"destination": "/tmp", "type": "tmpfs", "source": "tmpfs", "options": ["nosuid", "mode=1777"]})
        if g.root == "pg":
            c["mounts"].append({"destination": "/pgdata", "type": "bind", "source": f"{C}/pg/x86_64/pgdata", "options": ["rbind", "rw"]})
        json.dump(c, open(d + "/config.json", "w"))
    return d


class Oci(Adapter):
    kind = "namespaces, cgroup, seccomp; shared kernel"

    def __init__(self, name):
        self.name, self.host_programs = name, (name,)

    def version(self):
        return sh(self.name, "--version").splitlines()[0]

    def launch(self, g):
        return Launch([self.name, f"--root={RUN}/{self.name}", "run", "--bundle", bundle(g), "b-%i"])


class Gvisor(Adapter):
    name, kind = "gvisor", "user-space kernel (systrap)"
    BIN = C + "/bin/gvisor/runsc"
    FLAGS = [BIN, "--platform=systrap", "--network=none", f"--root={RUN}/runsc"]
    host_programs = (BIN,)

    def version(self):
        return sh(self.BIN, "--version").splitlines()[0] + " systrap"

    def launch(self, g):
        return Launch(self.FLAGS + ["run", "--bundle", bundle(g), "b-%i"])


class Wasmtime(Adapter):
    """Modules are compiled ahead of time, as a service would. Python is CPython 3.14.11 for WASI, not the Alpine build."""
    name, isa, kind = "wasmtime", "wasm32", "wasm sandbox, one process each"
    W = C + "/wasm/wasmtime"
    host_programs = (W,)

    def version(self):
        return sh(self.W, "--version")

    def launch(self, g):
        base = [self.W, "run", "--allow-precompiled"]
        if g.argv[0] in STATIC:
            if g.argv[1] in ("fork", "pipe"):
                raise Unsupported("WASI has no fork")
            return Launch(base + [f"{C}/guest/wasm32/{os.path.basename(g.argv[0])}.cwasm"] + g.argv[1:])
        if g.argv[0].endswith("python3"):
            p = C + "/wasm/python"
            return Launch(base + ["-W", "max-wasm-stack=8388608", "--env", "PYTHONHASHSEED=0", "--env", "PYTHONDONTWRITEBYTECODE=1",
                                  "--dir", p + "/lib::/lib", "--dir", C + "/guest/bench::/bench", p + "/python.cwasm"] + g.argv[1:])
        raise Unsupported("no WASI build of this program (no fork/exec in WASI)")


class PGlite(Adapter):
    name, isa, kind, host_programs = "pglite", "wasm32", "V8 isolate in one node process", ("node",)

    def check(self):
        return super().check() or (None if os.path.isdir(C + "/pglite/node_modules") else "npm package not installed")

    def version(self):
        return "PGlite " + json.load(open(C + "/pglite/node_modules/@electric-sql/pglite/package.json"))["version"] + ", node " + sh("node", "--version")

    def prepare(self):
        self.data = RUN + "/pglite-data"
        r = runner(self._launch("version"), timeout=60)[0][0]
        assert "answer=500500" in r["out"], r

    def _launch(self, *a):
        return Launch([shutil.which("node"), C + "/pglite/pglite.mjs", self.data, *a])

    def launch(self, g):
        if g.root != "pg":
            raise Unsupported("Postgres only")
        return self._launch()


# ---------------------------------------------------------------- checkpoint / restore

LINE = "print('hi')"


class Snapshots(Adapter):
    """Base for "restore a checkpoint of a warm guest". One checkpoint holds a Python interpreter with its imports done, blocked
    just before it reads its code; another (branch) holds a state of `mib` MiB."""
    start = "warm"
    branches = True
    code = None

    def snapshot(self, tag, argv):
        raise NotImplementedError

    def restore(self, tag, payload):
        raise NotImplementedError

    def prepare(self):
        self.snapshot("python", self.py)

    def launch(self, g):
        if g.argv[0].endswith("python3") and g.argv[1] == "-c":
            return self.restore("python", g.argv[2])
        raise Unsupported("a checkpoint holds one prepared program; only the warm Python one is made")

    def branch(self, mib, touch, n):
        self.snapshot("state", self.kern(mib, touch))
        out = []
        for v in range(n):
            r = runner(self.restore("state", str(v)))[0][0]
            out.append({"v": v, "first": r["first"], "full": r["last"], "out": self.output(r)})
        return out

    @staticmethod
    def payload(tag, text):
        p = f"{RUN}/payload-{hashlib.sha1((tag + text).encode()).hexdigest()[:10]}"
        open(p, "w").write(text + "\n")
        return p

    py = ["/usr/local/bin/python3", "/bench/warm.py", "-"]

    @staticmethod
    def kern(mib, touch):
        return ["/bench/kern", "warmread", str(mib), str(touch)]


class Criu(Snapshots):
    """The dumped process polls for a file; the file is put in place before each restore and holds the code or variant."""
    name, kind = "criu-restore", "PID namespace, shared kernel"
    BIN = C + "/bin/criu"
    host_programs = (BIN, "unshare")

    def version(self):
        return " ".join(sh(self.BIN, "--version").split())

    def snapshot(self, tag, argv):
        d = f"{RUN}/criu-{tag}"
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(d)
        go, root = f"{d}/go", f"{C}/rootfs/x86_64"
        argv = [root + argv[0]] + argv[1:] if argv[0] in STATIC else argv
        if tag == "python":  # run from the host view through the image's own loader: CRIU cannot dump a chrooted task reliably
            argv = [f"{root}/lib/ld-musl-x86_64.so.1", "--library-path", f"{root}/usr/local/lib:{root}/usr/lib:{root}/lib",
                    root + "/usr/local/bin/python3.14", root + "/bench/warm.py", go]
        else:
            argv = [argv[0], "warmfile"] + argv[2:] + [go]
        env = dict(ENV, PYTHONHOME=root + "/usr/local")
        out = open(d + "/out", "wb")
        p = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=out, stderr=out, env=env, start_new_session=True, cwd="/")
        for _ in range(3000):
            if b"ready\n" in open(d + "/out", "rb").read():
                break
            time.sleep(0.01)
        else:
            raise RuntimeError("warm process never became ready: " + open(d + "/out").read()[-200:])
        r = subprocess.run([self.BIN, "dump", "-t", str(p.pid), "-D", d, "--shell-job", "-o", "dump.log"], capture_output=True, text=True)
        p.wait()
        if r.returncode:
            raise RuntimeError("criu dump: " + (r.stderr + open(d + "/dump.log").read())[-300:])

    def restore(self, tag, text):
        d = f"{RUN}/criu-{tag}"
        open(d + "/go.tmp", "w").write(text + "\n")
        os.rename(d + "/go.tmp", d + "/go")
        name = (d + "/out").lstrip("/")
        return Launch(["unshare", "--pid", "--fork", "--mount-proc", self.BIN, "restore", "-D", d, "--shell-job", "-o", "/dev/null",
                       "--inherit-fd", f"fd[1]:{name}", "--inherit-fd", f"fd[2]:{name}"])


class GvisorRestore(Snapshots):
    name, kind, host_programs = "gvisor-restore", "user-space kernel (systrap)", (Gvisor.BIN,)
    version = Gvisor.version
    BIN = Gvisor.BIN

    def snapshot(self, tag, argv):
        d = f"{RUN}/runsc-ckpt-{tag}"
        shutil.rmtree(d, ignore_errors=True)
        g = Guest(argv)
        cid = f"ckpt-{os.getpid()}-{time.monotonic_ns()}"
        p = subprocess.Popen(Gvisor.FLAGS + ["run", "--bundle", bundle(g), cid], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=ENV)
        if p.stdout.readline() != b"ready\n":
            raise RuntimeError("warm container never became ready")
        r = subprocess.run(Gvisor.FLAGS + ["checkpoint", f"--image-path={d}", cid], capture_output=True, text=True)
        p.stdin.close(), p.wait()
        subprocess.run(Gvisor.FLAGS + ["delete", "-force", cid], capture_output=True)
        if r.returncode:
            raise RuntimeError("runsc checkpoint: " + r.stderr[-300:])
        self.bundles = {**getattr(self, "bundles", {}), tag: bundle(g)}

    def restore(self, tag, text):
        return Launch(Gvisor.FLAGS + ["restore", "--bundle", self.bundles[tag], f"--image-path={RUN}/runsc-ckpt-{tag}", "r-%i"],
                      stdin=self.payload("gvisor", text))


# ---------------------------------------------------------------- full-system emulation

class Tcg(Adapter):
    """A whole Linux 7.3 guest without KVM: x86-64 on QEMU's `microvm` machine, riscv64 on `virt` (there is no riscv microvm).
    Kernel unpacked in advance, 1 vCPU, 512 MiB, root on read-only squashfs + tmpfs overlay."""
    kind, patience = "emulated machine, own kernel", 4

    def __init__(self, arch):
        self.arch, self.isa = arch, {"x86_64": "x86-64"}.get(arch, arch)
        self.name = {"x86_64": "tcg-microvm", "riscv64": "tcg-virt-rv64"}[arch]
        self.host_programs = ("qemu-system-" + arch,)

    def check(self):
        return super().check() or (None if os.path.exists(f"{C}/vm/{self.arch}/kernel") else "guest kernel not built")

    def version(self):
        return sh(self.host_programs[0], "--version").splitlines()[0]

    def args(self, g):
        v, extra = f"{C}/vm/{self.arch}", ""
        if self.arch == "x86_64":
            m = ["-M", "microvm,rtc=on", "-cpu", "max"]
            khz = int(float(next(l.split(":")[1] for l in open("/proc/cpuinfo") if "MHz" in l)) * 1000)
            # without KVM the microvm has no clock to calibrate the TSC against, so the kernel is told
            extra = f" tsc_early_khz={khz} lpj={khz} no_timer_check tsc=reliable"
        else:
            m = ["-M", "virt", "-cpu", "rv64"]
        cmd = "\x01".join(g.argv).encode().hex() + (f".{g.uid}" if g.uid else "")
        if len(cmd) > 1700:
            raise Unsupported("command too long for the kernel command line")
        return [shutil.which(self.host_programs[0]), *m, "-accel", "tcg", "-m", "512", "-smp", "1", "-nodefaults", "-no-user-config",
                "-nographic", "-no-reboot", "-kernel", v + "/kernel", "-initrd", v + "/initrd.img",
                "-append", f"quiet reboot=t panic=-1{extra} snowglob.cmd={cmd}",
                "-drive", f"if=none,id=d,file={v}/{g.root}.sqfs,format=raw,readonly=on", "-device", "virtio-blk-device,drive=d",
                "-device", "virtio-serial-device", "-chardev", "stdio,id=o,signal=off", "-device", "virtconsole,chardev=o"]

    def launch(self, g):
        return Launch(self.args(g))


class TcgRestore(Snapshots):
    def __init__(self, arch):
        self.vm = Tcg(arch)
        self.name, self.isa, self.kind, self.host_programs = self.vm.name + "-restore", self.vm.isa, self.vm.kind, self.vm.host_programs

    def check(self):
        return self.vm.check()

    def version(self):
        return self.vm.version()

    def snapshot(self, tag, argv):
        q, img = f"{RUN}/qmp-{self.name}", f"{RUN}/{self.name}-{tag}.mig"
        args = self.vm.args(Guest(argv))
        p = subprocess.Popen(args + ["-qmp", f"unix:{q},server=on,wait=off"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=ENV)
        try:
            if p.stdout.readline() != b"ready\n":
                raise RuntimeError("warm VM never became ready")
            s = socket.socket(socket.AF_UNIX)
            s.connect(q)
            f = s.makefile("rw")
            f.readline()

            def qmp(cmd, **a):
                f.write(json.dumps({"execute": cmd, "arguments": a}) + "\n"), f.flush()
                while True:
                    r = json.loads(f.readline())
                    if "event" not in r:
                        return r
            qmp("qmp_capabilities")
            qmp("migrate-set-parameters", **{"max-bandwidth": 1 << 34})
            qmp("migrate", uri=f"file:{img}")
            while (st := qmp("query-migrate")["return"].get("status")) not in ("completed", "failed"):
                time.sleep(0.02)
            if st == "failed":
                raise RuntimeError("migration to file failed")
        finally:
            p.kill(), p.wait()
        self.incoming = {**getattr(self, "incoming", {}), tag: args + ["-incoming", f"file:{img}"]}

    def restore(self, tag, text):
        return Launch(self.incoming[tag], stdin=self.payload("tcg", text))


# ---------------------------------------------------------------- user-mode emulation

class QemuUser(Adapter):
    """The riscv64 root filesystem in a chroot; binfmt_misc hands every riscv64 executable to qemu-riscv64."""
    name, isa, kind = "qemu-user", "riscv64", "none (emulated syscalls reach the host kernel)"
    host_programs = ("qemu-riscv64-static",)
    branches = True

    def check(self):
        return super().check() or (None if os.path.exists("/proc/sys/fs/binfmt_misc/snowglob-bench-riscv64") else "binfmt entry missing: run binfmt.py")

    def version(self):
        return sh("qemu-riscv64-static", "--version").splitlines()[0]

    def launch(self, g):
        return Launch(g.argv, chroot=f"{C}/{g.root}/riscv64", uid=g.uid or None)

    def branch(self, mib, touch, n):
        return rebuilt(self, mib, touch, n)


class Blink(Adapter):
    name, isa, kind = "blink", "x86-64", "none (emulated syscalls reach the host kernel)"
    host_programs = (C + "/bin/blink",)

    def version(self):
        return "git " + sh("git", "-C", C + "/src/blink", "rev-parse", "--short", "HEAD")

    def launch(self, g):
        return Launch(["/bench/blink"] + g.argv, chroot=f"{C}/{g.root}/x86_64", uid=g.uid or None)


class Embedded(Adapter):
    """libriscv and Risky: single-process RV64 Linux sandboxes. Their CLIs run the static guest programs."""
    isa, branches = "riscv64", True

    def static(self, g):
        if g.argv[0] not in STATIC:
            raise Unsupported(self.why)
        if g.argv[1] in ("fork", "pipe"):
            raise Unsupported("one guest process only: no fork")
        return f"{C}/guest/riscv64/{os.path.basename(g.argv[0])}"

    def driver(self, *argv, n):
        p = subprocess.run(list(map(str, argv)), capture_output=True, text=True, timeout=120)
        rows = [json.loads(l) for l in p.stdout.splitlines()]
        if p.returncode or len(rows) != n + 1:
            raise RuntimeError(f"exit {p.returncode}: " + p.stderr[-200:])
        self.extra = rows.pop()
        for r in rows:
            r["out"] = r["out"].replace("|", "\n")
        return rows


class Libriscv(Embedded):
    kind = "in-process sandbox"
    why = "its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run"

    def __init__(self, engine):
        self.engine, self.name = engine, {"interp": "libriscv", "asmjit": "libriscv-asmjit", "aot": "libriscv-aot"}[engine]
        self.host_programs = (f"{C}/bin/rvlinux-{engine}",)
        self.branches = engine == "interp"

    def version(self):
        return "git " + sh("git", "-C", C + "/src/libriscv", "rev-parse", "--short", "HEAD") + {"interp": ", interpreter", "asmjit": ", asmjit", "aot": ", gcc-translated, cached"}[self.engine]

    def prepare(self):
        if self.engine == "aot":  # the first run compiles the guest with gcc in the background, then caches it in /tmp
            runner(self.launch(Guest(["/bench/kern", "echo"])), timeout=600)

    def launch(self, g):
        if self.engine == "aot" and g.argv[0] in STATIC - {"/bench/kern"} and not os.path.exists(f"{C}/log/aot-{os.path.basename(g.argv[0])}"):
            raise Unsupported("not translated ahead of time (setup.sh aot takes about 8 minutes per sqlite program)")
        return Launch([f"{C}/bin/rvlinux-{self.engine}", "-s", "-m", "1024", "-f", "0", "--", self.static(g)] + g.argv[1:])

    def branch(self, mib, touch, n):
        return self.driver(C + "/bin/branch-libriscv", C + "/guest/riscv64/kern", mib, touch, n, n=n)


class Risky(Embedded):
    kind = "in-process sandbox with capability checks"
    why = "its CLI has no file system and Risky has no processes, so image programs do not run"

    def __init__(self, engine):
        self.engine, self.name = engine, "risky-jit" if engine == "jit" else "risky-interp"
        self.host_programs = (C + "/bin/risky",)

    def version(self):
        return "git " + sh("git", "-C", C + "/src/risky", "rev-parse", "--short", "HEAD") + (", JIT" if self.engine == "jit" else ", predecoded interpreter")

    def launch(self, g):
        return Launch([C + "/bin/risky", "run", self.static(g), "--engine", self.engine, "--mem", str(1 << 30), "--instructions", "0", "--"] + g.argv[1:])

    def branch(self, mib, touch, n):
        return self.driver(C + "/bin/branch-risky", C + "/guest/riscv64/kern", mib, touch, n, self.engine, n=n)


# ---------------------------------------------------------------- snowglob (plugs in when the engine exists)

class SnowglobCli(Adapter):
    """Set SNOWGLOB_CMD to a command prefix that runs one guest command from the riscv64 root in a fresh machine, for example
    SNOWGLOB_CMD="/path/to/snowglob run --rootfs {root} --". {root} is replaced by the directory of the riscv64 root filesystem."""
    name, isa, kind = "snowglob", "riscv64", "software MMU, own kernel"

    def check(self):
        if not os.environ.get("SNOWGLOB_CMD"):
            return "engine not available yet (set SNOWGLOB_CMD)"

    def launch(self, g):
        return Launch([a.replace("{root}", f"{C}/{g.root}/riscv64") for a in os.environ["SNOWGLOB_CMD"].split()] + g.argv)


class SnowglobHttp(Adapter):
    """Set SNOWGLOB_URL (http://127.0.0.1:PORT), SNOWGLOB_KEY and SNOWGLOB_TEMPLATE. Uses the HTTP API of docs/HTTP_API.md: POST .../rpc for
    Python, .../exec otherwise, over loopback, one connection per request, a new session each round. The template must
    contain /bench (see README). Output is taken from result.output and still verified; `first` is the reply's first byte."""
    name, isa, kind, start = "snowglob-http", "riscv64", "software MMU, own kernel", "warm"

    def check(self):
        if not os.environ.get("SNOWGLOB_URL"):
            return "engine not available yet (set SNOWGLOB_URL)"

    def call(self, method, path, body=None):
        req = urllib.request.Request(os.environ["SNOWGLOB_URL"] + path, method=method, data=json.dumps(body).encode() if body else None,
                                     headers={"Authorization": "Bearer " + os.environ.get("SNOWGLOB_KEY", ""), "Content-Type": "application/json"})
        return json.load(urllib.request.urlopen(req))

    def prepare(self):
        self.session = f"bench-{os.getpid()}"
        self.call("POST", "/v1/sessions", {"session_id": self.session, "template": os.environ.get("SNOWGLOB_TEMPLATE", "default")})

    def launch(self, g):
        import shlex
        if g.argv[0].endswith("python3") and g.argv[1] == "-c":
            verb, body = "rpc", {"code": g.argv[2], "ephemeral": True}
        else:
            verb, body = "exec", {"command": shlex.join(g.argv)}
        data = json.dumps(body).encode()
        port = os.environ["SNOWGLOB_URL"].rsplit(":", 1)[1].strip("/")
        head = (f"POST /v1/sessions/{self.session}/{verb} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {os.environ.get('SNOWGLOB_KEY', '')}\r\n"
                f"Content-Type: application/json\r\nContent-Length: {len(data)}\r\nConnection: close\r\n\r\n")
        return Launch(connect="tcp:" + port, request=head.encode() + data, half_close=False)

    def output(self, rec):
        body = json.loads(rec["out"].split("\r\n\r\n", 1)[1])
        return body["result"]["output"] if body.get("ok") else "error: " + str(body.get("error"))

    def close(self):
        if hasattr(self, "session"):
            self.call("DELETE", f"/v1/sessions/{self.session}")


ALL = [Native(), ForkWarm(), Criu(), Bwrap(), Oci("crun"), Oci("runc"), Gvisor(), GvisorRestore(), Wasmtime(), PGlite(),
       QemuUser(), Libriscv("interp"), Libriscv("asmjit"), Libriscv("aot"), Risky("fast"), Risky("jit"), Blink(),
       Tcg("x86_64"), Tcg("riscv64"), TcgRestore("x86_64"), TcgRestore("riscv64"), SnowglobCli(), SnowglobHttp()]
