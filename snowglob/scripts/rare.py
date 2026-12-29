#!/usr/bin/env python3
"""Run a test binary again and again, to find what fails once in a hundred times, and keep the state of each failure.

    scripts/rare.py --out DIR [--seconds 60] [--jobs 2] [--busy N] [--nice N] [--timeout 120] [--own-net] [--threads N] [--keep DIR] -- BINARY [FILTER ...]

Each run is a process of its own with a TMPDIR of its own. --busy starts that many threads that only compute, --own-net gives
every run a network namespace (needs root), so that two runs cannot meet on a port. For a run that fails, DIR/N.log has the output, the time
it began, how long it took and the load; for one that hangs also the stacks of all of its processes (gdb, /proc). Its files stay in DIR/N.
Prints one line per failing test with how often it failed. Nothing is run a second time to make it pass.
"""
import argparse, collections, ctypes, os, re, resource, shutil, signal, subprocess, sys, threading, time

ap = argparse.ArgumentParser(usage=__doc__)
ap.add_argument('--out', required=True)
ap.add_argument('--seconds', type=float, default=60)
ap.add_argument('--runs', type=int, default=10**9)
ap.add_argument('--jobs', type=int, default=2)
ap.add_argument('--busy', type=int, default=0)
ap.add_argument('--nice', type=int, default=0)
ap.add_argument('--timeout', type=float, default=120)
ap.add_argument('--own-net', action='store_true')
ap.add_argument('--keep', help='also copy this directory for a run that fails, without blobs')
ap.add_argument('--threads', type=int, default=0)
ap.add_argument('cmd', nargs='+')
a = ap.parse_args()
a.cmd[0] = os.path.abspath(a.cmd[0])
# Neither tests nor gdb need the keys that a shell may have, and a memory dump would hold them.
ENV = {k: v for k, v in os.environ.items() if k in ('PATH', 'HOME', 'LANG', 'HTTPS_PROXY', 'NO_PROXY', 'SSL_CERT_FILE') or k.startswith(('SNOWGLOB_', 'RUST', 'FAULT_'))}


def no_dumps():
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


def compute():
    os.nice(a.nice)
    ctypes.CDLL(None).prctl(1, signal.SIGKILL)  # PR_SET_PDEATHSIG: a script that is killed leaves no busy host behind


out = os.path.abspath(a.out)
os.makedirs(out, exist_ok=True)
# SIOCSIFFLAGS with IFF_UP|IFF_RUNNING; fails loudly, as without a loopback every run would.
LO_UP = '''import fcntl, os, socket, struct, sys
fcntl.ioctl(socket.socket(), 0x8914, struct.pack("16sh14x", b"lo", 0x41))
os.execv(sys.argv[1], sys.argv[1:])'''
lock, n, runs, stop = threading.Lock(), 0, [], ''
failed = collections.Counter()
until = time.time() + a.seconds


def family(pid):
    """The process and everything below it, also what has a session of its own."""
    kids = collections.defaultdict(list)
    for p in filter(str.isdigit, os.listdir('/proc')):
        try:
            kids[int(open(f'/proc/{p}/stat').read().rsplit(')', 1)[1].split()[1])].append(int(p))
        except OSError:
            pass
    todo, all_ = [pid], []
    while todo:
        p = todo.pop()
        all_.append(p)
        todo += kids[p]
    return all_


def look(pid):
    """What every thread of a hung run is doing."""
    r = []
    for p in family(pid):
        try:
            r.append(f'== {p} {open(f"/proc/{p}/cmdline").read()!r}')
            for t in os.listdir(f'/proc/{p}/task'):
                at = f'/proc/{p}/task/{t}/'
                r.append(f'  {t} {open(at + "comm").read().strip()} {open(at + "stat").read().rsplit(")", 1)[1].split()[0]} '
                         f'{open(at + "wchan").read()} syscall {open(at + "syscall").read().strip()}')
        except OSError as e:
            r.append(str(e))
        g = subprocess.run(['gdb', '-p', str(p), '-batch', '-ex', 'thread apply all bt 25'], capture_output=True, text=True, errors='replace',
                           env=ENV, preexec_fn=no_dumps, cwd=out)
        r.append(g.stdout[-20000:])
    return '\n'.join(r)


def one():
    global n, stop
    while time.time() < until:
        with lock:
            if n >= a.runs or stop:
                return
            n += 1
            me = n
        tmp = f'/tmp/rare{os.getpid()}-{me}'
        os.makedirs(tmp)
        cmd = a.cmd + ([f'--test-threads={a.threads}'] if a.threads else [])
        if a.own_net:
            cmd = ['unshare', '-n', sys.executable, '-IS', '-c', LO_UP] + cmd
        t, load, hung = time.time(), os.getloadavg()[0], ''
        with open(f'{out}/{me}.log', 'w') as f:
            p = subprocess.Popen(cmd, stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True, preexec_fn=no_dumps,
                                 env=dict(ENV, TMPDIR=tmp, RUST_BACKTRACE='1'))
            try:
                p.wait(a.timeout)
            except subprocess.TimeoutExpired:
                hung = look(p.pid)
                for q in family(p.pid):
                    try:
                        os.kill(q, signal.SIGKILL)
                    except OSError:
                        pass
                p.wait()
        took = time.time() - t
        text = open(f'{out}/{me}.log', errors='replace').read()
        with lock:
            runs.append(took)
            if p.returncode == 0:
                os.remove(f'{out}/{me}.log')
                shutil.rmtree(tmp, ignore_errors=True)
                continue
            bad = sorted(set(re.findall(r'^test (\S+) .*?FAILED$', text, re.M) + re.findall(r'^    (\w[\w:]+)$', text, re.M)))
            why = 'HUNG' if hung else f'exit {p.returncode}'
            for b in bad or [why]:
                failed[b if not hung else 'HUNG ' + b] += 1
            with open(f'{out}/{me}.log', 'a') as f:
                f.write(f'\n#### run {me}: {why}, began {time.strftime("%H:%M:%S", time.gmtime(t))}Z, took {took:.1f} s, load {load}, '
                        f'busy {a.busy}, jobs {a.jobs}, cmd {cmd}\n{hung}\n')
            if min(failed.values()) >= 5 and len(runs) == max(failed.values()):
                stop = 'every run fails, so this is not rare: stopped. '
            print(f'run {me}: {why} after {took:.1f} s: {" ".join(bad)}', flush=True)
            shutil.move(tmp, f'{out}/{me}')
            if a.keep:
                shutil.copytree(a.keep, f'{out}/{me}/kept', ignore=shutil.ignore_patterns('blobs'), symlinks=True, ignore_dangling_symlinks=True)


burn = [subprocess.Popen([sys.executable, '-IS', '-c', 'while 1: pass'], preexec_fn=compute) for _ in range(a.busy)]
try:
    ts = [threading.Thread(target=one) for _ in range(a.jobs)]
    [t.start() for t in ts]
    [t.join() for t in ts]
finally:
    [b.kill() for b in burn]
runs.sort()
q = lambda f: runs[min(len(runs) - 1, int(len(runs) * f))] if runs else 0
print(f'{stop}{len(runs)} runs, p50 {q(.5):.2f} s, p99 {q(.99):.2f} s, busy {a.busy}, jobs {a.jobs}; failures: {dict(failed) or "none"}')
sys.exit(bool(failed))
