import http.client
import time
import uuid

from .base import HOST, PORT, Case, request, together


class Concurrency(Case):
    def test_many_sessions(self):
        ss = [self.session() for _ in range(16)]

        def work(i):
            for k in range(5):
                ss[i].exec(f"echo {i}.{k} >> f")
            return ss[i].out("cat f")

        self.assertEqual(together(16, work), ["".join(f"{i}.{k}\n" for k in range(5)) for i in range(16)])

    def test_sessions_run_in_parallel(self):
        ss = [self.session() for _ in range(8)]
        t = time.monotonic()
        together(8, lambda i: ss[i].exec("sleep 1"))
        self.assertLess(time.monotonic() - t, 5)

    def test_commands_of_one_session_take_turns(self):
        s = self.session()
        # Without turns, the reads and writes would overlap and lose counts.
        together(12, lambda i: s.exec("n=$(cat n 2>/dev/null || echo 0); sleep 0.05; echo $((n + 1)) > n"))
        self.assertEqual(s.out("cat n"), "12\n")
        self.assertEqual(s.status()["checkpoints"], 13)

    def test_creating_one_name_at_once(self):
        id = f"ct-{uuid.uuid4().hex}"
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
        made = together(12, lambda i: self.ok(self.call("POST", "/v1/sessions", {"session_id": id}))["created"])
        self.assertEqual(made.count(True), 1)

    def test_mixed_operations_on_one_session(self):
        s = self.session()
        self.ok(s.post("branch", {"name": "b"}))

        def work(i):
            for k in range(6):
                r = [lambda: s.post("exec", {"command": f"echo {i} > f{i}"}), lambda: s.put(f"g{i}", b"x" * 1000),
                     lambda: s.post("undo"), lambda: s.post("checkout", {"name": "b"}), lambda: s.call("GET", "status"),
                     lambda: s.post("branch", {"name": f"b{i}"})][(i + k) % 6]()
                self.ok(r)

        together(12, work)
        self.assertEqual(s.out("echo alive"), "alive\n")

    def test_many_connections(self):
        def work(_):
            c = http.client.HTTPConnection(HOST, PORT, timeout=30)
            try:
                return [request("GET", "/healthz", conn=c).status for _ in range(20)]
            finally:
                c.close()

        self.assertEqual({x for l in together(100, work) for x in l}, {200})
