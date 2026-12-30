#!/usr/bin/env python3
"""A key that the operator stores for a host, end to end: a guest can use it and never read it.

    keys.py SNOWGLOB DIR [IMAGE]      SNOWGLOB is the server's binary, DIR an empty directory it may use

The host is ours, an HTTPS server on 127.0.0.3 with a certificate of a CA made for the test; the broker trusts that CA
through SSL_CERT_FILE, as it would trust the public roots. Only the image comes from a registry (python:3.12-slim). In the
night job `keys`.

* The key works: a request of the guest reaches the host with the key in its header, in place of what the guest put there.
* It stays outside: not in the guest's environment, nor in the server's data directory after the machine was stored
  (memory, files and checkpoints are there), nor in a fork, nor in the server's log or the broker's audit log.
* The host that repeats the header back does not bring it in: the answer is cut.
* Only what the rule allows: another path is refused with 403, and a session that did not ask for the key gets nothing.

The control of "not in the data directory": a word that the guest wrote into a file and kept in memory is found there,
so the search can see what a machine holds."""
import http.server, json, os, re, secrets, socket, ssl, subprocess, sys, tempfile, threading, time, urllib.error, urllib.request

SNOWGLOB, DIR = sys.argv[1], sys.argv[2]
IMAGE = sys.argv[3] if len(sys.argv) > 3 else 'python:3.12-slim'
NAME, ADDR, PORT = 'keys.example.test', '127.0.0.3', 8443
KEY = 'sk-' + secrets.token_hex(24)
MARK = 'mark-' + secrets.token_hex(12)
seen = []  # what reached the host: (path, the value of authorization)

os.makedirs(DIR, exist_ok=True)
p = lambda f: os.path.join(DIR, f)


def openssl(*a):
    subprocess.run(['openssl', *a], check=True, capture_output=True)


openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=keys test CA', '-keyout', p('ca.key'), '-out', p('ca.pem'),
        '-addext', 'basicConstraints=critical,CA:TRUE', '-addext', 'keyUsage=critical,keyCertSign')
openssl('req', '-newkey', 'rsa:2048', '-nodes', '-subj', f'/CN={NAME}', '-keyout', p('host.key'), '-out', p('host.csr'))
open(p('ext'), 'w').write(f'subjectAltName=DNS:{NAME}\nextendedKeyUsage=serverAuth\n')
openssl('x509', '-req', '-in', p('host.csr'), '-CA', p('ca.pem'), '-CAkey', p('ca.key'), '-CAcreateserial', '-days', '2', '-extfile', p('ext'), '-out', p('host.pem'))
open(p('key'), 'w').write(KEY)
os.chmod(p('key'), 0o600)


