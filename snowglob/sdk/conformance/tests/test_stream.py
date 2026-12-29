import json
import time

from .base import RESULT, Case, dial, head, read_all


class Stream(Case):
    def test_events(self):
        s = self.session()
        e = s.stream("echo out; echo err >&2; cd /tmp; exit 3")
        self.assertEqual(e.r.headers.get_content_type(), "application/x-ndjson")
        out, err, end = e.all()
        self.assertEqual((out, err), ("out\n", "err\n"))
        self.assertEqual((end["ok"], end["cwd"], end["result"]["exit_code"]), (True, "/tmp", 3))
        self.shape(end["result"], RESULT)

    def test_server_sent_events(self):
        s = self.session()
        e = s.stream("echo 'a\nb'; echo c >&2", accept="text/event-stream")
        self.assertEqual(e.r.headers.get_content_type(), "text/event-stream")
        seen = []
        for block in e.r.read().decode().split("\n\n"):
            lines = [l for l in block.split("\n") if l and not l.startswith(":")]
            if lines:
                self.assertEqual([l.split(":")[0] for l in lines], ["event", "data"])
                j = json.loads(lines[1][len("data: "):])
                self.assertEqual(lines[0], f"event: {j['type']}")
                seen.append(j)
        self.assertEqual("".join(j["data"] for j in seen if j["type"] == "stdout"), "a\nb\n")
        self.assertEqual(seen[-1]["type"], "exit")

    def test_output_arrives_while_the_command_runs(self):
        t = time.monotonic()
        for e in self.session().stream("echo first; sleep 3; echo second"):
            if e.get("data", "").startswith("first"):
                self.assertLess(time.monotonic() - t, 2)
                break
        else:
            self.fail("no output")

    def test_no_output(self):
        self.assertEqual([e["type"] for e in self.session().stream("true")], ["exit"])

    def test_characters_split_between_writes(self):
        cmd = r"printf '\360\237'; sleep 0.3; printf '\246\200'; printf '\342'; sleep 0.3; printf '\234\223'"
        self.assertEqual(self.session().stream(cmd).all()[0], "🦀✓")

    def test_output_that_is_not_text(self):
        self.assertEqual(self.session().stream(r"printf 'a\377b\000c\342'").all()[0], "a\ufffdb\0c\ufffd")

    def test_large_output(self):
        out, _, end = self.session().stream("head -c 10000000 /dev/zero | tr '\\0' x", timeout_ms=60_000).all()
        self.assertEqual((len(out), end["result"]["exit_code"]), (10_000_000, 0))

    def test_slow_reader(self):
        """The command has to wait for the client, not the other way round."""
        s = self.session()
        c = dial(rcvbuf=16 << 10)
        self.addCleanup(c.close)
        n = 3_000_000
        body = json.dumps({"command": f"head -c {n} /dev/zero | tr '\\0' x", "timeout_ms": 60_000}).encode()
        c.sendall(head("POST", f"{s.path}/exec/stream", f"Content-Length: {len(body)}") + body)
        got = bytearray()
        for _ in range(8):
            got += c.recv(4096)
            time.sleep(0.4)
        while not got.endswith(b"0\r\n\r\n"):
            b = c.recv(65536)
            self.assertTrue(b, "the stream was cut off")
            got += b
        self.assertGreaterEqual(got.count(b"x"), n)
        self.assertIn(b'"exit"', got)

    def test_timeout(self):
        out, _, end = self.session().stream("echo part; sleep 30", timeout_ms=600).all()
        self.assertEqual((out, end["ok"], end["result"]["exit_code"]), ("part\n", False, 124))
        self.assertTrue(end["error"])

    def test_interrupt(self):
        s = self.session()
        e = iter(s.stream("echo go; sleep 30", timeout_ms=60_000))
        self.assertEqual(next(e)["data"], "go\n")
        self.assertIs(self.ok(s.post("interrupt"))["interrupted"], True)
        *_, end = e
        self.assertEqual((end["type"], end["result"]["exit_code"]), ("exit", 130))

    def test_deleting_the_session_ends_the_stream(self):
        s = self.session()
        e = iter(s.stream("echo go; sleep 30", timeout_ms=60_000))
        next(e)
        self.ok(self.call("DELETE", s.path))
        *_, end = e
        self.assertEqual((end["type"], end["ok"]), ("exit", False))
        self.assertTrue(end["error"])

    def test_leaving_stops_the_command(self):
        s = self.session()
        e = s.stream("while :; do echo tick; sleep 0.1; done", timeout_ms=120_000)
        next(iter(e))
        e.r.close()
        e.conn.close()
        self.eventually(lambda: s.status()["mode"] != "running", "the abandoned command is stopped")
        self.assertEqual(s.out("echo alive"), "alive\n")

    def finished(self, raw: bytes) -> None:
        self.assertIn(b"one", raw)
        self.assertIn(b"two", raw, "the command was stopped although its client was still there")
        self.assertIn(b'"exit"', raw)

    def test_connection_close(self):
        s = self.session()
        body = b'{"command": "echo one; sleep 0.5; echo two"}'
        with dial() as c:
            c.sendall(head("POST", f"{s.path}/exec/stream", "Connection: close", f"Content-Length: {len(body)}") + body)
            self.finished(read_all(c))

    def test_http_1_0(self):
        s = self.session()
        body = b'{"command": "echo one; sleep 0.5; echo two"}'
        with dial() as c:
            c.sendall(head("POST", f"{s.path}/exec/stream", f"Content-Length: {len(body)}", version="1.0") + body)
            raw = read_all(c)
        self.finished(raw)
        self.assertNotIn(b"transfer-encoding", raw.split(b"\r\n\r\n")[0].lower(), "HTTP/1.0 has no chunks")

    def test_connection_is_reusable_afterwards(self):
        s = self.session()
        e = s.stream("echo x")
        e.all()
        e.conn.request("GET", "/healthz")
        self.assertEqual(e.conn.getresponse().status, 200)
