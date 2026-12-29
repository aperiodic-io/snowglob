"""Starts the contenders, seeds them identically and runs the driver. Used by run.py and isolation.py.

Everything lives in WORK (default .work/): `ram` is a tmpfs, `disk` the machine's disk, `xfs` an XFS file system with
reflinks inside a file on the tmpfs, so that PostgreSQL 18's `file_copy_method = clone` can be measured in RAM as well."""
import http.client, json, os, pathlib, pwd, shutil, socket, subprocess, threading, time

HERE = pathlib.Path(__file__).resolve().parent
SNOWGLOB = pathlib.Path(os.environ.get("SNOWGLOB_BIN", HERE / "../../target/release/snowglob")).resolve()
DRIVER = HERE / "driver/target/release/dbbench"
WORK = pathlib.Path(os.environ.get("DBBENCH_WORK", HERE / ".work"))
PG = {v: f"/usr/lib/postgresql/{v}/bin" for v in (17, 18)}
USER = pwd.getpwnam("postgres")
CUSTOMERS = {"10": 4_700, "100": 47_000, "1000": 470_000}   # MB of user data and indexes -> scale


def sh(*a, check=True, **k):
    r = subprocess.run([str(x) for x in a], capture_output=True, text=True, **k)
    if check and r.returncode:
        raise RuntimeError(f"{a}: {r.stdout[-500:]}{r.stderr[-1500:]}")
    return r.stdout


def mounts():
    WORK.mkdir(exist_ok=True, parents=True)
    os.chmod(WORK, 0o755)
    for d in ("ram", "disk", "xfs"):
        (WORK / d).mkdir(exist_ok=True)
    if not os.path.ismount(WORK / "ram"):
        sh("mount", "-t", "tmpfs", "-o", "size=13g", "tmpfs", WORK / "ram")
    if not os.path.ismount(WORK / "xfs"):
        img = WORK / "ram/xfs.img"
        sh("truncate", "-s", "10G", img)
        sh("mkfs.xfs", "-q", "-f", "-m", "reflink=1", img)
        sh("mount", "-o", "loop,discard", img, WORK / "xfs")
    for d in ("ram", "disk", "xfs"):
        os.chown(WORK / d, USER.pw_uid, USER.pw_gid)


def seed_sql(size, path=None):
    path = path or WORK / f"seed-{size}.sql"
    path.write_text((HERE / "sql/seed.sql").read_text().replace(":c:", str(CUSTOMERS[size])))
    return path


