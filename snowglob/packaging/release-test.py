#!/usr/bin/env python3
"""The real release.sh and advisories.sh on a small made-up tree, with stand-ins for the compiler and the packers: what a
release says and refuses, in seconds and without a toolchain. Needs git, gcc with a static C library and binutils.

    python3 -I packaging/release-test.py
"""
import glob
import json
import os
import re
import shutil
import subprocess
import tempfile
import time
import tomllib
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
# The planted fault: a program that holds where it was built.
data=1
[ ! -e packaging/plant-program ] || data=$(basename "$(dirname "$d")")
printf '#include <stdio.h>\nint main(void){printf("snowglob-%s/native-0123456789abcdef\\n%sdata state/%s\\n");return 0;}\n' "$pkg" "$guest" "$data" |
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

    # --verify compares all that is released.

    def test_verify_passes_what_is_reproducible(self):
        r = self.release("--verify")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("is reproducible", r.stdout)

    def verify_notices(self, packer, artifact):
        self.file(f"packaging/plant-{packer}", "")
        self.commit()
        r = self.release("--verify")
        self.assertNotEqual(r.returncode, 0, r.stdout)
        self.assertRegex(r.stderr, rf"{artifact} is not reproducible")
        # Nothing is left that looks like a release.
        self.assertFalse(os.path.exists(os.path.join(self.root, "target/dist")))

    def test_verify_notices_the_program(self):
        self.verify_notices("program", "/snowglob")

    def test_verify_notices_the_sbom(self):
        self.verify_notices("inventory", r"\.sbom\.cdx\.json|\.tar\.gz")

    def test_verify_notices_the_image(self):
        self.verify_notices("image", r"\.image\.tar")

    def test_verify_notices_the_package(self):
        self.verify_notices("deb", r"\.deb")

    def test_verify_notices_the_tarball(self):
        self.verify_notices("wheel", r"\.tar\.gz")


