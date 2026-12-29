# Kernel-facing parts of the Python standard library.
import asyncio, http.server, multiprocessing, os, signal, socket, sqlite3, subprocess, threading, time, urllib.request
db = sqlite3.connect("/tmp/a.db")
db.execute("pragma journal_mode=wal")
db.execute("create table t(x)")
db.executemany("insert into t values(?)", [(i,) for i in range(1000)])
db.commit()
assert db.execute("select sum(x) from t").fetchone() == (499500,)
r = subprocess.run(["sh", "-c", "echo out; echo err >&2; exit 3"], capture_output=True)
assert (r.returncode, r.stdout, r.stderr) == (3, b"out\n", b"err\n")
seen = []
threads = [threading.Thread(target=lambda i=i: (time.sleep(0.01), seen.append(i))) for i in range(10)]
[t.start() for t in threads]
[t.join() for t in threads]
assert sorted(seen) == list(range(10))
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"hello " + self.path.encode())
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
threading.Thread(target=s.serve_forever, daemon=True).start()
for i in range(3):
    assert urllib.request.urlopen(f"http://127.0.0.1:{s.server_port}/{i}").read() == b"hello /%d" % i
s.shutdown()
async def main():
    p = await asyncio.create_subprocess_exec("echo", "aio", stdout=-1)
    assert (await p.communicate())[0] == b"aio\n"
    await asyncio.sleep(0.01)
asyncio.run(main())
def square(x):
    return x * x
with multiprocessing.get_context("fork").Pool(3) as p:
    assert p.map(square, range(8)) == [0, 1, 4, 9, 16, 25, 36, 49]
hits = []
signal.signal(signal.SIGALRM, lambda *a: hits.append(1))
signal.setitimer(signal.ITIMER_REAL, 0.001, 0.001)
while len(hits) < 3:
    time.sleep(1)
signal.setitimer(signal.ITIMER_REAL, 0)
a, b = socket.socketpair()
a.sendall(b"x" * 100)
assert b.recv(200) == b"x" * 100
assert os.cpu_count() == 1
print("all good")
