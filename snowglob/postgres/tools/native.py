#!/usr/bin/env python3
"""native.py --root AMD64_ROOTFS [--data CLUSTER]: user CPU time of the same operations on native x86-64 PostgreSQL.

Gives (a) the "native CPU time" term of the wake bound and (b) ns per riscv64 instruction, by dividing by wake.py's
counts. Kernel time is excluded, since snowglob replaces it. Without --data a cluster is created with initdb."""
import argparse, os, shutil, signal, statistics, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)) + "/../acceptance")
import pgwire
HZ = os.sysconf("SC_CLK_TCK")


def cpu(pid, children):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
    return [int(x) / HZ for x in (f[13:15] if children else f[11:13])] + [int(f[8 if children else 7])]


ap = argparse.ArgumentParser()
ap.add_argument("--root", required=True); ap.add_argument("--data"); ap.add_argument("--port", type=int, default=5496)
ap.add_argument("-c", action="append", default=[], dest="opts"); ap.add_argument("-n", type=int, default=3000)
ap.add_argument("--fault-us", type=float, default=1.11, help="user time charged per page fault, from faultcal.c")
ap.add_argument("--bin", default="/usr/local/bin")
a = ap.parse_args()
d = f"{a.root}/lab{a.port}"
shutil.rmtree(d, ignore_errors=True)
ch = ["/usr/sbin/chroot", "--userspec=70:70", a.root]
env = {"PATH": "/usr/local/bin:/usr/bin:/bin", "LANG": "en_US.utf8"}
if a.data: subprocess.run(["cp", "-a", a.data, d], check=True)
else:
    os.mkdir(d); os.chown(d, 70, 70)
    subprocess.run(ch + [a.bin + "/initdb", "-D", f"/lab{a.port}", "-U", "postgres", "-A", "trust"], env=env, check=True, stdout=subprocess.DEVNULL)
opts = [x for o in a.opts for x in ("-c", o)]
log = open(d + ".log", "w")
p = subprocess.Popen(["taskset", "-c", "3"] + ch + [a.bin + "/postgres", "-D", f"/lab{a.port}", "-p", str(a.port), "-c", "unix_socket_directories=", *opts], env=env, stderr=log)
conn = lambda user="trusty": pgwire.Conn(port=a.port, user=user, password="secret", database="postgres")
for _ in range(100):
    time.sleep(0.1)
    try: conn("postgres").close(); break
    except OSError: pass
c = conn("postgres")
try: c.query("create role trusty login superuser")
except pgwire.PgError: pass
c.query("drop table if exists kv; create table kv(id int primary key, v int not null, filler text) ")
c.query("insert into kv select i, 0, repeat('x',80) from generate_series(1,10000) i"); c.query("vacuum analyze kv")
c.close()


def bench(name, fn, pid, children, n):
    u0, lat = cpu(pid, children), []
    for i in range(n):
        t = time.perf_counter(); fn(i); lat.append(time.perf_counter() - t)
    time.sleep(0.05)
    u1 = cpu(pid, children)
    lat.sort()
    flt = (u1[2] - u0[2]) / n
    print(f"| {name} | {n} | {flt:.0f} | {(u1[0]-u0[0])/n*1e6:.1f} | {(u1[0]-u0[0])/n*1e6 - flt*a.fault_us:.1f} | {(u1[1]-u0[1])/n*1e6:.1f} | {lat[n//2]*1e6:.0f} | {lat[n*99//100]*1e6:.0f} | {lat[0]*1e6:.0f} |", flush=True)


print("| operation | n | page faults | user CPU us | same, less faults | kernel CPU us | latency p50 us | p99 | min |\n|---|--:|--:|--:|--:|--:|--:|--:|--:|")
def cycle(user):
    def f(i):
        c = conn(user); c.query("SELECT 1"); c.close()
    return f
for _ in range(50): cycle("trusty")(0)
bench("connect(trust) + SELECT 1 + disconnect", cycle("trusty"), p.pid, True, a.n)
c = conn()
for i in range(1, 2000): c.query("SELECT 1")
bench("SELECT 1, warm backend", lambda i: c.query("SELECT 1"), c.pid, False, a.n * 20)
bench("SELECT by primary key, warm backend", lambda i: c.query(f"SELECT v FROM kv WHERE id={i%9999+1}"), c.pid, False, a.n * 5)
bench("UPDATE one row + commit, warm backend", lambda i: c.query(f"UPDATE kv SET v=v+1 WHERE id={i%9999+1}"), c.pid, False, a.n * 2)
c.close()
os.kill(p.pid, signal.SIGINT); p.wait()
