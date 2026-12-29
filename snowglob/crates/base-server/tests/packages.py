#!/usr/bin/env python3
"""Real package managers inside machines, through the outbound network, against the real registries.

    packages.py SNOWGLOB ENGINE DIR [CASE...]      SNOWGLOB is the server's binary, DIR a directory it may use

Needs Internet access, and runs in the night job `packages` for pip and git. If HTTPS_PROXY is set, the broker is not let around it: the names point at a forwarder on 127.0.0.2,
which asks that proxy for every connection. Its certificates (SSL_CERT_FILE) then go into the machines. Each case checks what
was installed by running it, and that everything else stays out of reach: another case's host, one outside all rules, another
port, a bare address, cloud metadata, and the same command in a session that asked for no network. That a probe can get
through at all, to the allowed host, is the control."""
import json, os, re, shutil, socket, struct, subprocess, sys, threading, time, urllib.error, urllib.parse, urllib.request

SNOWGLOB, ENGINE, DIR = sys.argv[1:4]
APT = "sed -i 's,http://,https://,' /etc/apt/sources.list.d/debian.sources && apt-get -q -o Acquire::Retries=0 update && "
# Name: image, what the session may reach, command, what the output must end with.
CASES = {
    'pip': ('python:3.12-slim-bookworm', [{'preset': 'pypi'}],
            "pip install -q --disable-pip-version-check --root-user-action ignore requests numpy && python3 -c 'import requests, numpy; print(numpy.arange(5).sum())'", '10'),
    'npm': ('node:22-bookworm', [{'preset': 'npm'}], "mkdir -p /tmp/n && cd /tmp/n && npm install --silent --no-fund --no-audit express && node -e 'console.log(typeof require(\"express\")())'", 'function'),
    'git': ('node:22-bookworm', [{'preset': 'github'}], 'cd /tmp && git clone -q --depth 1 https://github.com/octocat/Hello-World && git -C Hello-World log --oneline | wc -l', '1'),
    'apt': ('node:22-bookworm', [{'host': 'deb.debian.org'}], APT + 'apt-get -q install -y --no-install-recommends jq >/dev/null && echo \'{"a":42}\' | jq .a', '42'),
    'cargo': ('rust:1-slim-bookworm', [{'host': 'index.crates.io'}, {'host': 'static.crates.io'}],
              "cd /tmp && cargo new -q x && cd x && cargo add -q itoa@1 && echo 'fn main() { println!(\"{}\", itoa::Buffer::new().format(42)) }' > src/main.rs && cargo run -q", '42'),
}
HOSTS = ['pypi.org', 'files.pythonhosted.org', 'registry.npmjs.org', 'github.com', 'deb.debian.org', 'index.crates.io', 'static.crates.io']

def server_name(b):
    i = 5 + 4 + 34
    i += 1 + b[i]
    i += 2 + struct.unpack('>H', b[i:i + 2])[0]
    i += 1 + b[i]
    end, i = i + 2 + struct.unpack('>H', b[i:i + 2])[0], i + 2
    while i + 4 <= end:
        kind, n = struct.unpack('>HH', b[i:i + 4])
        if kind == 0:
            return b[i + 9:i + 4 + n].decode('ascii')
        i += 4 + n

def pipe(a, b):
    try:
        while d := a.recv(65536):
            b.sendall(d)
        b.shutdown(socket.SHUT_WR)
    except OSError:
        for s in (a, b):
            try: s.shutdown(socket.SHUT_RDWR)
            except OSError: pass

def forward(c, proxy):
    with c:
        b = b''
        while len(b) < 5 or len(b) < 5 + struct.unpack('>H', b[3:5])[0]:
            # A probe of whether the port is open hangs up without a word.
            try: d = c.recv(65536)
            except OSError: return
            if not d: return
            b += d
        name = server_name(b)
        if name not in HOSTS: return print('forwarder: no', name)
        with socket.create_connection((proxy.hostname, proxy.port)) as u:
            u.sendall(f'CONNECT {name}:443 HTTP/1.1\r\nHost: {name}:443\r\n\r\n'.encode())
            r = b''
            while not r.endswith(b'\r\n\r\n'):
                d = u.recv(1)
                if not d: break
                r += d
            if b' 200' not in r.split(b'\r\n')[0]: return print('proxy:', name, r.split(b'\r\n')[0])
            u.sendall(b)
            t = threading.Thread(target=pipe, args=(u, c))
            t.start()
            pipe(c, u)
            t.join()

def forwarder(proxy):
    l = socket.create_server(('127.0.0.2', 443), backlog=128)
    while True:
        threading.Thread(target=forward, args=(l.accept()[0], proxy), daemon=True).start()

rules = {'allow': [a for c in CASES.values() for a in c[1]]}
bundle = None
if p := os.environ.get('HTTPS_PROXY'):
    threading.Thread(target=forwarder, args=(urllib.parse.urlparse(p),), daemon=True).start()
    rules |= {'permit_host': ['127.0.0.2:443'], 'hosts': {h: ['127.0.0.2'] for h in HOSTS}}
    bundle = open(os.environ['SSL_CERT_FILE'], 'rb').read()

