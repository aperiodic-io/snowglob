import time
import uuid

from .base import RESULT, Case, Later


class Rpc(Case):
    def test_code(self):
        s = self.session()
        j = self.ok(s.post("rpc", {"code": "print(6 * 7)"}))
        self.assertEqual((j["session_id"], j["cwd"], j["result"]["output"], j["result"]["exit_code"]), (s.id, "/work", "42\n", 0))
        self.shape(j["result"], RESULT)

    def test_exceptions_and_exit(self):
        s = self.session()
        r = s.rpc("print('before')\n1 / 0")
        self.assertEqual(r["exit_code"], 1)
        self.assertIn("before", r["output"])
        self.assertIn("ZeroDivisionError", r["output"])
        self.assertEqual(s.rpc("def broken(:")["exit_code"], 1)
        self.assertEqual(s.rpc("import sys; sys.exit(3)")["exit_code"], 3)
        self.assertEqual(s.rpc("print('fine')")["output"], "fine\n")

    def test_globals_are_fresh(self):
        s = self.session()
        s.rpc("x = 1")
        self.assertEqual(s.rpc("print('x' in globals())")["output"], "False\n")

    def test_payload_goes_to_the_last_handler(self):
        s = self.session()
        s.rpc("def handler(p):\n    print('got', p)\n    return {'len': len(p)}")
        s.rpc("print('no handler here')")
        text = "x\n\"é🦀\""
        r = self.ok(s.post("rpc", {"payload": text}))["result"]
        self.assertEqual((r["output"], r["exit_code"]), (f"got {text}\n" + '{"len": 6}\n', 0))
        s.rpc("def handler(p): return 'second ' + p")
        self.assertEqual(self.ok(s.post("rpc", {"payload": ""}))["result"]["output"], "second \n")

    def test_handler_file(self):
        s = self.session()
        self.ok(s.put("handler.py", b"def handler(p):\n    return p.upper()\n"))
        self.assertEqual(self.ok(s.post("rpc", {"payload": "abc"}))["result"]["output"], "ABC\n")

    def test_payload_without_a_handler(self):
        r = self.ok(self.session().post("rpc", {"payload": "abc"}))["result"]
        self.assertNotEqual(r["exit_code"], 0)

    def test_shares_files_directory_and_environment_with_exec(self):
        s = self.session()
        s.exec("cd /tmp; export V=1; echo hi > /work/f")
        self.assertEqual(s.rpc("import os; print(os.getcwd(), os.environ['V'], os.path.getsize('/work/f'))")["output"], "/tmp 1 3\n")
        s.rpc("open('/work/g', 'w').write('from rpc')")
        self.assertEqual(s.get("g").raw, b"from rpc")

    def test_env_of_one_call(self):
        s = self.session()
        show = "import os; print(os.environ.get('Z'))"
        self.assertEqual(s.rpc(show, env={"Z": "ž"})["output"], "ž\n")
        self.assertEqual(s.rpc(show)["output"], "None\n")

    def test_timeout(self):
        s = self.session()
        r = s.post("rpc", {"code": "print('part', flush=True)\nwhile True: pass", "timeout_ms": 700})
        j = r.json
        self.assertEqual((r.status, j["ok"], j["result"]["exit_code"], j["result"]["output"]), (200, False, 124, "part\n"))
        self.assertEqual(s.rpc("print('again')")["output"], "again\n")

    def test_interrupt(self):
        for code in ("import time; time.sleep(8)", "import time; t = time.time()\nwhile time.time() < t + 8: pass"):
            with self.subTest(code):
                s = self.session()
                s.rpc("pass")
                l = Later(lambda: s.post("rpc", {"code": code}))
                self.eventually(lambda: s.status()["mode"] == "running", "the code is running")
                t = time.monotonic()
                self.assertIs(self.ok(s.post("interrupt"))["interrupted"], True)
                self.assertNotEqual(l.get().json["result"]["exit_code"], 0)
                self.assertLess(time.monotonic() - t, 5)
                self.assertEqual(s.rpc("print(1)")["output"], "1\n")

    def test_time_limit_stops_it(self):
        s = self.session()
        j = s.post("rpc", {"code": "import time\nwhile True: open('/work/n', 'a').write('x'); time.sleep(0.05)", "timeout_ms": 500}).json
        self.assertEqual(j["result"]["exit_code"], 124)
        a = s.get("n").raw
        time.sleep(0.5)
        self.assertEqual(s.get("n").raw, a, "it is still running")

    def test_undo_reverts_it(self):
        s = self.session()
        s.rpc("open('/work/f', 'w').write('x')")
        self.assertTrue(self.ok(s.post("undo"))["undo"]["reverted"])
        self.refused(s.get("f"), 404)

    def test_create_if_missing(self):
        id = f"ct-{uuid.uuid4().hex}"
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
        path = f"/v1/sessions/{id}/rpc"
        self.refused(self.call("POST", path, {"code": "print(1)"}), 404)
        b = {"code": "open('/work/n', 'a').write('x'); print(open('/work/n').read())", "create_if_missing": True}
        self.assertEqual(self.ok(self.call("POST", path, b))["result"]["output"], "x\n")
        self.assertEqual(self.ok(self.call("POST", path, b))["result"]["output"], "xx\n")
        self.ok(self.call("GET", f"/v1/sessions/{id}"))

    def test_ephemeral(self):
        id = f"ct-{uuid.uuid4().hex}"
        b = {"code": "import os; print(os.listdir('/work')); open('/work/x', 'w')", "ephemeral": True, "hot_grace_ms": 100}
        for _ in range(2):
            j = self.ok(self.call("POST", f"/v1/sessions/{id}/rpc", b))
            self.assertEqual((j["session_id"], j["result"]["output"]), (id, "[]\n"))
        self.refused(self.call("GET", f"/v1/sessions/{id}"), 404)

    def test_ephemeral_does_not_touch_a_session_of_that_name(self):
        s = self.session()
        s.exec("echo keep > f")
        r = s.rpc("import os; print(os.path.exists('/work/f'))", ephemeral=True)
        self.assertEqual(r["output"], "False\n")
        self.assertEqual(s.out("cat f"), "keep\n")

    def test_large_and_unicode(self):
        s = self.session()
        self.assertEqual(s.rpc("print('é🦀' * 300000)", timeout_ms=60_000)["output"], "é🦀" * 300_000 + "\n")
        self.assertEqual(s.rpc(f"print(len({'🦀' * 10_000!r}))")["output"], "10000\n")

    def test_bad_arguments(self):
        s = self.session()
        for b in [{}, {"code": "1", "payload": "x"}, {"code": 5}, {"payload": {"a": 1}}, {"code": "1", "timeout_ms": 0}, {"code": "1", "env": []}]:
            with self.subTest(b):
                self.refused(s.post("rpc", b), 400)
