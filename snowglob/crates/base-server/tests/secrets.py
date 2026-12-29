"""Programs that keep a random number generator in memory, and every way back or to the side: secrets.py URL KEY PID_FILE RESTART_COMMAND...

A program draws, the machine is forked, undone, checked out or its server killed, and the program that is still running draws again.
No number may come twice. The control is an exact fork, which repeats them on purpose: if it doesn't, the test looks at the wrong thing."""
import json, os, signal, socket, subprocess, sys, time, urllib.request
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from concurrent.futures import ThreadPoolExecutor
from postgres import PG

URL, KEY, PIDS, RESTART = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

# Each answers a line in the pipe `in` with `kind=number` words in the pipe `out`.
PYTHON = """
import mmap, os, secrets, ssl, uuid
def notice():
    return int.from_bytes(open('/dev/sysgenid', 'rb').read(4), 'little')
m = mmap.mmap(os.open('/dev/sysgenid', os.O_RDONLY), 4096, mmap.MAP_SHARED, mmap.PROT_READ)
while True:
    open('/work/in').read()
    assert int.from_bytes(m[:4], 'little') == notice(), 'the mapped notice is an old one'
    r = dict(notice='%08x' % notice(), urandom=os.urandom(16).hex(), openssl=ssl.RAND_bytes(16).hex(), secrets=secrets.token_hex(16), uuid=uuid.uuid4().hex)
    open('/work/out', 'w').write(' '.join(k + '=' + v for k, v in r.items()) + '\\n')
"""
NODE = """
const fs = require('fs'), c = require('crypto');
for (;;) {
    fs.readFileSync('/work/in');
    const key = c.generateKeyPairSync('x25519').publicKey.export({type: 'spki', format: 'der'}).toString('hex');
    const r = {bytes: c.randomBytes(16).toString('hex'), x25519: key, web: Buffer.from(c.webcrypto.getRandomValues(new Uint8Array(16))).toString('hex'), uuid: c.randomUUID(), fresh_uuid: c.randomUUID({disableEntropyCache: true})};
    fs.writeFileSync('/work/out', Object.entries(r).map(e => e.join('=')).join(' ') + '\\n');
}
"""
JAVA = """
import java.nio.file.*; import java.security.*; import java.util.*;
public class P { public static void main(String[] a) throws Exception {
    SecureRandom d = new SecureRandom(), n = SecureRandom.getInstance("NativePRNGNonBlocking"), g = SecureRandom.getInstance("DRBG");
    for (;;) {
        Files.readAllBytes(Path.of("/work/in"));
        String s = "";
        for (var e : Map.of("default", d, "native", n, "drbg", g).entrySet()) { byte[] b = new byte[16]; e.getValue().nextBytes(b); s += e.getKey() + "=" + HexFormat.of().formatHex(b) + " "; }
        Files.writeString(Path.of("/work/out"), s + "uuid=" + UUID.randomUUID() + "\\n", StandardOpenOption.WRITE);
    }
} }
"""
GO = """
package main
import ("crypto/rand"; "crypto/ecdh"; "fmt"; weak "math/rand/v2"; "os")
func main() {
    for {
        os.ReadFile("/work/in")
        b := make([]byte, 16); rand.Read(b)
        k, _ := ecdh.X25519().GenerateKey(rand.Reader)
        os.WriteFile("/work/out", []byte(fmt.Sprintf("bytes=%x x25519=%x weak=%x\\n", b, k.Bytes(), weak.Uint64())), 0)
    }
}
"""
RUBY = """
require 'securerandom'; require 'openssl'
loop do
  File.read('/work/in')
  File.write('/work/out', "secure=#{SecureRandom.hex(16)} uuid=#{SecureRandom.uuid} openssl=#{OpenSSL::Random.random_bytes(16).unpack1('H*')} key=#{OpenSSL::PKey.generate_key('X25519').raw_public_key.unpack1('H*')} weak=#{rand(2**60)}\\n")
end
"""
PHP = """<?php
for (;;) {
    file_get_contents('/work/in');
    file_put_contents('/work/out', 'bytes=' . bin2hex(random_bytes(16)) . ' openssl=' . bin2hex(openssl_random_pseudo_bytes(16)) . ' int=' . random_int(0, PHP_INT_MAX) . ' weak=' . mt_rand() . '-' . mt_rand() . "\\n");
}
"""
ERLANG = """
main(_) -> crypto:start(), loop().
loop() -> os:cmd("cat /work/in"),
  H = fun(B) -> binary_to_list(binary:encode_hex(B)) end, {K, _} = crypto:generate_key(ecdh, x25519),
  os:cmd("echo bytes=" ++ H(crypto:strong_rand_bytes(16)) ++ " key=" ++ H(K) ++ " weak=" ++ integer_to_list(rand:uniform(1 bsl 60)) ++ " > /work/out"), loop().
"""
# A page that stays open, asked over the port for debuggers. Its library is BoringSSL.
CHROMIUM = """
const fs = require('fs/promises'), http = require('http'), {spawn} = require('child_process');
const page = `(async () => { const hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, 0)).join('');
    const k = await crypto.subtle.generateKey({name: 'ECDH', namedCurve: 'P-256'}, true, ['deriveBits']);
    return 'web=' + hex(crypto.getRandomValues(new Uint8Array(16))) + ' uuid=' + crypto.randomUUID() + ' key=' + hex(await crypto.subtle.exportKey('raw', k.publicKey)) + ' weak=' + Math.random() })()`;
(async () => {
    http.createServer((q, r) => r.end('<p>')).listen(8000);
    spawn('chromium-browser', ['--headless=new', '--no-sandbox', '--disable-gpu', '--disable-dev-shm-usage', '--remote-debugging-port=9222', 'http://localhost:8000/'], {stdio: 'inherit'});
    let at;
    while (!at) {
        await new Promise(f => setTimeout(f, 200));
        at = await fetch('http://127.0.0.1:9222/json').then(r => r.json()).then(l => l.find(p => p.url.includes(':8000'))?.webSocketDebuggerUrl).catch(() => 0);
    }
    const ws = new WebSocket(at);
    await new Promise(f => ws.onopen = f);
    for (;;) {
        await fs.readFile('/work/in');
        const got = new Promise(f => ws.onmessage = m => f(JSON.parse(m.data)));
        ws.send(JSON.stringify({id: 1, method: 'Runtime.evaluate', params: {expression: page, awaitPromise: true}}));
        await fs.writeFile('/work/out', (await got).result.result.value + '\\n');
    }
})();
"""
# Bun, Deno and .NET have generators of their own beside their library.
BUN = """
const fs = require('fs'), c = require('crypto'), hex = b => Buffer.from(b).toString('hex');
for (;;) {
    fs.readFileSync('/work/in');
    const r = {bytes: hex(c.randomBytes(16)), web: hex(crypto.getRandomValues(new Uint8Array(16))), uuid: crypto.randomUUID(), node_uuid: c.randomUUID(), v7: Bun.randomUUIDv7().slice(14), weak: Math.random()};
    fs.writeFileSync('/work/out', Object.entries(r).map(e => e.join('=')).join(' ') + '\\n');
}
"""
DENO = """
import c from 'node:crypto'; import {Buffer} from 'node:buffer';
const hex = b => Buffer.from(b).toString('hex');
for (;;) {
    Deno.readTextFileSync('/work/in');
    const k = await crypto.subtle.generateKey('X25519', true, ['deriveBits']);
    const r = {bytes: hex(c.randomBytes(16)), web: hex(crypto.getRandomValues(new Uint8Array(16))), uuid: crypto.randomUUID(), node_uuid: c.randomUUID(), x25519: hex(await crypto.subtle.exportKey('raw', k.publicKey)), weak: Math.random()};
    Deno.writeTextFileSync('/work/out', Object.entries(r).map(e => e.join('=')).join(' ') + '\\n');
}
"""
DOTNET = """
while ($true) {
    [void][IO.File]::ReadAllText('/work/in')
    $b = [byte[]]::new(16); [Security.Cryptography.RandomNumberGenerator]::Fill($b)
    $k = [Security.Cryptography.ECDiffieHellman]::Create().ExportSubjectPublicKeyInfo()
    [IO.File]::WriteAllText('/work/out', "bytes=$([Convert]::ToHexString($b)) uuid=$([guid]::NewGuid()) key=$([Convert]::ToHexString($k)) weak=$([Random]::Shared.NextInt64())`n")
}
"""
REDIS = """
redis-server --save '' > /dev/null &
until redis-cli ping > /dev/null 2>&1; do sleep 0.1; done
while cat in > /dev/null; do echo "password=$(redis-cli acl genpass) weak=$(redis-cli eval 'return tostring(math.random(1e9))' 0)" > out; done
"""
MARIADB = """
mariadb-install-db --user=mysql > /dev/null 2>&1; mariadbd --user=mysql --skip-networking > /dev/null 2>&1 &
until mariadb -e 'select 1' > /dev/null 2>&1; do sleep 0.2; done
while cat in > /dev/null; do mariadb -Ne "select concat('bytes=', hex(random_bytes(16)), ' uuid4=', uuid_v4(), ' uuid=', uuid(), ' weak=', rand())" > out; done
"""
# Threads and processes of a program, also with an environment of their own. `lone` gets none at all, and with it no module.
NODE_ODD = """
const fs = require('fs/promises'), {Worker} = require('worker_threads'), {fork} = require('child_process');
const code = `const p = require('worker_threads').parentPort, c = require('crypto');
    if (p) p.on('message', () => p.postMessage(c.randomUUID())); else process.on('message', () => process.send(c.randomUUID()));`;
(async () => {
    await fs.writeFile('/work/child.js', code);
    const all = {
        worker: new Worker(code, {eval: true}), bare_worker: new Worker(code, {eval: true, env: {}, execArgv: []}),
        child: fork('/work/child.js'), own: fork('/work/child.js', {env: {...process.env, X: 'y'}}), lone: fork('/work/child.js', {env: {}}),
    };
    for (;;) {
        await fs.readFile('/work/in');
        const words = await Promise.all(Object.entries(all).map(([k, p]) => new Promise(f => { p.once('message', u => f(k + '=' + u)); p.postMessage ? p.postMessage(0) : p.send(0); })));
        await fs.writeFile('/work/out', words.join(' ') + '\\n');
    }
})();
"""
# The words a server sends in the clear, and its ticket for the next connection. `ticket_key` names the key that seals the tickets: it is
# drawn once, at the start of nginx, and so it is in every copy, like the certificate's own key.
NGINX = r"""
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=x -keyout key -out cert 2> /dev/null
cat > conf <<'C'
worker_processes 1; error_log /work/log2;
events {} http { server { listen 443 ssl; ssl_certificate /work/cert; ssl_certificate_key /work/key; } }
C
nginx -c /work/conf; mkfifo quiet
while cat in > /dev/null; do
    echo Q | openssl s_client -connect 127.0.0.1:443 -tls1_2 -msg > got 2>&1
    hello=$(sed -n '/<<<.*ServerHello$/,/<<<.*Certificate$/p' got | grep '^ ' | tr -d ' \n')
    share=$(sed -n '/<<<.*ServerKeyExchange$/,/<<<.*ServerHelloDone$/p' got | grep '^ ' | tr -d ' \n')
    ticket=$(sed -n '/TLS session ticket:/,/^ *$/p' got | grep ' - ' | cut -c12-58 | tr -d ' \n-')
    echo "random=$(echo $hello | cut -c13-76) share=$(echo $share | cut -c17-80) ticket=$(echo $ticket | cut -c33-64) ticket_key=$(echo $ticket | cut -c1-32)" > out
done
"""
# Both start processes for each draw, which repeat in an exact fork only by luck. `system` is the control.
SSHD = r"""
ssh-keygen -q -t ed25519 -N '' -f key; mkdir -p /run/sshd /var/empty; $(which sshd) -f /dev/null -h /work/key -p 2222 -o PidFile=none
until ssh-keyscan -p 2222 127.0.0.1 2> /dev/null | grep -q ed25519; do sleep 0.2; done
while cat in > /dev/null; do
    system=system=$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')
    (echo SSH-2.0-x; sleep 0.5) | nc 127.0.0.1 2222 | od -An -v -tx1 | tr -d ' \n' > got
    echo "cookie=$(sed 's/^[^:]*0d0a..........14\(.\{32\}\).*/\1/' got) $system" > out
done
"""
GPG = r"""
export GNUPGHOME=/work/home; mkdir -m 700 home; n=0; gpgconf --launch gpg-agent
while cat in > /dev/null; do
    system=system=$(head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n')
    n=$((n+1)); gpg --batch --quiet --passphrase '' --quick-gen-key "u$n" ed25519 sign never 2> /dev/null
    echo "key=$(gpg --list-keys --with-keygrip "=u$n" | sed -n 's/.*Keygrip = //p') $system" > out
done
"""
MYSQL = r"""
mysqld --initialize-insecure --user=mysql > /dev/null 2>&1; mysqld --user=mysql --mysqlx=OFF --innodb-buffer-pool-size=8M --performance-schema=OFF > /dev/null 2>&1 &
# From any address, or the server sends an error in place of its salt.
until mysql -uroot -e "create user x@'%'" > /dev/null 2>&1; do sleep 0.5; done
while cat in > /dev/null; do
    salt=$(exec 3<> /dev/tcp/127.0.0.1/3306; head -c 40 <&3 | od -An -v -tx1 | tr -d ' \n' | sed 's/^..........\(3.\|2e\)*00........\(.\{16\}\).*/\2/')
    [ ${#salt} = 16 ] || exit 1
    mysql -uroot -Ne "select concat('bytes=', hex(random_bytes(16)), ' salt=$salt uuid=', uuid(), ' weak=', rand())" > out
done
"""
PROGRAMS = {
    "python": ("python:3.12-alpine", "p.py", PYTHON, "python3 p.py"),
    "node": ("node:22-alpine", "p.js", NODE, "node p.js"),
    "postgres": ("postgres:17-alpine", "", "", ""),
    "java": ("eclipse-temurin:21-jdk-alpine", "P.java", JAVA, "java -Xmx128m P.java"),
}
# Only when asked for in SECRETS_OF: 3 GB of images.
MORE = {
    "node18": ("node:18-alpine", "p.js", NODE, "node p.js"),
    "node20": ("node:20-alpine", "p.js", NODE, "node p.js"),
    "node24": ("node:24-alpine", "p.js", NODE, "node p.js"),
    "bun": ("oven/bun:1-alpine", "p.js", BUN, "bun p.js"),
    "deno": ("denoland/deno:alpine", "p.mjs", DENO, "deno run -A p.mjs"),
    "chromium": ("zenika/alpine-chrome:with-node", "p.js", CHROMIUM, "node --experimental-websocket p.js"),
    "go": ("golang:1.24-alpine", "p.go", GO, "go build p.go && touch built && ./p"),
    # The certified module has a generator of its own in the program's memory.
    "gofips": ("golang:1.24-alpine", "p.go", GO, "go build p.go && touch built && GODEBUG=fips140=on ./p"),
    "ruby": ("ruby:3.4-alpine", "p.rb", RUBY, "ruby p.rb"),
    "php": ("php:8.4-cli-alpine", "p.php", PHP, "php p.php"),
    "erlang": ("erlang:27-alpine", "p.erl", ERLANG, "escript p.erl"),
    "dotnet": ("mcr.microsoft.com/powershell:lts-alpine-3.20", "p.ps1", DOTNET, "pwsh -NoProfile -File p.ps1"),
    "redis": ("redis:8-alpine", "p.sh", REDIS, "sh p.sh"),
    "nodeodd": ("node:22-alpine", "p.js", NODE_ODD, "node p.js"),
    "nginx": ("nginx:1", "p.sh", NGINX, "bash p.sh"),
    "sshd": ("panubo/sshd:latest", "p.sh", SSHD, "sh p.sh"),
    "gpg": ("buildpack-deps:bookworm-curl", "p.sh", GPG, "sh p.sh"),
    "mysql": ("mysql:8.4", "p.sh", MYSQL, "bash p.sh"),
    "mariadb": ("mariadb:11", "p.sh", MARIADB, "sh p.sh"),
}
# These lie in the program's memory already, and nothing makes it ask the system again. docs/HTTP_API.md says so.
KNOWN = {("java", "drbg"), ("redis", "password"), ("deno", "bytes"), ("deno", "web"), ("deno", "uuid"), ("deno", "node_uuid"),
         ("nodeodd", "lone"), ("nginx", "ticket_key")}
