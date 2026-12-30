"""How each sandbox is made, driven, rewound and branched. See README.md for what is and is not comparable."""
import atexit, ctypes, http.client, json, os, shutil, struct, subprocess, sys, threading, time, uuid
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = f"{HERE}/.cache"
TMP = "/dev/shm/agentbench"  # everything the alternatives write is in memory, as it is in snowglob
BASE = f"{TMP}/base"  # the prepared x86-64 root: project in /work, seeded database, Postgres stopped
LAUNCH, EXECD = f"{CACHE}/launch", f"{CACHE}/execd"
SNOWGLOB = os.environ.get("SNOWGLOB_BIN", f"{HERE}/../../target/release/snowglob")
RUNSC = [f"{CACHE}/gvisor/runsc", "--root", f"{TMP}/runsc", "--platform", "systrap", "--network", "none", "--ignore-cgroups", "--overlay2", "root:memory"]
ENV = {"PATH": "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "HOME": "/root", "LANG": "en_US.utf8",
       "PGDATA": "/var/lib/postgresql/data", "PGUSER": "postgres", "PGDATABASE": "app"}
CG = [l.split(":")[2].strip() for l in open("/proc/self/cgroup") if ":memory:" in l][0].rstrip("/") + "/agentbench"
CPU, MEM = f"/sys/fs/cgroup/cpuacct{CG}", f"/sys/fs/cgroup/memory{CG}"
REAL = False
ROOTS = os.environ.get("BENCH_ROOT", "real")  # .cache/ROOTS-x86_64: "real" or "tools"
libc = ctypes.CDLL(None, use_errno=True)


def use_real_root():
    """The set `real` has its own root: Django in /work, Postgres stopped."""
    global REAL, BASE
    REAL, BASE = True, f"{TMP}/{ROOTS}"
    ENV.update(PYTHONPATH="/work", PYTHONHASHSEED="0")
    Alternative.env = [f"{k}={v}" for k, v in ENV.items()]


def sh(*a, **k):
    r = subprocess.run(a, capture_output=True, text=True, **k)
    if r.returncode:
        raise RuntimeError(f"{a[:6]}: exit {r.returncode}: {(r.stderr or r.stdout)[-600:]}")
    return r.stdout


def mount(src, dst, kind=None, flags=0, data=None):
    if libc.mount(src.encode(), dst.encode(), kind and kind.encode(), flags, data and data.encode()):
        raise OSError(ctypes.get_errno(), f"mount {dst}")


def group(name):
    for d in (CPU, MEM):
        os.makedirs(f"{d}/{name}", exist_ok=True)
    return f"{CPU}/{name}:{MEM}/{name}"


def kill_group(name):
    """Ends the processes of one sandbox, found through its own cgroup, never through a pattern."""
    for _ in range(500):
        pids = set()
        for d in (CPU, MEM):
            for root, _, _ in os.walk(f"{d}/{name}"):
                try:
                    pids |= {int(p) for p in open(f"{root}/cgroup.procs").read().split()}
                except OSError:
                    pass
        if not pids:
            return
        for p in pids:
            try:
                os.kill(p, 9)
            except ProcessLookupError:
                pass
        time.sleep(.002)
    raise RuntimeError(f"{name} does not die")


def cpu_ns():
    return int(open(f"{CPU}/cpuacct.usage").read())


def mem_bytes():
    """Memory charged to everything below our group, without the page cache of real files (tmpfs counts)."""
    s = dict(l.split() for l in open(f"{MEM}/memory.stat"))
    return int(open(f"{MEM}/memory.usage_in_bytes").read()) - int(s["total_inactive_file"]) - int(s["total_active_file"])


