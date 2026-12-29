"""http.server with loopback clients: files, POST, keep-alive, chunked, errors, concurrency, urllib, socketserver"""
import http.client, http.server, json, os, socket, socketserver, threading, urllib.error, urllib.request
from functools import partial
os.mkdir("www"); open("www/a.txt", "w").write("file a\n"); open("www/big", "wb").write(bytes(range(256)) * 4000)
class H(http.server.SimpleHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_request(s, code="-", size="-"): log.append(int(code))
    def log_message(s, *a): pass
    def do_POST(s):
        b = s.rfile.read(int(s.headers["Content-Length"])); r = json.dumps({"path": s.path, "len": len(b), "sum": sum(b)}).encode()
        s.send_response(201); s.send_header("Content-Type", "application/json"); s.send_header("Content-Length", str(len(r))); s.end_headers(); s.wfile.write(r)
log = []; srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), partial(H, directory="www")); port = srv.server_port; t = threading.Thread(target=srv.serve_forever); t.start(); url = f"http://127.0.0.1:{port}"
r = urllib.request.urlopen(url + "/a.txt"); print(r.status, r.headers["Content-Type"], r.headers["Content-Length"], r.read()); print(urllib.request.urlopen(url + "/big").read() == bytes(range(256)) * 4000)
try: urllib.request.urlopen(url + "/nope")
except urllib.error.HTTPError as e: print(e.code, e.reason)
print(b'<a href="a.txt">' in urllib.request.urlopen(url).read(), json.load(urllib.request.urlopen(url + "/p?q=1", data=b"\x01" * 100000)))
c = http.client.HTTPConnection("127.0.0.1", port)
for m, p in (("GET", "/a.txt"), ("HEAD", "/big"), ("POST", "/x"), ("DELETE", "/a.txt")): c.request(m, p, body=b"abc" if m == "POST" else None); r = c.getresponse(); print(m, r.status, len(r.read()))
c.close(); out = []
def get(): out.append(len(urllib.request.urlopen(url + "/big").read()))
ts = [threading.Thread(target=get) for _ in range(20)]; [t.start() for t in ts]; [t.join() for t in ts]; print(set(out), len(out))
s = socket.create_connection(("127.0.0.1", port)); s.sendall(b"garbage\r\n\r\n"); print(s.recv(1000).split(b"\r\n")[0][:60]); s.close(); srv.shutdown(); t.join(); srv.server_close(); print(sorted(set(log)))
try: urllib.request.urlopen(url)
except urllib.error.URLError as e: print(e.reason)
class E(socketserver.StreamRequestHandler):
    def handle(s): s.wfile.write(b"%d " % (os.getpid() != main) + s.rfile.readline().upper())
main = os.getpid()
with socketserver.ForkingTCPServer(("127.0.0.1", 0), E) as f:
    t = threading.Thread(target=f.serve_forever); t.start()
    for i in range(3):
        with socket.create_connection(f.server_address) as s: s.sendall(b"line %d\n" % i); print(s.makefile().read(), end="")
    f.shutdown(); t.join()
