#!/usr/bin/env python3
"""Run a program N times and stop and continue it every 2 ms: does it take a moment without the CPU for a fault?

stopgo.py N PROGRAM [ARGS]    for example, in crates/net: stopgo.py 20 ../../target/release/deps/broker-...
"""
import os, signal, subprocess, sys, tempfile, time

bad = 0
for i in range(int(sys.argv[1])):
    with tempfile.TemporaryFile("w+") as f:
        p = subprocess.Popen(sys.argv[2:], stdout=f, stderr=f)
        while p.poll() is None:
            os.kill(p.pid, signal.SIGSTOP)
            os.kill(p.pid, signal.SIGCONT)
            time.sleep(.002)
        f.seek(0)
        if p.returncode:
            bad += 1
            print("".join(l for l in f if "FAILED" in l or "panicked" in l or "Interrupted" in l), flush=True)
print(f"{bad} of {sys.argv[1]} failed")
sys.exit(bad > 0)