# What the answer of a copy has to name. Java and nginx it can't.
NAMED = {"redis": "redis-server", "deno": "deno", "nodeodd": "node"}
# `weak` is not meant for secrets and is only reported.
# /dev/sysgenid tells a program that it is in a copy. Between copies it stays as it is.
SAME = {"before": 0, "parent": 0, "checkout 1": 1, "restart": 1, "fork": 2, "restart, fork": 2}


def api(m, path, body=None, want=(200, 201, 202)):
    q = urllib.request.Request(URL + "/v1" + path, method=m, data=None if body is None else json.dumps(body).encode(), headers={"Authorization": "Bearer " + KEY})
    try:
        with opener.open(q, timeout=320) as r:
            st, j = r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        st, j = e.code, json.loads(e.read())
    assert st in want, (m, path, st, j)
    return j


def sh(s, cmd):
    r = api("POST", f"/sessions/{s}/exec", {"command": cmd, "timeout_ms": 300000})["result"]
    assert r["exit_code"] == 0, (s, r)
    return r["output"]


def draw(s):
    if s.startswith("postgres"):
        # Undo takes back a command.
        sh(s, "true")
        port = next(v["tap_port"] for v in api("GET", f"/sessions/{s}/services")["services"] if v["port"] == 5432)
        c = PG(port)
        return dict(cancel_key=c.key.hex(), uuid=c.q("select gen_random_uuid()")[0][0])
    # A program that has died says why, and is not waited for.
    return dict(w.split("=", 1) for w in sh(s, "cd /work; [ -e ended ] || { echo > in; cat out; }; [ ! -e ended ] || { cat log; exit 1; }").split())


