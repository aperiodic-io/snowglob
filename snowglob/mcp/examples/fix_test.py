#!/usr/bin/env python3
"""What a coding agent does with snowglob-mcp: find out why a test fails, try two fixes in branches, compare, keep one.

    SNOWGLOB_URL=... SNOWGLOB_API_KEY=... examples/fix_test.py --wheels DIR [--quiet]

The calls are scripted, so no model is needed. Each one is printed with its result and the time it took, seen from
the client. It needs a real server.

First comes the operator's part, done once with the SDK: a machine with git, pytest and a repository, which every
agent then gets a copy of (`snowglob-mcp --from`). Machines have no network, so pytest comes from DIR, filled with
`pip download -d DIR pytest`.
"""
import argparse
import itertools
import json
import os
import re
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parents[1] / "sdk/python/src"))
from snowglob import Snowglob  # noqa: E402

IMAGE = "python:3.12-trixie"  # has git
PREPARED = "mcp-example-repo"

SPLIT = '''"""Split a bill between people. Amounts are in cents."""


def split(total: int, people: int) -> list[int]:
    """Shares for each person."""
    if people < 1:
        raise ValueError("nobody to pay")
    share = round(total / people)
    return [share] * people


def receipt(total: int, names: list[str]) -> str:
    shares = split(total, len(names))
    return "\\n".join(f"{n}: {s / 100:.2f}" for n, s in zip(names, shares))
'''
TESTS = '''import pytest

from bill import receipt, split


def test_even():
    assert split(900, 3) == [300, 300, 300]


def test_nothing_is_lost():
    assert sum(split(1000, 3)) == 1000


def test_receipt():
    assert receipt(500, ["Ann", "Bo"]) == "Ann: 2.50\\nBo: 2.50"


def test_nobody():
    with pytest.raises(ValueError):
        split(100, 0)
'''


def prepare(snowglob: Snowglob, wheels: Path) -> None:
    """The operator's part."""
    if any(m.session_id == PREPARED for m in snowglob.machines(prefix=PREPARED)):
        return
    snowglob.build_template("mcp-example", IMAGE, size_mib=4096)
    m = snowglob.machine(PREPARED, template="mcp-example", env={"HOME": "/root"})  # git wants one, and images set none
    try:
        for w in sorted(wheels.glob("*.whl")):
            data = w.read_bytes()
            for i in range(0, len(data), 1 << 20):  # a write can have 1 MiB
                m.write(f"wheels/{w.name}.{i >> 20:03}", data[i:i + (1 << 20)])
        m.exec("cd /work/wheels && for f in *.000; do cat ${f%.000}.* >/tmp/${f%.000}; done && "
               "pip install --no-index --root-user-action=ignore /tmp/*.whl && rm -r /work/wheels /tmp/*.whl", timeout=300, check=True)
        m.write("bill/bill.py", SPLIT)
        m.write("bill/test_bill.py", TESTS)
        m.write("bill/.gitignore", "__pycache__/\n.pytest_cache/\n")
        m.exec("cd /work/bill && git config --global user.name Agent && git config --global user.email agent@example.com && "
               "git init -qb main && git add . && git commit -qm 'Split bills'", check=True, timeout=60)
    except BaseException:
        m.delete()
        raise


