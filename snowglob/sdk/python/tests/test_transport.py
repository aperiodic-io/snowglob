"""Retries, limits, cancellation and broken connections, for both clients."""
import asyncio
import json
import os
import signal
import socket
import threading
import time
import unittest

from scripted import Scripted, created, reply, result

import snowglob
from snowglob import AsyncSnowglob, Snowglob


class Both(unittest.TestCase):
    """Runs a scenario, written as a coroutine function of an AsyncSnowglob, against the blocking client too."""

    def both(self, steps, scenario, **options):
        servers = []
        for blocking in (True, False):
            with self.subTest("sync" if blocking else "async"), Scripted(*steps) as s:
                servers.append(s)
                if blocking:
                    with Snowglob(s.url, "key", **options) as c:
                        drive(scenario(Lifted(c), s))
                else:
                    async def go():
                        async with AsyncSnowglob(s.url, "key", **options) as c:
                            await scenario(c, s)
                    asyncio.run(go())
        return servers


def drive(coro):
    try:
        coro.send(None)
    except StopIteration:
        return
    raise AssertionError("suspended")


class Lifted:
    """Makes the blocking client look like the async one, so that a scenario is written once."""

    def __init__(self, inner):
        self._inner = inner

    def __getattr__(self, name):
        v = getattr(self._inner, name)
        if not callable(v):
            return v
        if name == "stream":
            return lambda *a, **k: Lifted(v(*a, **k))

        async def call(*a, **k):
            r = v(*a, **k)
            return Lifted(r) if type(r).__module__ == "snowglob._sync" else r

        return call

    def __aiter__(self):
        return self

    def __len__(self):
        return len(self._inner)

    def __iter__(self):
        return iter(self._inner)

    def __getitem__(self, i):
        return self._inner[i]

    async def __anext__(self):
        try:
            return next(self._inner)
        except StopIteration:
            raise StopAsyncIteration from None

    async def __aenter__(self):
        self._inner.__enter__()
        return self

    async def __aexit__(self, *e):
        self._inner.__exit__(*e)


BUSY = reply(429, {"ok": False, "error": "slow down", "retry_after_s": 0}, [("Retry-After", "0")])
OOPS = reply(503, {"ok": False, "error": "later"})