class Execd:
    """Client of guest/execd.c over the pipes of the process that runs it."""

    def __init__(self, argv, **k):
        self.p = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0, **k)
        self.lock, self.wait, self.n = threading.Lock(), {}, 0
        threading.Thread(target=self.reader, daemon=True).start()

    def read(self, n):
        b = b""
        while len(b) < n:
            c = os.read(self.p.stdout.fileno(), n - len(b))
            if not c:
                raise EOFError
            b += c
        return b

    def reader(self):
        try:
            while True:
                i, code, n = struct.unpack("IiI", self.read(12))
                w = self.wait.pop(i)
                w[1:] = [code, self.read(n).decode(errors="replace")]
                w[0].set()
        except (EOFError, OSError, ValueError):
            with self.lock:
                self.n = None
                for w in self.wait.values():
                    w[0].set()

    def run(self, cmd, timeout=300):
        w = [threading.Event()]
        with self.lock:
            if self.n is None:
                raise RuntimeError("the sandbox is gone")
            self.n += 1
            self.wait[self.n] = w
            c = cmd.encode()
            self.p.stdin.write(struct.pack("II", self.n, len(c)) + c)
        if not w[0].wait(timeout) or len(w) < 3:
            raise RuntimeError(f"no answer to {cmd[:60]!r}")
        return w[1], w[2]

    def close(self):
        self.p.stdin.close()
        self.p.wait()


class Part:
    """A branch inside a sandbox that cannot be copied: another directory and another database."""

    def __init__(self, box, i):
        self.box, self.i = box, i

    def run(self, cmd):
        return self.box.run(f"cd /branches/{self.i} && export PGDATABASE=app_{self.i}\n{cmd}")


class Box:
    """A sandbox whose rewind and branches are made by hand: file copies and Postgres template databases."""

    def __init__(self, kind, name):
        self.kind, self.name = kind, name

    def run(self, cmd):
        return self.x.run(cmd)

    def must(self, cmd):
        code, out = self.run("set -e; cd /\n" + cmd)
        if code:
            raise RuntimeError(f"{self.kind.name}: {cmd[:80]}: {out[-300:]}")

    def checkpoint(self):
        self.must("rm -rf /ckpt; cp -a /work /ckpt; psql -Xq -d postgres -c 'create database ckpt template app'")

    def rewind(self, steps):
        self.must("rm -rf /work; mv /ckpt /work; psql -Xq -d postgres -c 'drop database app with (force)' -c 'alter database ckpt rename to app'")

    def branch(self, n):
        self.must("".join(f"cp -a /work /branches/{i}; psql -Xq -d postgres -c 'create database app_{i} template app'\n" for i in range(n)))
        return [Part(self, i) for i in range(n)]

    def keep(self, parts, i):
        drop = "".join(f" -c 'drop database app_{p.i} with (force)'" for p in parts if p.i != i)
        self.must(f"rm -rf /work; mv /branches/{i} /work; rm -rf /branches; mkdir /branches; psql -Xq -d postgres "
                  f"-c 'drop database app with (force)' -c 'alter database app_{i} rename to app'{drop}")
        return self

    def destroy(self):
        kill_group(self.name)
        self.x.close()
        self.kind.cleanup(self)


