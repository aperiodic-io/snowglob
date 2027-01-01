"""What an agent does with the tools, over stdio."""
import re
import unittest

import subprocess

from harness import TODAY, Case, Postgres, undo


class Tools(Case):
    def setUp(self):
        self.a = self.stdio().start()

    def test_run(self):
        a = self.a
        t = a.call("run", command="echo out; echo err >&2; exit 3")
        self.assertRegex(t, r"^\[exit 3 after [\d.]+ m?s; undo: #\w+\]\nout\nerr$")
        self.assertIn("(no output)", a.call("run", command="true"))
        self.assertIn("now in /work/d", a.call("run", command="mkdir d && cd d && export X=1"))
        self.assertEqual(a.run("echo $X; pwd"), "1\n/work/d")
        self.assertIn("a program was not found", a.call("run", command="nonesuch"))
        self.assertIn("empty", a.fails("run", command=" \n"))

    def test_timeout(self):
        t = self.a.fails("run", command="echo begun; sleep 30", timeout_s=1)
        self.assertRegex(t, r"^\[stopped after 1\.\d s; undo: #\w+\]\nStopped after 1 s;")
        self.assertIn("raise timeout_s", t)
        self.assertTrue(t.endswith("\nbegun"))

    def test_long_output(self):
        a = self.a
        t = a.call("run", command="seq 1 20000; echo the end")
        self.assertLess(len(t), 9000)
        self.assertIn("\n1\n2\n", t)
        self.assertTrue(t.endswith("the end"))
        path, offset = re.search(r'read_file path="(out:\w+)" offset=(\d+)', t).groups()
        self.assertIn("left out", t)
        page = a.call("read_file", path=path, offset=int(offset))
        self.assertIn(f"next: offset={int(offset) + 400}]\n{offset}\n", page)
        self.assertIn("the end]", a.call("read_file", path=path, offset=20001))
        self.assertIn("only 20,001 lines", a.call("read_file", path=path, offset=30000))
        # the notes about the output come before it
        self.assertLess(t.index("Shown:"), t.index("\n1\n"))
        self.assertIn("no longer kept", a.fails("read_file", path="out:000000"))

    def test_output_is_cleaned(self):
        t = self.a.run(r"printf '\033[31mred\033[0m\n10%%\r50%%\r100%%\ntab\there\001\n'")
        self.assertEqual(t, "red\n100%\ntab\there")

    def test_one_long_line(self):
        t = self.a.call("run", command="head -c 100000 /dev/zero | tr '\\0' x")
        self.assertLess(len(t), 3000)
        self.assertIn("[+98000 characters]", t)

    def test_files(self):
        a = self.a
        self.assertRegex(a.call("write_file", path="src/a.py", content="x = 1\ny = 2\n"), r"^\[wrote /work/src/a.py, 2 lines; undo: #\w+\]$")
        self.assertEqual(a.call("read_file", path="/work/src/a.py"), "[/work/src/a.py, 2 lines]\nx = 1\ny = 2")
        t = a.call("write_file", path="src/a.py", content="y = 3", replaces="y = 2")
        self.assertIn("changed at line 2", t)
        self.assertEqual(a.run("cat src/a.py"), "x = 1\ny = 3")
        a.call("rewind", to=undo(t))
        self.assertEqual(a.run("cat src/a.py"), "x = 1\ny = 2")
        a.run("seq 1 1000 > n; : > empty")
        self.assertIn("[/work/n, lines 11-15 of 1000; next: offset=16]\n11\n", a.call("read_file", path="n", offset="11", limit=5))
        self.assertIn("empty", a.call("read_file", path="empty"))

    def test_edit_errors(self):
        a = self.a
        a.call("write_file", path="a", content="if x:\n\tgo()\nend\nend\n")
        steps = a.call("rewind").count("#")
        self.assertIn("occurs 2 times in /work/a (lines 3, 4)", a.fails("write_file", path="a", content="", replaces="end"))
        self.assertIn("different spaces", a.fails("write_file", path="a", content="", replaces="if x:\n    go()"))
        self.assertIn("Read the file again", a.fails("write_file", path="a", content="", replaces="nope"))
        a.call("write_file", path="w", content="a\r\nb\r\n")
        self.assertIn("Windows", a.fails("write_file", path="w", content="", replaces="a\nb"))
        self.assertEqual(a.call("rewind").count("#"), steps + 1)

    def test_paths_are_relative_to_the_current_directory(self):
        a = self.a
        a.run("mkdir -p p/q; echo here > p/f; cd p/q")
        self.assertEqual(a.call("read_file", path="../f"), "[/work/p/f, 1 line]\nhere")
        a.call("write_file", path="g", content="x")
        a.call("branch", names=["b"])
        a.run("cd /tmp", branch="main")
        self.assertEqual(a.call("read_file", path="g", branch="b"), "[/work/p/q/g, 1 line]\nx")
        self.assertIn("/tmp/g is outside /work", a.fails("read_file", path="g", branch="main"))

    def test_file_errors(self):
        a = self.a
        a.run("mkdir d; head -c 2000000 /dev/zero > big; printf '\\000\\001' > bin; printf '\\377abc' > latin")
        for path, words in {"nothing": "does not exist", "session.py": "does not exist", "d": "ls -la", "big": "larger than 1 MiB",
                            "bin": "binary", "latin": "UTF-8", "/etc/passwd": "outside /work", "../x": "/x is outside /work",
                            "d/": "not a file", "": "not a file"}.items():
            self.assertIn(words, a.fails("read_file", path=path), path)
        self.assertIn("ls -la", a.fails("write_file", path="d", content="x"))
        self.assertIn("outside /work", a.fails("write_file", path="/etc/x", content="x"))
        self.assertIn("1 MiB", a.fails("write_file", path="x", content="x" * (1 << 20) + "y"))
        a.call("write_file", path="ok", content="x")
        self.assertIn("before writing ok", a.call("rewind"))

    def test_rewind(self):
        a = self.a
        a.run("echo 1 > f")
        two = undo(a.call("run", command="echo 2 > f; export V=2; mkdir s; cd s"))
        a.run("echo 3 > /work/f")
        self.assertIn("2 steps taken back", a.call("rewind", to=two))
        self.assertEqual(a.run("cat f; echo [$V]; pwd"), "1\n[]\n/work")
        self.assertIn("back at checkpoint 'before-rewind'", a.call("rewind", to="before-rewind"))
        self.assertEqual(a.run("cat /work/f; echo [$V]; pwd"), "3\n[2]\n/work/s")
        a.call("rewind", to="before-rewind-2")
        self.assertEqual(a.run("cat /work/f"), "1")
        self.assertIn("no checkpoint '#zzzz'", a.fails("rewind", to="#zzzz"))
        a.call("rewind", to="start")
        self.assertEqual(a.run("ls"), "(no output)")

    def test_rewind_accepts_id_without_hash(self):
        self.a.call("rewind", to=undo(self.a.call("run", command="echo 1 > f")).lstrip("#"))
        self.assertEqual(self.a.run("ls"), "(no output)")

    def test_checkpoints(self):
        a = self.a
        a.run("echo 1 > f")
        self.assertIn('"tests pass" made', a.call("checkpoint", name="tests pass"))
        a.run("echo 2 > f")
        t = a.call("rewind")
        self.assertRegex(t, r"latest first:\n  #\w+  before `echo 2 > f`, \d s ago\n  #\w+  before `echo 1")
        self.assertIn("  tests pass\n", t + "\n")
        self.assertIn("  start\n", t + "\n")
        a.call("rewind", to="tests pass")
        self.assertEqual(a.run("cat f"), "1")
        self.assertIn("moved to", a.call("checkpoint", name="tests pass"))
        self.assertIn("not valid", a.fails("checkpoint", name="#k7q2"))

    def test_more_steps_than_history(self):
        a = self.a
        first = undo(a.call("run", command="echo x > f0"))
        ids = [undo(a.call("run", command=f"echo x > f{i}")) for i in range(1, 70)]
        self.assertIn("44 older ones", a.call("rewind"))
        self.assertIn("no checkpoint", a.fails("rewind", to=first))
        a.call("rewind", to=ids[-64])
        self.assertEqual(a.run("ls | wc -l").strip(), "6")

    def test_named_checkpoints_run_out(self):
        a = self.a
        for i in range(59):
            a.call("checkpoint", name=f"n{i}")
        self.assertIn("the most possible", a.fails("checkpoint", name="one more"))
        a.call("checkpoint", name="n3")
        a.call("rewind", to="n4")

    def test_restart_of_the_mcp_server(self):
        a = self.a
        old = undo(a.call("run", command="echo 1 > f"))
        a.run("echo 2 > f")
        b = self.stdio()
        b.machine = a.machine
        if not TODAY:  # the ids are the server's
            self.assertRegex(b.call("rewind"), "before `echo 2 > f`.*\n.*before `echo 1 > f`")
            b.call("rewind", to=old)
            self.assertEqual(b.run("ls"), "(no output)")
            return
        self.assertIn("no checkpoint", b.fails("rewind", to=old))
        ids = re.findall(r"(#\w+)  before an earlier step", b.call("rewind"))
        self.assertEqual(len(ids), 2)
        b.call("rewind", to=ids[1])
        self.assertEqual(b.run("ls"), "(no output)")

    @unittest.skipIf(TODAY, "needs ids for checkpoints")
    def test_two_mcp_servers_for_one_machine(self):
        a, b = self.a, self.stdio()
        b.machine = a.machine
        ids = [undo(x.call("run", command=f"echo {i} >> f")) for i, x in enumerate((a, b, a, b))]
        ids.append(undo(b.call("write_file", path="f", content="x")))
        a.call("rewind", to=ids[3])
        self.assertEqual(b.run("cat f"), "0\n1\n2")
        b.call("rewind", to=ids[1])
        self.assertEqual(a.run("cat f"), "0")

    @unittest.skipIf(TODAY, "needs a server that knows")
    def test_programs_that_repeat_random_numbers(self):
        a = self.a
        self.assertNotIn("random", a.call("branch", names=["a"]))
        # Known to the fake server by the name of this file.
        a.run("touch deno", branch="main")
        self.assertRegex(a.call("branch", names=["b"], from_="main"), "deno .*same random numbers.*start it again")
        a.call("checkpoint", name="c", branch="main")
        a.run("true", branch="main")
        self.assertRegex(a.call("rewind", to="c", branch="main"), "deno .*same random numbers")
        strict = self.stdio("--fresh").start()
        strict.run("touch deno")
        self.assertRegex(strict.fails("branch", names=["b"]), "deno.*[Ss]top it.*Nothing was done")
        self.assertIn("Branches: main.", strict.call("branch"))

    def test_branches(self):
        a = self.a
        first = undo(a.call("run", command="echo 1 > f"))
        t = a.call("branch", names=["fix-a", "fix-b"])
        self.assertIn(f'rewind to="{"start" if TODAY else "branched"}" returns to this moment', t)
        self.assertIn("There are now 3 branches: main, fix-a, fix-b", t)
        self.assertIn("Say which one", a.fails("run", command="ls"))
        self.assertIn("exists already", a.fails("branch", names=["fix-a"], from_="main"))
        self.assertIn("no branch 'fix-c'. Branches: main, fix-a", a.fails("run", command="ls", branch="fix-c"))
        self.assertIn("on fix-a; undo", a.call("run", command="echo 2 > f; echo n > new", branch="fix-a"))
        a.run("ln -s f l; mkdir node_modules; echo x > node_modules/x", branch="fix-b")
        t = a.call("compare", a="fix-b", b="fix-a")
        self.assertIn("Files: 3 differences below /work", t)
        self.assertIn("  changed: /work/f\n  only in fix-b: /work/l\n  only in fix-a: /work/new", t)
        self.assertIn("--- fix-b:/work/f\n+++ fix-a:/work/f\n@@ -1 +1 @@\n-1\n+2", t)
        self.assertNotIn("b/work/new", t)
        self.assertNotIn("Database", t)
        self.assertIn("no differences below /work/f", a.call("compare", a="main", b="fix-b", path="f"))
        self.assertIn("same branch", a.fails("compare", a="main", b="main"))
        # looking leaves no trace
        self.assertIn("latest first:\n  none", a.call("rewind", branch="main").replace("  #", "  none", 1)[:200])
        self.assertEqual(len([s for s in self.sessions() if "._" in s]), 0)
        self.assertEqual(a.call("keep", branch="fix-a"), "[kept fix-a, deleted main, fix-b]")
        self.assertEqual(a.run("cat f"), "2")
        self.assertIn("Branches: fix-a.", a.call("branch"))
        a.call("rewind", to="start" if TODAY else "branched")
        self.assertEqual(a.run("cat f"), "1")
        if not TODAY:  # back to before there were branches
            a.call("rewind", to=first)
            self.assertEqual(a.run("ls"), "(no output)")
        self.assertIn("no other branch", a.call("keep", branch="fix-a"))

    def test_several_branches_at_once(self):
        a = self.a
        a.call("write_file", path="f", content="one\ntwo\n")
        a.call("branch", names=["x", "y"])
        t = a.call("write_file", path="f", replaces="two", content="2", branches=["x", "y"])
        self.assertRegex(t, r"^\[wrote /work/f, 2 lines, changed at line 2 on x; undo: #\w+\]\n\n\[wrote .* on y; undo: #\w+\]$")
        a.run("echo only >> f", branch="y")
        t = a.call("run", command="cat f; seq 1 100", branches=["main", "x", "y"])
        self.assertIn("two", t.split("\n\n")[0])
        self.assertIn("only", t.split("\n\n")[2])
        self.assertIn("(the same as on main)", a.call("run", command="seq 1 100", branches=["main", "x"]))
        # one can fail and the others not
        t = a.fails("write_file", path="f", replaces="only", content="-", branches=["x", "y"])
        self.assertRegex(t, r"^\[failed on x\]\nThe text in `replaces` does not occur(.|\n)*\n\n\[wrote /work/f")
        self.assertIn("Give either", a.fails("run", command="ls", branch="x", branches=["y"]))
        self.assertIn("no branch 'z'", a.fails("run", command="touch no", branches=["x", "z"]))
        self.assertNotIn("no\n", a.run("ls", branch="x") + "\n")

    def test_pipes_do_not_hide_failures(self):
        a = self.a
        t = a.call("run", command="(echo no) | cat | tail -1")
        self.assertNotIn("Hidden", t)
        t = a.call("run", command="sh -c 'echo a; exit 3' | tail -3 && echo committed")
        self.assertRegex(t, r"^\[exit 0 .*\]\nHidden by a pipe: `sh -c 'echo a; exit 3'` ended with exit 3\. The exit code above is "
                            r"not from it, but from `tail -3` or what came later\.\na\ncommitted$")
        for ok in ("grep x /dev/null | wc -l", "yes | head -1", "echo 'a | b' | cat", "false | false"):
            self.assertNotIn("Hidden", a.call("run", command=ok))

    def test_compare_long(self):
        a = self.a
        a.call("branch", names=["b"])
        a.run("seq 5000 | sed s/^/b/ > long; for i in $(seq 150); do echo > f$i; done", branch="b")
        a.run("seq 5000 > long", branch="main")
        t = a.call("compare", a="main", b="b")
        self.assertLess(len(t), 13_000)
        self.assertIn("and 51 more", t)
        path, offset = re.search(r'path="(out:\w+)" offset=(\d+)', t).groups()
        self.assertIn("-", a.call("read_file", path=path, offset=int(offset)))

    def test_too_many_branches(self):
        a = self.a
        a.call("branch", names=[f"b{i}" for i in range(15)])
        self.assertIn("Use keep", a.fails("branch", names=["c"], from_="main"))
        a.call("keep", branch="b3")

    def test_arguments(self):
        a = self.a
        self.assertIn("no argument `cmd`. This tool takes: machine, command, timeout_s, branch, branches. Nothing was done.",
                      a.fails("run", cmd="ls"))
        self.assertIn("`command` is missing", a.fails("run"))
        self.assertIn("whole number from 1 to 600", a.fails("run", command="ls", timeout_s=0))
        self.assertIn("whole number", a.fails("run", command="ls", timeout_s=True))
        self.assertIn("must be text", a.fails("run", command=["ls"]))
        self.assertIn("zero byte", a.fails("run", command="a\0b"))
        self.assertIn("lower-case", a.fails("branch", names=["A.b"]))
        self.assertIn("list of 1 to 15", a.fails("branch", names=["a", "a"]))
        self.assertIn("(no output)", a.call("run", command="true", timeout_s="5", branch=None))
        a.machine = None
        self.assertIn("Call start to get one", a.fails("run", command="ls"))

    def test_odd_text(self):
        a = self.a
        s = "naïve 日本 🎉 'q' \"d\" $x `y` \\ \u2028"
        a.call("write_file", path="ü n.txt", content=s)
        self.assertTrue(a.call("read_file", path="ü n.txt").endswith(s))
        a.call("write_file", path="s", content="\ud800")
        a.call("branch", names=["b"])
        a.run("echo x >> 'ü n.txt'", branch="b")
        self.assertIn("+", a.call("compare", a="main", b="b"))


