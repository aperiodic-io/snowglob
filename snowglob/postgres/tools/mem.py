#!/usr/bin/env python3
"""mem.py: memory a running native server holds: anonymous pages per process, shared memory, WAL files.
    mem.py DATADIR     (as root or the server's user)"""
import glob, os, sys
data = sys.argv[1]
pm = int(open(data + "/postmaster.pid").readline())
kids = [int(p) for p in os.listdir("/proc") if p.isdigit() and os.path.exists(f"/proc/{p}/stat") and int(open(f"/proc/{p}/stat").read().rsplit(")", 1)[1].split()[1]) == pm]
shared = 0
print("| process | private kB | resident kB |\n|---|--:|--:|")
for p in [pm] + sorted(kids):
    priv = rss = shm = 0
    for l in open(f"/proc/{p}/smaps"):
        k, *v = l.split()
        if "-" in k and ":" not in k: cur = l
        elif k in ("Private_Dirty:",) and "s " not in cur.split()[1] + " " : priv += int(v[0])
        elif k == "Rss:":
            rss += int(v[0])
            if cur.split()[1][3] == "s": shm += int(v[0])
    shared = max(shared, shm)
    print(f"| {open(f'/proc/{p}/cmdline').read().split(chr(0))[0][:60]} | {priv} | {rss} |")
wal = glob.glob(data + "/pg_wal/0*")
print(f"| shared memory touched (largest view) | | {shared} |\n| WAL: {len(wal)} files, allocated | | {sum(os.stat(w).st_blocks for w in wal) // 2} |")