class Alternative:
    env = [f"{k}={v}" for k, v in ENV.items()]
    boot = "sh /bench/pgstart.sh"

    def prepare(self):
        """Unpack the root into memory and run guest/prepare.sh in it, once for all alternatives."""
        os.makedirs(f"{TMP}/box", exist_ok=True)
        if not os.path.exists(f"{BASE}.ok"):
            kill_group("prepare")
            shutil.rmtree(BASE, ignore_errors=True)  # left by an interrupted run
            if REAL:
                sh("cp", "-a", f"{CACHE}/{ROOTS}-x86_64", BASE)
                os.makedirs(f"{BASE}/bench", exist_ok=True)
                sh("cp", EXECD, f"{BASE}/bench/")
                open(f"{BASE}.ok", "w").close()
                return
            sh("cp", "-a", f"{CACHE}/rootfs-x86_64", BASE)
            for n, a, b in [("null", 1, 3), ("zero", 1, 5), ("random", 1, 8), ("urandom", 1, 9)]:
                os.mknod(f"{BASE}/dev/{n}", 0o20666, os.makedev(a, b))
                os.chmod(f"{BASE}/dev/{n}", 0o666)
            for d in ("proc", "sys", "dev/shm", "bench"):
                os.makedirs(f"{BASE}/{d}", exist_ok=True)
            os.chmod(f"{BASE}/dev/shm", 0o1777)
            sh("cp", "-r", f"{HERE}/guest/project", f"{HERE}/guest/schema.sql", f"{HERE}/guest/prepare.sh", f"{HERE}/guest/pgstart.sh",
               f"{HERE}/../../postgres/snowglob.conf", EXECD, f"{BASE}/bench/")
            group("prepare")
            sh(LAUNCH, group("prepare"), "chroot", BASE, "--", "/usr/bin/env", "-i", *self.env, "/bin/sh", "-c",
               'sh /bench/prepare.sh && su postgres -c "pg_ctl -D $PGDATA -w -m fast stop"')
            kill_group("prepare")
            open(f"{BASE}.ok", "w").close()

    def overlay(self, name):
        d = f"{TMP}/box/{name}"
        for s in ("up", "wk", "root"):
            os.makedirs(f"{d}/{s}")
        mount("overlay", f"{d}/root", "overlay", 0, f"lowerdir={BASE},upperdir={d}/up,workdir={d}/wk")
        return f"{d}/root"

    def create(self, name):
        b = Box(self, name)
        group(name)
        b.x = Execd(self.argv(b, name))
        b.must(self.boot)
        return b

    def cleanup(self, b):
        d = f"{TMP}/box/{b.name}"
        libc.umount2(f"{d}/root".encode(), 2)
        shutil.rmtree(d, ignore_errors=True)

    def written(self):
        return 0  # everything is in memory

    def close(self):
        pass


# Sessions side by side would otherwise meet at the same port. A network of its own, with its loopback device up.
OWN_NET = ("import fcntl, os, socket, struct, sys\nos.unshare(os.CLONE_NEWNET)\ns = socket.socket()\n"
           "fcntl.ioctl(s, 0x8914, struct.pack('16sH22x', b'lo', 1))\ns.close()\nos.execv(sys.argv[1], sys.argv[1:])")


class Native(Alternative):
    """Plain processes in a chroot on an overlay. No isolation at all."""
    name = "native"

    def argv(self, b, name):
        a = [LAUNCH, group(name), "chroot", self.overlay(name), "--", "/usr/bin/env", "-i", *self.env, "/bench/execd"]
        return [sys.executable, "-c", OWN_NET, *a] if os.environ.get("BENCH_NETNS") else a


class Bwrap(Alternative):
    name = "bwrap"

    def argv(self, b, name):
        env = [x for kv in ENV.items() for x in ("--setenv", *kv)]
        return [LAUNCH, group(name), "--", "bwrap", "--unshare-pid", "--unshare-ipc", "--unshare-net", "--unshare-uts", "--unshare-cgroup-try", "--clearenv", *env, "--cap-add", "ALL",
                "--bind", self.overlay(name), "/", "--dev", "/dev", "--perms", "1777", "--tmpfs", "/dev/shm", "--proc", "/proc", "--chdir", "/work", "/bench/execd"]


def bundle(d, root, cgroup=None):
    sh("runc", "spec", "-b", d) if not os.path.exists(f"{TMP}/spec.json") else None
    if os.path.exists(f"{d}/config.json"):
        os.rename(f"{d}/config.json", f"{TMP}/spec.json")
    c = json.load(open(f"{TMP}/spec.json"))
    c["process"].update(terminal=False, args=["/bench/execd"], cwd="/work", env=Alternative.env)
    caps = ["CAP_" + x for x in "CHOWN DAC_OVERRIDE FOWNER FSETID KILL SETGID SETUID SETPCAP SYS_CHROOT".split()]  # Docker's list, shortened
    c["process"]["capabilities"] = {k: caps for k in ("bounding", "effective", "permitted")}
    c["process"]["rlimits"] = [{"type": "RLIMIT_NOFILE", "hard": 4096, "soft": 4096}]
    c["root"] = {"path": root, "readonly": False}
    c["linux"].pop("resources", None)
    if cgroup:
        c["linux"]["cgroupsPath"] = cgroup
    json.dump(c, open(f"{d}/config.json", "w"))