class Pipelines(unittest.TestCase):
    def test_reporting_changes_nothing(self):
        from snowglob_mcp.shell import Pipes
        done = 0
        for c in PIPELINES.strip().splitlines():
            c = c.replace("\\n", "\n")
            p = Pipes(c)
            done += p.command != c
            r = [subprocess.run(["sh", "-c", x], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) for x in (c, p.command)]
            self.assertEqual((r[0].returncode, r[0].stdout), (r[1].returncode, p.read(r[1].stdout)[0]), c)
        self.assertEqual(done, 18)


PIPELINES = r"""
echo a | cat
echo a | cat | cat | wc -c
false | cat || echo no
false | cat && echo yes; echo "$?"
echo "a | b" | tr '|' '&'
echo 'it' "is \"quoted|\"" | cat
echo a\|b | cat
echo a |\n cat &&\n echo b
x=1 sh -c 'echo $x; exit 4' | cat; echo $?
echo err >&2 | cat
ls /nonesuch 2>&1 | wc -l
sh -c 'echo out; echo err >&2' 2>/dev/null | cat
printf 'b\na\n' | sort | head -1; echo done
echo $HOME$$x | wc -l
cd / | cat; test "$PWD" != /; echo $?
echo a#b | cat
true | false; echo $?
echo $(echo a | cat)
(echo a; false) | cat
if true; then echo a | cat; fi
cat <<X | wc -l\na | b\nX
echo a & wait | cat
echo a # b | cat
echo "$(false | cat)" | cat
echo a || echo b
for i in 1 2; do echo $i | cat; done
echo a | | cat
echo a |
echo 'open | cat
"""


