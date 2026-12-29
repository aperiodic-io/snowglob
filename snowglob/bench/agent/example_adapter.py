#!/usr/bin/env python3
"""The smallest useful adapter: a chroot on a plain copy of the root; checkpoints are copies of /work. See PROTOCOL.md."""
import json, os, shutil, signal, subprocess, sys, threading

TOP, lock, env, root = "/dev/shm/agentbench-example", threading.Lock(), {}, None
at = lambda s: f"{TOP}/{s}"
copy = lambda a, b: subprocess.run(["cp", "-a", a, b], check=True)
procs = {}


def popen(s, cmd, **k):
    return subprocess.Popen(["chroot", at(s), "/bin/sh", "-c", f"cd /work\n{cmd}"], env=env, stdin=subprocess.DEVNULL,
                            stderr=subprocess.STDOUT, start_new_session=True, **k)


def serve(op, session=None, name=None, command=None, checkpoint=None, to=(), timeout_s=60, **q):
    global root
    if op == "hello":
        root = q["root_x86_64"]
        env.update(q["env"])
        os.makedirs(TOP, exist_ok=True)
        return {"name": "example", "rewinds": ["files"]}
    if op == "create":
        copy(root, at(session))
    elif op == "exec":
        r, w = os.pipe()  # not communicate(): a background child may keep the pipe open after the shell has ended
        p = popen(session, command, stdout=w)
        os.close(w)
        out = []
        t = threading.Thread(target=lambda: out.extend(iter(lambda: os.read(r, 65536), b"")), daemon=True)
        t.start()
        code = p.wait(timeout_s)
        t.join(.2)
        return {"code": code, "output": b"".join(out).decode(errors="replace")}
    elif op == "start":
        procs[session, name] = popen(session, command, stdout=open(f"{at(session)}/tmp/{name}.log", "w"))
    elif op == "stop":
        os.killpg(procs.pop((session, name)).pid, signal.SIGTERM)
    elif op == "checkpoint":
        copy(f"{at(session)}/work", f"{at(session)}/ckpt-{checkpoint}")
    elif op == "rewind":
        shutil.rmtree(f"{at(session)}/work")
        copy(f"{at(session)}/ckpt-{checkpoint}", f"{at(session)}/work")
    elif op == "branch":
        for t in to:
            copy(at(session), at(t))
    elif op == "destroy":
        shutil.rmtree(at(session))
    elif op == "stats":
        return {"cpu_s": sum(os.times()[2:4]), "memory_bytes": None, "written_bytes": 0}


def answer(q):
    i = q.pop("id")
    try:
        a = {"id": i, "ok": True, **(serve(**q) or {})}
    except Exception as e:
        a = {"id": i, "ok": False, "error": f"{type(e).__name__}: {e}"}
    with lock:
        print(json.dumps(a), flush=True)


for line in sys.stdin:
    threading.Thread(target=answer, args=(json.loads(line),)).start()
for p in procs.values():
    os.killpg(p.pid, signal.SIGKILL)
