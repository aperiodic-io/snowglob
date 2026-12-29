#!/usr/bin/env python3
"""Run the smoke tests of smoke.toml on qemu-user or mote, or through the real server.

usage: smoke.py --roots OUT [--on qemu|mote] [--runner PATH] [--jit] [--cpu CPU] [--trace DIR] [--isa FILE]
                [-j N] [--net] [--limit SECONDS] [--json FILE] [--tasks] [ID...]
       smoke.py --on server --url URL --key KEY [-j N] [--limit SECONDS] [--json FILE] [ID...]

--on server  the tests that name a `server_image` (linux/amd64, from its registry), each in a session of its own on the
         server at URL, through its HTTP API. `server_wheels` are fetched by the host (pip download) into /wheels first.

--cpu    qemu CPU model, default `rv64,v=off,...`: RV64GC plus Zba, Zbb and Zbs, like mote's. `max` has vectors.
--trace  one system call log per process in DIR/<id>/
--isa    counts the translated instructions by mnemonic, per test, into this JSON file. Use with `--cpu max` to see what
         programs choose to run when the CPU offers everything. The log is streamed: it can exceed 10 GB.
"""
import argparse, collections, json, os, pathlib, re, shutil, subprocess, sys, tempfile, threading, time, tomllib
import urllib.error, urllib.parse, urllib.request
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).resolve().parent
MOTE_CPU = "rv64,v=off,zfa=off,zawrs=off,zbc=off,zicbom=off,zicboz=off,zihintntl=off,zihintpause=off"


ISA = {}


def count(fd, c):
    """Mnemonics of an in_asm log. Processes share the pipe, so a line can be cut now and then; rare garbage is harmless."""
    pat = re.compile(rb"^0x[0-9a-f]{8,16}:  [0-9a-f ]{8,24} +([a-z][a-z0-9.]*)", re.M)
    rest = b""
    while b := os.read(fd, 1 << 20):
        b = rest + b
        cut = b.rfind(b"\n") + 1
        c.update(pat.findall(b[:cut]))
        rest = b[cut:]
    os.close(fd)


def api(a, method, path, body=None, raw=None, timeout=60):
    """A call to the server; its answer as JSON, also for an error status."""
    data = raw if raw is not None else None if body is None else json.dumps(body).encode()
    q = urllib.request.Request(a.url.rstrip("/") + path, data=data, method=method, headers={"Authorization": f"Bearer {a.key}"})
    try:
        with urllib.request.urlopen(q, timeout=timeout) as r:
            return r.status, json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


TEMPLATES, LOCK = {}, threading.Lock()


def template(a, image):
    """A template of the image, made once for all the tests that use it."""
    name = "smoke-" + re.sub(r"[^a-z0-9]+", "-", image.lower()).strip("-")
    with LOCK:
        if name not in TEMPLATES:
            t0 = time.time()
            # One template is built at a time, the server's default first: it says when to ask again.
            while (st := api(a, "POST", "/v1/templates", {"name": name, "image": image, "size_mib": 4096}))[0] == 429 and time.time() - t0 < 900:
                time.sleep(st[1].get("retry_after_s", 1))
            st, j = st
            while st in (200, 202) and j["template"]["status"] == "building" and time.time() - t0 < 900:
                time.sleep(1)
                st, j = api(a, "GET", f"/v1/templates/{name}")
            TEMPLATES[name] = None if st != 200 or j["template"]["status"] != "ready" else name
            if not TEMPLATES[name]:
                print(f"template of {image}: {st} {j}", flush=True)
    return TEMPLATES[name]


def wheels(pins, into):
    """What pip on the host downloads for the guest: exactly these, for CPython 3.12 on amd64."""
    subprocess.run([sys.executable, "-m", "pip", "download", "--quiet", "--no-deps", "--only-binary", ":all:", "--python-version", "3.12",
                    "--platform", "manylinux2014_x86_64", "-d", into, *pins], check=True)
    return sorted(pathlib.Path(into).iterdir())


