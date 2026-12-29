#!/usr/bin/env python3
"""Conformance tests for the snowglob HTTP API.

    python3 run.py                                     against the bundled fake server
    python3 run.py --url http://127.0.0.1:8787 --key KEY
    python3 run.py ... --official DIR                  also run the official vers-burst clients
    python3 run.py ... files stream.Stream.test_timeout   some tests only

Python 3.10+, no packages. DIR is where the clients are kept; they are downloaded from PyPI and npm if
missing, checked against known hashes and never executed from anywhere else. Test modules run side by
side, except for those that use up limits.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
ALONE = ["limits"]
PARALLEL = ["sessions", "exec", "stream", "rpc", "files", "state", "services", "templates", "protocol", "concurrency", "console", "planned"]


def fetch_clients(dir: Path) -> None:
    """The published packages, unmodified."""
    import clients.packages as p

    for name, (url, digest) in p.PACKAGES.items():
        out = dir / name
        if out.exists():
            continue
        data = urllib.request.urlopen(url, timeout=60).read()
        if hashlib.sha256(data).hexdigest() != digest:
            raise SystemExit(f"{url}: unexpected contents")
        out.mkdir(parents=True)
        if url.endswith(".whl"):
            zipfile.ZipFile(io.BytesIO(data)).extractall(out)
        else:
            tarfile.open(fileobj=io.BytesIO(data)).extractall(out, filter="data")


def wait_until_ready(url: str, key: str) -> None:
    """A new server spends its first moments building the default template."""
    q = urllib.request.Request(f"{url}/v1/templates/default", headers={"Authorization": f"Bearer {key}"})
    for _ in range(240):
        with urllib.request.urlopen(q, timeout=10) as r:
            t = json.load(r)["template"]
        if t["status"] != "building":
            break
        time.sleep(0.5)
    if t["status"] != "ready":
        raise SystemExit(f"the default template is not ready: {t}")


def main() -> int:
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--url")
    a.add_argument("--key", default=os.environ.get("SNOWGLOB_API_KEY", ""), help="an admin token: some tests make keys")
    a.add_argument("--today", action="store_true", help="the fake server without what is planned")
    a.add_argument("--strict", action="store_true", help="with --today: it refuses unknown fields all the same")
    a.add_argument("--official", type=Path, metavar="DIR")
    a.add_argument("--jobs", type=int, default=4)
    a.add_argument("-v", action="store_true", help="show the output of passing modules too")
    a.add_argument("only", nargs="*")
    o = a.parse_args()
    env = {**os.environ, "SNOWGLOB_API_KEY": o.key, "SNOWGLOB_URL": o.url or ""}
    fake = None
    if not o.url:
        fake = subprocess.Popen([sys.executable, HERE / "fake_server.py", "--port", "0", "--demo", *["--today"] * o.today, *["--strict"] * o.strict], stdout=subprocess.PIPE, text=True)
        env["SNOWGLOB_URL"], env["SNOWGLOB_API_KEY"] = (fake.stdout.readline().split()[-1] for _ in range(2))
    wait_until_ready(env["SNOWGLOB_URL"].rstrip("/"), env["SNOWGLOB_API_KEY"])
    if o.official:
        fetch_clients(o.official)
        env["SNOWGLOB_OFFICIAL"] = str(o.official.resolve())
    totals = {"run": 0, "failures": 0, "errors": 0, "skipped": 0}
    crashed = False

    def run(module: str) -> tuple[str, str, int]:
        p = subprocess.run([sys.executable, "-m", "unittest", "-v", f"tests.test_{module}"], cwd=HERE, env=env,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        return module, p.stdout, p.returncode

    def report(r: tuple[str, str, int]) -> None:
        nonlocal crashed
        module, out, code = r
        n = re.search(r"^Ran (\d+) tests? in ([\d.]+)s", out, re.M)
        counts = {k: int(v) for k, v in re.findall(r"(failures|errors|skipped)=(\d+)", out.rsplit("\n\n", 1)[-1])}
        totals["run"] += int(n[1]) if n else 0
        crashed |= not n or code != 0
        for k, v in counts.items():
            totals[k] += v
        bad = code != 0
        print(f"{'FAIL' if bad else 'ok  '} {module:32} {n[1] if n else '?':>3} tests {n[2] if n else '?':>7} s  "
              + " ".join(f"{k}={v}" for k, v in counts.items()), flush=True)
        if bad or o.v:
            print("    " + out.replace("\n", "\n    "))
        else:
            for l in re.findall(r"^.* skipped .*$", out, re.M):
                print(f"       {l}")

    try:
        side, alone = PARALLEL + (["clients"] if o.official else []), ALONE
        if o.only:
            side, alone = [m for m in o.only if m.split(".")[0] not in ALONE], [m for m in o.only if m.split(".")[0] in ALONE]
        with ThreadPoolExecutor(o.jobs) as pool:
            for r in pool.map(run, side):
                report(r)
        for m in alone:
            report(run(m))
    finally:
        if fake:
            fake.terminate()
            fake.wait(10)
    print(f"{totals['run']} tests: {totals['failures']} failures, {totals['errors']} errors, {totals['skipped']} skipped")
    return int(crashed)


if __name__ == "__main__":
    sys.exit(main())
