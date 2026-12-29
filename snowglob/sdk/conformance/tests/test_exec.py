import time

from .base import RESULT, Case


class Exec(Case):
    def test_reply(self):
        s = self.session()
        j = self.ok(s.post("exec", {"command": "echo hi"}))
        self.assertEqual((j["session_id"], j["cwd"], j["result"]["output"], j["result"]["exit_code"]), (s.id, "/work", "hi\n", 0))
        self.shape(j["result"], RESULT)
        self.assertGreater(j["result"]["exec_ns"], 0)
        self.assertGreater(j["result"]["icount"], 0)

    def test_exit_codes(self):
        s = self.session()
        for cmd, code in [("true", 0), ("false", 1), ("exit 255", 255), ("no-such-command-x", 127), ("sh -c 'kill -9 $$'", 137),
                          ("kill -9 $$", 137), ("if", 2)]:
            with self.subTest(cmd):
                s.exec(cmd, code)

    def test_output_has_stdout_and_stderr(self):
        r = self.session().exec("echo out; echo err >&2; exit 3", 3)
        self.assertCountEqual(r["output"].split(), ["out", "err"])

    def test_no_output(self):
        self.assertEqual(self.session().out("true"), "")

    def test_shell_syntax_and_quoting(self):
        s = self.session()
        self.assertEqual(s.out("echo 'a  b' \"c  d\" | tr a-z A-Z"), "A  B C  D\n")
        self.assertEqual(s.out("for i in 1 2 3\ndo\n  printf $i\ndone\n# comment"), "123")
        self.assertEqual(s.out("cat <<'E'\n$HOME `x` \\\nE\n"), "$HOME `x` \\\n")

    def test_directory_and_variables_persist(self):
        s = self.session()
        self.assertEqual(self.ok(s.post("exec", {"command": "cd /tmp && export K='v 1' && L=lost"}))["cwd"], "/tmp")
        self.assertEqual(s.out('pwd; echo "$K,$L"'), "/tmp\nv 1,\n")
        s.exec("unset K; cd /; exit 5", 5)
        self.assertEqual(s.out('pwd; echo "[$K]"'), "/\n[]\n")

    def test_variables_with_awkward_values_persist(self):
        s = self.session()
        s.exec("export Q=\"it's \\\"x\\\" \\$y\" N='a\nb' U=žluťoučký E=")
        self.assertEqual(s.out('printf "%s|%s|%s|%s" "$Q" "$N" "$U" "${E-unset}"'), 'it\'s "x" $y|a\nb|žluťoučký|')

    def test_env_of_one_call_does_not_stay(self):
        s = self.session(env={"A": "session"})
        self.assertEqual(s.out("echo $A$B", env={"A": "call", "B": "too"}), "calltoo\n")
        self.assertEqual(s.out("echo $A$B"), "session\n")

    def test_removed_directory(self):
        s = self.session()
        s.exec("mkdir d; cd d; rmdir ../d", None)
        self.ok(s.post("exec", {"command": "cd /work && echo back"}))
        self.assertEqual(s.out("pwd"), "/work\n")

    def test_unicode(self):
        s = self.session()
        text = "héllo ✓ 漢字 🦀 \u202e \u0000".replace("\u0000", "")
        self.assertEqual(s.out(f"printf %s '{text}'"), text)

    def test_output_that_is_not_text(self):
        s = self.session()
        self.assertEqual(s.out(r"printf 'a\377\376b'"), "a\ufffd\ufffdb")
        self.assertEqual(s.out(r"printf 'a\000b\033[1m\177'"), "a\0b\x1b[1m\x7f")

    def test_large_output_arrives_whole(self):
        r = self.session().exec("head -c 5000000 /dev/zero | tr '\\0' x", timeout_ms=60_000)
        self.assertEqual(len(r["output"]), 5_000_000)
        self.assertEqual(set(r["output"]), {"x"})

    def test_excessive_output_does_not_break_the_command(self):
        r = self.session().exec("head -c 20000000 /dev/zero | tr '\\0' x; echo done > f; exit 4", 4, timeout_ms=60_000)
        self.assertGreaterEqual(len(r["output"]), 1_000_000)

    def test_long_command(self):
        n = 100_000
        self.assertEqual(self.session().out(f": {'x' * n}; echo ok"), "ok\n")

    def test_stdin_is_empty(self):
        self.assertEqual(self.session().out("cat; echo end", timeout_ms=5000), "end\n")

    def test_background_process_does_not_hold_the_reply(self):
        s = self.session()
        t = time.monotonic()
        self.assertEqual(s.out("sleep 20 & echo started"), "started\n")
        self.assertLess(time.monotonic() - t, 8)

    def test_background_process_keeps_running(self):
        s = self.session()
        s.exec("(sleep 1; echo late > /work/f) >/dev/null 2>&1 &")
        self.eventually(lambda: s.get("f").raw == b"late\n", "the background process writes its file")

    def test_timeout(self):
        s = self.session()
        t = time.monotonic()
        r = s.post("exec", {"command": "echo part; sleep 30; echo never", "timeout_ms": 700})
        self.assertLess(time.monotonic() - t, 10)
        self.assertEqual(r.status, 200)
        j = r.json
        self.assertIs(j["ok"], False)
        self.assertTrue(j["error"])
        self.shape(j["result"], RESULT)
        self.assertEqual((j["result"]["exit_code"], j["result"]["output"]), (124, "part\n"))
        self.assertEqual(s.out("echo alive"), "alive\n")

    def test_timeout_of_a_busy_loop(self):
        s = self.session()
        r = s.post("exec", {"command": "while :; do :; done", "timeout_ms": 500})
        self.assertEqual((r.status, r.json["ok"], r.json["result"]["exit_code"]), (200, False, 124))
        self.assertEqual(s.out("echo alive"), "alive\n")

    def test_bad_arguments(self):
        s = self.session()
        for b in [{}, {"command": ""}, {"command": None}, {"command": 5}, {"command": ["ls"]}, {"command": "a\0b"},
                  {"command": "true", "timeout_ms": 0}, {"command": "true", "timeout_ms": -5},
                  {"command": "true", "timeout_ms": "10"}, {"command": "true", "timeout_ms": 1.5},
                  {"command": "true", "timeout_ms": True}, {"command": "true", "env": {"A": 1}}, {"command": "true", "env": "A=1"}]:
            for op in ("exec", "exec/stream"):
                with self.subTest(op=op, body=b):
                    self.refused(s.post(op, b), 400)
        self.refused(s.post("exec", b"{not json"), 400)
        self.assertEqual(s.status()["checkpoints"], 0, "refused requests must not become undo steps")

    def test_walking_proc_ends(self):
        """Linux has no `task` below /proc/PID/task/TID; with it, `find /` would never finish."""
        self.assertEqual(self.session().out("for t in /proc/$$/task/*/task; do [ -e $t ] && echo $t; done; true"), "")

    def test_interrupt(self):
        s = self.session()
        l = s.later("sleep 30; echo not reached", timeout_ms=60_000)
        t = time.monotonic()
        self.assertIs(self.ok(s.post("interrupt"))["interrupted"], True)
        j = self.ok(l.get(5))
        self.assertLess(time.monotonic() - t, 1.8, "SIGINT should have been enough")
        self.assertEqual(j["result"]["exit_code"], 130)
        self.assertNotIn("not reached", j["result"]["output"])
        self.assertEqual(s.out("echo alive"), "alive\n")

    def test_interrupt_of_a_stubborn_command(self):
        s = self.session()
        l = s.later("trap '' INT; while :; do sleep 0.1; done", timeout_ms=60_000)
        self.ok(s.post("interrupt"))
        self.assertNotEqual(l.get(10).json["result"]["exit_code"], 0)

    def test_interrupt_without_a_command(self):
        self.assertIs(self.ok(self.session().post("interrupt"))["interrupted"], False)

    def test_status_answers_during_a_command(self):
        s = self.session()
        l = s.later("sleep 1; echo x")
        t = time.monotonic()
        self.assertEqual(s.status()["mode"], "running")
        self.assertLess(time.monotonic() - t, 0.5)
        self.assertEqual(l.get().json["result"]["output"], "x\n")
