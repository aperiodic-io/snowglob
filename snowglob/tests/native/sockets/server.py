#!/usr/bin/env python3
"""server.py [SNOWGLOB] [NAME...]: programs that need netlink or multicast, from their images, in sessions of the real server and in Docker: Envoy, BIND and Jellyfin answer, two of
Hazelcast find each other by multicast, Couchbase starts and ends when it is told to. Couchbase also wants a processor of level x86-64-v3 in /proc/cpuinfo, which snowglob doesn't show yet: without that repair (the sweep's cpuinfo.patch) it says DIFFER. Needs Docker and the network. Data stays in WORK/server (/tmp/snowglob-sockets)."""
import http.client, json, os, socket, subprocess, sys, time
SNOWGLOB = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "../../../target/release/snowglob")); W = os.path.join(os.environ.get("WORK", "/tmp/snowglob-sockets"), "server"); os.makedirs(W, exist_ok=True)
HTTP = r"""ask() { exec 3<>/dev/tcp/127.0.0.1/$1 && printf 'GET %s HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n' $2 >&3 && timeout 5 head -c 15 <&3; echo; }"""
JOBS = {
    # Its own log goes to a file: who may open /dev/stdout by name is another matter.
    "envoy": ("envoyproxy/envoy:v1.31-latest", HTTP + r"""
cat > /tmp/e.yaml <<'X'
admin: {address: {socket_address: {address: 127.0.0.1, port_value: 9901}}}
static_resources: {listeners: [{address: {socket_address: {address: 0.0.0.0, port_value: 8080}}, filter_chains: [{filters: [{name: envoy.filters.network.http_connection_manager, typed_config: {"@type": type.googleapis.com/envoy.extensions.filters.network.http_connection_manager.v3.HttpConnectionManager, stat_prefix: a, route_config: {virtual_hosts: [{name: a, domains: ["*"], routes: [{match: {prefix: /}, direct_response: {status: 200, body: {inline_string: hi}}}]}]}, http_filters: [{name: envoy.filters.http.router, typed_config: {"@type": type.googleapis.com/envoy.extensions.filters.http.router.v3.Router}}]}}]}]}]}
X
envoy -c /tmp/e.yaml --concurrency 2 > /tmp/log 2>&1 & p=$!
for i in $(seq 100); do ask 9901 /ready 2>/dev/null | grep -q 200 && break; sleep .2; done; ask 8080 / ; ask 8080 /; kill $p; wait $p; echo end $?"""),
    "bind": ("ubuntu/bind9:latest", r"""
printf 'options { directory "/tmp"; listen-on { any; }; recursion no; pid-file none; };\nzone "a.test" { type primary; file "/tmp/z"; };\n' > /tmp/n.conf
printf '$TTL 60\n@ SOA n h 1 60 60 60 60\n@ NS n\nn A 127.0.0.1\nw A 1.2.3.4\n' > /tmp/z; N=$(command -v named || echo /usr/sbin/named)
$N -g -c /tmp/n.conf > /tmp/log 2>&1 & p=$!
for i in $(seq 100); do grep -q ' running$' /tmp/log && break; sleep .1; done
Q='\x00\x07\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x01w\x01a\x04test\x00\x00\x01\x00\x01'
exec 3<>/dev/udp/127.0.0.1/53; printf "$Q" >&3; timeout 5 dd bs=512 count=1 <&3 2>/dev/null | od -An -tu1 | tr -d '\n' | grep -o ' 1 *2 *3 *4 ' | tr -s ' '
exec 4<>/dev/tcp/127.0.0.1/53; printf "\x00\x1a$Q" >&4; timeout 5 dd bs=512 count=1 <&4 2>/dev/null | od -An -tu1 | tr -d '\n' | grep -o ' 1 *2 *3 *4 ' | tr -s ' '
kill $p; wait $p; echo end $?"""),
    "couchbase": ("library/couchbase:community", HTTP + r"""
/entrypoint.sh couchbase-server > /tmp/log 2>&1 & p=$!
for i in $(seq 120); do ask 8091 /ui/index.html 2>/dev/null | grep -q 200 && break; sleep .5; done; ask 8091 /ui/index.html; t=$(date +%s); kill $p; wait $p; [ $(($(date +%s) - t)) -lt 60 ] && echo ended in time; pgrep -c beam.smp"""),
    # Two members find each other by multicast.
    "hazelcast": ("hazelcast/hazelcast:latest", r"""
cd /tmp; cat > h.xml <<'X'
<hazelcast xmlns="http://www.hazelcast.com/schema/config"><network><join><auto-detection enabled="false"/><multicast enabled="true"/></join></network></hazelcast>
X
export HAZELCAST_CONFIG=/tmp/h.xml JAVA_OPTS=-Xmx256m; hz start > a 2>&1 & hz start > b 2>&1 & n=0
until grep -q "size:2" a && grep -q "size:2" b || [ $((n += 1)) -gt 120 ]; do sleep 1; done; grep -ho "Members {size:2" a b | sort | uniq -c; pkill java; wait; echo end"""),
    # .NET asks netlink to be told of new addresses, and doesn't start without.
    "jellyfin": ("jellyfin/jellyfin:latest", HTTP + r"""
/jellyfin/jellyfin > /tmp/log 2>&1 & p=$!; for i in $(seq 240); do grep -q "Startup complete" /tmp/log && break; sleep .5; done; ask 8096 /health; kill -9 $p; echo end"""),
}
def native(image, cmd):
    r = subprocess.run(["docker", "run", "--rm", "-i", "-u", "0", "--entrypoint", "bash", "mirror.gcr.io/" + image, "-c", cmd], capture_output=True, text=True, timeout=300); return r.stdout
