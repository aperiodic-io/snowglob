#!/usr/bin/env python3
"""syncs.py SG DIR ROUNDS: a service in a machine answers `p` at once and `c` after writing 100 bytes and fsync, like a database's commit.
A client on the host measures round trips over one connection and new connections, for servers with --durability delta and acked side by
side, and the same service natively, in turn. Every answer is checked: `c` returns how many commits the file holds, and that must count up."""
import json, os, re, socket, subprocess, sys, time, urllib.request, statistics
SG, DIR, ROUNDS = sys.argv[1], sys.argv[2], int(sys.argv[3])
N = int(os.environ.get('N', 300))
SRV = r'''
import os, socket, sys
s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); s.bind(("0.0.0.0", int(sys.argv[1]))); s.listen(64)
f = os.open(sys.argv[2], os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o644); n = 0
while True:
    c, _ = s.accept(); c.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    while True:
        b = c.recv(1)
        if not b: break
        if b == b"c":
            os.write(f, b"x" * 100); os.fsync(f); n += 1; c.sendall(b"%010d" % n)
        else:
            c.sendall(b"%010d" % n)
    c.close()
'''
def server(mode):
    data = f'{DIR}/{mode}'; os.makedirs(data, exist_ok=True)
    o = subprocess.run([SG, 'keys', 'add', 't', '--data', data], capture_output=True, text=True, check=True)
    key = re.search(r'[A-Za-z0-9_-]{24,}', o.stdout + o.stderr)[0]
    with socket.create_server(('127.0.0.1', 0)) as s: port = s.getsockname()[1]
    def call(m, p, body=None, t=300):
        q = urllib.request.Request(f'http://127.0.0.1:{port}/v1{p}', json.dumps(body).encode() if body is not None else None, {'Authorization': f'Bearer {key}'}, method=m)
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(q, timeout=t) as r: return json.load(r)
    p = subprocess.Popen([SG, 'serve', '--engine', 'native', '--durability', mode, '--listen', f'127.0.0.1:{port}', '--data', data, '--image', 'python:3.12-alpine'], stdout=open(f'{data}.log', 'a'), stderr=subprocess.STDOUT)
    t = time.time()
    while True:
        if p.poll() is not None or time.time() - t > 600: sys.exit(f'{mode}: no start')
        try:
            if call('GET', '/templates/default')['template']['status'] == 'ready': break
        except (OSError, KeyError): pass
        time.sleep(.1)
    call('POST', '/sessions', {'session_id': 'a'})
    src = json.dumps(SRV)
    call('POST', '/sessions/a/exec', {'command': f"python3 -c 'open(\"/srv.py\", \"w\").write({src})' && (nohup python3 /srv.py 8000 /db >/dev/null 2>&1 &) && sleep 1", 'timeout_ms': 60000})
    for _ in range(100):
        sv = call('GET', '/sessions/a/services')['services']
        if sv and sv[0]['tap_port']: break
        time.sleep(.1)
    sess = call('GET', '/sessions/a')['session']
    assert sess['durability'] == mode, sess
    return p, (sv[0]['bind_addr'], sv[0]['tap_port'])
def native():
    open(f'{DIR}/srv.py', 'w').write(SRV)
    with socket.create_server(('127.0.0.1', 0)) as s: port = s.getsockname()[1]
    p = subprocess.Popen([sys.executable, '-I', f'{DIR}/srv.py', str(port), f'{DIR}/native.db'])
    time.sleep(1)
    return p, ('127.0.0.1', port)
def measure(addr):
    s = socket.create_connection(addr); s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    def ask(c):
        a = time.perf_counter(); s.sendall(c); b = b''
        while len(b) < 10: b += s.recv(10 - len(b))
        return time.perf_counter() - a, int(b)
    ask(b'p')
    ping = [ask(b'p')[0] for _ in range(N)]
    last, com = ask(b'p')[1], []
    for _ in range(N):
        t, n = ask(b'c'); assert n == last + 1, (n, last); last = n; com.append(t)
    s.close()
    new = []
    for _ in range(N // 10):
        a = time.perf_counter(); c = socket.create_connection(addr); c.sendall(b'p'); c.recv(10); new.append(time.perf_counter() - a); c.close()
    q = lambda v: (statistics.median(v) * 1e3, sorted(v)[len(v) * 99 // 100] * 1e3)
    return q(ping), q(com), q(new)
procs, addrs = {}, {}
for m in ['delta', 'acked']:
    procs[m], addrs[m] = server(m)
procs['native'], addrs['native'] = native()
order = ['delta', 'acked', 'native']
for r in range(ROUNDS):
    for m in (order if r % 2 == 0 else order[::-1]):
        (p50, p99), (c50, c99), (n50, n99) = measure(addrs[m])
        print(f'{m:6} round {r}: round trip p50 {p50:.3f} p99 {p99:.3f} ms | commit p50 {c50:.3f} p99 {c99:.3f} ms | new connection p50 {n50:.3f} p99 {n99:.3f} ms', flush=True)
for p in procs.values(): p.terminate()
for p in procs.values(): p.wait(60)
