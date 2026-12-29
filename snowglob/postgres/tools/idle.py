#!/usr/bin/env python3
"""idle.py: what keeps a sleeping database awake, and what a wake after a long sleep costs.

1. Warm the server, close the client, and count per process what runs during SECONDS of idleness.
2. Print the timeout each process is sleeping with (its next `wake_at`).
3. Stop every process for SECONDS (= the machine is data, but guest time jumps when it resumes), then connect."""
import argparse, collections, os, signal, sys, threading, time
import wake, mc, pgwire

ap = argparse.ArgumentParser()
for a in ("--root", "--data"): ap.add_argument(a, required=True)
ap.add_argument("--bin", default="/usr/local/bin/postgres"); ap.add_argument("--marks", default="/opt/qemu/marks"); ap.add_argument("--conf")
ap.add_argument("-c", action="append", default=[], dest="opts"); ap.add_argument("--port", type=int, default=5495); ap.add_argument("--cpu", default="3")
ap.add_argument("--settle", type=float, default=12, help="seconds between the last client and the measurement")
ap.add_argument("--seconds", type=float, default=65); ap.add_argument("--name", default="")
a = ap.parse_args()
s = wake.Server(a.root, a.data, a.bin, a.conf, a.opts, a.port, cpu=a.cpu, marks=a.marks)
full = lambda: pgwire.Conn(port=a.port, user="trusty", database="postgres", timeout=60)
def once():
    c = full(); c.query("SELECT 1"); return c
try:
    c = once(); c.query("UPDATE kv SET v=v+1 WHERE id=1"); c.close()
    s.quiet(); time.sleep(a.settle); s.learn()   # let the writers reach hibernation
    start, before, t0 = s.c.nevents, s.c.slots(), time.time()
    s.c.epoch += 1
    time.sleep(a.seconds)
    evs, after = list(s.c.events(start)), s.c.slots()
    s.learn()
    print(f"\n#### {a.name or a.opts}\n\n| process | wake-ups in {a.seconds:.0f} s | syscalls | insns (k) | pages dirtied | sleeping with timeout |\n|---|--:|--:|--:|--:|--:|")
    tmo = {}
    for e in s.c.events():
        if e.type == mc.SYS and e.a in (22, 101, 98): tmo[e.slot] = e.x if e.a == 22 else 0
        if e.type == mc.SYS and e.a == 94: tmo.pop(e.slot, None)
    tot = collections.Counter()
    for slot in sorted(set(e.slot for e in evs) | set(tmo)):
        mine = [e for e in evs if e.slot == slot]
        w = sum(e.type == mc.RET and e.a == 22 for e in mine); sc = sum(e.type == mc.SYS for e in mine)
        d = len({e.a for e in mine if e.type == mc.WRITE}); n = after.get(slot, (0, 0, 0))[1] - before.get(slot, (0, 0, 0))[1]
        t = tmo.get(slot)
        print(f"| {s.known.get(slot, slot)} | {w} | {sc} | {n/1e3:.1f} | {d} | {'exited' if t is None else 'forever' if t == 0xffffffff else f'{t/1e3:.1f} s'} |")
        tot.update(w=w, sc=sc, n=n, d=d)
    print(f"| **total** | {tot['w']} | {tot['sc']} | {tot['n']/1e3:.1f} | {tot['d']} | |")
    pids = [p for p, _, _ in after.values() if os.path.exists(f"/proc/{p}")]
    for p in pids: os.kill(p, signal.SIGSTOP)
    time.sleep(a.seconds)
    def resume():
        time.sleep(0.05)
        for p in pids: os.kill(p, signal.SIGCONT)
    threading.Thread(target=resume).start()
    c, ph = s.phase("connect(trust) + SELECT 1 after a long sleep", once)
    c.close()
    s.learn()
    wake.show([ph], 0.35)
    print("Instructions before the answer (k): " + ", ".join(f"{s.known.get(k, k)} {v/1e3:.0f}" for k, v in sorted(ph.answer["by"].items(), key=lambda x: -x[1])))
finally:
    s.stop()
