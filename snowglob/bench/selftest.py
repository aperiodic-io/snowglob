#!/usr/bin/env python3
"""Checks of the harness itself: percentiles, the wrong-answer path, and the snowglob-http adapter against a mock server."""
import http.server, json, os, re, subprocess, threading
import adapters as A, bench, report, workloads as W


class Mock(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        out = {"ok": True}
        if self.path.endswith("/exec"):
            out["result"] = {"exit_code": 0, "output": subprocess.run(body["command"], shell=True, capture_output=True, text=True).stdout}
        elif self.path.endswith("/rpc"):
            out["result"] = {"exit_code": 0, "output": subprocess.run(["python3", "-c", body["code"]], capture_output=True, text=True).stdout}
        data = json.dumps(out).encode()
        self.send_response(200), self.send_header("Content-Length", str(len(data))), self.end_headers(), self.wfile.write(data)

    def do_DELETE(self):
        self.send_response(200), self.send_header("Content-Length", "2"), self.end_headers(), self.wfile.write(b"{}")

    def log_message(self, *a):
        pass


assert report.pct(list(range(1, 101)), 50) == 50 and report.pct(list(range(1, 101)), 99) == 99 and report.pct([5], 99) == 5
os.makedirs(A.RUN, exist_ok=True)
cell = lambda: {"n": 0, "failed": 0, **{f: [] for f in bench.FIELDS}}

# a wrong answer, a crash and a timeout must not produce samples
w = W.Workload("t", "cold", A.Guest(["x"]), "hi\n", timeout=0.3)
for argv in (["/bin/echo", "ho"], ["/bin/false"], ["/bin/sleep", "5"]):
    c = cell()
    bench.Run.record(A.Native(), w, c, *A.runner(A.Launch(argv), timeout=0.3))
    assert c["n"] == 0 and c["failed"] == 1 and c["reason"], (argv, c)
c = cell()
bench.Run.record(A.Native(), w, c, *A.runner(A.Launch(["/bin/echo", "hi"]), "--n", 5))
assert c["n"] == 5 and not c["failed"] and len(c["first"]) == 5

srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Mock)
threading.Thread(target=srv.serve_forever, daemon=True).start()
os.environ["SNOWGLOB_URL"] = f"http://127.0.0.1:{srv.server_port}"
m = A.SnowglobHttp()
assert m.check() is None
m.prepare()
for argv in (["/bin/echo", "hi"], ["/usr/local/bin/python3", "-c", "print('hi')"]):
    c = cell()
    bench.Run.record(m, w, c, *A.runner(m.launch(A.Guest(argv)), "--n", 3))
    assert c["n"] == 3 and not c["failed"], c
m.close()
os.environ["SNOWGLOB_CMD"] = "/bin/echo {root}"
assert re.search("rootfs/riscv64", A.runner(A.SnowglobCli().launch(A.Guest(["hi"])))[0][0]["out"])
print("ok")