class Retries(Both):
    def test_429_is_retried_for_any_request(self):
        async def f(c, s):
            m = await c.machine("m")
            self.assertEqual((await m.exec("x")).output, "hi")
            self.assertEqual(len(s.requests), 4)
        self.both([created(), BUSY, BUSY, reply(body=result("hi"))], f)

    def test_retry_after_is_honoured(self):
        async def f(c, s):
            t = time.monotonic()
            await c.health()
            self.assertGreaterEqual(time.monotonic() - t, 0.4)
        self.both([reply(429, {"ok": False, "error": "x", "retry_after_s": 0.4})], f)

    def test_503_retry_after_is_exposed(self):
        async def f(c, s):
            for after in (2, 3):
                with self.assertRaises(snowglob.ServerError) as e:
                    await c.health()
                self.assertEqual((e.exception.retry_after, e.exception.status, e.exception.message), (after, 503, "later"))
            self.assertEqual(len(s.requests), 2)
        self.both([
            reply(503, {"ok": False, "error": "later", "retry_after_s": 2}),
            reply(503, {"ok": False, "error": "later"}, [("Retry-After", "3")]),
        ], f, max_retries=0)

    def test_retry_after_beyond_the_deadline_fails_at_once(self):
        async def f(c, s):
            t = time.monotonic()
            with self.assertRaises(snowglob.RateLimited) as e:
                await c.health()
            self.assertLess(time.monotonic() - t, 1)
            self.assertEqual((e.exception.retry_after, e.exception.status, e.exception.message), (30, 429, "x"))
        self.both([reply(429, {"ok": False, "error": "x"}, [("Retry-After", "30")])], f, timeout=5)

    def test_retries_are_limited(self):
        async def f(c, s):
            with self.assertRaises(snowglob.RateLimited):
                await c.health()
            self.assertEqual(len(s.requests), 3)
        self.both([BUSY] * 9, f, max_retries=2)

    def test_misdirected_is_retried_for_any_request(self):
        async def f(c, s):
            self.assertEqual((await (await c.machine("m")).exec("x")).output, "hi")
        self.both([created(), reply(421, {"ok": False, "error": "other worker"}), reply(body=result("hi"))], f)

    def test_only_harmless_requests_are_repeated_after_5xx(self):
        async def f(c, s):
            m = await c.machine("m")  # the client chose the id, so this may be repeated
            await m.park()
            before = len(s.requests)
            for call in (lambda: m.exec("x"), lambda: m.rpc("x"), lambda: m.write("f", b""), lambda: m.undo(),
                         lambda: m.branch("b"), lambda: m.checkout("b"), lambda: m.fork()):
                with self.assertRaises(snowglob.ServerError):
                    await call()
            self.assertEqual(len(s.requests) - before, 7)
        self.both([OOPS, created(), OOPS, reply()] + [OOPS] * 7, f)

    def test_only_harmless_requests_are_repeated_after_a_lost_reply(self):
        async def f(c, s):
            self.assertEqual((await c.health()).status, "ok")
            m = await c.machine("m")
            with self.assertRaises(snowglob.TransportError) as e:
                await m.exec("x")
            self.assertTrue(e.exception.sent)
            self.assertEqual(len(s.requests), 4)
        self.both([None, reply(body={"ok": True, "status": "ok"}), created(), None], f)

    def test_a_cut_body_is_a_lost_reply(self):
        cut = reply(body=b"x" * 100)[:-50]
        async def f(c, s):
            m = await c.machine("m")
            self.assertEqual(await m.read("f"), b"whole")
            with self.assertRaises(snowglob.TransportError):
                await m.exec("x")
        self.both([created(), [cut, None], reply(body=b"whole"), [cut, None]], f)

    def test_a_refused_connection_is_retried(self):
        with socket.create_server(("127.0.0.1", 0)) as s:
            port = s.getsockname()[1]
        c = Snowglob(f"http://127.0.0.1:{port}", max_retries=1)
        with self.assertRaises(snowglob.TransportError) as e:
            c.run("1")
        self.assertFalse(e.exception.sent)
        self.assertEqual(c._a._core.pool.opened, 2)

    def test_client_errors_are_not_repeated(self):
        kinds = {400: snowglob.BadRequest, 401: snowglob.AuthError, 403: snowglob.AuthError, 404: snowglob.NotFound,
                 405: snowglob.Unsupported, 409: snowglob.Conflict, 413: snowglob.TooLarge, 418: snowglob.APIError}
        async def f(c, s):
            for n, (status, kind) in enumerate(kinds.items(), 1):
                with self.assertRaises(kind) as e:
                    await c.health()
                self.assertEqual((e.exception.status, e.exception.message), (status, "no"))
                self.assertEqual(len(s.requests), n)
        self.both([reply(k, {"ok": False, "error": "no"}) for k in kinds], f)

    def test_options_the_server_does_not_know(self):
        def no(text):
            return reply(400, {"ok": False, "error": text})

        async def f(c, s):
            m = await c.machine(id="m")
            with self.assertRaisesRegex(snowglob.Unsupported, "this server does not support 'label'") as e:
                await m.exec("x", label="a")
            self.assertEqual(e.exception.status, 400)
            with self.assertRaisesRegex(snowglob.Unsupported, "'label'"):
                await m.stream("x", label="a").wait()
            with self.assertRaisesRegex(snowglob.Unsupported, "'auth.password'"):
                await c.build_template("t", "i", username="u", password="p")
            for _ in range(2):  # not a field of ours; another complaint about one
                with self.assertRaises(snowglob.BadRequest):
                    await m.exec("x", label="a")
        self.both([created(), no("unknown field 'label'"), no("Unknown field `label`"), no("unknown field 'auth.password'"),
                   no("unknown field 'other'"), no("'label' must be a string")], f)

    def test_only_what_was_asked_for_is_sent(self):
        async def f(c, s):
            m = await c.machine(id="m")
            await m.exec("x")
            await m.fork(ids=["n"])
            await c.build_template("t", "i", wait=False)
            self.assertEqual([json.loads(r.body) for r in s.requests],
                             [{"session_id": "m"}, {"command": "x", "timeout_ms": 30000}, {"session_id": "n"}, {"name": "t", "image": "i"}])
        self.both([created(), reply(body=result()), created("n"), reply(body={"ok": True, "template": {"name": "t", "image": "i", "status": "building"}})], f)

    def test_a_cut_output_says_so(self):
        async def f(c, s):
            m = await c.machine(id="m")
            self.assertEqual([(await m.exec(x)).truncated for x in "xy"], [True, False])
        cut = {"ok": True, "cwd": "/work", "result": {"exit_code": 0, "output": "a", "truncated": True}}
        self.both([created(), reply(body=cut), reply(body=result("b"))], f)

    def test_errors_that_are_not_json(self):
        async def f(c, s):
            with self.assertRaises(snowglob.ServerError) as e:
                await c.health()
            self.assertEqual(e.exception.message, "<h1>Bad gateway</h1>")
            with self.assertRaises(snowglob.SnowglobError):
                await c.health()
        self.both([reply(502, b"<h1>Bad gateway</h1>"), reply(body=b"hello")], f, max_retries=0)


