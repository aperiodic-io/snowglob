"""The official vers-burst clients must work unmodified."""
import os
import shutil
import subprocess
import sys
import unittest
from pathlib import Path

from .base import KEY, URL

DIR = Path(os.environ.get("SNOWGLOB_OFFICIAL", "/nonexistent"))
HERE = Path(__file__).resolve().parent.parent / "clients"


@unittest.skipUnless(DIR.exists(), "run with --official DIR")
class OfficialClients(unittest.TestCase):
    def run_client(self, *argv):
        p = subprocess.run([*map(str, argv), URL, KEY], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=90)
        self.assertEqual((p.returncode, p.stdout), (0, "ok\n"), p.stdout)

    def test_python(self):
        self.run_client(sys.executable, "-I", HERE / "official.py", DIR / "python")

    @unittest.skipUnless(shutil.which("node"), "needs node")
    def test_javascript(self):
        self.run_client("node", HERE / "official.mjs", DIR / "js" / "package")
