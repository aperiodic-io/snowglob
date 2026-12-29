#!/usr/bin/env python3
"""killstop.py SNOWGLOB ROUNDS MIB [FLAGS...]: a real machine with a file of MIB is killed (-9) while the server stops in order (WHEN=stop) or
writes a checkpoint (WHEN=checkpoint), and started again. What was acknowledged has to be there, and what is there has to be one moment.

DISK=flaky: from the acknowledgement until the kill every third write or flush of the server's files fails. CONTROL=1 forgets the log before the
new start, so what only the log had is gone: then this has to say WRONG. DATA: an empty directory of its own, IMAGE: python:3.12-alpine by default."""
import json, mmap, os, random, re, signal, socket, struct, subprocess, sys, tempfile, time, urllib.request
SNOWGLOB, ROUNDS, MIB, FLAGS = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4:]
WHEN, FLAKY, CONTROL = os.environ.get('WHEN', 'stop'), os.environ.get('DISK') == 'flaky', 'CONTROL' in os.environ
here, data = os.path.dirname(os.path.abspath(__file__)), os.path.abspath(os.environ['DATA']); random.seed(int(os.environ.get('SEED', 7)))
tmp = tempfile.mkdtemp(); gens, lib, flag = f'{tmp}/gens', f'{tmp}/killstop.so', f'{tmp}/flaky'
subprocess.run(['gcc', '-O2', '-static', '-w', f'{here}/gens.c', '-o', gens], check=True)
subprocess.run(['gcc', '-O2', '-shared', '-fPIC', '-w', f'{here}/killstop.c', '-o', lib, '-ldl'], check=True)
o = subprocess.run([SNOWGLOB, 'keys', 'add', 't', '--data', data], capture_output=True, text=True, check=True)
key = re.search(r'[A-Za-z0-9_-]{24,}', o.stdout + o.stderr)[0]
with socket.create_server(('127.0.0.1', 0)) as s: port = s.getsockname()[1]
def call(m, p, body=None, t=90):
    raw = body if isinstance(body, bytes) else json.dumps(body).encode()
    q = urllib.request.Request(f'http://127.0.0.1:{port}/v1{p}', raw if m != 'GET' else None, {'Authorization': f'Bearer {key}'}, method=m)
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(q, timeout=t) as r: return json.load(r)
run = lambda c: call('POST', '/sessions/a/exec', {'command': c, 'timeout_ms': 80000})['result']['output'].strip()
log = open(f'{tmp}/out', 'a'); open(flag, 'wb').write(bytes(4096)); table = mmap.mmap(os.open(flag, os.O_RDWR), 4096)
def start():
    e = dict(os.environ, FLAKY=flag, FLAKY_DIR=data, LD_PRELOAD=lib) if FLAKY else None
    p = subprocess.Popen([SNOWGLOB, 'serve', '--engine', 'native', '--durability', 'delta', '--listen', f'127.0.0.1:{port}', '--data', data, '--image',
                          os.environ.get('IMAGE', 'python:3.12-alpine'), *FLAGS], stdout=log, stderr=subprocess.STDOUT, env=e)
    t = time.time()
    while time.time() - t < 300:
        if p.poll() is not None: sys.exit('no start: ' + open(log.name).read()[-1500:])
        try:
            if call('GET', '/templates/default')['template']['status'] == 'ready': return p
        except (OSError, KeyError): pass
        time.sleep(.05)
    sys.exit('no template')
def files(kind):
    return [f'{data}/{f}' for f in os.listdir(data) if f.startswith(kind)]
def size(kind):
    n = 0
    for f in files(kind):
        try: n += os.path.getsize(f)
        except OSError: pass
    return n
p = start(); call('POST', '/sessions', {'session_id': 'a'}); call('PUT', '/sessions/a/files?path=/work/gens', open(gens, 'rb').read())
n = MIB * 256; run('chmod +x /work/gens'); have, bad, inside, ended, seen, refused, was = 0, 0, 0, 0, 0, 0, "cat: can't open '/work/small': No such file or directory"
try:
    for i in range(ROUNDS):
        have += 1; got = run(f'/work/gens /work/big {have} {n}')
        assert got == f'wrote {have}', got
        if WHEN == 'stop':
            # Something that nobody was told of, so that the stop has pages to store.
            run(f'(/work/gens /work/other {have} {n} >/dev/null 2>&1; sleep 1000) >/dev/null 2>&1 &'); time.sleep(random.uniform(.05, .5))
        if FLAKY: table[:4] = struct.pack('I', 1)
        # The last thing that is acknowledged is small: only the log has it, no checkpoint yet.
        # On a disk that fails it may be refused. Then both are right: it is there, or what was there before.
        may, told = {str(have)}, True
        try: assert run(f'echo {have} > /work/small; cat /work/small') == str(have)
        except (OSError, KeyError):
            if not FLAKY: raise
            may, told = {str(have), was}, False; refused += 1
        q = None
        if WHEN == 'stop':
            p.send_signal(signal.SIGTERM); t = time.time(); wait = random.uniform(0, .6)
            while time.time() - t < wait and p.poll() is None: time.sleep(.0005)
            ended += p.poll() is not None
        else:
            # Whatever makes the server write a checkpoint: work. Killed when a random share of the file is there.
            q = subprocess.Popen([sys.executable, '-c', f'''
import json, urllib.request
for k in range(20):
    q = urllib.request.Request("http://127.0.0.1:{port}/v1/sessions/a/exec", json.dumps({{"command": "/work/gens /work/other {have} {n}", "timeout_ms": 50000}}).encode(), {{"Authorization": "Bearer {key}"}})
    urllib.request.build_opener(urllib.request.ProxyHandler({{}})).open(q).read()'''], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            at, t = random.uniform(.02, .98) * MIB * 2**20, time.time()
            while size('new-') < at and time.time() - t < 20: time.sleep(.0003)
        if p.poll() is None: p.kill()
        p.wait()
        if q: q.kill(); q.wait()
        half = size('new-'); inside += half > 1 << 20
        table[:4] = bytes(4)
        if CONTROL:
            for f in files('wal-'): os.unlink(f)
        try: p = start(); got = run('/work/gens /work/big; cat /work/small')
        except (SystemExit, OSError) as e: got = f'no answer: {e}'
        with open(log.name) as l: l.seek(seen); said = l.read(); seen = l.tell()
        was = got.split('\n')[-1]
        if got.split('\n')[0] != f'good {have} {have} {n}' or was not in may or 'damaged' in said or 'ignoring' in said:
            bad += 1; print('WRONG round', i, 'acknowledged', have, told, 'found', got[:200], said[-600:], flush=True)
            if p.poll() is not None or got.startswith('no answer'): break
        run('pkill gens; pkill sleep; rm -f /work/other; true')
finally:
    p.kill(); p.wait()
failed = struct.unpack('I', table[8:12])[0]
if FLAKY and not failed: bad += 1; print('WRONG: the disk never failed')
print('WRONG' if bad else 'ok', f'{WHEN}, disk {"flaky" if FLAKY else "honest"}: {i + 1} kills, {bad} bad; {inside} inside a checkpoint file, {ended} after the stop had ended, {failed} calls to the disk failed, {refused} writes refused')
sys.exit(bad != 0)
