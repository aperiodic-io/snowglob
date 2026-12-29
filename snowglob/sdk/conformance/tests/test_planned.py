"""The section "Planned" of docs/HTTP_API.md. Each part is tested once /healthz announces it."""
import time
import uuid

from .base import KEY, Case, request, together

FEATURES = {"checkpoints", "delete_branch", "fork_history", "expiry", "list_prefix", "key_prefix", "strict_fields", "fresh"}


class Planned(Case):
    def need(self, *features):
        have = self.ok(self.call("GET", "/healthz", key=None)).get("features", [])
        for f in features:
            if f not in have:
                self.skipTest(f"the server does not announce {f!r}")

    def fork(self, s, key=KEY, **body):
        j = self.ok(s.post("fork", body, key=key))
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{j['session_id']}")
        s = type(s)(self, j["session_id"])
        return s, j

    def list(self, s):
        l = self.ok(s.call("GET", "checkpoints"))["checkpoints"]
        for c in l:
            self.shape(c, {"id": int, "op": str, "label": str, "at_unix_ms": int})
        ids = [c["id"] for c in l]
        self.assertEqual(ids, sorted(set(ids)), "ids grow")
        return l

    def exec(self, s, command, **kw):
        return self.ok(s.post("exec", {"command": command, **kw}))["checkpoint"]

    def undo(self, s, to):
        return self.ok(s.post("undo", {"to": to}))["undo"]

    def test_announcement(self):
        have = self.ok(self.call("GET", "/healthz", key=None)).get("features")
        if have is None:
            self.skipTest("the server announces nothing")
        self.assertLessEqual({type(f) for f in have}, {str})
        s = self.session()
        for f, m, op in [("checkpoints", "GET", "checkpoints"), ("delete_branch", "DELETE", "branches/x")]:
            r = s.call(m, op)
            self.assertEqual(r.status == 405, f not in have, f"{f} and what the server does disagree: {r}")

    # strict_fields
    def unknown(self, r, *names):
        """400, and the message names the field."""
        e = self.refused(r, 400)
        self.assertRegex(e.lower(), "unknown field")
        self.assertTrue(any(f"'{n}'" in e for n in names), f"{e!r} names none of {names}")

    def test_unknown_fields_stop_commands(self):
        self.need("strict_fields")
        s = self.session()
        for op, body in [("exec", {"command": "echo x > f"}), ("exec/stream", {"command": "echo x > f"}),
                         ("rpc", {"code": "open('/work/f', 'w')"})]:
            for extra in ({"future": 1}, {"future": None}, {"Command": "true"}, {"timeout": 5}, {"env.X": "1"}):
                with self.subTest(op, extra=extra):
                    self.unknown(s.post(op, {**body, **extra}), *extra)
        id = f"ct-{uuid.uuid4().hex[:16]}"
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
        self.unknown(self.call("POST", f"/v1/sessions/{id}/rpc", {"code": "print(1)", "create_if_missing": True, "future": 1}), "future")
        self.refused(self.call("GET", f"/v1/sessions/{id}"), 404)
        self.unknown(self.call("POST", f"/v1/sessions/{id}/rpc", {"code": "print(1)", "ephemeral": True, "future": 1}), "future")
        self.assertEqual(s.out("ls"), "")
        self.assertEqual(s.status()["checkpoints"], 1, "refused requests must not become undo steps")

    def test_unknown_fields_change_no_session(self):
        self.need("strict_fields")
        s = self.session()
        s.out("echo 1 > f")
        self.ok(s.post("branch", {"name": "b"}))
        s.out("echo 2 > f")
        for op in ("branch", "checkout"):
            self.unknown(s.post(op, {"name": "b", "future": 1}), "future")
        for op in ("undo", "interrupt", "park"):
            self.unknown(s.post(op, {"future": 1}), "future")
        self.unknown(s.call("PUT", "services/5432", {"sleep_through_timers": True, "future": 1}), "future")
        self.assertEqual(s.out("cat f"), "2\n")
        self.assertEqual(s.status()["checkpoints"], 3)
        self.ok(s.post("checkout", {"name": "b"}))
        self.assertEqual(s.out("cat f"), "1\n", "a refused `branch` has replaced the state")

    def test_unknown_fields_make_no_session(self):
        self.need("strict_fields")
        s = self.session()
        for path in ("/v1/sessions", s.path + "/fork"):
            for extra, names in [({"future": 1}, ["future"]), ({"environment": {}}, ["environment"]),
                                 # `limits` itself may be unknown
                                 ({"limits": {"future": 1}}, ["limits", "limits.future"])]:
                with self.subTest(path, extra=extra):
                    id = f"ct-{uuid.uuid4().hex[:16]}"
                    self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
                    self.unknown(self.call("POST", path, {"session_id": id, **extra}), *names)
                    self.refused(self.call("GET", f"/v1/sessions/{id}"), 404)
        self.unknown(s.post("fork", {"session_id": id, "count": 2, "future": 1}), "future")
        self.refused(self.call("GET", f"/v1/sessions/{id}-1"), 404)

    def test_unknown_fields_elsewhere(self):
        self.need("strict_fields")
        name = f"ct-{uuid.uuid4().hex[:16]}"
        self.addCleanup(self.call, "DELETE", f"/v1/templates/{name}")
        t = {"name": name, "image": "example.invalid/x"}
        self.unknown(self.call("POST", "/v1/templates", {**t, "future": 1}), "future")
        self.unknown(self.call("POST", "/v1/templates", {**t, "auth": {"username": "a", "password": "b", "token": "c"}}), "auth.token")
        self.refused(self.call("GET", f"/v1/templates/{name}"), 404)
        self.unknown(self.call("POST", "/api/console/keys", {"label": name, "future": 1}), "future")
        self.assertNotIn(name, [k["label"] for k in self.call("GET", "/api/console/keys").json["keys"]])
        self.unknown(self.call("POST", "/api/console/login", {"token": KEY, "future": 1}, key=None), "future")
        self.unknown(self.call("POST", "/api/console/playground", {"code": "print(1)", "future": 1}), "future")
        self.unknown(self.call("POST", "/api/console/burst", {"count": 1, "future": 1}), "future")

    def test_what_is_not_a_field(self):
        """Names of variables and the contents of files are the caller's own."""
        self.need("strict_fields")
        s = self.session(env={"future": "1"})
        self.assertEqual(s.out("echo $future $label2", env={"label2": "2"}), "1 2\n")
        raw = b'{"future": 1}'
        self.ok(s.call("PUT", "files?path=a.json", raw, headers={"Content-Type": "application/json"}))
        self.assertEqual(s.call("GET", "files?path=a.json").raw, raw)

    # checkpoints
    def test_every_step_has_a_checkpoint(self):
        self.need("checkpoints")
        s, t0 = self.session(), time.time() * 1000
        self.assertEqual(self.list(s), [])
        a = self.exec(s, "echo 1 > f")
        b = self.ok(s.put("d/g", b"x"))["checkpoint"]
        c = self.ok(s.post("rpc", {"code": "print(1)"}))["checkpoint"]
        d = s.stream("echo 3 > f").all()[2]["checkpoint"]
        e = self.ok(s.post("exec", {"command": "exit 3"}))["checkpoint"]
        f = s.post("exec", {"command": "sleep 9", "timeout_ms": 200}).json["checkpoint"]
        l = self.list(s)
        self.assertEqual([x["id"] for x in l], [a, b, c, d, e, f])
        self.assertGreater(a, 0)
        self.assertEqual([(x["op"], x["label"]) for x in l],
                         [("exec", "echo 1 > f"), ("write", "/work/d/g"), ("rpc", "print(1)"), ("exec", "echo 3 > f"),
                          ("exec", "exit 3"), ("exec", "sleep 9")])
        if abs(l[0]["at_unix_ms"] - t0) > 10_000:
            self.fail(f"at_unix_ms is off, or the clocks are: {l[0]} {t0}")

    def test_labels(self):
        self.need("checkpoints")
        s = self.session()
        self.exec(s, "true", label="install ü")
        self.exec(s, "true; " + "ü" * 100)
        self.ok(s.post("rpc", {"code": "1", "label": "x" * 81}))
        self.assertEqual([c["label"] for c in self.list(s)], ["install ü", "true; " + "ü" * 74, "x" * 80])
        self.refused(s.post("exec", {"command": "true", "label": 5}), 400)

    def test_refused_steps_leave_none(self):
        self.need("checkpoints")
        s = self.session()
        s.exec("mkdir d")
        n = len(self.list(s))
        self.refused(s.put("d", b"x"), 400)
        self.refused(s.post("exec", {"command": 5}), 400)
        self.assertEqual(len(self.list(s)), n)
        self.assertEqual(s.status()["checkpoints"], n)

    def test_undo_to(self):
        self.need("checkpoints")
        s = self.session()
        ids = [self.exec(s, f"echo {i} > f; export N={i}; mkdir d{i}; cd d{i}") for i in range(5)]
        u = self.undo(s, ids[2])
        self.assertEqual((u["reverted"], u["to"], u["checkpoints_remaining"], u["cwd"]), (True, ids[2], 2, "/work/d0/d1"))
        self.assertEqual([c["id"] for c in self.list(s)], ids[:2])
        n = self.exec(s, "echo $N; cat /work/f")
        self.assertGreater(n, ids[-1], "ids are not used twice")
        self.assertEqual(self.ok(s.post("undo"))["undo"]["to"], n)
        self.assertEqual(self.ok(s.post("undo", {"to": None}))["undo"]["to"], ids[1])
        self.assertEqual(self.undo(s, ids[0])["cwd"], "/work")
        u = self.ok(s.post("undo"))["undo"]
        self.assertEqual((u["reverted"], u["to"]), (False, None))
        self.refused(s.get("f"), 404)

    def test_undo_to_what_is_gone_changes_nothing(self):
        self.need("checkpoints")
        s = self.session()
        ids = [self.exec(s, f"echo {i} > f") for i in range(3)]
        self.undo(s, ids[2])
        for to, status in [(ids[2], 404), (ids[2] + 1000, 404), (0, 400), (-1, 400), ("1", 400), (True, 400), (1.5, 400)]:
            with self.subTest(to):
                self.refused(s.post("undo", {"to": to}), status)
        self.assertEqual(s.get("f").raw, b"1\n")
        self.assertEqual([c["id"] for c in self.list(s)], ids[:2])

    def test_checkout_leaves_the_history_alone(self):
        self.need("checkpoints")
        s = self.session()
        a = self.exec(s, "echo 1 > f")
        self.ok(s.post("branch", {"name": "b"}))
        b = self.exec(s, "echo 2 > f")
        self.ok(s.post("checkout", {"name": "b"}))
        self.assertEqual([c["id"] for c in self.list(s)], [a, b])
        self.undo(s, b)
        self.assertEqual(s.get("f").raw, b"1\n")

    def test_the_history_is_limited(self):
        self.need("checkpoints")
        s = self.session()
        ids = [self.ok(s.put("f", str(i).encode()))["checkpoint"] for i in range(70)]
        l = [c["id"] for c in self.list(s)]
        self.assertEqual(l, ids[-len(l):])
        if len(l) < 70:
            self.refused(s.post("undo", {"to": ids[0]}), 404)
        self.undo(s, l[0])
        self.assertEqual(s.get("f").raw, str(70 - len(l) - 1).encode())

    def test_steps_at_the_same_time_get_different_ids(self):
        self.need("checkpoints")
        s = self.session()
        ids = together(8, lambda i: self.exec(s, f"echo {i} >> f"))
        self.assertEqual(sorted(ids), [c["id"] for c in self.list(s)])
        self.assertEqual(len(set(ids)), 8)

    # named states
    def test_deleting_a_named_state(self):
        self.need("delete_branch")
        s = self.session()
        for n in ("a", "feature/x y", "ü", "../../etc"):
            self.ok(s.post("branch", {"name": n}))
        from urllib.parse import quote
        for n in ("feature/x y", "ü", "../../etc"):
            self.assertEqual(self.ok(s.call("DELETE", "branches/" + quote(n, safe="")))["deleted"], n)
        self.assertEqual(s.status()["branches"], ["a"])
        self.refused(s.post("checkout", {"name": "ü"}), 404)
        self.refused(s.call("DELETE", "branches/none"), 404)
        for i in range(63):
            self.ok(s.post("branch", {"name": f"n{i}"}))
        self.refused(s.post("branch", {"name": "one more"}), 409)
        self.ok(s.call("DELETE", "branches/n0"))
        self.ok(s.post("branch", {"name": "one more"}))

    # forks
    def test_fork_with_history(self):
        self.need("fork_history", "checkpoints")
        s = self.session()
        ids = [self.exec(s, f"echo {i} > f") for i in range(3)]
        self.ok(s.post("branch", {"name": "b"}))
        f, j = self.fork(s, history=True)
        self.assertIs(j["history"], True)
        self.assertEqual(self.list(f), self.list(s))
        self.assertEqual(f.status()["branches"], ["b"])
        self.assertGreater(self.exec(f, "echo fork > f"), ids[-1])
        self.exec(s, "echo parent > f")
        self.undo(f, ids[1])
        self.assertEqual(f.get("f").raw, b"0\n")
        self.assertEqual(s.get("f").raw, b"parent\n")
        self.assertEqual([c["id"] for c in self.list(s)][:3], ids)
        self.ok(self.call("DELETE", s.path))
        self.ok(f.post("checkout", {"name": "b"}))
        self.assertEqual(f.get("f").raw, b"2\n")

    def test_fork_of_a_named_state_with_history(self):
        self.need("fork_history", "checkpoints")
        s = self.session()
        a = self.exec(s, "echo 1 > f")
        self.ok(s.post("branch", {"name": "b"}))
        b = self.exec(s, "echo 2 > f")
        f, _ = self.fork(s, history=True, branch="b")
        self.assertEqual(f.get("f").raw, b"1\n")
        self.assertEqual([c["id"] for c in self.list(f)], [a, b])

    def test_fork_without_history(self):
        self.need("fork_history")
        s = self.session()
        s.exec("true")
        self.ok(s.post("branch", {"name": "b"}))
        for kw in ({}, {"history": False}):
            f, j = self.fork(s, **kw)
            self.assertNotIn("history", j)
            self.assertEqual((f.status()["checkpoints"], f.status()["branches"]), (0, []))
        self.refused(s.post("fork", {"history": "yes"}), 400)

    # expiry
    def test_expiry(self):
        self.need("expiry")
        s, forever = self.session(expires_after_s=2), self.session()
        self.assertEqual(self.call("GET", s.path).json["session"]["expires_after_s"], 2)
        self.assertIsNone(self.call("GET", forever.path).json["session"]["expires_after_s"])
        f, j = self.fork(s)
        self.assertIsNone(j["expires_after_s"], "forks do not inherit it")
        g, j = self.fork(f, expires_after_s=2)
        self.assertEqual(j["expires_after_s"], 2)
        s.exec("sleep 3")  # longer than the limit, but in use
        for _ in range(3):
            time.sleep(1)
            s.exec("true")
        self.refused(self.call("GET", g.path), 404)
        for _ in range(8):  # looking is not using
            if self.call("GET", f"{s.path}/status").status == 404:
                break
            time.sleep(0.5)
        self.refused(self.call("GET", s.path), 404)
        self.refused(s.post("exec", {"command": "true"}), 404)
        self.ok(self.call("GET", f.path))
        self.ok(self.call("GET", forever.path))

    def test_expiry_arguments(self):
        self.need("expiry")
        s = self.session()
        for v in (0, -1, 1.5, "5", True, 31_536_001):
            with self.subTest(v):
                self.refused(self.call("POST", "/v1/sessions", {"session_id": "ct-never", "expires_after_s": v}), 400)
                self.refused(s.post("fork", {"expires_after_s": v}), 400)
        r = self.ok(self.call("POST", "/v1/sessions", {"session_id": s.id, "expires_after_s": 5}))
        self.assertEqual((r["created"], r["expires_after_s"]), (False, None), "no effect on a session that exists")

    # prefixes
    def ids(self, key=KEY, query=""):
        return {x["session_id"] for x in self.ok(self.call("GET", f"/v1/sessions{query}", key=key))["sessions"]}

    def test_listing_by_prefix(self):
        self.need("list_prefix")
        a, b = self.session(), self.session()
        self.assertEqual(self.ids(query=f"?prefix={a.id[:-1]}"), {a.id})
        self.assertEqual(self.ids(query="?prefix=ct-none"), set())
        self.assertLessEqual({a.id, b.id}, self.ids(query="?prefix="))

    def limited(self, prefix):
        j = self.ok(self.call("POST", "/api/console/keys", {"label": "conformance", "session_prefix": prefix}))
        self.addCleanup(self.call, "DELETE", f"/api/console/keys/{j['key_id']}")
        self.assertEqual(j["session_prefix"], prefix)
        return j["api_key"]

    def test_a_limited_key_sees_only_its_sessions(self):
        self.need("key_prefix")
        prefix = f"ct-{uuid.uuid4().hex[:12]}."
        key, other = self.limited(prefix), self.session()
        self.ok(other.post("branch", {"name": "b"}))
        j = self.ok(self.call("POST", "/v1/sessions", {"session_id": prefix + "a"}, key=key))
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{prefix}a")
        self.assertTrue(j["created"])
        mine = type(other)(self, prefix + "a")
        self.ok(mine.post("exec", {"command": "true"}, key=key))
        auto = self.ok(self.call("POST", "/v1/sessions", {}, key=key))["session_id"]
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{auto}")
        _, f = self.fork(mine, key=key)
        for id in (auto, f["session_id"]):
            self.assertTrue(id.startswith(prefix), id)
        self.assertEqual(self.ids(key), {mine.id, auto, f["session_id"]})

        ops = [("GET", "", None), ("DELETE", "", None), ("POST", "/exec", {"command": "true"}), ("POST", "/exec/stream", {"command": "true"}),
               ("POST", "/rpc", {"code": "1"}), ("GET", "/files?path=a", None), ("PUT", "/files?path=a", b"x"), ("POST", "/branch", {"name": "b"}),
               ("POST", "/checkout", {"name": "b"}), ("POST", "/undo", {}), ("POST", "/interrupt", {}), ("POST", "/park", {}),
               ("POST", "/fork", {}), ("POST", "/fork", {"session_id": prefix + "stolen"}), ("GET", "/services", None),
               ("DELETE", "/services/all", None), ("GET", "/status", None), ("GET", "/checkpoints", None), ("DELETE", "/branches/b", None)]
        for m, op, body in ops:
            with self.subTest(f"{m} {op}"):
                there, not_there = (self.refused(self.call(m, f"/v1/sessions/{id}{op}", body, key=key), 404)
                                    for id in (other.id, "ct-none"))
                self.assertEqual(there.replace(other.id, "ID"), not_there.replace("ct-none", "ID"), "the answer betrays that it exists")
        self.assertEqual(other.status()["branches"], ["b"])
        for id in (other.id, "ct-none", prefix[:-1]):
            self.refused(self.call("POST", "/v1/sessions", {"session_id": id}, key=key), 403)
            self.refused(mine.post("fork", {"session_id": id}, key=key), 403)
            self.refused(self.call("POST", f"/v1/sessions/{id}/rpc", {"code": "1", "create_if_missing": True}, key=key), 403)

    def test_a_limited_key_cannot_do_more(self):
        self.need("key_prefix")
        key = self.limited("ct-x.")
        self.ok(self.call("GET", "/v1/templates", key=key))
        self.refused(self.call("POST", "/v1/templates", {"name": "ct-t", "image": "x"}, key=key), 403)
        self.refused(self.call("DELETE", "/v1/templates/ct-t", key=key), 403)
        for m, p in [("GET", "keys"), ("POST", "keys"), ("GET", "sessions"), ("DELETE", "sessions/x"), ("POST", "playground"),
                     ("POST", "templates"), ("GET", "usage")]:
            with self.subTest(p):
                self.refused(request(m, f"/api/console/{p}", {} if m == "POST" else None, key=key), 403)
        self.refused(self.call("POST", "/api/console/login", {"token": key}, key=None), 401)
        r = self.call("POST", "/v1/sessions/anything/rpc", {"code": "print(1)", "ephemeral": True}, key=key)
        self.assertEqual(self.ok(r)["result"]["output"], "1\n")

    def test_prefixes(self):
        self.need("key_prefix")
        for p in ("", ".a", "a/b", "a b", "x" * 41, 5, ["a"]):
            with self.subTest(p):
                self.refused(self.call("POST", "/api/console/keys", {"label": "x", "session_prefix": p}), 400)
        ks = self.ok(self.call("GET", "/api/console/keys"))["keys"]
        self.limited("ct-shown.")
        now = self.ok(self.call("GET", "/api/console/keys"))["keys"]
        self.assertIn("ct-shown.", [k["session_prefix"] for k in now])
        self.assertIn(None, [k["session_prefix"] for k in ks])