class Server:
    def __init__(s, name, image):
        d = os.path.join(W, name); os.makedirs(d, exist_ok=True); key = subprocess.run([SNOWGLOB, "keys", "add", "t", "--data", d], capture_output=True, text=True, check=True).stdout; s.key = next(w for w in key.split() if w.startswith("mote_"))
        with socket.socket() as x: x.bind(("127.0.0.1", 0)); s.port = x.getsockname()[1]
        s.log = open(d + ".log", "w"); s.p = subprocess.Popen([SNOWGLOB, "serve", "--engine", "native", "--cpus", "2", "--memory-mib", "3000", "--disk-mib", "4000", "--listen", f"127.0.0.1:{s.port}", "--data", d, "--image", image], env={**{k: os.environ[k] for k in ("PATH", "HOME", "HTTPS_PROXY", "https_proxy", "NO_PROXY", "SSL_CERT_FILE") if k in os.environ}, "SNOWGLOB_DOCKER_MIRROR": "mirror.gcr.io"}, stdout=s.log, stderr=s.log)
        t = time.time()
        while True:
            time.sleep(.3)
            try: st = s.call("GET", "/v1/templates/default")["template"]["status"]
            except (OSError, KeyError): st = ""
            if st == "ready": return
            if st == "failed" or time.time() - t > 500 or s.p.poll() is not None: raise SystemExit(f"{name}: no template, see {d}.log")
    def call(s, how, path, body=None):
        c = http.client.HTTPConnection("127.0.0.1", s.port, timeout=330); c.request(how, path, body and json.dumps(body), {"Authorization": "Bearer " + s.key, "Content-Type": "application/json"}); return json.loads(c.getresponse().read())
bad = 0
for name in sys.argv[2:] or JOBS:
    image, cmd = JOBS[name]; want = native(image, cmd); s = Server(name, image)
    try: s.call("POST", "/v1/sessions", {"session_id": "a"}); r = s.call("POST", "/v1/sessions/a/exec", {"command": "bash -c '" + cmd.replace("'", "'\\''") + "'", "timeout_ms": 300000})
    finally: s.p.terminate(); s.p.wait()
    got = r.get("result", {}).get("output", str(r)); ok = got == want and "end" in want; bad |= not ok
    print("ok    " if ok else "DIFFER", name, repr(want), "" if ok else "snowglob: " + repr(got)[:600], flush=True)
sys.exit(bad)