def eventually(what, f, limit=300):
    end = time.time() + limit
    while True:
        try:
            v = f()
            if v:
                return v
        except Exception as e:
            v = e
        assert time.time() < end, f"{what}: {v!r}"
        time.sleep(0.1)


def ready(t):
    j = api("GET", f"/templates/{t}")["template"]
    if "image is not available for" in (j["error"] or ""):
        return "none"
    if j["status"] == "failed":
        # Not an error that goes away.
        raise SystemExit(f"{t}: {j}")
    return j["status"] == "ready" and "ready"


def start(name):
    image, file, text, run = PROGRAMS[name]
    # One is built at a time; the others are told to wait.
    eventually("a place", lambda: api("POST", "/templates", {"name": name, "image": image}, (200, 201, 202, 429)).get("ok"))
    if eventually(name, lambda: ready(name)) == "none":
        return print(f"{name}: NOT TESTED, {image} does not exist for this processor", flush=True)
    api("POST", "/sessions", {"session_id": name, "template": name})
    if name == "postgres":
        r = api("POST", f"/sessions/{name}/exec", {"command": "docker-entrypoint.sh postgres > /tmp/log 2>&1 &", "env": {"POSTGRES_PASSWORD": "x"}})
        assert r["result"]["exit_code"] == 0, r
        eventually("postgres", lambda: draw(name))
        # It never comes to rest again, and gets forks all the same, since it answers.
        sh(name, "(while :; do :; done) > /dev/null 2>&1 &")
        return name, [draw(name) for _ in range(2)]
    sh(name, f"mkdir -p /work; cd /work; mkfifo in out; cat > {file} <<'END'\n{text}\nEND\n({run} > log 2>&1; touch ended; cat in & echo > out) > /dev/null 2>&1 &")
    if "touch built" in run:
        eventually("the compiler", lambda: sh(name, "[ ! -e /work/built -a ! -e /work/ended ] || echo done"), 1800)
    return name, [draw(name) for _ in range(2)]


