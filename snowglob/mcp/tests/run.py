#!/usr/bin/env python3
"""Run all tests, the classes side by side, with the API as planned and as it is today. Needs Python 3.10+; `Sql` needs a local Postgres and is skipped without."""
import os
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
CLASSES = ["test_tools.Tools", "test_tools.Sql", "test_tools.Pipelines", "test_protocol.OverStdio", "test_protocol.OverHTTP", "test_protocol.Walls", "test_protocol.Limited",
           "test_protocol.Trouble"]

t0 = time.monotonic()
runs = [(f"{c} ({api})", subprocess.Popen([sys.executable, "-W", "error::ResourceWarning", "-m", "unittest", c], cwd=HERE, text=True, stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, env={**os.environ, **env}))
        for api, env in (("planned", {}), ("today", {"TODAY": "1"})) for c in CLASSES]
bad = 0
for name, p in runs:
    out = p.communicate()[0]
    bad += p.returncode != 0
    print(f"{name}: {out.strip().splitlines()[-1]}" if p.returncode == 0 else f"{name}\n{out}")
print(f"{'FAILED' if bad else 'passed'} in {time.monotonic() - t0:.0f} s")
sys.exit(bad > 0)
