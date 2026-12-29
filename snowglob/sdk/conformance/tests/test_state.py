import time

from .base import BRANCH, UNDO, Case, together


class State(Case):
    def test_branch_and_checkout(self):
        s = self.session()
        s.exec("echo 1 > f; mkdir d; cd d; export V=one")
        b = self.ok(s.post("branch", {"name": "x"}))["branch"]
        self.shape(b, BRANCH)
        self.assertEqual((b["name"], b["cwd"]), ("x", "/work/d"))
        s.exec("echo 2 > /work/f; rm -r /work/d; cd /tmp; export V=two W=new")
        b = self.ok(s.post("checkout", {"name": "x"}))["branch"]
        self.shape(b, BRANCH)
        self.assertEqual((b["name"], b["cwd"]), ("x", "/work/d"))
        self.assertEqual(s.out("cat /work/f; pwd; echo $V$W"), "1\n/work/d\none\n")

    def test_a_branch_does_not_change(self):
        s = self.session()
        s.exec("echo base > f")
        self.ok(s.post("branch", {"name": "b"}))
        for i in range(3):
            s.exec(f"echo {i} >> f")
            self.ok(s.post("checkout", {"name": "b"}))
            self.assertEqual(s.out("cat f"), "base\n")

    def test_branching_again_replaces(self):
        s = self.session()
        self.ok(s.post("branch", {"name": "b"}))
        s.exec("echo 2 > f")
        self.ok(s.post("branch", {"name": "b"}))
        s.exec("rm f")
        self.ok(s.post("checkout", {"name": "b"}))
        self.assertEqual(s.out("cat f"), "2\n")
        self.assertEqual(s.status()["branches"], ["b"])

    def test_names(self):
        s = self.session()
        names = ["main", "feature/x y", "ü🦀", "x" * 128, "../../etc"]
        for n in names:
            self.assertEqual(self.ok(s.post("branch", {"name": n}))["branch"]["name"], n)
            self.assertEqual(self.ok(s.post("checkout", {"name": n}))["branch"]["name"], n)
        self.assertCountEqual(s.status()["branches"], names)
        for op in ("branch", "checkout"):
            for b in [{}, {"name": ""}, {"name": 5}, {"name": None}, {"name": "x" * 129}]:
                with self.subTest(op=op, body=str(b)[:30]):
                    self.refused(s.post(op, b), 400)
        self.refused(s.post("checkout", {"name": "unknown"}), 404)

    def test_undo(self):
        s = self.session()
        for i in range(3):
            s.exec(f"echo {i} > f; cd /tmp; export N={i}")
        self.assertEqual(s.status()["checkpoints"], 3)
        u = self.ok(s.post("undo"))["undo"]
        self.shape(u, UNDO)
        self.assertEqual((u["reverted"], u["checkpoints_remaining"], u["cwd"]), (True, 2, "/tmp"))
        u = self.ok(s.post("undo"))["undo"]
        self.assertEqual(u["checkpoints_remaining"], 1)
        self.assertEqual(s.get("f").raw, b"0\n")
        self.ok(s.post("undo"))
        u = self.ok(s.post("undo"))["undo"]
        self.assertEqual((u["reverted"], u["checkpoints_remaining"], u["cwd"]), (False, 0, "/work"))
        self.refused(s.get("f"), 404)

    def test_undo_covers_commands_that_failed_or_ran_out_of_time(self):
        s = self.session()
        s.exec("echo keep > f")
        s.exec("rm f; exit 1", 1)
        self.ok(s.post("undo"))
        self.assertEqual(s.get("f").raw, b"keep\n")
        self.assertEqual(s.post("exec", {"command": "rm f; sleep 30", "timeout_ms": 500}).json["result"]["exit_code"], 124)
        self.ok(s.post("undo"))
        self.assertEqual(s.get("f").raw, b"keep\n")

    def test_undo_after_rm_rf(self):
        s = self.session()
        s.exec("mkdir -p a/b; echo 1 > a/b/f; ln -s a/b/f l; chmod 751 a")
        s.exec("rm -rf /work/*")
        self.ok(s.post("undo"))
        self.assertEqual(s.out("cat l; ls -ld a | cut -c1-10"), "1\ndrwxr-x--x\n")

    def test_sessions_do_not_see_each_other(self):
        a, b = self.session(), self.session()
        a.exec("echo secret > f; export S=secret")
        a.post("branch", {"name": "mine"})
        self.assertEqual(b.out("ls; echo $S"), "\n")
        self.refused(b.get("f"), 404)
        self.refused(b.post("checkout", {"name": "mine"}), 404)

    def test_fork(self):
        s = self.session(env={"E": "1"})
        s.exec("echo base > f")
        j = self.fork(s)
        self.assertIs(j["created"], True)
        path = f"/v1/sessions/{j['session_id']}/exec"
        s.exec("echo changed > f")
        self.assertEqual(self.call("POST", path, {"command": "cat f; echo $E; echo other > f"}).json["result"]["output"], "base\n1\n")
        self.assertEqual(s.out("cat f"), "changed\n")
        self.refused(s.post("fork", {"branch": "unknown"}), 404)

    def fork(self, s, **body):
        r = s.post("fork", body)
        if r.status == 405:
            self.skipTest("the server has no fork operation")
        j = self.ok(r)
        self.addCleanup(self.call, "DELETE", f"/v1/sessions/{j['session_id']}")
        self.shape(j, {"session_id": str, "cwd": str, "template": str, "created": bool})
        return j

    def test_fork_of_a_branch_under_a_name(self):
        s = self.session()
        s.exec("mkdir d; cd d; echo old > f")
        self.ok(s.post("branch", {"name": "b"}))
        s.exec("echo new > f")
        id = s.id + "-x"
        j = self.fork(s, session_id=id, branch="b")
        self.assertEqual((j["session_id"], j["cwd"], j["created"]), (id, "/work/d", True))
        self.assertEqual(self.call("POST", f"/v1/sessions/{id}/exec", {"command": "cat f"}).json["result"]["output"], "old\n")
        self.refused(s.post("fork", {"session_id": id}), 409)
        self.refused(s.post("fork", {"session_id": "no/slash"}), 400)
        self.refused(s.post("fork", {"branch": 5}), 400)
        self.refused(self.call("POST", f"/v1/sessions/{id}-none/fork", {}), 404)

    def test_many_forks_at_once(self):
        s = self.session()
        s.exec("echo x > f")
        ids = [f"{s.id}-{i}" for i in (1, 2, 3)]
        for id in ids:
            self.addCleanup(self.call, "DELETE", f"/v1/sessions/{id}")
        l = self.ok(s.post("fork", {"session_id": s.id, "count": 2}))["sessions"]
        self.assertEqual([j["session_id"] for j in l], ids[:2])
        self.assertEqual(self.call("POST", f"/v1/sessions/{ids[1]}/exec", {"command": "cat f"}).json["result"]["output"], "x\n")
        self.ok(self.call("DELETE", f"/v1/sessions/{ids[0]}"))
        self.refused(s.post("fork", {"session_id": s.id, "count": 3}), 409)
        self.refused(self.call("GET", f"/v1/sessions/{ids[0]}"), 404)
        for n in (0, 257, "2"):
            self.refused(s.post("fork", {"count": n}), 400)

    def test_forks_run_in_parallel_and_outlive_the_original(self):
        s = self.session()
        s.exec("echo x > f")
        ids = [self.fork(s)["session_id"] for _ in range(3)]
        self.ok(self.call("DELETE", s.path))
        t = time.monotonic()
        rs = together(3, lambda i: self.call("POST", f"/v1/sessions/{ids[i]}/exec", {"command": f"sleep 1; cat f; echo {i}"}))
        self.assertEqual([r.json["result"]["output"] for r in rs], [f"x\n{i}\n" for i in range(3)])
        self.assertLess(time.monotonic() - t, 2.5)

    def test_forks_do_not_share_random_numbers(self):
        s = self.session()
        s.rpc("import random; random.random()")
        code = "import os, random; print(os.urandom(8).hex(), random.random())"
        ids = [self.fork(s)["session_id"] for _ in range(2)] + [s.id]
        out = [self.call("POST", f"/v1/sessions/{i}/rpc", {"code": code}).json["result"]["output"].split() for i in ids]
        for column in zip(*out):
            self.assertEqual(len(set(column)), 3, out)

    def run_in(self, id, command):
        j = self.ok(self.call("POST", f"/v1/sessions/{id}/exec", {"command": command}))
        self.assertEqual(j["result"]["exit_code"], 0, j)
        return j["result"]["output"]

    def test_dev_urandom_differs_between_forks(self):
        s = self.session()
        s.exec("head -c 16 /dev/urandom > /dev/null")
        ids = [s.id] + [self.fork(s)["session_id"] for _ in range(2)]
        self.assertEqual(len({self.run_in(i, "head -c 16 /dev/urandom | od -An -tx1") for i in ids}), 3)

    def test_exact_forks_repeat_the_random_stream(self):
        if self.ok(self.call("GET", "/healthz"))["version"] == "fake":
            self.skipTest("the fake server cannot repeat random numbers")
        s = self.session()
        s.exec("head -c 16 /dev/urandom > /dev/null")
        ids = [s.id] + [self.fork(s, exact=True)["session_id"] for _ in range(2)]
        # Not a pipe: starting a program draws too, and which end of a pipe starts first is not promised.
        self.assertEqual(len({self.run_in(i, "head -c 16 /dev/urandom > r; od -An -tx1 r") for i in ids}), 1)

    def test_copies_name_programs_known_to_repeat(self):
        """An answer without the field says that nothing is known, never that all is well."""
        if "fresh" not in self.ok(self.call("GET", "/healthz", key=None)).get("features", []):
            self.skipTest("the server does not announce 'fresh'")
        s = self.session()
        self.assertNotIn("repeats_random", self.fork(s, fresh="strict"))
        # Python under a name that the server knows. The fake one goes by the file.
        s.exec("""cp "$(python3 -c 'import sys; print(sys.executable)')" deno; ./deno -c 'import time; time.sleep(99)' > /dev/null 2>&1 &
                  while [ ! -e deno ]; do sleep 0.1; done; sleep 0.5""")
        self.ok(s.post("branch", {"name": "b"}))
        s.exec("echo kept > f")
        for op, body in ("fork", {}), ("fork", {"branch": "b"}), ("undo", {}), ("checkout", {"name": "b"}):
            self.assertIn("'deno'", self.refused(s.post(op, {**body, "fresh": "strict"}), 409))
            self.refused(s.post(op, {**body, "fresh": True}), 400)
        self.assertEqual(s.out("cat f"), "kept\n", "something that was refused has happened")
        self.refused(s.post("fork", {"exact": True, "fresh": "strict"}), 400)
        undo, checkout = self.ok(s.post("undo"))["undo"], self.ok(s.post("checkout", {"name": "b"}))["branch"]
        for j in self.fork(s), self.fork(s, branch="b"), undo, checkout:
            self.assertEqual([p["program"] for p in j["repeats_random"]], ["deno"])
            self.shape(j["repeats_random"][0], {"pid": int, "program": str})

    def test_exact_must_be_a_boolean(self):
        s = self.session()
        self.fork(s, exact=True)
        self.refused(s.post("fork", {"exact": "yes"}), 400)

    def test_writes_in_a_fork_are_invisible_elsewhere(self):
        s = self.session()
        s.exec("echo base > f")
        a, b = (self.fork(s)["session_id"] for _ in range(2))
        self.run_in(a, "echo a > f; echo a > only-a; export V=a; cd /tmp")
        look = "cat f; ls; echo [$V]; pwd"
        for id in (b, s.id):
            self.assertEqual(self.run_in(id, look), "base\nf\n[]\n/work\n")
        s.exec("echo parent > f")
        self.assertEqual(self.run_in(a, "cat /work/f"), "a\n")
        self.assertEqual(self.run_in(b, "cat f"), "base\n")