@unittest.skipUnless(Postgres.BIN, "needs a local Postgres (/usr/lib/postgresql/*/bin)")
class Sql(Case):
    @classmethod
    def setUpClass(cls):
        super().setUpClass()
        cls.pg = Postgres()
        cls.addClassCleanup(cls.pg.close)

    def setUp(self):
        self.a = self.stdio().start()
        self.a.run(f"export PGHOST={self.pg.dir}")

    def test_query(self):
        a = self.a
        self.assertIn("CREATE TABLE", a.call("sql", query="CREATE TABLE t (id int primary key, name text)"))
        self.assertIn("INSERT 0 2", a.call("sql", query="INSERT INTO t VALUES (1, 'it''s'), (2, NULL)"))
        t = a.call("sql", query="SELECT * FROM t ORDER BY id")
        self.assertRegex(t, r"^\[ok after [\d.]+ m?s; undo: #\w+\]\nid,name\n1,it's\n2,NULL$")
        self.assertRegex(a.call("sql", query="SELECT * FROM t WHERE id = 9"), r"^\[0 rows after .*\nid,name$")
        self.assertIn("\nid,integer,,not null,", a.call("sql", query=r"\d t"))
        t = a.fails("sql", query="INSERT INTO t VALUES (3, 'c'); SELEC 1")
        self.assertIn('syntax error at or near "SELEC"', t)
        self.assertNotIn("3,c", a.call("sql", query="TABLE t"))
        self.assertIn("before sql `INSERT INTO t VALUES (3, 'c'); SELEC 1`", a.call("rewind"))
        self.assertIn("read_file", a.call("sql", query="SELECT generate_series(1, 9999)"))
        self.assertIn("raise", a.fails("sql", query="SELECT pg_sleep(20)", timeout_s=1).lower())
        self.assertEqual(a.run("echo [$PGPASSWORD$PGOPTIONS]"), "[]")
        a.call("sql", query="DROP TABLE t")

    def test_errors(self):
        a = self.a
        self.assertIn('database "nope" does not exist', a.fails("sql", query="SELECT 1", database="nope"))
        a.run("export PGHOST=/nowhere")
        self.assertIn("could not be reached", a.fails("sql", query="SELECT 1"))
        a.run("mkdir bin; ln -s $(command -v env) $(command -v sh) bin; export PATH=/work/bin")
        self.assertIn("has no psql", a.fails("sql", query="SELECT 1"))

    def test_compare(self):
        a = self.a
        seed = "CREATE TABLE u (id int, name text); INSERT INTO u SELECT i, 'n' FROM generate_series(1, 5) i; CREATE TABLE \"O'x\" (a int)"
        for db in ("one", "two"):
            a.call("sql", query=f"CREATE DATABASE {db}")
            a.call("sql", query=seed, database=db)
        a.call("branch", names=["b"])
        for db, br in (("one", "main"), ("two", "b")):
            a.run(f"export PGDATABASE={db}", branch=br)
        self.assertIn("Database: no differences", a.call("compare", a="main", b="b"))
        a.call("sql", query="ALTER TABLE u ADD age int NOT NULL DEFAULT 1; CREATE INDEX ui ON u (name); CREATE TABLE v (x int); "
                            "INSERT INTO \"O'x\" VALUES (1)", branch="b")
        t = a.call("compare", a="main", b="b")
        for line in ["+table public.u: age integer not null default 1", "+index CREATE INDEX ui ON public.u USING btree (name)",
                     "+table public.v: x integer", "rows public.u: 5 in both, but with different contents",
                     "rows public.v: only in b, 0", "rows public.\"O'x\": 0 in main, 1 in b"]:
            self.assertIn(line, t)


if __name__ == "__main__":
    unittest.main()