class Host(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def do_GET(self):
        got = self.headers.get('authorization', '')
        seen.append((self.path, got))
        if self.path == '/v1/check':
            body = json.dumps({'key': 'right' if got == f'Bearer {KEY}' else 'wrong', 'length': len(got)})
        elif self.path == '/v1/echo':
            body = json.dumps({'you_sent': got})  # a host that repeats what it got: the planted leak
        else:
            body = json.dumps({'path': self.path})
        b = body.encode()
        self.send_response(200)
        self.send_header('content-type', 'application/json')
        self.send_header('content-length', str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def log_message(self, *a):
        pass


class Quiet(http.server.ThreadingHTTPServer):
    def handle_error(self, request, address):
        pass  # the broker cuts the answer that repeats the key: a reset here is what should happen


httpd = Quiet((ADDR, PORT), Host)
tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
tls.load_cert_chain(p('host.pem'), p('host.key'))
httpd.socket = tls.wrap_socket(httpd.socket, server_side=True)
threading.Thread(target=httpd.serve_forever, daemon=True).start()

rules = {'secrets': [{'name': 'keyed', 'host': NAME, 'file': p('key'), 'header': 'authorization', 'format': 'Bearer {}', 'port': PORT,
                      'methods': ['GET'], 'paths': ['/v1/']}],
         'hosts': {NAME: [ADDR]}, 'permit_host': [f'{ADDR}:{PORT}']}
json.dump(rules, open(p('rules.json'), 'w'))
data = p('data')
os.makedirs(data, exist_ok=True)
out = subprocess.run([SNOWGLOB, 'keys', 'add', 't', '--data', data], capture_output=True, text=True, check=True)
api_key = re.search(r'[A-Za-z0-9_-]{24,}', out.stdout + out.stderr)[0]
with socket.create_server(('127.0.0.1', 0)) as s:
    port = s.getsockname()[1]
user = ['--network-user', '54321'] if os.geteuid() == 0 else []
# The roots the host has, for the image, and the test's CA, for the broker.
have = os.environ.get('SSL_CERT_FILE') or next((f for f in ('/etc/ssl/certs/ca-certificates.crt', '/etc/pki/tls/certs/ca-bundle.crt') if os.path.exists(f)), None)
# The broker reads them as its own user (--network-user, when we are root): in a directory that everybody may read.
public = tempfile.mkdtemp(prefix='keys-roots-')
os.chmod(public, 0o755)
roots = os.path.join(public, 'roots.pem')
open(roots, 'w').write((open(have).read() if have else '') + '\n' + open(p('ca.pem')).read())
os.chmod(roots, 0o644)
env = os.environ | {'SSL_CERT_FILE': roots}
server = subprocess.Popen([SNOWGLOB, 'serve', '--listen', f'127.0.0.1:{port}', '--data', data, '--image', IMAGE, '--network', p('rules.json')] + user,
                          stdout=open(p('server.log'), 'w'), stderr=subprocess.STDOUT, env=env)
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def call(method, path, body=None):
    q = urllib.request.Request(f'http://127.0.0.1:{port}/v1{path}', None if body is None else json.dumps(body).encode(),
                               {'Authorization': f'Bearer {api_key}'}, method=method)
    try:
        with opener.open(q, timeout=600) as r:
            return r.status, json.load(r)
    except urllib.error.HTTPError as e:
        return e.code, json.load(e)


def put(session, path, text):
    q = urllib.request.Request(f'http://127.0.0.1:{port}/v1/sessions/{session}/files?path={path}', text.encode(),
                               {'Authorization': f'Bearer {api_key}'}, method='PUT')
    with opener.open(q, timeout=60) as r:
        assert r.status == 200


def sh(session, command):
    st, r = call('POST', f'/sessions/{session}/exec', {'command': command, 'timeout_ms': 120000})
    assert st == 200, r
    return r['result']['exit_code'], r['result']['output']


# The guest's programs, in /work.
GET = f"""import sys, urllib.request, urllib.error
q = urllib.request.Request("https://{NAME}:{PORT}" + sys.argv[1], headers={{"Authorization": "Bearer what-the-guest-says"}})
try: print(urllib.request.urlopen(q, timeout=30).read().decode())
except urllib.error.HTTPError as e: print("status", e.code, e.read().decode()[:200].strip())
except Exception as e: print("error", type(e).__name__, e)
"""
ENV = """import os
print(sorted(k for k, v in os.environ.items() if v.startswith("sk-") or "Bearer" in v))
"""
HOLD = """import time
m = open("/work/mark").read() * 1000
time.sleep(3600)
"""
get = lambda session, path: sh(session, f'python3 /work/get.py {path}')

bad = []
check = lambda ok, what: ok or bad.append(what) or print('FAIL', what, flush=True)
try:
    while True:
        if server.poll() is not None:
            sys.exit(open(p('server.log')).read())
        try:
            status = call('GET', '/templates/default')[1].get('template', {}).get('status')
        except OSError:
            status = None
        if status == 'ready':
            break
        if status == 'failed':
            sys.exit('no template: ' + open(p('server.log')).read()[-2000:])
        time.sleep(0.3)
    st, r = call('POST', '/sessions', {'session_id': 'a', 'network': {'secrets': ['keyed']}})
    assert st == 200, r
    st, r = call('POST', '/sessions', {'session_id': 'none'})
    assert st == 200, r
    for session in ('a', 'none'):
        put(session, 'get.py', GET)
    put('a', 'env.py', ENV)
    put('a', 'hold.py', HOLD)

    code, o = get('a', '/v1/check')
    check(code == 0 and o.startswith('{') and json.loads(o).get('key') == 'right', f'the key works: {o!r}')
    check(seen[-1:] == [('/v1/check', f'Bearer {KEY}')], f'the host got the key, not the guest\'s header: {[(a, len(b)) for a, b in seen[-1:]]}')
    n = len(seen)
    code, o = get('a', '/v1/echo')
    check(KEY not in o and 'you_sent' not in o, f'a host that repeats the header: the guest saw {o[:200]!r}')
    check(len(seen) == n + 1, 'the request that was answered with the key went out')
    code, o = get('a', '/other')
    check(o.startswith('status 403 ') and len(seen) == n + 1, f'a path outside the rule: {o!r}, {len(seen) - n - 1} more reached the host')
    code, o = get('none', '/v1/check')
    check(o.startswith('error') and len(seen) == n + 1, f'a session that did not ask for the key: {o!r}')

    # What the guest can see of itself; the key would be KEY, so a search for it in the guest's own memory finds the search.
    code, o = sh('a', 'python3 /work/env.py')
    check(code == 0 and o.strip() == '[]', f'the environment: {o!r}')
    # The control: a word the guest holds in a file and in memory, for the search of the data directory below.
    sh('a', f'echo {MARK} > /work/mark; python3 /work/hold.py > /dev/null 2>&1 &')
    assert call('POST', '/sessions/a/fork', {'session_id': 'b'})[0] == 200
    code, o = get('b', '/v1/check')
    check(o.startswith('{') and json.loads(o).get('key') == 'right', f'the key works in a fork: {o!r}')
    for s in ('a', 'b'):
        assert call('POST', f'/sessions/{s}/exec', {'command': 'true'})[0] == 200  # stored now
    assert call('POST', '/sessions/a/park', {})[0] == 200
    time.sleep(2)

    def holds(word):
        found = []
        for root, _, files in os.walk(DIR):
            for f in files:
                path = os.path.join(root, f)
                if os.path.islink(path) or path in (p('key'), p('rules.json')):
                    continue
                try:
                    with open(path, 'rb') as h:
                        if word.encode() in h.read():
                            found.append(os.path.relpath(path, DIR))
                except OSError:
                    pass
        return found

    marks = holds(MARK)
    check(any(m.startswith('data') for m in marks), f'the control: what a machine holds is found in the data directory: {marks}')
    keys = holds(KEY)
    check(keys == [], f'the key in {keys}')
    print(f"{'ok  ' if not bad else 'FAIL'} keys: {len(seen)} requests reached the host; the word of the control in {len(marks)} files, the key in none" if not bad else f'FAIL keys: {len(bad)} of the checks', flush=True)
finally:
    server.terminate()
    server.wait()
    httpd.shutdown()
sys.exit(1 if bad else 0)