def on_server(t, a):
    t0 = time.time()
    res = lambda status, code="", out="", err="": {"id": t["id"], "status": status, "code": code, "s": round(time.time() - t0, 1), "out": out[-1500:], "err": err[-3000:]}
    name = template(a, t["server_image"])
    if not name:
        return res("no root", err="the template could not be made")
    sid = f"smoke-{t['id']}-{os.getpid()}"
    st, j = api(a, "POST", "/v1/sessions", {"session_id": sid, "template": name})
    if st != 200:
        return res("fail", st, err=json.dumps(j))
    try:
        if t.get("server_wheels"):
            with tempfile.TemporaryDirectory() as d:
                for w in wheels(t["server_wheels"], d):
                    b = w.read_bytes()
                    # The API takes at most 1 MiB in one file: larger ones go in pieces, which the machine joins.
                    parts = [b[i:i + (1 << 20)] for i in range(0, len(b), 1 << 20)] or [b""]
                    for i, part in enumerate(parts):
                        q = urllib.parse.quote(f"wheels/{w.name}.{i:03}")
                        st, j = api(a, "PUT", f"/v1/sessions/{sid}/files?path={q}", raw=part)
                        if st != 200:
                            return res("fail", st, err=f"upload of {w.name}: {j}")
            st, j = api(a, "POST", f"/v1/sessions/{sid}/exec", {"command": "cd /work/wheels && for p in *.000; do w=${p%.000}; cat \"$w\".[0-9][0-9][0-9] > \"$w\" && rm \"$w\".[0-9][0-9][0-9]; done && ln -sfn /work/wheels /wheels"})
            if st != 200 or j["result"]["exit_code"] != 0:
                return res("fail", st, err=f"the wheels: {j}")
        limit = a.limit or t.get("timeout", 120)
        st, j = api(a, "POST", f"/v1/sessions/{sid}/exec", {"command": t["run"], "timeout_ms": limit * 1000}, timeout=limit + 60)
        r = j.get("result") or {}
        out, code = r.get("output", ""), r.get("exit_code")
        if st != 200:
            return res("fail", st, out, json.dumps(j))
        if code == 124:
            return res("timeout", code, out)
        good = t["expect_line"] in out.split("\n") if "expect_line" in t else out == t["expect"].lstrip("\n")
        return res("pass" if good and code == 0 else "fail", code, out)
    finally:
        api(a, "DELETE", f"/v1/sessions/{sid}")


