import uuid

from .base import KEY, SESSION, STATUS, Case, request

OPS = [("GET", ""), ("DELETE", ""), ("POST", "/exec"), ("POST", "/exec/stream"), ("POST", "/rpc"), ("GET", "/files?path=a"),
       ("PUT", "/files?path=a"), ("POST", "/branch"), ("POST", "/checkout"), ("POST", "/undo"), ("POST", "/interrupt"),
       ("POST", "/park"), ("GET", "/services"), ("DELETE", "/services/80"), ("DELETE", "/services/all"), ("GET", "/status")]
BODY = {"/exec": {"command": "true"}, "/exec/stream": {"command": "true"}, "/rpc": {"code": "1"},
        "/branch": {"name": "a"}, "/checkout": {"name": "a"}}


class Sessions(Case):
    def test_health_needs_no_key(self):
        j = self.ok(self.call("GET", "/healthz", key=None))
        self.shape(j, {"status": str, "active_sessions": int, "healthy_backends": int, "total_backends": int, "version": str})
        self.assertEqual((j["status"], j["healthy_backends"], j["total_backends"]), ("ok", 1, 1))

    def test_create_without_a_name(self):
        j = self.ok(self.call("POST", "/v1/sessions", {}))
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{j['session_id']}")
        self.shape(j, {"session_id": str, "cwd": str, "template": str, "fs_disk": (str, type(None)), "created": bool})
        self.assertEqual((j["cwd"], j["template"], j["created"]), ("/work", "default", True))

    def test_create_accepts_an_empty_body(self):
        j = self.ok(self.call("POST", "/v1/sessions"))
        self.ok(self.call("DELETE", f"/v1/sessions/{j['session_id']}"))

    def test_creating_twice_opens_the_same_session(self):
        s = self.session(env={"A": "first"})
        s.exec("cd /tmp; echo x > /work/f")
        j = self.ok(self.call("POST", "/v1/sessions", {"session_id": s.id, "env": {"A": "second"}}))
        self.assertEqual((j["session_id"], j["created"], j["cwd"]), (s.id, False, "/tmp"))
        self.assertEqual(s.out("cat /work/f; echo $A"), "x\nfirst\n")

    def test_get_and_list(self):
        s = self.session()
        j = self.ok(self.call("GET", s.path))["session"]
        self.shape(j, SESSION)
        self.assertEqual((j["session_id"], j["template"], j["cwd"]), (s.id, "default", "/work"))
        l = self.ok(self.call("GET", "/v1/sessions"))["sessions"]
        self.assertEqual([x["session_id"] for x in l].count(s.id), 1)
        for x in l:
            self.shape(x, SESSION)

    def test_status(self):
        s = self.session()
        j = self.ok(s.call("GET", "status"))
        self.assertEqual((j["session_id"], j["cwd"]), (s.id, "/work"))
        self.shape(j["status"], STATUS)
        self.assertEqual((j["status"]["checkpoints"], j["status"]["branches"]), (0, []))
        self.assertNotEqual(j["status"]["mode"], "running")

    def test_delete(self):
        s = self.session()
        self.assertEqual(self.ok(self.call("DELETE", s.path))["deleted"], s.id)
        self.refused(self.call("DELETE", s.path), 404)
        self.assertNotIn(s.id, self.call("GET", "/v1/sessions").raw.decode())
        # The name is free again and nothing is left of the old machine.
        j = self.ok(self.call("POST", "/v1/sessions", {"session_id": s.id}))
        self.assertTrue(j["created"])

    def test_deleting_answers_a_running_command(self):
        s = self.session()
        l = s.later("sleep 30")
        self.ok(self.call("DELETE", s.path))
        self.refused(l.get(), 404)

    def test_names(self):
        for bad in ["", " ", "a b", "a/b", ".hidden", "..", "x" * 65, "é", "a\n", 7, True, ["a"], {}]:
            with self.subTest(bad):
                r = self.call("POST", "/v1/sessions", {"session_id": bad})
                if r.status == 200:
                    self.call("DELETE", f"/v1/sessions/{r.json['session_id']}")
                self.refused(r, 400)
        good = "A.b_c-" + uuid.uuid4().hex
        good += "x" * (64 - len(good))
        self.assertEqual(self.ok(self.call("POST", "/v1/sessions", {"session_id": good}))["session_id"], good)
        self.ok(self.call("DELETE", f"/v1/sessions/{good}"))

    def test_bad_arguments(self):
        for body, status in [({"template": "no-such-template"}, 404), ({"template": 5}, 400), ({"env": ["A=1"]}, 400),
                             ({"env": {"A": 1}}, 400), ({"env": {"A=B": "x"}}, 400), ({"env": {"": "x"}}, 400),
                             ({"env": {"A": "x\0y"}}, 400)]:
            with self.subTest(body):
                self.refused(self.call("POST", "/v1/sessions", body), status)

    def test_bodies_that_are_not_objects(self):
        for raw in [b"{", b"nonsense", b"\xff\xfe", b'{"a":1}x', b"[]", b"3", b'"x"']:
            with self.subTest(raw):
                r = self.call("POST", "/v1/sessions", raw)
                if r.status == 200:
                    self.call("DELETE", f"/v1/sessions/{r.json['session_id']}")
                self.refused(r, 400)

    def test_deeply_nested_json_is_harmless(self):
        self.refused(self.call("POST", "/v1/sessions", b"[" * 200_000), 400)
        self.ok(self.call("GET", "/healthz"))

    def test_missing_session_is_404_everywhere(self):
        for m, op in OPS:
            with self.subTest(f"{m} {op}"):
                self.refused(self.call(m, f"/v1/sessions/ct-none{op}", BODY.get(op, b"x" if m == "PUT" else None)), 404)

    def test_every_endpoint_wants_a_valid_key(self):
        paths = [(m, f"/v1/sessions/x{op}") for m, op in OPS]
        paths += [("GET", "/v1/sessions"), ("POST", "/v1/sessions"), ("GET", "/v1/templates"), ("POST", "/v1/templates"),
                  ("GET", "/v1/templates/default"), ("DELETE", "/v1/templates/x")]
        for m, p in paths:
            with self.subTest(f"{m} {p}"):
                self.refused(request(m, p, key=None), 401)
        for h in [f"Bearer {KEY}x", "Bearer", "Bearer ", f"Basic {KEY}", KEY, ""]:
            with self.subTest(h[:8]):
                self.refused(request("GET", "/v1/sessions", key=None, headers={"Authorization": h}), 401)
        # The scheme is case-insensitive (RFC 9110).
        self.ok(request("GET", "/v1/sessions", key=None, headers={"Authorization": f"bearer {KEY}"}))

    def test_unknown_paths_and_methods(self):
        s = self.session()
        self.refused(self.call("GET", "/v1/nope"), 404)
        self.refused(s.call("GET", "nope"), 404, 405)
        self.refused(s.call("GET", "exec"), 405)
        self.refused(s.call("DELETE", "branch"), 405)
        self.refused(self.call("PUT", "/v1/sessions"), 405)

    def test_environment_reaches_commands(self):
        s = self.session(env={"GREETING": "grüß dich", "EMPTY": "", "Q": "a'b\"c$d\ne"})
        self.assertEqual(s.out('printf "%s|%s|%s" "$GREETING" "$EMPTY" "$Q"'), "grüß dich||a'b\"c$d\ne")
