#!/usr/bin/env python3
"""builds.py SG DATA MODE ROUNDS: a build-like load (many small files, fsync of every 10th) in a durable session, an ephemeral rpc, and its time
inside the guest and at the client. MODE: delta | acked | off (the server's --durability). Each run checks that every file is there with its
size. N files (2000), EVERY how often an fsync (10). ONLY=durable|ephemeral runs one kind; MARK=FILE is written when the measuring starts,
and DATA.pid holds the server's pid, for counting its own syncs from outside (strace -f -c -e trace=fsync,fdatasync -p PID)."""
import json, os, re, socket, subprocess, sys, time, urllib.request, statistics
SG, DATA, MODE, ROUNDS = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
os.makedirs(DATA, exist_ok=True)
o = subprocess.run([SG, 'keys', 'add', 't', '--data', DATA], capture_output=True, text=True, check=True)
key = re.search(r'[A-Za-z0-9_-]{24,}', o.stdout + o.stderr)[0]
with socket.create_server(('127.0.0.1', 0)) as s: port = s.getsockname()[1]
def call(m, p, body=None, t=300):
    q = urllib.request.Request(f'http://127.0.0.1:{port}/v1{p}', json.dumps(body).encode() if body is not None else None, {'Authorization': f'Bearer {key}'}, method=m)
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(q, timeout=t) as r: return json.load(r)
log = open(f'{DATA}.log', 'a')
p = subprocess.Popen([SG, 'serve', '--engine', 'native', '--durability', MODE, '--listen', f'127.0.0.1:{port}', '--data', DATA, '--image', os.environ.get('IMAGE', 'python:3.12-alpine')], stdout=log, stderr=subprocess.STDOUT)
open(f'{DATA}.pid', 'w').write(str(p.pid)); t = time.time()
while True:
    if p.poll() is not None or time.time() - t > 600: sys.exit('no start: ' + open(log.name).read()[-1500:])
    try:
        if call('GET', '/templates/default')['template']['status'] == 'ready': break
    except (OSError, KeyError): pass
    time.sleep(.1)
N, EVERY, SIZE = int(os.environ.get('N', 2000)), int(os.environ.get('EVERY', 10)), 2048
GUEST = f'''
import os, time
d = "/tmp/b%d" % time.time_ns(); os.mkdir(d)
fs, t0 = [], time.perf_counter()
for i in range({N}):
    f = os.open("%s/f%d" % (d, i), os.O_WRONLY | os.O_CREAT, 0o644); os.write(f, b"x" * {SIZE})
    if i % {EVERY} == 0:
        a = time.perf_counter(); os.fsync(f); fs.append(time.perf_counter() - a)
    os.close(f)
assert sorted(os.listdir(d)) == sorted("f%d" % i for i in range({N})) and all(os.path.getsize("%s/f%d" % (d, i)) == {SIZE} for i in range({N}))
fs.sort(); print("%.1f %.1f %.1f" % ((time.perf_counter() - t0) * 1e3, fs[len(fs) // 2] * 1e6, fs[len(fs) * 99 // 100] * 1e6))
'''
os.environ.get('ONLY') != 'ephemeral' and call('POST', '/sessions/a/rpc', {'code': 'pass', 'create_if_missing': True, 'timeout_ms': 60000})
res = {'durable': [], 'ephemeral': []}
if os.environ.get('MARK'): open(os.environ['MARK'], 'w').write('go'); time.sleep(2)
for r in range(ROUNDS):
    for kind in [os.environ['ONLY']] if os.environ.get('ONLY') else (['durable', 'ephemeral'] if r % 2 == 0 else ['ephemeral', 'durable']):
        a = time.perf_counter()
        out = call('POST', '/sessions/a/rpc' if kind == 'durable' else '/sessions/e/rpc', {'code': GUEST, 'timeout_ms': 120000, **({'ephemeral': True} if kind == 'ephemeral' else {})})
        wall = (time.perf_counter() - a) * 1e3
        g = str(out.get('result', {}).get('output', out) if isinstance(out.get('result'), dict) else out)
        if len(g.split()) != 3: sys.exit(f'{kind}: no right answer: {out}')
        res[kind].append((wall, g.strip()))
        print(MODE, kind, r, '%.1f ms' % wall, 'guest(ms total, fsync p50 us, p99 us):', g.strip()[:80], flush=True)
p.terminate(); p.wait(60)
