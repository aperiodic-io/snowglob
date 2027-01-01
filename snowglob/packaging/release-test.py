#!/usr/bin/env python3
"""The real release.sh and advisories.sh on a small made-up tree, with stand-ins for the compiler and the packers: what a
release says and refuses, in seconds and without a toolchain. Needs git, gcc with a static C library and binutils.

    python3 -I packaging/release-test.py
"""
import json
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

RUSTC = """#!/bin/sh
case "$*" in
    -V) echo "rustc 1.0.0 (stand-in)" ;;
    "--print sysroot") echo /sysroot ;;
    *) echo /usr ;;
esac
"""
# Builds a static program that answers `version` from the sources it is built from.
CARGO = r"""#!/bin/sh
while [ $# -gt 0 ]; do
    case $1 in --target) t=$2 ;; --target-dir) d=$2 ;; esac
    shift
done
pkg=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)
n=$(sed -n 's/^pub const GUEST_VERSION: u32 = \([0-9]*\);$/\1/p' crates/crystal/src/lib.rs)
guest="guest snowglob-$pkg/${FAKE_GUEST:-$n}\\n"
grep -q '"guest ' crates/base-server/src/main.rs || guest=
mkdir -p "$d/$t/release"
printf '#include <stdio.h>\nint main(void){printf("snowglob-%s/native-0123456789abcdef\\n%sdata state/1\\n");return 0;}\n' "$pkg" "$guest" |
    gcc -static -x c - -o "$d/$t/release/snowglob"
"""
# A packer: the same bytes from the same input, unless the tree says to plant a fault in it.
PACKER = """import os, sys
def out(path, what):
    with open(path, "wb") as f:
        f.write(what.encode())
        if os.path.exists(os.path.join(os.path.dirname(os.path.abspath(__file__)), "plant-" + NAME)):
            f.write(os.urandom(16))
"""


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, mode)


class Release(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)
        self.repo = os.path.join(self.tmp, "repo")
        self.root = os.path.join(self.repo, "snowglob")
        self.bin = os.path.join(self.tmp, "bin")
        for name, text in (("rustc", RUSTC), ("cargo", CARGO), ("musl-gcc", "#!/bin/sh\n")):
            write(os.path.join(self.bin, name), text, 0o755)
        for real in ("packaging/release.sh", "scripts/lib.sh"):
            with open(os.path.join(ROOT, real)) as f:
                self.file(real, f.read(), 0o755)
        self.file("packaging/toolchain", "1.0.0\n")
        self.file("scripts/switches.py", "")
        self.versions("1.0.0", 3)
        self.file("crates/base-server/src/main.rs", 'println!("guest {}", GUEST);\n')
        for f in ("packaging/snowglob.service", "packaging/snowglob.sysusers.conf", "sdk/python/x", "mcp/x", "sdk/examples/x"):
            self.file(f, "x\n")
        self.file("packaging/docs.sh", "#!/bin/sh\n", 0o755)
        self.packer("wheel", 'out(os.path.join(sys.argv[3], os.path.basename(sys.argv[1]) + ".whl"), "wheel")')
        self.packer("inventory", 'out(sys.argv[4], "sbom"); out(sys.argv[5], "licences")')
        self.packer("deb", 'out(sys.argv[5], "deb")')
        self.packer("image", 'out(sys.argv[6], "image")')
        self.git("init", "-q")
        self.commit()

    def file(self, rel, text, mode=0o644):
        write(os.path.join(self.root, rel), text, mode)

    def packer(self, name, call):
        self.file(f"packaging/{name}.py", f"NAME = {name!r}\n{PACKER}{call}\n")

    def versions(self, package, guest):
        self.file("Cargo.toml", f'[workspace.package]\nversion = "{package}"\n')
        self.file("crates/crystal/src/lib.rs", f"pub const GUEST_VERSION: u32 = {guest};\n")

    def git(self, *args):
        subprocess.run(["git", "-C", self.repo, "-c", "user.name=t", "-c", "user.email=t@invalid", "-c", "commit.gpgsign=false", *args], check=True)

    def commit(self):
        self.git("add", "snowglob")
        self.git("commit", "-q", "--allow-empty", "-m", "c")

    def release(self, *args, **env):
        env = {"PATH": self.bin + ":" + os.environ["PATH"], "HOME": os.path.join(self.tmp, "no-such-home"), **env}
        return subprocess.run([os.path.join(self.root, "packaging/release.sh"), *args], env=env, text=True, capture_output=True)

    def manifest(self, r):
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        with open(os.path.join(self.root, "target/dist/MANIFEST.json")) as f:
            return json.load(f)

    # The versions a release names are those of the commit it was built from.

    def test_versions_of_an_old_commit(self):
        self.versions("2.0.0", 9)
        self.commit()
        m = self.manifest(self.release("--rev", "HEAD~1"))
        self.assertEqual((m["version"], m["guest_version"]), ("1.0.0", "snowglob-1.0.0/3"))

    def test_versions_with_a_dirty_version_file(self):
        self.versions("2.0.0", 9)
        m = self.manifest(self.release())
        self.assertEqual((m["version"], m["guest_version"]), ("1.0.0", "snowglob-1.0.0/3"))

    def test_a_program_with_another_guest_version_is_refused(self):
        r = self.release(FAKE_GUEST="4")
        self.assertNotEqual(r.returncode, 0, r.stdout)
        self.assertIn("guest version snowglob-1.0.0/4", r.stderr)

    def test_a_commit_from_before_the_line_is_released_and_said(self):
        self.file("crates/base-server/src/main.rs", "\n")
        self.commit()
        r = self.release()
        self.assertEqual(self.manifest(r)["guest_version"], "snowglob-1.0.0/3")
        self.assertIn("does not print its guest version", r.stdout)


if __name__ == "__main__":
    unittest.main()