class Client:
    """The least an MCP client needs over stdio, protocol revision 2026-07-28."""

    def __init__(self, *args: str) -> None:
        self.p = subprocess.Popen([str(HERE.parent / "snowglob-mcp"), "stdio", *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.ids, self.replies, self.arrived = itertools.count(1), {}, threading.Condition()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self) -> None:
        for line in self.p.stdout:
            m = json.loads(line)
            with self.arrived:
                self.replies[m.get("id")] = m
                self.arrived.notify_all()

    def request(self, method: str, params: dict) -> dict:
        p = "io.modelcontextprotocol/"
        meta = {p + "protocolVersion": "2026-07-28", p + "clientInfo": {"name": "example", "version": "0"}, p + "clientCapabilities": {}}
        with self.arrived:
            id = next(self.ids)
            self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": {**params, "_meta": meta}}).encode() + b"\n")
            self.p.stdin.flush()
            if not self.arrived.wait_for(lambda: id in self.replies, 120):
                raise TimeoutError(method)
            m = self.replies.pop(id)
        if "error" in m:
            raise RuntimeError(m["error"]["message"])
        return m["result"]

    def close(self) -> None:
        self.p.stdin.close()
        self.p.wait(10)


a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
a.add_argument("--wheels", type=Path, required=True)
a.add_argument("--quiet", action="store_true", help="print times only")
o = a.parse_args()
with Snowglob(timeout=300) as snowglob:
    t = time.monotonic()
    prepare(snowglob, o.wheels)
    print(f"prepared {PREPARED} in {time.monotonic() - t:.1f} s\n")

agent = Client("--from", PREPARED)
machine = ""
table, size = [], 0


def call(name: str, /, **args: object) -> str:
    global size
    args = {k.rstrip("_"): v for k, v in args.items()}
    t = time.monotonic()
    r = agent.request("tools/call", {"name": name, "arguments": {**({"machine": machine} if machine else {}), **args}})
    ms = 1000 * (time.monotonic() - t)
    text = r["content"][0]["text"]
    size += len(text) + len(json.dumps(args))
    what = f"{name} {json.dumps(args, ensure_ascii=False)}"
    table.append((ms, what))
    if not o.quiet:
        print(f"> {what}\n{text}\n({ms:.0f} ms)\n")
    if r["isError"]:
        raise SystemExit(f"{name} failed: {text}")
    return text


def both(f) -> list:
    """The same for both branches, at the same time, as an agent does with parallel tool calls."""
    with ThreadPoolExecutor() as pool:
        return list(pool.map(f, ("last-pays", "spread")))


def say(s: str) -> None:
    if not o.quiet:
        print(f"# {s}\n")


began = time.monotonic()
machine = re.search("m-[0-9a-f]{24}", call("start"))[0]
say("Look around, then see the failure.")
call("run", command="cd bill && git log --oneline && git status --short && ls")
assert "1 failed, 3 passed" in call("run", command="python -m pytest -q")
call("read_file", path="bill.py")

say("Rounding loses a cent. Two ways to repair it: the last person pays what is left, or the first ones pay a cent more. Try both.")
call("branch", names=["last-pays", "spread"])
OLD = "    share = round(total / people)\n    return [share] * people\n"
FIX = {"last-pays": "    share = round(total / people)\n    return [share] * (people - 1) + [total - share * (people - 1)]\n",
       "spread": "    share, left = divmod(total, people)\n    return [share + 1] * left + [share] * (people - left)\n"}
both(lambda b: call("write_file", path="bill.py", replaces=OLD, content=FIX[b], branch=b))
TRY = ["last-pays", "spread"]
assert call("run", command="python -m pytest -q", branches=TRY).count("4 passed") == 2

say("Both pass, so the tests do not tell which is better. Shares should also be fair: add a test for that.")
FAIR = "\n\ndef test_fair():\n    for people in range(1, 30):\n        shares = split(1000, people)\n        assert max(shares) - min(shares) <= 1\n"
call("write_file", path="test_bill.py", replaces="        split(100, 0)\n", content="        split(100, 0)\n" + FAIR, branches=TRY)
last, spread = call("run", command="python -m pytest -q", branches=TRY).split("\n\n[")
assert "1 failed, 4 passed" in last and "5 passed" in spread
call("compare", a="last-pays", b="spread", path="/work/bill")

say("A slip: this throws away the work that is not committed yet. Take it back.")
slip = call("run", command="git checkout -q . && git status --short", branch="spread")
call("rewind", to=re.search(r"undo: (#\w+)", slip)[1], branch="spread")

say("Keep the fair one and commit.")
call("keep", branch="spread")
end = call("run", command="python -m pytest -q && git commit -qam 'Split without losing cents' && git show --stat --format=%s")
assert "5 passed" in end and "2 files changed" in end
took = time.monotonic() - began
agent.close()

print("   ms  call")
for ms, what in table:
    print(f"{ms:5.0f}  {what[:110]}")
print(f"\n{len(table)} calls, {sum(ms for ms, _ in table):.0f} ms in calls, {took * 1000:.0f} ms in all; {size} characters for the model to read and write")
with Snowglob() as snowglob:  # agents leave this to the expiry
    for m in snowglob.machines(prefix="mcp-"):
        if m.session_id.endswith(".spread") and "Split without" in snowglob.attach(m.session_id).exec("git log -1 --format=%s").output:
            snowglob.attach(m.session_id).delete()
