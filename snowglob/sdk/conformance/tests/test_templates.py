import os
import uuid

from .base import TEMPLATE, Case

IMAGE = os.environ.get("SNOWGLOB_TEST_IMAGE", "alpine:3.20")


class Templates(Case):
    prefix = "/v1/templates"

    def test_default(self):
        l = self.ok(self.call("GET", self.prefix))["templates"]
        for t in l:
            self.shape(t, TEMPLATE)
            self.assertIn(t["status"], ("building", "ready", "failed"))
        d = next(t for t in l if t["name"] == "default")
        self.assertEqual((d["status"], d["built_in"]), ("ready", True))
        self.assertEqual(self.ok(self.call("GET", "/v1/templates/default"))["template"], d)
        self.refused(self.call("DELETE", f"{self.prefix}/default"), 400, 403, 409)

    def test_missing(self):
        self.refused(self.call("GET", "/v1/templates/ct-none"), 404)
        self.refused(self.call("DELETE", f"{self.prefix}/ct-none"), 404)

    def test_bad_arguments(self):
        good = {"name": "ct-bad", "image": "alpine"}
        for b in [{}, {"name": "ct-bad"}, {"image": "alpine"}, {**good, "name": "a b"}, {**good, "name": "default"},
                  {**good, "name": 5}, {**good, "image": ""}, {**good, "image": 5}, {**good, "size_mib": 0},
                  {**good, "size_mib": "64"}, {**good, "size_mib": 10**9}]:
            with self.subTest(b):
                self.refused(self.call("POST", self.prefix, b), 400)

    def build(self, name, image):
        self.addCleanup(self.call, "DELETE", f"{self.prefix}/{name}")

        def begin():
            r = self.call("POST", self.prefix, {"name": name, "image": image, "size_mib": 256})
            # One build at a time is allowed.
            return None if r.status == 429 else r

        t = self.ok(self.eventually(begin, "a build can start", 60), 202)["template"]
        self.shape(t, TEMPLATE)
        self.assertEqual((t["name"], t["image"], t["built_in"]), (name, image, False))

    def done(self, name):
        def poll():
            t = self.ok(self.call("GET", f"/v1/templates/{name}"))["template"]
            return t if t["status"] != "building" else None

        return self.eventually(poll, "the build ends", 120)

    def test_failed_build(self):
        name = f"ct-{uuid.uuid4().hex[:8]}"
        self.build(name, "snowglob-conformance/does-not-exist:0")
        t = self.done(name)
        self.assertEqual(t["status"], "failed")
        self.assertTrue(t["error"])
        self.refused(self.call("POST", "/v1/sessions", {"template": name}), 400, 409, 503)

    def test_build_and_use(self):
        name = f"ct-{uuid.uuid4().hex[:8]}"
        self.build(name, IMAGE)
        t = self.done(name)
        if t["status"] == "failed":
            self.skipTest(f"cannot build {IMAGE}: {t['error']}")
        s = self.session(template=name)
        self.assertEqual(s.out("echo ok"), "ok\n")
        self.assertEqual(self.ok(self.call("GET", s.path))["session"]["template"], name)
        self.assertEqual(self.ok(self.call("POST", self.prefix, {"name": name, "image": IMAGE}))["template"]["status"], "ready")
        self.assertEqual(self.ok(self.call("DELETE", f"{self.prefix}/{name}"))["deleted"], name)
        self.assertEqual(s.out("echo still here"), "still here\n")
        self.refused(self.call("POST", "/v1/sessions", {"template": name}), 404)