class Connections(Both):
    def test_one_connection_is_reused(self):
        async def f(c, s):
            for _ in range(10):
                await c.health()
            self.assertEqual({r.conn for r in s.requests}, {1})
        self.both([], f)

    def test_a_connection_closed_while_idle_is_replaced_even_for_exec(self):
        async def f(c, s):
            m = await c.machine("m")
            time.sleep(0.05)
            await asyncio.sleep(0.05) if isinstance(c, AsyncSnowglob) else None
            self.assertEqual((await m.exec("x")).output, "hi")
            self.assertEqual([r.conn for r in s.requests], [1, 2])
        self.both([[created(), None], reply(body=result("hi"))], f)

    def test_connection_close_is_respected(self):
        async def f(c, s):
            await c.health()
            await c.health()
            self.assertEqual([r.conn for r in s.requests], [1, 2])
        self.both([reply(headers=[("Connection", "close")])], f)

    def test_an_early_refusal_of_a_large_body_is_reported(self):
        def serve(l):
            while True:
                try:
                    c, _ = l.accept()
                except OSError:
                    return
                c.recv(1000)
                c.sendall(reply(413, {"ok": False, "error": "too big"}))
                c.shutdown(socket.SHUT_WR)
                while c.recv(1 << 16):
                    pass
                c.close()
        with socket.create_server(("127.0.0.1", 0)) as l:
            threading.Thread(target=serve, args=(l,), daemon=True).start()
            c = Snowglob("http://127.0.0.1:%d" % l.getsockname()[1])
            self.addCleanup(c.close)
            m = snowglob.Machine(snowglob.AsyncMachine(c._a, "m", "default", True, False))
            with self.assertRaises(snowglob.TooLarge):
                m.write("f", bytes(5 << 20))

    def test_the_key_and_the_path_are_sent_correctly(self):
        async def f(c, s):
            m = await c.machine("a/b c")
            await m.read("ü & ?.txt")
            self.assertEqual(s.requests[0].headers["authorization"], "Bearer key")
            self.assertEqual(s.requests[1].path, "/v1/sessions/a%2Fb%20c/files?path=%C3%BC+%26+%3F.txt")
        self.both([created("a/b c"), reply(body=b"")], f)

    def test_bad_arguments(self):
        for bad in ("ftp://x", "http://", "http://u:p@h", "http://h?x=1"):
            with self.assertRaises(ValueError):
                Snowglob(bad)
        for key in ("a b", "a\r\nX: y", "é"):
            with self.assertRaises(ValueError):
                Snowglob(api_key=key)
        with Scripted(created()) as s, Snowglob(s.url) as c:
            m = c.machine("m")
            for call in (lambda: c.machine(".."), lambda: c.info(""), lambda: m.exec("x", timeout=0),
                         lambda: m.rpc(), lambda: m.rpc("a", payload="b")):
                with self.assertRaises(ValueError):
                    call()
            self.assertEqual(len(s.requests), 1)

    def test_a_closed_client_refuses(self):
        async def f(c, s):
            await c.close()
            with self.assertRaises(snowglob.TransportError):
                await c.health()
        self.both([], f, max_retries=0)


class Timeouts(Both):
    def test_no_answer(self):
        async def f(c, s):
            t = time.monotonic()
            with self.assertRaises(TimeoutError) as e:
                await c.health()
            self.assertIsInstance(e.exception, snowglob.RequestTimeout)
            self.assertLess(time.monotonic() - t, 1)
            self.assertEqual(len(s.requests), 1)
        self.both([5], f, timeout=0.2)

    def test_a_trickling_reply_does_not_extend_the_deadline(self):
        async def f(c, s):
            t = time.monotonic()
            with self.assertRaises(snowglob.RequestTimeout):
                await c.health()
            self.assertLess(time.monotonic() - t, 1)
        self.both([[b"HTTP/1.1 200 OK\r\n"] + [b"a: b\r\n", 0.05] * 60], f, timeout=0.3)

    def test_giving_up_on_a_command_stops_it(self):
        async def f(c, s):
            m = await c.machine("m")
            with self.assertRaises(snowglob.RequestTimeout):
                await m.exec("sleep 9", timeout=0.1)
            self.assertEqual(s.interrupts, 1)
        self.both([created(), 5], f, timeout=0.2)

    def test_the_command_limit_extends_the_request(self):
        async def f(c, s):
            m = await c.machine("m")
            r = await m.exec("x", timeout=2)
            self.assertEqual(s.requests[1].json, {"command": "x", "timeout_ms": 2000})
            self.assertTrue(r.success)
        self.both([created(), [0.5, reply(body=result())]], f, timeout=0.25)