def named(name, answer):
    """A copy says which of its programs is known to repeat: exactly those, or nothing."""
    got = [p["program"] for p in answer.get("repeats_random", [])]
    assert got == [n for k, n in NAMED.items() if k == name] and answer.get("repeats_random") != [], f"{name}: {answer}"


def go_everywhere(name, first):
    """The way, and what came out. All of them start from the same moment."""
    strict = {"session_id": f"{name}-no", "fresh": "strict"}
    j = api("POST", f"/sessions/{name}/fork", strict, (409,) if name in NAMED else (200,))
    assert name not in NAMED or f"'{NAMED[name]}'" in j["error"], j
    seen = [("before", d) for d in first]
    forks = [f["session_id"] for f in api("POST", f"/sessions/{name}/fork", {"session_id": f"{name}-f", "count": 3})["sessions"] if not named(name, f)]
    exact = f"{name}-exact"
    api("POST", f"/sessions/{name}/fork", {"session_id": exact, "exact": True})
    api("POST", f"/sessions/{name}/branch", {"name": "b"})
    named(name, api("POST", f"/sessions/{forks[0]}/fork", {"session_id": f"{name}-ff"}))
    seen += [("fork", draw(f)) for f in forks] + [("fork of a fork", draw(f"{name}-ff"))]
    seen.append(("parent", draw(name)))
    control = draw(exact)
    for i in range(2):
        named(name, api("POST", f"/sessions/{name}/undo", {})["undo"])
        seen.append((f"undo {i}", draw(name)))
    for i in range(2):
        named(name, api("POST", f"/sessions/{name}/checkout", {"name": "b"})["branch"])
        seen.append((f"checkout {i}", draw(name)))
    api("POST", f"/sessions/{name}/fork", {"session_id": f"{name}-fb", "branch": "b"})
    seen.append(("fork of a branch", draw(f"{name}-fb")))
    return seen, control


