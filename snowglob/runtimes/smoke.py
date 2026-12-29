#!/usr/bin/env python3
"""Run the smoke tests of smoke.toml on qemu-user or mote.

usage: smoke.py --roots OUT [--on qemu|mote] [--runner PATH] [--jit] [--cpu CPU] [--trace DIR] [--isa FILE]
                [-j N] [--net] [--limit SECONDS] [--json FILE] [--tasks] [ID...]

--cpu    qemu CPU model, default `rv64,v=off,...`: RV64GC plus Zba, Zbb and Zbs, like mote's. `max` has vectors.
--trace  one system call log per process in DIR/<id>/
--isa    counts the translated instructions by mnemonic, per test, into this JSON file. Use with `--cpu max` to see what
         programs choose to run when the CPU offers everything. The log is streamed: it can exceed 10 GB.
"""
import argparse, collections, json, os, pathlib, re, shutil, subprocess, sys, tempfile, threading, time, tomllib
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


def run(t, a):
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
    ap.add_argument("--roots", required=True)
    ap.add_argument("--on", default="qemu", choices=["qemu", "mote"])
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