class Runc(Alternative):
    name = "runc"

    def argv(self, b, name):
        root = self.overlay(name)
        bundle(f"{TMP}/box/{name}", root, f"{CG}/{name}/c")
        return [LAUNCH, group(name), "--", "runc", "--root", f"{TMP}/runc", "run", "-b", f"{TMP}/box/{name}", name]

    def cleanup(self, b):
        subprocess.run(["runc", "--root", f"{TMP}/runc", "delete", "-f", b.name], capture_output=True)
        super().cleanup(b)


class Gvisor(Alternative):
    """gVisor without KVM (systrap). Starts cold; rewind and branches by hand, as in the containers."""
    name = "gvisor"

    def argv(self, b, name):
        d = f"{TMP}/box/{name}"
        os.makedirs(d)
        bundle(d, BASE)
        return [LAUNCH, group(name), "--", *RUNSC, "run", "-bundle", d, name]

    def cleanup(self, b):
        subprocess.run([*RUNSC, "delete", "-force", b.name], capture_output=True)
        shutil.rmtree(f"{TMP}/box/{b.name}", ignore_errors=True)


class GvisorBox(Box):
    def checkpoint(self, to=None):
        self.img = to or f"{TMP}/img/{self.name}-{uuid.uuid4().hex[:6]}"
        os.makedirs(self.img)
        sh(LAUNCH, group(self.name), "--", *RUNSC, "checkpoint", "-image-path", self.img, "-compression", "none", "-leave-running", self.name)

    def rewind(self, steps):
        new = self.kind.restore(self.name + "r", self.img)
        old = Box.__new__(GvisorBox)
        old.__dict__.update(self.__dict__)
        self.__dict__.update(new.__dict__)
        self.img = None
        old.destroy()

    def branch(self, n):
        self.checkpoint()
        with ThreadPoolExecutor(n) as p:
            return list(p.map(lambda i: self.kind.restore(f"{self.name}b{i}", self.img), range(n)))

    def keep(self, parts, i):
        for p in [self, *parts]:
            if p is not parts[i]:
                p.destroy()
        return parts[i]

    def destroy(self):
        if getattr(self, "img", None):
            shutil.rmtree(self.img, ignore_errors=True)
        super().destroy()


class GvisorCkpt(Gvisor):
    """gVisor with its own checkpoint and restore: running processes are copied too. Starts from a warm image."""
    name = "gvisor-ckpt"

    def prepare(self):
        super().prepare()
        self.image = f"{TMP}/img/{ROOTS if REAL else 'base'}"
        if not os.path.exists(self.image):
            os.makedirs(f"{TMP}/img", exist_ok=True)
            b = GvisorBox(self, "warmbase")
            group("warmbase")
            b.x = Execd(super().argv(b, "warmbase"))
            b.must(self.boot if REAL else self.boot + "; psql -XAtc 'select count(*) from orders' >/dev/null")
            b.checkpoint(self.image)
            b.img = None
            b.destroy()

    def restore(self, name, img):
        b = GvisorBox(self, name)
        d = f"{TMP}/box/{name}"
        os.makedirs(d)
        bundle(d, BASE)
        b.x = Execd([LAUNCH, group(name), "--", *RUNSC, "restore", "-image-path", img, "-bundle", d, name])
        b.must("true")
        return b

    def create(self, name):
        return self.restore(name, self.image)