names = os.environ.get("SECRETS_OF", " ".join(PROGRAMS)).split()
PROGRAMS |= MORE
with ThreadPoolExecutor(3) as pool:
    started = [s for s in pool.map(start, names) if s]
    names = [n for n, _ in started]
    assert "python" in names or "SECRETS_OF" in os.environ, "nothing was tested"
    results = dict(zip(names, pool.map(lambda x: go_everywhere(*x), started)))
os.kill(int(open(PIDS).read()), signal.SIGKILL)
# A server with gigabytes takes a moment to die, and only then is the port free for the next.
eventually("the end of the server", lambda: socket.socket().connect_ex(("127.0.0.1", int(URL.rsplit(":", 1)[1]))))
# Its messages go to a file: whoever reads ours would wait for its end otherwise.
again = subprocess.Popen(RESTART, stdout=subprocess.DEVNULL, stderr=open(PIDS + ".log", "w"))
while True:
    assert again.poll() is None, f"the server did not start again: {again.returncode}"
    try:
        api("GET", "/sessions")
        break
    except OSError:
        time.sleep(0.1)
bad = []
for n, (seen, control) in results.items():
    seen += [("restart", draw(n)), ("restart, fork", draw(f"{n}-f-1"))]
    parent = next(d for w, d in seen if w == "parent")
    for kind in seen[0][1]:
        by = {}
        for way, d in seen:
            by.setdefault(d[kind], []).append(way)
        twice = [w for w in by.values() if len(w) > 1]
        if kind == "notice":
            one_life = lambda w: "fork" not in w[1:] and len({SAME.get(x, x) for x in w}) == 1
            twice = [w for w in twice if not one_life(w)]
            assert len({d[kind] for w, d in seen if w == "before"}) == 1, "a notice without a copy"
        print(f"{n:8} {kind:11} {'REPEATS ' + str(twice) if twice else 'never twice'}; exact fork repeats: {control[kind] == parent[kind]}", flush=True)
        bad += [(n, kind, w) for w in twice if (n, kind) not in KNOWN and kind != "weak"]
    assert any(control[k] == parent[k] for k in control if k != "notice"), f"{n}: an exact fork repeats nothing, so this test proves nothing"
assert not bad, f"numbers came twice: {bad}"