def run(name):
    image, want, command, last = CASES[name]
    data = os.path.join(DIR, re.sub(r'\W', '-', image))
    os.makedirs(data, exist_ok=True)
    for f in os.listdir(data):
        if os.path.isfile(os.path.join(data, f)): os.unlink(os.path.join(data, f))
    json.dump(rules, open(os.path.join(DIR, 'rules.json'), 'w'))
    out = subprocess.run([SNOWGLOB, 'keys', 'add', 't', '--data', data], capture_output=True, text=True, check=True)
    key = re.search(r'[A-Za-z0-9_-]{24,}', out.stdout + out.stderr)[0]
    with socket.create_server(('127.0.0.1', 0)) as s: port = s.getsockname()[1]
    user = ['--network-user', '54321'] if os.geteuid() == 0 else []
    server = subprocess.Popen([SNOWGLOB, 'serve', '--engine', ENGINE, '--listen', f'127.0.0.1:{port}', '--data', data, '--image', image, '--memory-mib', '2048',
                               '--network', os.path.join(DIR, 'rules.json')] + user, stdout=open(os.path.join(data, 'out'), 'w'), stderr=subprocess.STDOUT)
    def call(method, path, body=None):
        raw = body if isinstance(body, bytes) else json.dumps(body).encode()
        q = urllib.request.Request(f'http://127.0.0.1:{port}/v1{path}', raw if method != 'GET' else None, {'Authorization': f'Bearer {key}'}, method=method)
        try:
            with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(q, timeout=1000) as r: return r.status, json.load(r)
        except urllib.error.HTTPError as e: return e.code, json.load(e)
    try:
        while True:
            if server.poll() is not None: sys.exit(open(os.path.join(data, 'out')).read())
            try: status = call('GET', '/templates/default')[1].get('template', {}).get('status')
            except OSError: status = None
            if status == 'ready': break
            if status == 'failed': sys.exit(f'{name}: no template')
            time.sleep(0.2)
        st, r = call('POST', '/sessions', {'session_id': 'a', 'network': {'allow': want}})
        assert st == 200, r
        env = {}
        if bundle:
            st, r = call('PUT', '/sessions/a/files?path=/work/ca.pem', bundle)
            assert st == 200, r
            env = {k: '/work/ca.pem' for k in ['SSL_CERT_FILE', 'PIP_CERT', 'REQUESTS_CA_BUNDLE', 'NODE_EXTRA_CA_CERTS', 'GIT_SSL_CAINFO', 'CARGO_HTTP_CAINFO']}
            if name == 'apt': command = "echo 'Acquire::https::CAInfo \"/work/ca.pem\";' > /etc/apt/apt.conf.d/99ca && " + command
        t = time.time()
        st, r = call('POST', '/sessions/a/exec', {'command': command, 'env': env, 'timeout_ms': 600000})
        took = time.time() - t
        r = r.get('result', r)
        ok = r.get('exit_code') == 0 and r['output'].split()[-1:] == [last]
        print(f"{'ok  ' if ok else 'FAIL'} {name:6} {took:6.1f} s" + ('' if ok else f'  {json.dumps(r)[-1500:]}'), flush=True)
        # The rules of this session, not only the operator's: another case's host is out of reach.
        other = 'registry.npmjs.org' if name != 'npm' else 'pypi.org'
        st, r = call('POST', '/sessions/a/exec', {'command': f'getent hosts {other}'})
        shut = r['result']['exit_code'] == 2
        if not shut: print('FAIL', name, 'reaches', other, r)
        # Everything else is refused too, and the probe that shows it can get through: the control.
        allowed = want[0].get('host') or {'pypi': 'pypi.org', 'npm': 'registry.npmjs.org', 'github': 'github.com'}[want[0]['preset']]
        probe = lambda host, to: f"timeout 20 bash -c 'exec 3<>/dev/tcp/{host}/{to}' 2>/dev/null && echo open || echo shut"
        for what, host, to, session, expect in [
            ('an allowed host', allowed, 443, 'a', 'open'),
            ('a host outside the rules', 'example.com', 443, 'a', 'shut'),
            ('another port of an allowed host', allowed, 80, 'a', 'shut'),
            ('an address, without a name', '1.1.1.1', 443, 'a', 'shut'),
            ('the address of cloud metadata', '169.254.169.254', 80, 'a', 'shut'),
            ('an allowed host, from a session that asked for nothing', allowed, 443, 'b', 'shut'),
        ]:
            if session == 'b' and call('GET', '/sessions/b')[0] != 200:
                assert call('POST', '/sessions', {'session_id': 'b'})[0] == 200
            st, r = call('POST', f'/sessions/{session}/exec', {'command': probe(host, to), 'timeout_ms': 60000})
            got = (r.get('result') or {}).get('output', '').strip()
            if got != expect:
                shut = False
                print('FAIL', name, f'{what} ({host}:{to}): {got or r}, not {expect}')
        st, r = call('POST', '/sessions/b/exec', {'command': command, 'env': env, 'timeout_ms': 300000})
        if r.get('result', {}).get('exit_code') == 0:
            shut = False
            print('FAIL', name, 'works in a session that asked for no network')
        return ok and shut
    finally:
        server.terminate()
        server.wait()

sys.exit(0 if all([run(n) for n in sys.argv[4:] or CASES]) else 1)
