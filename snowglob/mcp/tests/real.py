#!/usr/bin/env python3
"""A short scripted session against a real snowglob server: SNOWGLOB_URL=... SNOWGLOB_API_KEY=... tests/real.py [snowglob-mcp options]

Checks what the fake server cannot do, above all processes that survive rewind and branch. With a session that runs
Postgres (--from NAME) it also branches the database. Deletes nothing: the machine expires like any other."""
import os
import re
import sys
import time

from harness import Stdio, undo

COUNT = "sh -c 'i=0; while :; do i=$((i+1)); echo $i >/work/n; sleep 0.1; done' >/dev/null 2>&1 & echo $! >/work/pid"
ALIVE = "a=$(cat /work/n); sleep 1; [ $(cat /work/n) -gt $a ] && echo alive || echo gone"


def step(what, got, want):
    ok = re.search(want, got, re.S) is not None
    print(f"{'ok  ' if ok else 'FAIL'} {what}" + ("" if ok else f": {got[:600]!r}"), flush=True)
    failed.append(what) if not ok else None


failed = []
a = Stdio(os.environ["SNOWGLOB_URL"], os.environ["SNOWGLOB_API_KEY"], *sys.argv[1:]).start()


def do(tool, /, **args):
    t0 = time.monotonic()
    text, _ = a.attempt(tool, **args)
    print(f"     {1000 * (time.monotonic() - t0):6.1f} ms {tool}", flush=True)
    return text


step("exit code and both streams", do("run", command="echo out; echo err >&2; exit 3"), r"^\[exit 3 .*(out\nerr|err\nout)")
step("directory and variables", do("run", command="mkdir -p d; cd d; export X=1") + do("run", command="echo $X; pwd"), "1\n/work/d")
do("run", command="cd /work; " + COUNT)
kill = do("run", command="kill $(cat /work/pid); sleep 0.2; " + ALIVE)
step("process killed", kill, "gone")
do("rewind", to=undo(kill))
step("rewind brings the process back", do("run", command=ALIVE), "alive")
step("rewind of the rewind", do("rewind", to="before-rewind") + do("run", command=ALIVE), "gone")
do("rewind", to="before-rewind-2")
step("write and edit", do("write_file", path="f.txt", content="one\ntwo\n") + do("write_file", path="f.txt", content="2", replaces="two"), "line 2")
if "--from" in sys.argv:
    do("run", command="psql -U postgres -At -c 'SELECT pg_sleep(2)' -c 'SELECT 6*7' >query 2>&1 &\nsleep 0.5")
step("branches", do("branch", names=["left", "right"]), "3 branches")
step("processes go on in a branch", do("run", command=ALIVE, branch="left"), "alive")
do("run", command="kill $(cat pid); echo left >f.txt; ln -s f.txt link", branch="left")
step("branches are apart", do("run", command=ALIVE + "; cat f.txt", branch="right"), "alive\none\n2")
step("compare", do("compare", a="right", b="left", path="f.txt"), r"changed: /work/f.txt.*-one.*\+left")
step("compare finds links", do("compare", a="right", b="left"), "only in left: /work/link")
step("long output", do("run", command="seq 1 20000", branch="left"), "offset=")
step("time limit", do("run", command="echo begun; sleep 20", timeout_s=1, branch="left"), r"^\[stopped after 1.*begun")
step("binary file", do("run", command="head -c 100 /dev/urandom >b; printf '\\000' >>b", branch="left") + do("read_file", path="b", branch="left"), "binary")
if "--from" in sys.argv:
    step("a query that was running goes on in both", "".join(do("run", command="sleep 1; cat query", branch=b) for b in ("main", "right")), "42.*42")
    seed = "CREATE TABLE mcp_t (id int); INSERT INTO mcp_t SELECT generate_series(1, 5)"
    step("sql", do("sql", query=seed, branch="left"), "INSERT 0 5")
    step("the other branch has no such table", do("sql", query="TABLE mcp_t", branch="right"), "does not exist")
    step("compare databases", do("compare", a="right", b="left"), "table public.mcp_t: id integer.*rows public.mcp_t: only in left, 5")
    gone = do("sql", query="DROP TABLE mcp_t", branch="left")
    do("rewind", to=undo(gone), branch="left")
    step("rewind brings the table back", do("sql", query="SELECT count(*) FROM mcp_t", branch="left"), "count\n5")
step("keep", do("keep", branch="left") + do("run", command="cat f.txt"), "deleted main, right.*left")
a.close()
print(f"{len(failed)} failed" if failed else "all passed")
sys.exit(bool(failed))
