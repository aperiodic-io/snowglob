#!/usr/bin/env python3
"""pgconn.py SG DIR [ROUNDS]: new connections to a fork of a running Postgres, against the same Postgres natively, in turn.

In a machine (image postgres:16-alpine, trust, fsync off) Postgres is started and the session is forked once per round. A client on the
host speaks the wire protocol itself: it connects, sends the startup message and waits for ReadyForQuery ("connect"), then asks
SELECT 1 and checks that the answer is 1 ("+ SELECT 1"). The first connection to each fresh fork is reported apart from N more to the
same fork. Natively, the host's Postgres 16 runs with the same settings as the user postgres, in a new directory under /tmp that it can reach,
removed at the end.
ROUNDS (5) rounds, snowglob and native in turn; p50 and p99 of each. N (100) connections a round. The server runs with its default
durability, delta; DIR is emptied first."""
import json, os, re, shutil, tempfile, socket, struct, subprocess, sys, time, urllib.request, statistics
SG, DIR = sys.argv[1], os.path.abspath(sys.argv[2])
ROUNDS, N = int(sys.argv[3]) if len(sys.argv) > 3 else 5, int(os.environ.get('N', 100))
shutil.rmtree(DIR, ignore_errors=True); os.makedirs(DIR)

def ask(addr):
    """One new connection: seconds until ReadyForQuery, and until SELECT 1 is answered."""
    a = time.perf_counter()
    s = socket.create_connection(addr); s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    body = struct.pack('!i', 196608) + b'user\0postgres\0database\0postgres\0\0'
    s.sendall(struct.pack('!i', len(body) + 4) + body)
    buf = b''
    def until_ready():
        nonlocal buf
        got = []
        while True:
            while len(buf) < 5 or len(buf) < 1 + struct.unpack('!i', buf[1:5])[0]:
                r = s.recv(65536)
                if not r: sys.exit(f'closed: {got} {buf!r}')
                buf += r
            n = 1 + struct.unpack('!i', buf[1:5])[0]
            m, buf = buf[:n], buf[n:]
            if m[:1] == b'E': sys.exit(f'error: {m!r}')
            got.append(m)
            if m[:1] == b'Z': return got
    until_ready(); b = time.perf_counter()
    q = b'SELECT 1\0'; s.sendall(b'Q' + struct.pack('!i', len(q) + 4) + q)
    rows = [m for m in until_ready() if m[:1] == b'D']
    e = time.perf_counter()
    assert len(rows) == 1 and rows[0][-1:] == b'1', rows
    s.sendall(b'X\0\0\0\4'); s.close()
    return b - a, e - a

def snowglob():
    data = f'{DIR}/sg'; os.makedirs(data)
    o = subprocess.run([SG, 'keys', 'add', 't', '--data', data], capture_output=True, text=True, check=True)
    key = re.search(r'[A-Za-z0-9_-]{24,}', o.stdout + o.stderr)[0]
    with socket.create_server(('127.0.0.1', 0)) as l: port = l.getsockname()[1]
    def call(m, p, body=None, t=300):
        q = urllib.request.Request(f'http://127.0.0.1:{port}/v1{p}', json.dumps(body).encode() if body is not None else None, {'Authorization': f'Bearer {key}'}, method=m)
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(q, timeout=t) as r: return json.load(r)
    p = subprocess.Popen([SG, 'serve', '--engine', 'native', '--listen', f'127.0.0.1:{port}', '--data', data, '--image', 'postgres:16-alpine'], stdout=open(f'{data}.log', 'a'), stderr=subprocess.STDOUT)
    t = time.time()
    while True:
        if p.poll() is not None or time.time() - t > 900: sys.exit('snowglob: no start: ' + open(f'{data}.log').read()[-1000:])
        try:
            if call('GET', '/templates/default')['template']['status'] == 'ready': break
        except (OSError, KeyError): pass
        time.sleep(.2)
    call('POST', '/sessions', {'session_id': 'pg'})
    start = ("mkdir -p /tmp/pg && chown postgres /tmp/pg && su postgres -c 'initdb -D /tmp/pg -A trust >/tmp/initdb.log 2>&1 && "
             "echo host all all 0.0.0.0/0 trust >>/tmp/pg/pg_hba.conf && "
             "pg_ctl -D /tmp/pg -l /tmp/pg.log -o \"-c listen_addresses=* -c fsync=off\" start' && sleep 1")
    r = call('POST', '/sessions/pg/exec', {'command': start, 'timeout_ms': 300000})['result']
    if r['exit_code'] != 0: sys.exit(f'snowglob: Postgres did not start: {r}')
    k = [0]
    def fork():
        k[0] += 1
        f = call('POST', '/sessions/pg/fork', {'session_id': f'f{k[0]}'})
        sv = [s for s in f['services'] if s['port'] == 5432]
        if not sv or not sv[0]['tap_port']: sys.exit(f'snowglob: no port 5432 in the fork: {f}')
        return (sv[0]['bind_addr'], sv[0]['tap_port']), f'f{k[0]}'
    def done(name): call('DELETE', f'/sessions/{name}')
    return p, fork, done

def native():
    d = tempfile.mkdtemp(prefix='pgconn-'); shutil.chown(d, 'postgres')
    b = '/usr/lib/postgresql/16/bin'
    with socket.create_server(('127.0.0.1', 0)) as l: port = l.getsockname()[1]
    run = lambda *c: subprocess.run(['runuser', '-u', 'postgres', '--', *c], check=True, capture_output=True)
    run(f'{b}/initdb', '-D', f'{d}/data', '-A', 'trust')
    run(f'{b}/pg_ctl', '-D', f'{d}/data', '-l', f'{d}/log', '-o', f'-c listen_addresses=127.0.0.1 -c port={port} -c fsync=off -k {d}', 'start', '-w')
    return (lambda: (('127.0.0.1', port), None), lambda _: None,
            lambda: (run(f'{b}/pg_ctl', '-D', f'{d}/data', 'stop', '-m', 'fast'), shutil.rmtree(d)))

sgp, sg_fork, sg_done = snowglob()
nat_fork, nat_done, nat_stop = native()
res = {k: {'first': [], 'first+': [], 'more': [], 'more+': []} for k in ('snowglob', 'native')}
try:
    for r in range(ROUNDS):
        for who in (['snowglob', 'native'] if r % 2 == 0 else ['native', 'snowglob']):
            fork, done = (sg_fork, sg_done) if who == 'snowglob' else (nat_fork, nat_done)
            addr, name = fork()
            c, q = ask(addr); res[who]['first'].append(c); res[who]['first+'].append(q)
            for _ in range(N):
                c, q = ask(addr); res[who]['more'].append(c); res[who]['more+'].append(q)
            done(name)
            print(f'round {r} {who:8} done', flush=True)
finally:
    sgp.terminate(); sgp.wait(60); nat_stop()
pct = lambda v, p: sorted(v)[min(len(v) - 1, len(v) * p // 100)] * 1e3
for who, v in res.items():
    print(f"{who:8} first connection to a fresh fork: connect p50 {statistics.median(v['first'])*1e3:.3f} ms, + SELECT 1 p50 {statistics.median(v['first+'])*1e3:.3f} ms ({len(v['first'])} forks)")
    print(f"{who:8} more connections to it:          connect p50 {statistics.median(v['more'])*1e3:.3f} p99 {pct(v['more'], 99):.3f} ms, + SELECT 1 p50 {statistics.median(v['more+'])*1e3:.3f} p99 {pct(v['more+'], 99):.3f} ms ({len(v['more'])})")