class Advisories(unittest.TestCase):
    """A release is not made with a database that may miss what is known today."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)
        self.root = os.path.join(self.tmp, "repo/snowglob")
        for real in ("packaging/advisories.sh", "scripts/lib.sh"):
            with open(os.path.join(ROOT, real)) as f:
                write(os.path.join(self.root, real), f.read(), 0o755)
        write(os.path.join(self.root, "packaging/deny.toml"), "[advisories]\n")
        write(os.path.join(self.root, "Cargo.lock"), "")
        write(os.path.join(self.tmp, "bin/cargo"), "#!/bin/sh\n", 0o755)
        self.git(os.path.join(self.tmp, "repo"), "init", "-q")
        self.git(os.path.join(self.tmp, "repo"), "add", "snowglob")

    def git(self, repo, *args, **env):
        subprocess.run(["git", "-C", repo, "-c", "user.name=t", "-c", "user.email=t@invalid", "-c", "commit.gpgsign=false", *args],
                       check=True, env={**os.environ, **env})

    def database(self, path, age_days):
        os.makedirs(path)
        self.git(path, "init", "-q")
        when = f"{int(time.time()) - age_days * 86400} +0000"
        self.git(path, "commit", "-q", "--allow-empty", "-m", "db", GIT_COMMITTER_DATE=when)
        return path

    def run_it(self, *args, **env):
        env = {"PATH": os.path.join(self.tmp, "bin") + ":" + os.environ["PATH"], "HOME": self.tmp,
               "SNOWGLOB_CACHE": os.path.join(self.tmp, "cache"), **env}
        return subprocess.run([os.path.join(self.root, "packaging/advisories.sh"), *args], env=env, text=True, capture_output=True)

    def test_a_fresh_database_passes(self):
        r = self.run_it("--release", SNOWGLOB_ADVISORY_DB=self.database(os.path.join(self.tmp, "db"), 1))
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_an_old_database_fails_a_release_and_only_warns_otherwise(self):
        db = self.database(os.path.join(self.tmp, "db"), 31)
        r = self.run_it(SNOWGLOB_ADVISORY_DB=db)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("older than 30 days", r.stdout)
        r = self.run_it("--release", SNOWGLOB_ADVISORY_DB=db)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("older than 30 days", r.stdout)

    def test_a_database_that_cannot_be_updated_fails_a_release(self):
        # A clone with no upstream: `git pull` fails.
        self.database(os.path.join(self.tmp, "cache/advisory-db"), 1)
        r = self.run_it()
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        r = self.run_it("--release")
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("could not update", r.stdout)

    def test_a_database_that_cannot_be_fetched_fails_a_release(self):
        nowhere = {"GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": f"url.file://{self.tmp}/nowhere.insteadOf",
                   "GIT_CONFIG_VALUE_0": "https://github.com/rustsec/advisory-db"}
        self.assertEqual(self.run_it(**nowhere).returncode, 77)
        self.assertEqual(self.run_it("--release", **nowhere).returncode, 1)


def log(*targets, extra=()):
    """What cargo prints for one run: (target, source, passed names, {ignored name: reason})."""
    out = list(extra)
    for target, source, passed, ignored in targets:
        out += [f"     Running {'unittests ' if source.startswith('src/') else ''}{source} (target/release/deps/{target}-0123456789abcdef)", "",
                f"running {len(passed) + len(ignored)} tests"]
        out += [f"test {n} ... ok" for n in passed] + [f"test {n} ... ignored, {why}" for n, why in ignored.items()]
        # --show-output: what the tests printed, then the names of those that passed.
        out += ["", "successes:", "", "---- x stdout ----", "    not_a_name", "", "successes:"] + [f"    {n}" for n in passed]
        out += ["", f"test result: ok. {len(passed)} passed; 0 failed; {len(ignored)} ignored", ""]
    return "\n".join(out) + "\n"


LIST = "- one tests/one.rs case # started by another\nnot-here scripts/gone.py # not in this tree\none tests/one.rs a\none tests/one.rs b\n"


class Verdict(unittest.TestCase):
    """release-tests.py: what a release expects of the logs of its tests."""

    def check(self, passed=("a", "b"), ignored=None, extra=(), manifest=""):
        tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, tmp)
        # A copy of the script, so that the crates it looks at are those of the made-up tree.
        script = os.path.join(tmp, "scripts/release-tests.py")
        os.makedirs(os.path.dirname(script))
        shutil.copy(os.path.join(ROOT, "scripts/release-tests.py"), script)
        write(os.path.join(tmp, "crates/c/Cargo.toml"), '[package]\nname = "c"\n' + manifest)
        write(os.path.join(tmp, "list"), LIST)
        write(os.path.join(tmp, "log"), log(("one", "tests/one.rs", list(passed), ignored or {}), extra=extra))
        r = subprocess.run(["python3", "-I", script, "check", os.path.join(tmp, "list"), os.path.join(tmp, "log")],
                           text=True, capture_output=True)
        return r.returncode, r.stdout + r.stderr

    def refused(self, why, **run):
        rc, out = self.check(**run)
        self.assertEqual(rc, 1, out)
        self.assertIn(why, out)

    def test_all_that_is_expected_passed(self):
        self.assertEqual(self.check(ignored={"case": "one case, started by another"}), (0, ""))

    def test_a_name_that_matched_nothing(self):
        self.refused("expected, and did not pass (not run, ignored, renamed or matched by nothing): one tests/one.rs b", passed=("a",))
        self.refused("no test passed", passed=())

    def test_an_ignored_known_issue(self):
        self.refused("ignored known issue: one tests/one.rs c: fails: see the notes", ignored={"c": "fails: see the notes"})
        self.refused("ignored known issue: one tests/one.rs case", ignored={"case": "fails: see the notes"})

    def test_a_test_that_is_ignored_and_not_left_out_on_purpose(self):
        self.refused("ignored: one tests/one.rs c: needs a tool", ignored={"c": "needs a tool"})

    def test_a_line_that_says_skipped(self):
        self.refused("skipped: log: skipped: needs root", extra=("skipped: needs root",))

    def test_a_test_that_is_not_in_the_list(self):
        self.refused("passed, but is not in the list (list): one tests/one.rs new", passed=("a", "b", "new"))


    # A test target that cargo builds only with a feature is not built, and not missed, unless somebody names it.
    def test_a_target_with_required_features_that_the_list_lacks(self):
        gated = '[[test]]\nname = "gated"\nrequired-features = ["tape"]\n'
        self.refused("no test of the target gated tests/gated.rs of c is in the list", manifest=gated)
        self.assertEqual(self.check(manifest='[[test]]\nname = "one"\nrequired-features = ["tape"]\n'), (0, ""))


def cargo_tests():
    """Each `cargo test` that check.sh runs, continuation lines joined."""
    with open(os.path.join(ROOT, "scripts/check.sh")) as f:
        lines = f.read().replace("\\\n", " ").split("\n")
    return [c for line in lines if not line.lstrip().startswith(("#", "echo ")) for c in re.findall(r'(?<![`"\w])cargo test [^|&;]*', line)]


def started(text, command):
    """Is the function of check.sh that holds `command` the function of a `step` line?"""
    functions = re.findall(r"(?ms)^([a-z0-9_]+)\(\) \{(.*?)^\}$", text)
    return any(command in body and re.search(rf"(?m)^ *step \S+ .* {name}$", text) for name, body in functions)


class Steps(unittest.TestCase):
    """What the steps of check.sh must do so that the verdict sees every test."""

    def test_every_cargo_test_names_what_passed(self):
        commands = cargo_tests()
        self.assertGreater(len(commands), 20)
        self.assertEqual([c for c in commands if "--show-output" not in c and '"${r[@]}"' not in c], [])

    def test_the_step_of_such_a_target_is_started(self):
        with open(os.path.join(ROOT, "scripts/check.sh")) as f:
            text = f.read()
        self.assertTrue(started(text, "--test power"))
        # The control: the function alone, with no `step` line, runs nothing.
        self.assertFalse(started(re.sub(r"(?m)^ *step power .*\n", "", text), "--test power"))

    def test_every_target_with_required_features_has_a_step(self):
        found = 0
        for manifest in glob.glob(os.path.join(ROOT, "crates/*/Cargo.toml")):
            with open(manifest, "rb") as f:
                m = tomllib.load(f)
            for t in m.get("test", []):
                for feature in t.get("required-features", []):
                    found += 1
                    self.assertTrue([c for c in cargo_tests() if re.search(rf"-p {m['package']['name']} .*--features \S*\b{feature}\b.* --test {t['name']}\b", c)],
                                    f"no step of check.sh runs the test target {t['name']} with {feature}")
        self.assertGreater(found, 0)


# The steps of check.sh run this in place of cargo.
STEPS_CARGO = """#!/bin/sh
[ "$1" = test ] && cat "$HOME/output"
exit 0
"""


class CheckRelease(unittest.TestCase):
    """check.sh release hands the logs of its steps to release-tests.py, and is strict about the advisories."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)
        self.root = os.path.join(self.tmp, "snowglob")
        for real in ("scripts/check.sh", "scripts/lib.sh", "scripts/release-tests.py"):
            with open(os.path.join(ROOT, real)) as f:
                write(os.path.join(self.root, real), f.read(), 0o755)
        write(os.path.join(self.root, "scripts/release-tests.txt"), LIST)
        write(os.path.join(self.root, "packaging/advisories.sh"), '#!/bin/sh\necho "advisories $*"\n', 0o755)
        write(os.path.join(self.tmp, "bin/cargo"), STEPS_CARGO, 0o755)
        write(os.path.join(self.tmp, "bin/uname"), "#!/bin/sh\necho x86_64\n", 0o755)

    def run_it(self, *args, passed=("a", "b")):
        write(os.path.join(self.tmp, "output"), log(("one", "tests/one.rs", list(passed), {})))
        env = {"PATH": os.path.join(self.tmp, "bin") + ":" + os.environ["PATH"], "HOME": self.tmp}
        r = subprocess.run([os.path.join(self.root, "scripts/check.sh"), *args], env=env, text=True, capture_output=True)
        return r.returncode, r.stdout + r.stderr

    def test_the_logs_are_judged_and_a_step_left_out_is_no_release(self):
        rc, out = self.run_it("release", "--only", "tests")
        self.assertEqual(rc, 1, out)
        self.assertIn("steps were left out", out)
        self.assertNotIn("did not pass", out)
        rc, out = self.run_it("release", "--only", "tests", passed=("a",))
        self.assertIn("did not pass (not run, ignored, renamed or matched by nothing): one tests/one.rs b", out)
        # full stays as it was.
        rc, out = self.run_it("full", "--only", "tests", passed=("a",))
        self.assertEqual(rc, 0, out)

    def test_the_advisories_are_strict(self):
        for mode, said in (("release", "advisories --release"), ("full", "advisories ")):
            self.run_it(mode, "--only", "advisories")
            with open(os.path.join(self.root, "target/check/advisories.log")) as f:
                self.assertEqual(f.read().splitlines()[-1], said)

    def test_nothing_can_be_left_out_by_hand(self):
        for option in (("--skip", "memory"), ("--crates", "none")):
            rc, out = self.run_it("release", *option)
            self.assertEqual(rc, 2, out)


if __name__ == "__main__":
    unittest.main()