def as_pg(*a):
    return subprocess.Popen([str(x) for x in a], user=USER.pw_uid, group=USER.pw_gid, extra_groups=[], cwd="/",
                            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def psql(port, db, sql=None, file=None, check=True, user="postgres"):
    a = [f"{PG[17]}/psql", "-XqAt", "-v", "ON_ERROR_STOP=1", "-h", "127.0.0.1", "-p", str(port), "-U", user, "-d", db]
    if file:
        text = pathlib.Path(file).read_text().replace(";;\n", ";\n")
        return sh(*a, "-f", "-", input=text, check=check)
    return sh(*a, "-c", sql, check=check)


def wait(port, limit=120):
    t = time.time()
    while time.time() - t < limit:
        r = subprocess.run([f"{PG[17]}/pg_isready", "-q", "-h", "127.0.0.1", "-p", str(port)])
        if r.returncode == 0:
            return
        time.sleep(0.02)
    raise RuntimeError(f"nothing answers on {port}")


class ServerSaid(Exception):
    pass


class Cluster:
    """A native cluster. `where` is ram, disk or xfs; `conf` is appended to postgresql.conf."""
    def __init__(self, where, port, version=17, conf="", name=None, tuned=True):
        self.dir, self.port, self.v = WORK / where / (name or f"c{port}"), port, version
        shutil.rmtree(self.dir, ignore_errors=True)
        t = time.time()
        p = as_pg(f"{PG[version]}/initdb", "-D", self.dir, "-A", "trust", "-U", "postgres", "--no-sync", "--locale=C", "-E", "UTF8")
        out = p.communicate()[0]
        assert p.returncode == 0, out
        with open(self.dir / "postgresql.conf", "a") as f:
            f.write(((HERE / "native.conf").read_text() if tuned else "unix_socket_directories = ''\nmax_connections = 300\n") + conf + "\n")
        self.start()
        self.setup = {"cluster_s": time.time() - t}

    def start(self):
        self.p = subprocess.Popen([f"{PG[self.v]}/postgres", "-D", self.dir, "-p", str(self.port)], user=USER.pw_uid, group=USER.pw_gid,
                                  extra_groups=[], cwd="/", stdin=subprocess.DEVNULL, stdout=open(WORK / f"pg-{self.port}.log", "w"),
                                  stderr=subprocess.STDOUT)
        wait(self.port)

    def seed(self, size):
        try:
            return self._seed(size)
        except Exception:
            self.remove()
            raise

    def _seed(self, size):
        t = time.time()
        psql(self.port, "postgres", "CREATE DATABASE seed")
        psql(self.port, "seed", file=seed_sql(size))
        self.setup["seed_s"] = time.time() - t
        self.setup["db_mib"] = int(psql(self.port, "seed", "SELECT pg_database_size('seed')")) >> 20
        return self

    def stop(self, fast=True):
        if self.p.poll() is None:
            self.p.send_signal(2 if fast else 3)
            self.p.wait(120)

    def remove(self):
        self.stop(False)
        shutil.rmtree(self.dir, ignore_errors=True)


class Snowglob:
    """A snowglob server with a seeded Postgres in session `seed`. Every fork copies that session."""
    def __init__(self, port=18787, durability="off", memory=2048, where="ram", slots=None, extra=(), bin=None):
        self.local = threading.local()
        self.data, self.addr = WORK / where / "snowglob", f"127.0.0.1:{port}"
        shutil.rmtree(self.data, ignore_errors=True)
        self.data.mkdir(parents=True)
        # Images are downloaded once.
        (WORK / "blobs").mkdir(exist_ok=True)
        (self.data / "blobs").symlink_to(WORK / "blobs")
        self.bin = str(bin or SNOWGLOB)
        self.key = sh(self.bin, "keys", "add", "bench", "--data", self.data).split()[0]
        self.args = [self.bin, "serve", "--listen", self.addr, "--data", str(self.data), "--rps", "1000000", "--in-flight", "1000",
                     "--memory-mib", str(memory), "--tenant-mib", "13000", "--durability", durability, "--image", "postgres:17-alpine", "--no-sandbox", *extra]
        self.setup = {}
        self.start()

    def start(self):
        t = time.time()
        self.p = subprocess.Popen(self.args, stdin=subprocess.DEVNULL, stdout=open(WORK / "snowglob.log", "a"), stderr=subprocess.STDOUT)
        while True:
            assert self.p.poll() is None, (WORK / "snowglob.log").read_text()[-2000:]
            try:
                s = self.call("GET", "/v1/templates/default")["template"]
                if s["status"] == "ready":
                    break
                assert s["status"] != "failed", s
            except (OSError, http.client.HTTPException, ServerSaid):
                pass
            time.sleep(0.05)
        self.setup["server_and_image_s"] = time.time() - t

    def call(self, method, path, body=None, timeout=900):
        """One request on this thread's kept-open connection, so that connecting is not charged to the server."""
        c = getattr(self.local, "c", None)
        if c is None or c.timeout != timeout:
            c = self.local.c = http.client.HTTPConnection(self.addr, timeout=timeout)
            c.connect()
            c.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        try:
            c.request(method, path, None if body is None else json.dumps(body), {"Authorization": f"Bearer {self.key}", "Content-Type": "application/json"})
            r = c.getresponse()
            b = r.read()
        except (OSError, http.client.HTTPException):
            c.close()
            self.local.c = None
            raise
        if r.status >= 300:
            raise ServerSaid(f"{method} {path}: {r.status} {b[:300]}")
        return json.loads(b) if b else {}

    def sh(self, s, cmd, timeout_ms=600_000):
        r = self.call("POST", f"/v1/sessions/{s}/exec", {"command": cmd, "timeout_ms": timeout_ms})["result"]
        assert r["exit_code"] == 0, (cmd, r)
        return r["output"]

    def port(self, s, guest=5432, limit=180):
        t = time.time()
        while time.time() - t < limit:
            for v in self.call("GET", f"/v1/sessions/{s}/services")["services"]:
                if v["port"] == guest and v["tap_port"]:
                    return v["tap_port"]
            time.sleep(0.02)
        raise RuntimeError(f"{s} does not listen on {guest}: " + self.sh(s, "tail -50 /var/log/postgres.log"))

    def boot(self, args="", s="seed"):
        t = time.time()
        self.call("POST", "/v1/sessions", {"session_id": s, "env": {"POSTGRES_HOST_AUTH_METHOD": "trust", "POSTGRES_INITDB_ARGS": "--locale=C -E UTF8"}})
        self.sh(s, f"docker-entrypoint.sh postgres {args} > /var/log/postgres.log 2>&1 &")
        p = self.port(s)
        while psql(p, "postgres", "SELECT 1", check=False).strip() != "1":
            time.sleep(0.05)
        self.setup["postgres_boot_s"] = time.time() - t
        return p

    def seed(self, size, args="", s="seed"):
        try:
            return self._seed(size, args, s)
        except Exception:
            self.remove()
            raise

    def _seed(self, size, args, s):
        p = self.boot(args, s)
        t = time.time()
        psql(p, "postgres", "CREATE DATABASE seed")
        psql(p, "seed", file=seed_sql(size))
        self.setup["seed_s"] = time.time() - t
        self.setup["db_mib"] = int(psql(p, "seed", "SELECT pg_database_size('seed')")) >> 20
        return self

    def rss(self):
        return int(next(l for l in open(f"/proc/{self.p.pid}/status") if l.startswith("VmRSS")).split()[1]) >> 10

    def stop(self):
        self.p.terminate()
        try:
            self.p.wait(30)
        except subprocess.TimeoutExpired:
            self.p.kill()
            self.p.wait()

    def remove(self):
        self.stop()
        shutil.rmtree(self.data, ignore_errors=True)


def drive(provider, script, n=1, workers=4, **k):
    """One run of the driver on an otherwise idle machine."""
    a = {"provider": provider, "script": HERE / f"sql/{script}.sql" if "/" not in str(script) else script, "n": n, "workers": workers,
         "uid": USER.pw_uid, "gid": USER.pw_gid, "bin": PG[k.pop("version", 17)], **k}
    r = subprocess.run([str(DRIVER), *[str(x) for kv in a.items() for x in (f"--{kv[0]}", kv[1])]], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(r.stderr[-2000:])
    return json.loads(r.stdout)


def machine():
    cpu = next(l.split(":")[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name"))
    return {"cpu": cpu, "vcpus": os.cpu_count(), "mem_gib": round(os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") / 2**30, 1),
            "kernel": os.uname().release, "commit": sh("git", "-C", HERE, "rev-parse", "HEAD").strip(), "date": time.strftime("%Y-%m-%d")}