class Snowglob:
    """Over HTTP, through the public API. A sandbox is a fork of a prepared session whose Postgres is running."""
    name, extra, port, note = "snowglob", [], 8791, ""

    def __init__(self):
        self.local = threading.local()

    def call(self, method, path, body=None, raw=False):
        c = getattr(self.local, "c", None)
        if c is None:
            c = self.local.c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=400)
        data = body if isinstance(body, bytes) or body is None else json.dumps(body)
        c.request(method, path, data, {"Authorization": f"Bearer {self.key}"})
        r = c.getresponse()
        d = r.read()
        if raw:
            return d
        j = json.loads(d)
        if not j.get("ok") and "result" not in j:
            raise RuntimeError(f"{method} {path}: {r.status} {j.get('error')}")
        return j

    def prepare(self):
        self.dir = f"{CACHE}/snowglob-{self.name}{'-real' if REAL else ''}"
        os.makedirs(self.dir, exist_ok=True)
        out = sh(SNOWGLOB, "keys", "add", uuid.uuid4().hex[:8], "--data", self.dir)
        self.key = next(w for w in out.split() if w.startswith(("sg_", "mote_")))
        self.log = open(f"{CACHE}/{self.name}.log", "a")
        self.p = subprocess.Popen([LAUNCH, group("server"), "--", SNOWGLOB, "serve", "--listen", f"127.0.0.1:{self.port}", "--data", self.dir,
                                   "--image", f"postgres@{IMAGE}", "--rps", "1000000", "--in-flight", "2000", "--tenant-mib", "11000", *self.extra],
                                  stdout=self.log, stderr=self.log, env={**os.environ, "SSL_CERT_FILE": "/root/.ccr/ca-bundle.crt"})
        atexit.register(self.close)
        for _ in range(600):
            time.sleep(.5)
            if self.p.poll() is not None:
                raise RuntimeError("the server ended; see " + self.log.name)
            try:
                t = next(t for t in self.call("GET", "/v1/templates")["templates"] if t["name"] == "default")
                if t["status"] == "failed":
                    raise SystemExit(f"template: {t['error']}")
                if t["status"] == "ready":
                    break
            except (OSError, http.client.HTTPException, StopIteration):
                self.local.c = None
        if not any(s["session_id"] == "base" for s in self.call("GET", "/v1/sessions")["sessions"]):
            self.base()

    def base(self):
        """Put the tools and the project into a new session through the API, then prepare it like the others."""
        if any(s["session_id"] == "new" for s in self.call("GET", "/v1/sessions")["sessions"]):
            self.call("DELETE", "/v1/sessions/new")  # left by an interrupted run
        self.call("POST", "/v1/sessions", {"session_id": "new", "env": {k: v for k, v in ENV.items() if k.startswith(("PG", "PYTHON")) or k == "HOME"}})
        tar = tools_archive()
        parts = [tar[i:i + (1 << 20)] for i in range(0, len(tar), 1 << 20)]
        for i, p in enumerate(parts):
            self.call("PUT", f"/v1/sessions/new/files?path=/work/.tools.{i:03}", p)
        b = SnowglobBox(self, "new")
        for c in ("cat /work/.tools.* | tar -xz -C / && rm /work/.tools.*", "sh /bench/real/initdb.sh" if REAL else "sh /bench/prepare.sh"):
            code, out = b.run(c)
            if code:
                raise RuntimeError(f"{c}: {code}: {out[-1500:]}")
        self.call("POST", "/v1/sessions/new/fork", {"session_id": "base"})
        b.destroy()

    def create(self, name):
        self.call("POST", "/v1/sessions/base/fork", {"session_id": name})
        return SnowglobBox(self, name)

    def written(self):
        """Bytes the server has sent to the disk so far."""
        return int(next(l for l in open(f"/proc/{self.p.pid}/io") if l.startswith("write_bytes")).split()[1])

    def close(self):
        if self.p.poll() is None:
            self.p.terminate()
            self.p.wait(60)