def lines(*events):
    return [json.dumps(e, ensure_ascii=False).encode() + b"\n" for e in events]


OUT = {"type": "stdout", "data": "grüße 🐢\n"}
ERR = {"type": "stderr", "data": "no\0"}
EXIT = {"type": "exit", "ok": True, "cwd": "/tmp", "result": {"exit_code": 3}}


class Streams(Both):
    def test_events_may_be_split_anywhere(self):
        whole = b"".join(lines(OUT, ERR, EXIT))
        for size in (1, 7, 10**6):
            async def f(c, s):
                m = await c.machine("m")
                st = m.stream("x")
                with self.assertRaises(snowglob.SnowglobError):
                    st.result
                got = [(o.type, o.data) async for o in st]
                self.assertEqual(got, [("stdout", OUT["data"]), ("stderr", ERR["data"])])
                self.assertEqual((st.result.exit_code, st.result.cwd), (3, "/tmp"))
                await c.health()
                self.assertEqual({r.conn for r in s.requests}, {1})
            self.both([created(), reply(chunks=[whole[i:i + size] for i in range(0, len(whole), size)])], f)

    def test_leaving_early_stops_the_command(self):
        head = reply(chunks=lines(OUT))[:-5]
        async def f(c, s):
            m = await c.machine("m")
            async with m.stream("x") as st:
                async for o in st:
                    self.assertEqual(o.data, OUT["data"])
                    break
            self.assertEqual(s.interrupts, 1)
        self.both([created(), [head, 5]], f)

    def test_a_finished_stream_does_not_interrupt(self):
        async def f(c, s):
            m = await c.machine("m")
            async with m.stream("x") as st:
                await st.wait()
            async with m.stream("x"):
                pass  # never started
            self.assertEqual((s.interrupts, len(s.requests)), (0, 2))
        self.both([created(), reply(chunks=lines(EXIT))], f)

    def test_an_ending_without_exit_is_an_error(self):
        async def f(c, s):
            m = await c.machine("m")
            for _ in range(2):
                with self.assertRaises(snowglob.TransportError):
                    await m.stream("x").wait()
        self.both([created(), reply(chunks=lines(OUT)), [reply(chunks=lines(OUT))[:-5], None]], f)

    def test_refusals(self):
        async def f(c, s):
            m = await c.machine("m")
            with self.assertRaises(snowglob.NotFound):
                await m.stream("x").wait()
            with self.assertRaisesRegex(snowglob.SnowglobError, "gone"):
                await m.stream("x").wait()
            self.assertEqual(s.interrupts, 0)
        self.both([created(), reply(404, {"ok": False, "error": "no"}),
                   reply(chunks=lines({"type": "exit", "ok": False, "error": "gone"}))], f)

    def test_silence_is_bounded_but_length_is_not(self):
        beat = b"1\r\n\n\r\n"
        head = reply(chunks=[])[:-5]
        async def f(c, s):
            m = await c.machine("m")
            await m.stream("x").wait()  # takes 0.6 s, twice the client's timeout
            with self.assertRaises(snowglob.RequestTimeout):
                await m.stream("x").wait()
            self.assertEqual(s.interrupts, 1)
        done = b"%x\r\n%s\r\n0\r\n\r\n" % (len(lines(EXIT)[0]), lines(EXIT)[0])
        self.both([created(), [head] + [beat, 0.1] * 6 + [done], [head, 5]], f, timeout=0.3)


