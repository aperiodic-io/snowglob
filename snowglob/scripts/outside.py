#!/usr/bin/env python3
"""Latency from outside a running release server: HTTP, Postgres over TCP, open-loop load, wake storms,
memory per sleeping machine, and a soak. See docs/perf/README.md for how to read the results.

  outside.py [--data DIR] [--seconds S] [--out FILE] PART...
  PART: http  pg  storm  density  soak     --rates 50,200,...  --storm 10,50,...  --machines N  --hours H

Starts `target/release/snowglob serve` itself on a free port, with its data in DIR/outside-run,
which every run deletes first; except for its downloads. Prints and appends one JSON line per result.
"""
import argparse, json, os, re, shutil, socket, subprocess, sys, time, urllib.error, urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release"
PG_START = ("mkdir -p /run/postgresql && export PGDATA=/var/lib/postgresql/data POSTGRES_HOST_AUTH_METHOD=trust LANG=en_US.utf8 && "
            "(docker-entrypoint.sh postgres > /tmp/pg.log 2>&1 &) ; echo hi")


class Server:
    def __init__(self, a, durability="delta"):
        # Sessions of an earlier run would be there and counted, so every run starts empty; only
        # this subdirectory is ours to delete. Its downloads stay: Landlock allows no link to elsewhere.
        self.data = Path(a.data) / "outside-run"
        self.data.mkdir(parents=True, exist_ok=True)
        for f in self.data.iterdir():
            if f.name != "blobs":
                shutil.rmtree(f) if f.is_dir() else f.unlink()
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.addr = f"127.0.0.1:{s.getsockname()[1]}"
        self.key = subprocess.run([BIN / "snowglob", "keys", "add", "load", "--data", self.data], check=True, stdout=subprocess.PIPE,
                                  text=True).stdout
        self.key = re.search(r"\S{20,}", self.key).group()
        self.log = open(self.data / "server.log", "w")
        self.p = subprocess.Popen([BIN / "snowglob", "serve", "--listen", self.addr, "--data", self.data, "--rps", "1000000",
                                   "--in-flight", "100000", "--durability", durability, *a.serve.split()], stdout=self.log, stderr=self.log)
        self.wait("default")

    def call(self, method, path, body=None, timeout=300):
        r = urllib.request.Request(f"http://{self.addr}/v1/{path}", method=method, data=None if body is None else json.dumps(body).encode(),
                                   headers={"Authorization": "Bearer " + self.key})
        try:
            with urllib.request.urlopen(r, timeout=timeout) as f:
                return json.load(f)
        except urllib.error.HTTPError as e:
            raise SystemExit(f"{method} {path}: {e.code} {e.read()[:300]!r}")

    def wait(self, template, limit=600):
        end = time.time() + limit
        while time.time() < end:
            if self.p.poll() is not None:
                raise SystemExit(f"the server ended: {(self.data / 'server.log').read_text()[-1000:]}")
            try:
                t = self.call("GET", f"templates/{template}")["template"]
                if t["status"] != "building":
                    assert t["status"] == "ready", t
                    return
            except (OSError, urllib.error.URLError):
                pass
            time.sleep(0.2)
        raise SystemExit(f"template {template} is not ready")

    def proc(self):
        """Memory and descriptors of the server."""
        st = dict(re.findall(r"^(\w+):\s+(\d+)", Path(f"/proc/{self.p.pid}/status").read_text(), re.M))
        roll = dict(re.findall(r"^(\w+):\s+(\d+)", Path(f"/proc/{self.p.pid}/smaps_rollup").read_text(), re.M))
        return {"rss_kib": int(st["VmRSS"]), "shmem_kib": int(st["RssShmem"]), "pss_kib": int(roll["Pss"]), "threads": int(st["Threads"]),
                "fds": len(os.listdir(f"/proc/{self.p.pid}/fd"))}

    def postgres(self, name="pg"):
        """A session with a seeded, sleeping Postgres; returns the address of its service."""
        self.call("POST", "templates", {"name": "postgres", "image": "postgres:17-alpine"})
        self.wait("postgres")
        t = time.time()
        self.call("POST", "sessions", {"session_id": name, "template": "postgres"})
        r = self.call("POST", f"sessions/{name}/exec", {"command": PG_START})
        assert r["result"]["exit_code"] == 0, r
        while True:
            log = self.call("POST", f"sessions/{name}/exec", {"command": "cat /tmp/pg.log"})["result"]["output"]
            if log.count("ready to accept connections") >= 2:
                break
            assert time.time() - t < 300, log
            time.sleep(0.3)
        self.first_boot = time.time() - t
        sql = ("create table accounts(id int primary key, name text, balance int); "
               "insert into accounts select i, md5(i::text), i from generate_series(1, 10000) i; analyze; checkpoint")
        r = self.call("POST", f"sessions/{name}/exec", {"command": f"psql -qU postgres -c '{sql}' && echo hi"})
        assert r["result"]["output"].endswith("hi\n"), r
        return self.service(name)

    def service(self, name):
        for s in self.call("GET", f"sessions/{name}/services")["services"]:
            if s["port"] == 5432:
                return f"{s['bind_addr']}:{s['tap_port']}"
        raise SystemExit(f"{name} has no Postgres service")

    def asleep(self, name, limit=120):
        end = time.time() + limit
        while self.call("GET", f"sessions/{name}/status")["status"]["vms_alive"]:
            if time.time() > end:
                return False
            time.sleep(0.2)
        return True

    def close(self):
        self.p.terminate()
        self.p.wait(60)


