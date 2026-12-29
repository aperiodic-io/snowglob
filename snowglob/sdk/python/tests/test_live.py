"""The clients against a server: $SNOWGLOB_URL and $SNOWGLOB_API_KEY, or the fake one from ../conformance."""
import asyncio
import os
import sys
import threading
import time
import unittest
from pathlib import Path

import snowglob
from snowglob import AsyncSnowglob, Snowglob

fake = None


def setUpModule():
    global fake
    if not os.environ.get("SNOWGLOB_URL"):
        sys.path.insert(0, str(Path(__file__).parents[2] / "conformance"))
        from fake_server import Fake
        fake = Fake().__enter__()
        os.environ.update(SNOWGLOB_URL=fake.url, SNOWGLOB_API_KEY=fake.secret)


def tearDownModule():
    if fake:
        fake.__exit__(None, None, None)
        del os.environ["SNOWGLOB_URL"], os.environ["SNOWGLOB_API_KEY"]


class Blocking(unittest.TestCase):
    def setUp(self):
        self.c = Snowglob()
        self.addCleanup(self.c.close)
        self.m = self.c.machine()
        self.addCleanup(self.m.delete)

    def test_state_stays_between_commands(self):
        m = self.m
        self.assertTrue(m.created)
        m.exec("mkdir -p a && cd a && export X='1 2'", check=True)
        r = m.exec('pwd; echo "$X"; echo oops >&2; exit 3')
        self.assertEqual((r.output, r.exit_code, r.success, r.error), ("/work/a\n1 2\noops\n", 3, False, None))
        self.assertGreater(r.exec_ns, 0)
        with self.assertRaises(snowglob.CommandFailed) as e:
            r.check()
        self.assertIs(e.exception.result, r)
        self.assertEqual(m.exec("echo $Y", env={"Y": "ü"}).output, "ü\n")
        self.assertEqual(m.exec("echo $Y").output, "\n")
        again = self.c.machine(m.id)
        self.assertFalse(again.created)
        self.assertEqual(again.exec("pwd").output, "/work/a\n")
        self.assertIn(m.id, [s.session_id for s in self.c.machines()])
        self.assertEqual(self.c.info(m.id).session_id, m.id)

    def test_time_limit(self):
        r = self.m.exec("echo before; sleep 10", timeout=0.5)
        self.assertEqual((r.timed_out, r.exit_code, r.output), (True, 124, "before\n"))

    def test_streaming(self):
        with self.m.stream("echo a; echo b >&2; exit 4") as s:
            got = sorted((o.type, o.data) for o in s)
        self.assertEqual(got, [("stderr", "b\n"), ("stdout", "a\n")])
        self.assertEqual(s.result.exit_code, 4)

    def test_leaving_a_stream_frees_the_machine(self):
        t = time.monotonic()
        with self.m.stream("echo x; sleep 20") as s:
            next(s)
        self.assertEqual(self.m.exec("echo free").output, "free\n")
        self.assertLess(time.monotonic() - t, 5)

    def test_interrupt_from_another_thread(self):
        def stop():
            while not self.m.interrupt():
                time.sleep(0.02)
        self.assertFalse(self.m.interrupt())
        th = threading.Thread(target=stop)
        th.start()
        t = time.monotonic()
        self.assertNotEqual(self.m.exec("sleep 20").exit_code, 0)
        self.assertLess(time.monotonic() - t, 5)
        th.join()

    def test_rpc(self):
        self.assertEqual(self.m.rpc("print(6 * 7)").output, "42\n")
        self.m.rpc("def handler(p): print(p[::-1])", check=True)
        self.assertEqual(self.m.rpc(payload="äbc").output, "cbä\n")
        self.assertEqual(self.c.run("import os; print(os.environ['A'])", env={"A": "b"}).output, "b\n")

    def test_files(self):
        blob = bytes(range(256)) * 500
        self.assertEqual(self.m.write("d/ü b.bin", blob), len(blob))
        self.assertEqual(self.m.read("d/ü b.bin"), blob)
        self.m.write("empty", "")
        self.assertEqual(self.m.read("empty"), b"")
        with self.assertRaises(snowglob.NotFound):
            self.m.read("nothing")
        with self.assertRaises(snowglob.TooLarge):
            self.m.write("big", bytes((1 << 20) + 1))

    def test_branch_checkout_undo(self):
        m = self.m
        m.write("f", "1")
        self.assertEqual(m.branch("one").name, "one")
        m.write("f", "2")
        self.assertEqual(m.undo().reverted, True)
        self.assertEqual(m.read("f"), b"1")
        m.exec("rm f")
        m.checkout("one")
        self.assertEqual(m.read("f"), b"1")
        self.assertIn("one", m.status().branches)
        with self.assertRaises(snowglob.NotFound):
            m.checkout("two")

    def test_explore_keeps_one(self):
        m = self.m
        m.write("f", "0")
        x = m.explore(["echo 1 > f", lambda m: m.write("f", "22"), lambda m: 1 / 0])
        self.assertIs(x.parallel, False)
        self.assertEqual(x.outcomes[0].exit_code, 0)
        self.assertEqual(x.outcomes[1], 2)
        self.assertIsInstance(x.outcomes[2], ZeroDivisionError)
        self.assertEqual(m.read("f"), b"0")
        x.keep(1)
        self.assertEqual(m.read("f"), b"22")
        with self.assertRaises(IndexError):
            x.keep(3)

    def test_nested_explore(self):
        m = self.m
        def outer(m):
            m.write("f", "a")
            x = m.explore(["echo b >> f", "echo c >> f"])
            x.keep(1)
            return m.read("f")
        x = m.explore([outer, "true"])
        self.assertEqual(x.outcomes[0], b"ac\n")
        x.keep(0)
        self.assertEqual(m.read("f"), b"ac\n")

    def test_fork(self):
        self.m.write("f", "0")
        try:
            forks = self.m.fork(3)
        except snowglob.Unsupported:
            self.skipTest("this server has no fork")
        with forks:
            self.assertIs(forks.parallel, True)
            ids = [m.id for m in forks.machines]
            out = forks.run(["echo 1 >> f; cat f", "exit 2", lambda m: 1 / 0])
            self.assertEqual((out[0].output, out[1].exit_code, type(out[2])), ("01\n", 2, ZeroDivisionError))
            best = forks.keep(0)
        self.addCleanup(best.delete)
        self.assertEqual(best.read("f"), b"01\n")
        self.assertEqual(self.m.read("f"), b"0")
        alive = {s.session_id for s in self.c.machines()}
        self.assertEqual(alive & set(ids), {best.id})

    def test_fork_under_given_ids_and_attach(self):
        self.m.write("f", "0")
        ids = [f"{self.m.id}.a", f"{self.m.id}.b"]
        with self.m.fork(ids=ids) as forks:
            self.assertEqual([(m.id, m.template) for m in forks.machines], [(i, self.m.template) for i in ids])
            self.assertEqual(sorted(s.session_id for s in self.c.machines(prefix=f"{self.m.id}.")), ids)
            self.assertEqual(self.c.attach(ids[0]).read("f"), b"0")
            with self.assertRaises(snowglob.Conflict):
                self.m.fork(ids=[f"{self.m.id}.c", ids[1]])
        self.assertEqual(self.c.machines(prefix=f"{self.m.id}."), [])
        for use in (lambda: self.c.attach(ids[0]).exec("true"), lambda: self.c.info(ids[0])):  # attach creates nothing
            with self.assertRaises(snowglob.NotFound):
                use()
        for bad in ({"ids": "ab"}, {"n": 3, "ids": ids}, {"ids": [""]}, {"expires_after": -1}):
            with self.assertRaises(ValueError):
                self.m.fork(**bad)

    def test_checkpoints(self):
        m = self.m
        if "checkpoints" not in self.c.health().features:
            self.skipTest("this server has no ids for checkpoints")
        a = m.exec("echo 1 > f", label="first")
        m.write("f", "2")
        m.rpc("open('/work/f', 'w').write('3')")
        l = m.checkpoints()
        self.assertEqual([(c.op, c.label) for c in l],
                         [("exec", "first"), ("write", "/work/f"), ("rpc", "open('/work/f', 'w').write('3')")])
        self.assertEqual(l[0].id, a.checkpoint)
        self.assertLess(abs(l[0].at_unix_ms / 1000 - time.time()), 60)
        with m.fork(history=True, expires_after=59.5) as forks:
            f = forks.machines[0]
            self.assertEqual(self.c.info(f.id).expires_after_s, 60)
            u = m.undo(to=l[1].id)
            self.assertEqual((u.reverted, u.to, u.checkpoints_remaining, m.read("f")), (True, l[1].id, 1, b"1\n"))
            with self.assertRaises(snowglob.NotFound):
                m.undo(to=l[2].id)
            self.assertEqual((f.checkpoints(), f.read("f")), (l, b"3"))
        m.branch("a/b")
        self.assertEqual((m.delete_branch("a/b"), m.delete_branch("a/b"), m.status().branches), (True, False, []))
        with self.assertRaises(snowglob.NotFound):
            self.c.attach("no-such-machine").delete_branch("x")

    def test_copies_that_would_repeat_random_numbers(self):
        m = self.m
        if "fresh" not in self.c.health().features:
            self.skipTest("this server does not know")
        with m.fork(fresh="strict") as forks:
            self.assertIsNone(forks.machines[0].repeats_random)
        m.exec("""cp "$(python3 -c 'import sys; print(sys.executable)')" deno; ./deno -c 'import time; time.sleep(99)' > /dev/null 2>&1 &
                  while [ ! -e deno ]; do sleep 0.1; done; sleep 0.5""")
        m.branch("b")
        m.exec("true")
        for f in lambda: m.fork(2, fresh="strict"), lambda: m.undo(fresh="strict"), lambda: m.checkout("b", fresh="strict"):
            with self.assertRaisesRegex(snowglob.Conflict, "'deno'"):
                f()
        with m.fork() as forks:
            for l in forks.machines[0].repeats_random, m.undo().repeats_random, m.checkout("b").repeats_random:
                self.assertEqual([p.program for p in l], ["deno"])

    def test_what_an_old_server_lacks_is_refused_before_anything_happens(self):
        sys.path.insert(0, str(Path(__file__).parents[2] / "conformance"))
        from fake_server import Fake
        with Fake(planned=False) as old, Snowglob(old.url, old.secret) as c:
            m = c.machine()
            m.write("f", "1")
            m.write("f", "2")
            for f in (lambda: m.undo(to=1), m.checkpoints, lambda: m.delete_branch("b"), lambda: m.fork(history=True),
                      lambda: m.fork(fresh="strict"), lambda: m.undo(fresh="strict"), lambda: m.checkout("b", fresh="strict"),
                      lambda: m.fork(expires_after=1), lambda: c.machine(expires_after=1)):
                with self.assertRaises(snowglob.Unsupported):
                    f()
            self.assertEqual((m.read("f"), len(c.machines()), m.exec("true").checkpoint), (b"2", 1, None))
            self.assertEqual(c.machines(prefix="x"), [])

    def test_services(self):
        self.m.exec("nohup python3 -m http.server 8123 >/dev/null 2>&1 &", check=True)
        s = self.m.wait_for_service(8123)
        self.assertEqual(s.port, 8123)
        self.assertGreater(s.address[1], 0)
        try:
            self.m.configure_service(8123, sleep_through_timers=True)
            self.assertTrue(self.m.services()[0].sleep_through_timers)
        except snowglob.Unsupported:
            pass
        self.assertEqual(self.m.stop_service(8123), 1)
        with self.assertRaises(snowglob.RequestTimeout):
            self.m.wait_for_service(8123, timeout=0.1)

    def test_park_templates_health(self):
        self.assertTrue(self.m.park())
        self.assertEqual(self.m.exec("echo up").output, "up\n")
        self.assertEqual(self.c.health().status, "ok")
        self.assertEqual(self.c.template("default").status, "ready")
        self.assertIn("default", [t.name for t in self.c.templates()])
        self.assertFalse(self.c.delete_template("no-such-template"))

    def test_deleted(self):
        self.assertTrue(self.m.delete())
        self.assertFalse(self.m.delete())
        self.assertFalse(self.c.delete(self.m.id))
        with self.assertRaises(snowglob.NotFound):
            self.m.exec("true")

    def test_threads_share_a_client(self):
        out = []
        def one(i):
            with self.c.machine() as m:
                out.append(m.exec(f"echo {i}").output)
        ts = [threading.Thread(target=one, args=(i,)) for i in range(8)]
        [t.start() for t in ts]
        [t.join() for t in ts]
        self.assertEqual(sorted(out), [f"{i}\n" for i in range(8)])