class Cancelling(unittest.TestCase):
    def cancel(self, start, steps):
        with Scripted(*steps) as s:
            async def go():
                async with AsyncSnowglob(s.url) as c:
                    m = await c.machine("m")
                    t = asyncio.ensure_future(start(m))
                    while len(s.requests) < 2:
                        await asyncio.sleep(0.005)
                    t.cancel()
                    with self.assertRaises(asyncio.CancelledError):
                        await t
            asyncio.run(go())
            return s.interrupts

    def test_a_cancelled_exec_is_interrupted(self):
        self.assertEqual(self.cancel(lambda m: m.exec("x"), [created(), 5]), 1)

    def test_a_cancelled_stream_is_interrupted(self):
        self.assertEqual(self.cancel(lambda m: m.stream("x").wait(), [created(), [reply(chunks=[])[:-5], 5]]), 1)

    def test_wait_for(self):
        with Scripted(created(), 5) as s:
            async def go():
                async with AsyncSnowglob(s.url) as c:
                    m = await c.machine("m")
                    with self.assertRaises(asyncio.TimeoutError):
                        await asyncio.wait_for(m.exec("x"), 0.1)
            asyncio.run(go())
            self.assertEqual(s.interrupts, 1)

    def test_other_commands_of_the_machine_are_spared(self):
        with Scripted(created(), 5, [0.5, reply(body=result("mine"))]) as s:
            async def go():
                async with AsyncSnowglob(s.url) as c:
                    m = await c.machine("m")
                    a = asyncio.ensure_future(m.exec("a"))
                    while len(s.requests) < 2:
                        await asyncio.sleep(0.005)
                    b = asyncio.ensure_future(m.exec("b"))
                    await asyncio.sleep(0.05)
                    a.cancel()
                    self.assertEqual((await b).output, "mine")
            asyncio.run(go())
            self.assertEqual(s.interrupts, 0)

    def test_ctrl_c(self):
        with Scripted(created(), 5) as s, Snowglob(s.url) as c:
            m = c.machine("m")
            threading.Timer(0.1, os.kill, (os.getpid(), signal.SIGINT)).start()
            with self.assertRaises(KeyboardInterrupt):
                m.exec("x")
            self.assertEqual(s.interrupts, 1)


class Lifetimes(Both):
    def test_unnamed_machines_are_deleted_and_named_ones_stay(self):
        async def f(c, s):
            async with await c.machine():
                pass
            async with await c.machine("mine"):
                pass
            self.assertEqual([r.method for r in s.requests], ["POST", "DELETE", "POST"])
            self.assertRegex(s.requests[0].json["session_id"], r"^m-[0-9a-f]{16}$")
        self.both([created("auto"), reply(), created("mine")], f)

    def test_a_failing_clean_up_does_not_hide_the_error(self):
        async def f(c, s):
            with self.assertRaises(ZeroDivisionError):
                async with await c.machine():
                    1 / 0
        self.both([created(), OOPS], f, max_retries=0)

    def test_several_forks_are_one_request(self):
        # The server stores the machine once for each request, which is what takes the time.
        async def f(c, s):
            m = await c.machine("m")
            forks = await m.fork(3, branch="b")
            self.assertEqual([m.id for m in forks.machines], ["x-1", "x-2", "x-3"])
            # What people write first.
            self.assertEqual([m.id for m in forks] + [len(forks), forks[0].id], ["x-1", "x-2", "x-3", 3, "x-1"])
            sent = s.requests[1].json
            self.assertRegex(sent.pop("session_id"), r"^m-[0-9a-f]{16}$")
            self.assertEqual(sent, {"count": 3, "branch": "b"})
            await forks.close()
            self.assertEqual([r.method for r in s.requests], ["POST", "POST"] + ["DELETE"] * 3)
        three = [{"session_id": f"x-{i}", "template": "default", "created": True} for i in (1, 2, 3)]
        self.both([created(), reply(body={"ok": True, "sessions": three}), reply(), reply(), reply()], f)

    def test_the_network_is_asked_for_or_refused(self):
        rules = {"allow": [{"preset": "pypi"}]}

        async def f(c, s):
            m = await c.machine("m", network=rules)
            await m.fork(network=rules)
            self.assertEqual([r.json["network"] for r in s.requests if r.method == "POST"], [rules, rules])
        self.both([reply(body={"ok": True, "features": ["strict_fields"]}), created(), created("f")], f)

        # A server that ignores what it does not know would make a machine without network and say nothing.
        async def old(c, s):
            with self.assertRaises(snowglob.Unsupported):
                await c.machine("m", network=rules)
            self.assertNotIn("POST", [r.method for r in s.requests])
        self.both([reply(body={"ok": True})], old)

    def test_a_half_done_fork_leaves_nothing_behind(self):
        async def f(c, s):
            m = await c.machine("m")
            with self.assertRaises(snowglob.RateLimited):
                await m.fork(ids=["f1", "f2", "f3"])
            self.assertEqual([r.method + r.path[-3:] for r in s.requests[1:]], ["POSTork", "POSTork", "DELETE/f1"])
        self.both([created(), created("f1"), BUSY], f, max_retries=0)


if __name__ == "__main__":
    unittest.main()
