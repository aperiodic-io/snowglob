import re
import time

from .base import HOST, KEY, PORT, SESSION, TEMPLATE, Case, NUM, request

C = "/api/console"
ORIGIN = {"Origin": f"http://{HOST}:{PORT}"}


class Console(Case):
    def login(self):
        r = self.call("POST", f"{C}/login", {"token": KEY}, key=None)
        self.ok(r)
        c = r.headers["Set-Cookie"]
        self.assertIn("httponly", c.lower())
        return {"Cookie": re.match(r"snowglob_session=[^;]+", c)[0]}

    def test_sign_in_and_out(self):
        j = self.call("GET", f"{C}/me", key=None).json
        self.assertIs(j["authenticated"], False)
        self.assertNotIn("user", j)
        self.refused(self.call("POST", f"{C}/login", {"token": "wrong"}, key=None), 401)
        self.refused(self.call("POST", f"{C}/login", {}, key=None), 400, 401)
        h = self.login()
        j = self.call("GET", f"{C}/me", key=None, headers=h).json
        self.assertIs(j["authenticated"], True)
        self.shape(j["user"], {"name": str, "tenant_id": str, "tier": str, "limits": dict})
        self.shape(j["user"]["limits"], {"rate_limit_rps": NUM, "burst_capacity": NUM, "max_in_flight": int, "max_active_keys": int})
        self.ok(self.call("GET", "/v1/sessions", key=None, headers=h))
        self.ok(self.call("POST", f"{C}/logout", key=None, headers={**h, **ORIGIN}))
        self.assertIs(self.call("GET", f"{C}/me", key=None, headers=h).json["authenticated"], False)
        self.refused(self.call("GET", "/v1/sessions", key=None, headers=h), 401)

    def test_cookies_only_count_for_our_own_pages(self):
        h = self.login()
        other_port = f"http://{HOST}:{PORT % 65535 + 1}"
        for extra in [{}, {"Origin": "https://evil.example"}, {"Origin": "null"}, {"Origin": f"https://{HOST}:{PORT}"}, {"Origin": other_port}]:
            with self.subTest(extra):
                self.refused(self.call("POST", f"{C}/keys", {"label": "x"}, key=None, headers={**h, **extra}), 403)
        self.ok(self.call("GET", f"{C}/keys", key=None, headers=h))

    def test_keys(self):
        j = self.ok(self.call("POST", f"{C}/keys", {"label": "conformance ✓"}))
        new, id = j["api_key"], j["key_id"]
        self.ok(self.call("GET", "/v1/sessions", key=new))
        raw = self.call("GET", f"{C}/keys")
        self.assertNotIn(new, raw.raw.decode(), "keys are shown once")
        k = next(k for k in raw.json["keys"] if k["key_id"] == id)
        self.shape(k, {"prefix": str, "label": str, "active": bool, "rate_limit_rps": NUM, "max_in_flight": int,
                       "requests_total": int, "created_unix": int})
        self.assertEqual((k["label"], k["active"], new.startswith(k["prefix"])), ("conformance ✓", True, True))
        # A key that was lost must end when it is revoked, so it makes no others.
        self.refused(self.call("POST", f"{C}/keys", {"label": "x"}, key=new), 403)
        self.refused(self.call("DELETE", f"{C}/keys/{id}", key=new), 403)
        self.ok(self.call("DELETE", f"{C}/keys/{id}"))
        self.refused(self.call("GET", "/v1/sessions", key=new), 401)
        self.refused(self.call("DELETE", f"{C}/keys/none"), 404)

    def test_everything_else_needs_a_key(self):
        for m, p in [("GET", "keys"), ("POST", "keys"), ("DELETE", "keys/x"), ("GET", "usage"), ("GET", "sessions"),
                     ("DELETE", "sessions/x"), ("GET", "templates"), ("POST", "templates"), ("DELETE", "templates/x"),
                     ("POST", "playground"), ("POST", "burst"), ("GET", "stats")]:
            with self.subTest(p):
                self.refused(request(m, f"{C}/{p}", key=None), 401)

    def test_usage_and_stats(self):
        self.session().exec("true")
        n = {"requests_total": int, "errors_total": int, "rate_limited_total": int, "active_keys": int, "avg_summon_us": NUM,
             "avg_exec_us": NUM, "avg_wal_us": NUM, "avg_summon_ns": int}
        self.shape(self.ok(self.call("GET", f"{C}/usage"))["usage"], n)
        s = self.ok(self.call("GET", f"{C}/stats"))
        self.shape(s, dict.fromkeys(["boots_per_sec", "capacity_per_sec", "boots_total", "sessions", "machines_asleep",
                                     "machines_running", "live_frames_kib", "workers"], NUM))
        self.shape(s["burst"], {"max_count": int, "cooldown_s": NUM})

    def test_sessions_and_templates(self):
        s = self.session()
        l = self.ok(self.call("GET", f"{C}/sessions"))["sessions"]
        self.shape(next(x for x in l if x["session_id"] == s.id), SESSION)
        self.assertEqual(self.ok(self.call("DELETE", f"{C}/sessions/{s.id}"))["deleted"], s.id)
        self.refused(self.call("GET", s.path), 404)
        for t in self.ok(self.call("GET", f"{C}/templates"))["templates"]:
            self.shape(t, TEMPLATE)
        self.refused(self.call("POST", f"{C}/templates", {}), 400)

    def test_playground(self):
        j = self.ok(self.call("POST", f"{C}/playground", {"code": "print('hi')"}))
        self.shape(j, {"session_id": str, "backend_id": str, "output": str, "exit_code": int, "summon_us": NUM, "exec_us": NUM,
                       "wal_sync_us": NUM, "summon_ns": int})
        self.assertEqual((j["output"], j["exit_code"]), ("hi\n", 0))
        self.refused(self.call("GET", f"/v1/sessions/{j['session_id']}"), 404)
        s = self.session()
        j = self.ok(self.call("POST", f"{C}/playground", {"code": "open('/work/f', 'w').write('x')", "session_id": s.id}))
        self.assertEqual((j["session_id"], s.get("f").raw), (s.id, b"x"))
        self.refused(self.call("POST", f"{C}/playground", {}), 400)

    def test_burst(self):
        def go():
            r = self.call("POST", f"{C}/burst", {"count": 5})
            return None if r.status == 429 else r

        j = self.ok(self.eventually(go, "the cooldown ends", 15))
        self.shape(j, {"count": int, "failed": int, "wall_us": NUM, "samples_us": list, "samples_ns": list, "hosts": dict,
                       "summon_us": dict, "summon_ns": dict})
        self.assertEqual((j["count"], j["failed"], len(j["samples_us"]), len(j["samples_ns"])), (5, 0, 5, 5))
        for q in (j["summon_us"], j["summon_ns"]):
            self.shape(q, dict.fromkeys(["p50", "p95", "p99", "max"], NUM))
            self.assertLessEqual(q["p50"], q["max"])

    def test_comparison(self):
        r = self.call("GET", f"{C}/comparison", key=None)
        if r.status in (401, 404):
            self.skipTest("the server has no comparison")
        j = self.ok(r)
        for row in j["rows"]:
            self.shape(row, {"id": str, "name": str})
            for k in ("cold_p50_us", "cold_p95_us", "warm_p50_us", "idle_bytes", "sample_count"):
                self.assertIsInstance(row[k], (int, float, type(None)))

    def test_demo_tokens(self):
        r = self.call("GET", f"{C}/demo-token", key=None)
        if r.status == 404:
            self.skipTest("the server runs without --demo")
        j = self.ok(r)
        self.shape(j, {"token": str, "expires_at_unix": int, "api_base": str})
        self.assertGreater(j["expires_at_unix"], time.time())
        t, id = j["token"], f"demo-ct{time.time_ns()}"
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
        b = {"code": "print(1)", "create_if_missing": True}
        self.assertEqual(self.ok(self.call("POST", f"/v1/sessions/{id}/rpc", b, key=t))["result"]["output"], "1\n")
        self.refused(self.call("POST", "/v1/sessions/other/rpc", b, key=t), 403)
        self.refused(self.call("GET", "/v1/sessions", key=t), 403)
        self.refused(self.call("GET", f"{C}/usage", key=t), 403)
        for m, op, body in [("POST", "exec", {"command": "echo x > f"}), ("POST", "branch", {"name": "b"}), ("GET", "files?path=f", None),
                            ("POST", "checkout", {"name": "b"}), ("POST", "undo", {})]:
            self.assertEqual(self.call(m, f"/v1/sessions/{id}/{op}", body, key=t).status, 200, op)
        for m, op in [("PUT", "files?path=f"), ("GET", "services"), ("POST", "fork")]:
            self.refused(self.call(m, f"/v1/sessions/{id}/{op}", b"", key=t), 403)
        self.ok(self.call("POST", "/v1/sessions", {"session_id": id}, key=t))
        self.assertRegex(self.ok(self.call("POST", "/v1/sessions", {}, key=t))["session_id"], "^demo-")
        self.refused(self.call("POST", "/v1/sessions", {"session_id": "other"}, key=t), 403)
        other = self.ok(self.call("GET", f"{C}/demo-token", key=None))["token"]
        self.refused(self.call("POST", f"/v1/sessions/{id}/rpc", b, key=other), 403)

    def test_pages(self):
        r = request("GET", "/", key=None)
        self.assertEqual((r.status, r.headers.get_content_type()), (200, "text/html"))
        self.assertEqual(request("GET", "/some/page", key=None).raw, r.raw)
        self.assertEqual(request("GET", "/missing.js", key=None).status, 404)
        self.refused(self.call("GET", f"{C}/nope"), 404)
        self.refused(request("GET", "/api/nope", key=None), 401, 404)