def run(t, a):
    if a.on == "server":
        return on_server(t, a)
    root = pathlib.Path(a.roots) / t["root"]
    if not (root / "config.json").exists():
        return {"id": t["id"], "status": "no root", "s": 0, "out": "", "err": ""}
    cfg = json.loads((root / "config.json").read_text())["config"]
    env = cfg.get("Env") or []
    argv = t.get("argv") or ["sh", "-c", t["run"]]
    cwd = cfg.get("WorkingDir") or "/"
    if a.on == "qemu":
        cmd = [HERE / "guest", "--cwd", cwd, "--cpu", a.cpu] + (["--net"] if t.get("net") else [])
        if a.trace:
            cmd += ["--trace", pathlib.Path(a.trace) / t["id"]]
        if a.isa:
            tmp = tempfile.mkdtemp()
            os.mkfifo(tmp + "/fifo")
            os.chmod(tmp + "/fifo", 0o666)
            rd = os.open(tmp + "/fifo", os.O_RDONLY | os.O_NONBLOCK)
            hold = os.open(tmp + "/fifo", os.O_WRONLY)  # keeps the pipe open while processes come and go
            os.set_blocking(rd, True)
            ISA[t["id"]] = collections.Counter()
            reader = threading.Thread(target=count, args=(rd, ISA[t["id"]]))
            reader.start()
            cmd += ["--trace", tmp, "--log", "in_asm"]
        cmd += sum((["--env", e] for e in env), []) + [root / "root"]
    else:
        cmd = [a.runner, "-s"] + (["-j"] if a.jit else []) + (["-t"] if a.trace else [])
        cmd += ["-w", cwd] + sum((["-e", e] for e in env), []) + [root / "layers"]
    t0 = time.time()
    p = subprocess.Popen([str(c) for c in cmd] + argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE, start_new_session=True)
    limit = a.limit or t.get("timeout", 120)
    try:
        out, err = p.communicate(timeout=limit)
        code = p.returncode
    except subprocess.TimeoutExpired:
        os.killpg(p.pid, 9)
        out, err = p.communicate()
        code = "timeout"
    if a.isa and a.on == "qemu":
        os.close(hold)
        reader.join()
        shutil.rmtree(tmp)
    out, err = out.decode(errors="replace"), err.decode(errors="replace")
    if a.trace and a.on == "mote":
        d = pathlib.Path(a.trace) / t["id"]
        d.mkdir(parents=True, exist_ok=True)
        (d / "mote.log").write_text(err)
    good = t["expect_line"] in out.split("\n") if "expect_line" in t else out == t["expect"].lstrip("\n")
    status = "timeout" if code == "timeout" else "pass" if good and code == 0 else "fail"
    return {"id": t["id"], "status": status, "code": code, "s": round(time.time() - t0, 1), "out": out[-1500:], "err": err[-3000:]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--roots")
    ap.add_argument("--on", default="qemu", choices=["qemu", "mote", "server"])
    ap.add_argument("--url")
    ap.add_argument("--key", default=os.environ.get("SNOWGLOB_API_KEY", ""))
    ap.add_argument("--runner", default="runner/target/release/runner")
    ap.add_argument("--jit", action="store_true")
    ap.add_argument("--cpu", default=MOTE_CPU)
    ap.add_argument("--trace")
    ap.add_argument("--isa")
    ap.add_argument("-j", type=int, default=3)
    ap.add_argument("--limit", type=int)
    ap.add_argument("--json")
    ap.add_argument("--tasks", action="store_true", help="only the traced workloads")
    ap.add_argument("--net", action="store_true", help="only the tests that need the Internet; otherwise they are left out")
    ap.add_argument("ids", nargs="*")
    a = ap.parse_args()
    ts = tomllib.loads((HERE / "smoke.toml").read_text())["test"]
    if a.on == "server":
        if not a.url:
            ap.error("--on server needs --url")
        ts = [t for t in ts if t.get("server_image") and (not a.ids or t["id"] in a.ids)]
        if not ts:
            ap.error("no test with a server_image is chosen")
    elif not a.roots:
        ap.error("--roots is needed")
    else:
        ts = [t for t in ts if (not a.ids or t["id"] in a.ids) and (not a.tasks or t.get("task")) and (t["id"] in a.ids or a.net == bool(t.get("net")))]
    res = []
    with ThreadPoolExecutor(a.j) as ex:
        for r in ex.map(lambda t: run(t, a), ts):
            res.append(r)
            print(f"{r['status']:8} {r['s']:6} s  {r['id']}", flush=True)
            if r["status"] == "fail":
                print("   out:", repr(r["out"][-300:]), "\n   err:", repr(r["err"][-300:]), f"\n   code: {r.get('code')}", flush=True)
            if a.json:
                pathlib.Path(a.json).write_text(json.dumps(res, indent=1))
    if a.isa:
        pathlib.Path(a.isa).write_text(json.dumps({k: {m.decode(): n for m, n in c.most_common()} for k, c in ISA.items()}, indent=1))
    n = sum(r["status"] == "pass" for r in res)
    print(f"{n} of {len(res)} passed")
    return n != len(res)


if __name__ == "__main__":
    sys.exit(main())