def load(*args):
    o = subprocess.run([BIN / "examples/load", *map(str, args)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if o.returncode:
        raise SystemExit(f"load {args[0]}: {o.stderr[-500:]}")
    return json.loads(o.stdout)


def main():
    ap = argparse.ArgumentParser(formatter_class=argparse.RawDescriptionHelpFormatter, description=__doc__)
    ap.add_argument("parts", nargs="+", choices=["http", "pg", "storm", "density", "soak"])
    ap.add_argument("--data", default=str(Path.home() / ".cache/snowglob/outside"))
    ap.add_argument("--seconds", type=float, default=10), ap.add_argument("--out")
    ap.add_argument("--rates", default=""), ap.add_argument("--storm", default="1,10,50,200")
    ap.add_argument("--machines", type=int, default=1000), ap.add_argument("--hours", type=float, default=3)
    ap.add_argument("--serve", default="", help="more options for snowglob serve")
    ap.add_argument("--durability", default="delta")
    a = ap.parse_args()
    s = Server(a, a.durability)
    commit = subprocess.run(["git", "rev-parse", "--short=12", "HEAD"], cwd=ROOT, stdout=subprocess.PIPE, text=True).stdout.strip()

    def emit(what, r):
        line = json.dumps({"what": what, "commit": commit, "load1": os.getloadavg()[0], **r})
        print(line, flush=True)
        if a.out:
            with open(a.out, "a") as f:
                f.write(line + "\n")

    try:
        for part in a.parts:
            PARTS[part](a, s, emit)
    finally:
        s.close()


def http(a, s, emit):
    for what, path, body, rates in [
        ("sh, new machine", "/v1/sessions/e/exec", {"command": "echo hi", "ephemeral": True}, "100,500,1000,2000"),
        ("python, new machine", "/v1/sessions/e/rpc", {"code": "print('hi')", "ephemeral": True}, "100,500,1000,2000"),
        ("sh, same machine, durable", "/v1/sessions/k/exec", {"command": "echo hi", "create_if_missing": True}, "100,300"),
    ]:
        load("http", s.addr, s.key, path, json.dumps(body), 50, 2, 8)  # warm up
        for r in (a.rates or rates).split(","):
            emit(f"http: {what}", load("http", s.addr, s.key, path, json.dumps(body), r, a.seconds, 64))


def pg(a, s, emit):
    addr = s.postgres()
    emit("pg: first boot in a session", {"seconds": round(s.first_boot, 2)})
    load("pg", addr, "connect", 20, 2, 4)
    # Alone and far apart: between two requests the machine falls asleep.
    emit("pg: SELECT 1 on a kept connection, asleep", load("pg", addr, "open", 5, a.seconds, 1))
    emit("pg: connect + SELECT 1, asleep", load("pg", addr, "connect", 5, a.seconds, 1))
    for mode, rates in [("open", "100,1000,3000"), ("connect", "20,50,100")]:
        for r in (a.rates or rates).split(","):
            emit(f"pg: {'SELECT 1 on kept connections' if mode == 'open' else 'connect + SELECT 1'}", load("pg", addr, mode, r, a.seconds, 32))


def storm(a, s, emit):
    s.postgres()
    s.asleep("pg")
    have, times = 0, []
    for n in map(int, a.storm.split(",")):
        while have < n:
            t = time.perf_counter()
            s.call("POST", "sessions/pg/fork", {"session_id": f"f{have}"})
            times.append((time.perf_counter() - t) * 1e6)
            have += 1
        addrs = [s.service(f"f{i}") for i in range(n)]
        for mode in ["connect", "connect", "open"]:
            for i in range(n):
                assert s.asleep(f"f{i}"), f"f{i} does not fall asleep"
            emit(f"storm: {mode}", load("storm", mode, 5 if mode == "open" else 0, *addrs))
    times.sort()
    emit("fork over HTTP, one at a time", {"n": len(times), "p50_us": times[len(times) // 2], "max_us": times[-1]})


def density(a, s, emit):
    """Memory per sleeping machine: forks of a seeded Postgres, and shells that ran one command."""
    before = s.proc()
    emit("density: before", before)
    step = max(1, a.machines // 5)
    for i in range(a.machines):
        s.call("POST", f"sessions/d{i}/exec", {"command": "echo hi > f; cat f", "create_if_missing": True})
        if (i + 1) % step == 0:
            p = s.proc()
            emit("density: shell sessions", {"machines": i + 1, "bytes_each": (p["pss_kib"] - before["pss_kib"]) * 1024 // (i + 1), **p})


def soak(a, s, emit):
    addr = s.postgres()
    end = time.time() + a.hours * 3600
    n = 0
    while time.time() < end:
        n += 1
        r = {"python": load("http", s.addr, s.key, "/v1/sessions/e/rpc", json.dumps({"code": "print('hi')", "ephemeral": True}), 200, 20, 32),
             "sh": load("http", s.addr, s.key, "/v1/sessions/e/exec", json.dumps({"command": "echo hi", "ephemeral": True}), 200, 20, 32),
             "pg": load("pg", addr, "connect", 20, 20, 16)}
        name = f"s{n}"
        s.call("POST", "sessions/pg/fork", {"session_id": name})
        s.call("DELETE", f"sessions/{name}")
        size = sum(f.stat().st_size for f in s.data.rglob("*") if f.is_file())
        emit("soak", {"round": n, **{k: {"p50": v["latency_us"]["p50"], "p99": v["latency_us"]["p99"], "errors": v["errors"], "error": v["error"]}
                                    for k, v in r.items()}, **s.proc(), "disk_kib": size >> 10})


PARTS = {"http": http, "pg": pg, "storm": storm, "density": density, "soak": soak}
if __name__ == "__main__":
    main()
