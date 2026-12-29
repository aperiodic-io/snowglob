import socket
import unittest
import urllib.request

from .base import HOST, LOCAL, SERVICE, Case, Session

# Answers every connection with a counter, so that a test can see whether the process was kept.
SERVER = """import socket, sys
s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.bind(('0.0.0.0', int(sys.argv[1])))
s.listen(16)
n = 0
while True:
    c, _ = s.accept()
    n += 1
    c.sendall(b'%d ' % n + c.recv(65536))
    c.close()
"""


def free_port() -> int:
    """The fake server shares the ports of this computer."""
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Services(Case):
    def start(self, s: Session, port: int) -> dict:
        self.ok(s.put("server.py", SERVER.encode()))
        s.exec(f"python3 server.py {port} >/dev/null 2>&1 &")
        return self.eventually(lambda: self.find(s, port), "the service is listed", 20)

    def find(self, s: Session, port: int) -> dict | None:
        l = self.ok(s.call("GET", "services"))["services"]
        return next((x for x in l if x["port"] == port), None)

    def ask(self, v: dict, text: bytes = b"hi") -> bytes:
        host = v["bind_addr"] if v["bind_addr"] != "0.0.0.0" else HOST
        with socket.create_connection((host, v["tap_port"]), 10) as c:
            c.sendall(text)
            out = b""
            while b := c.recv(65536):
                out += b
            return out

    def test_none(self):
        self.assertEqual(self.ok(self.session().call("GET", "services"))["services"], [])

    def test_list_and_stop(self):
        s = self.session()
        a, b = free_port(), free_port()
        self.shape(self.start(s, a), SERVICE)
        self.start(s, b)
        self.assertEqual(s.status()["services_count"], 2)
        j = self.ok(s.call("DELETE", f"services/{a}"))
        self.shape(j, {"stopped": int, "target": str, "cwd": str})
        self.assertEqual((j["stopped"], j["target"]), (1, str(a)))
        self.eventually(lambda: not self.find(s, a), "the stopped service is gone")
        self.assertTrue(self.find(s, b))
        j = self.ok(s.call("DELETE", "services/all"))
        self.assertEqual((j["stopped"], j["target"]), (1, "all"))
        self.eventually(lambda: s.status()["services_count"] == 0, "no service is left")

    def test_sleep_through_timers(self):
        s = self.session()
        p = free_port()
        self.start(s, p)
        r = s.call("PUT", f"services/{p}", {"sleep_through_timers": True})
        if r.status == 405:
            self.skipTest("the server cannot set it")
        j = self.ok(r)
        self.assertEqual((j["port"], j["sleep_through_timers"]), (p, True))
        self.assertIs(self.find(s, p)["sleep_through_timers"], True)
        self.ok(s.call("PUT", f"services/{p}", {"sleep_through_timers": False}))
        self.assertIs(self.find(s, p)["sleep_through_timers"], False)
        self.refused(s.call("PUT", f"services/{p}", {"sleep_through_timers": 1}), 400)
        self.refused(s.call("PUT", "services/1", {"sleep_through_timers": True}), 404)

    @unittest.skipUnless(LOCAL, "services listen on the server's loopback address")
    def test_connections_reach_the_process(self):
        s = self.session()
        v = self.start(s, free_port())
        self.assertEqual(self.ask(v), b"1 hi")
        self.assertEqual(self.ask(v, bytes(range(256))), b"2 " + bytes(range(256)))
        self.assertIs(self.ok(s.post("park"))["parked"], True)
        self.assertEqual(self.ask(v), b"3 hi", "a connection wakes a parked machine")

    @unittest.skipUnless(LOCAL, "services listen on the server's loopback address")
    def test_http_server(self):
        s = self.session()
        port = free_port()
        s.exec("echo page > index.html")
        s.exec(f"python3 -m http.server {port} >/dev/null 2>&1 &")
        v = self.eventually(lambda: self.find(s, port), "the service is listed", 30)
        with urllib.request.urlopen(f"http://127.0.0.1:{v['tap_port']}/", timeout=20) as r:
            self.assertEqual(r.read(), b"page\n")

    def test_stopping_what_is_not_there(self):
        s = self.session()
        self.assertEqual(self.ok(s.call("DELETE", "services/all"))["stopped"], 0)
        self.assertEqual(self.ok(s.call("DELETE", "services/1"))["stopped"], 0)
        self.refused(s.call("DELETE", "services/http"), 400)
        self.refused(s.call("DELETE", "services/99999999"), 400)

    def test_park(self):
        s = self.session()
        s.exec("echo x > f")
        j = self.ok(s.post("park"))
        self.assertEqual((j["parked"], j["vms_alive"]), (True, 0))
        self.assertEqual(s.out("cat f"), "x\n")
        l = s.later("sleep 1; echo y")
        self.assertIs(self.ok(s.post("park"))["parked"], False, "a running command is not put to sleep")
        self.assertEqual(l.get().json["result"]["output"], "y\n")