class Async(unittest.IsolatedAsyncioTestCase):
    async def test_many_machines_at_once(self):
        async with AsyncSnowglob() as c:
            async def one(i):
                async with await c.machine() as m:
                    return (await m.exec(f"echo {i}")).output
            self.assertEqual(await asyncio.gather(*map(one, range(8))), [f"{i}\n" for i in range(8)])

    async def test_everything_once(self):
        async with AsyncSnowglob() as c, await c.machine() as m:
            async with m.stream("echo a; exit 4") as s:
                self.assertEqual([o.data async for o in s], ["a\n"])
            self.assertEqual(s.result.exit_code, 4)
            await m.write("f", "0")
            async def two(m):
                return await m.write("f", "22")
            x = await m.explore(["echo 1 > f", two])
            await x.keep(1)
            self.assertEqual(await m.read("f"), b"22")
            self.assertTrue((await m.undo()).checkpoints_remaining >= 0)
            self.assertEqual((await m.rpc("print(1)")).output, "1\n")
            try:
                async with await m.fork(2) as forks:
                    self.assertEqual([r.output for r in await forks.run("echo x")], ["x\n"] * 2)
            except snowglob.Unsupported:
                pass

    async def test_cancelling_frees_the_machine(self):
        async with AsyncSnowglob() as c, await c.machine() as m:
            t = time.monotonic()
            with self.assertRaises(asyncio.TimeoutError):
                await asyncio.wait_for(m.exec("sleep 20"), 0.3)
            self.assertEqual((await m.exec("echo free")).output, "free\n")
            self.assertLess(time.monotonic() - t, 5)


if __name__ == "__main__":
    unittest.main()
