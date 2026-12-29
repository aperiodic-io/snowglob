"""Uses up the key's limits, so it must not run next to other tests."""
import time

from .base import NUM, Case, Reply, request, together

C = "/api/console"


class Limits(Case):
    def limited(self, r: Reply) -> None:
        self.refused(r, 429)
        self.assertRegex(r.headers["Retry-After"], r"^[1-9]\d*$")
        self.shape(r.json, {"retry_after_s": NUM})
        self.assertEqual(int(r.headers["Retry-After"]), r.json["retry_after_s"])

    def test_requests_in_flight(self):
        n = self.call("GET", f"{C}/me").json["user"]["limits"]["max_in_flight"]
        if n > 128:
            self.skipTest(f"{n} requests at once are allowed")
        ss = [self.session() for _ in range(n + 4)]
        rs = together(n + 4, lambda i: request("POST", f"{ss[i].path}/exec", {"command": "sleep 2"}))
        bad = [r for r in rs if r.status != 200]
        self.assertTrue(bad, "nothing was refused")
        for r in bad:
            self.limited(r)
        self.assertGreaterEqual(len(rs) - len(bad), n - 1)
        self.ok(ss[0].post("exec", {"command": "true"}))

    def test_request_rate(self):
        r = request("GET", f"{C}/demo-token", key=None)
        lim = self.call("GET", f"{C}/me").json["user"]["limits"]
        if lim["burst_capacity"] <= 200:
            key, n = {}, int(lim["burst_capacity"])
        elif r.status == 200:
            key, n = {"key": r.json["token"]}, 40
        else:
            self.skipTest("the limit is high and there are no demo tokens")
        path = "/v1/sessions/demo-none/rpc"
        rs = [request("POST", path, {"payload": "x"}, **key) for _ in range(3 * n)]
        bad = [r for r in rs if r.status == 429]
        self.assertTrue(bad, "nothing was refused")
        self.limited(bad[-1])
        # Waiting as told must be enough.
        time.sleep(float(bad[-1].headers["Retry-After"]))
        self.assertNotEqual(request("POST", path, {"payload": "x"}, **key).status, 429)

    def test_number_of_branches(self):
        s = self.session()
        for i in range(200):
            r = s.post("branch", {"name": f"b{i}"})
            if r.status != 200:
                self.refused(r, 409)
                self.assertGreaterEqual(i, 32)
                break
        self.ok(s.post("branch", {"name": "b0"}))
        self.ok(s.post("checkout", {"name": "b1"}))