class SnowglobBox:
    def __init__(self, kind, name):
        self.kind, self.name, self.result = kind, name, None

    def run(self, cmd):
        # snowglob keeps the working directory from command to command; the scripts expect to start in /work, as in the others.
        j = self.kind.call("POST", f"/v1/sessions/{self.name}/exec", {"command": "cd /work\n" + cmd, "timeout_ms": 300_000})
        self.result = j["result"]
        return j["result"]["exit_code"], j["result"]["output"] + (j.get("error") or "")

    def checkpoint(self):
        """Nothing to do: every command can be undone."""

    def rewind(self, steps):
        for _ in range(steps):
            self.kind.call("POST", f"/v1/sessions/{self.name}/undo")

    def branch(self, n):
        with ThreadPoolExecutor(n) as p:
            names = [f"{self.name}b{i}" for i in range(n)]
            list(p.map(lambda x: self.kind.call("POST", f"/v1/sessions/{self.name}/fork", {"session_id": x}), names))
        return [SnowglobBox(self.kind, x) for x in names]

    def keep(self, parts, i):
        for p in [self, *parts]:
            if p is not parts[i]:
                p.destroy()
        return parts[i]

    def destroy(self):
        self.kind.call("DELETE", f"/v1/sessions/{self.name}")


class SnowglobNoLog(Snowglob):
    """Without the durable log, which none of the alternatives has either."""
    name, extra, port = "snowglob-nolog", ["--durability", "off"], 8792


class SnowglobInterp(Snowglob):
    name, extra, port = "mote-interp", ["--engine", "interp"], 8793


IMAGE = next(l.split("=")[1].split()[0] for l in open(f"{HERE}/pins.env") if l.startswith("POSTGRES_IMAGE="))


def tools_archive():
    """What `apk add` put on top of the riscv64 image, plus /bench."""
    path = f"{CACHE}/{'real' if REAL else 'tools'}.tgz"
    if REAL and not os.path.exists(path):
        root = f"{CACHE}/real-riscv64"
        before = {tuple(l.rsplit(" ", 2)) for l in open(f"{CACHE}/before-riscv64.txt").read().splitlines()}
        now = [tuple(l.rsplit(" ", 2)) for l in sh("find", root, "(", "-type", "f", "-o", "-type", "l", ")", "-printf", "%P %s %T@\n").splitlines()]
        new = [n for n, s, t in now if (n, s, t) not in before and not n.startswith(("tmp/", "root/", "etc/resolv", "lib/apk", "usr/lib/apk", "var/"))]
        sh("tar", "-czf", path + ".part", "--owner=0", "--group=0", "-C", root, "-T", "-", input="\n".join(new) + "\n")
        os.rename(path + ".part", path)
    if not os.path.exists(path):
        root = f"{CACHE}/rootfs-riscv64"
        before = {tuple(l.rsplit(" ", 2)) for l in open(f"{CACHE}/before-riscv64.txt").read().splitlines()}
        now = sh("find", root, "(", "-type", "f", "-o", "-type", "l", ")", "-printf", "%P %s %T@\n").splitlines()
        new = [n for n, s, t in (tuple(l.rsplit(" ", 2)) for l in now) if (n, s, t) not in before]
        new = [n for n in new if not n.startswith(("tmp/", "root/", "etc/resolv", "lib/apk", "usr/lib/apk", "var/"))]
        stage = f"{CACHE}/stage/bench"
        os.makedirs(stage, exist_ok=True)
        sh("cp", "-r", f"{HERE}/guest/project", f"{HERE}/guest/schema.sql", f"{HERE}/guest/prepare.sh", f"{HERE}/guest/pgstart.sh", f"{HERE}/../../postgres/snowglob.conf", stage)
        sh("tar", "-czf", path + ".part", "--owner=0", "--group=0", "-C", root, "-T", "-", "-C", f"{CACHE}/stage", "bench", input="\n".join(new) + "\n")
        os.rename(path + ".part", path)
    return open(path, "rb").read()


ALL = {c.name: c for c in (Native, Bwrap, Runc, Gvisor, GvisorCkpt, Snowglob, SnowglobNoLog, SnowglobInterp)}
