"""How load.py judges `go test -v` of the uuid project: python3 -I bench/soak/load_test.py.

The soak once counted 41 passed tests where 42 were wanted, twice in 704 rounds, and kept only the count. google/uuid's own
TestVersion6 fails natively too ("time reversed", about 6 in 10,000 rounds), so the soak counts that one failure and reports it
instead of stopping; every other difference, or a cut output, is still a wrong answer."""
import os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from load import GO_FAIL, GO_TESTS, go_verdict  # noqa: E402


def run(fail=(), msgs=None, end=None, drop=0):
    """The output of one round with the top-level tests in `fail` failing, `msgs` their lines, the last `drop` tests left out."""
    names = ["ClockSeqRace", "FuzzX"] + [f"T{i}" for i in range(GO_TESTS - 10)] + sorted(set(GO_FAIL.split()))
    lines = []
    for n in names[: len(names) - drop]:
        t = n if n.startswith("Fuzz") else f"Test{n}"
        lines.append(f"=== RUN   {t}")
        if n == "ClockSeqRace":
            lines += ["    seq_test.go:22: skipping regression tests", f"--- SKIP: Test{n} (0.00s)"]
            continue
        lines += [f"    {m}" for m in (msgs or {}).get(n, [])]
        lines.append(f"--- {'FAIL' if n in fail else 'PASS'}: {t} (0.00s)")
        if n == "T0":
            lines += [f"=== RUN   Test{n}/sub", f"    --- PASS: Test{n}/sub (0.00s)"]
    if end is None:
        end = ["FAIL", "FAIL\tgithub.com/google/uuid\t0.012s", "FAIL"] if fail else ["PASS", "ok  \tgithub.com/google/uuid\t0.011s"]
    return "\n".join(lines + end)


FLAKE = {"Version6": ["uuid_test.go:817: time reversed"]}
BROKEN = frozenset(GO_FAIL.split())


class GoVerdict(unittest.TestCase):
    def test_all_passed(self):
        self.assertEqual(go_verdict(run(), frozenset()), (set(), False, None))

    def test_the_known_flake_is_counted_not_wrong(self):
        self.assertEqual(go_verdict(run({"Version6"}, FLAKE), frozenset()), ({"Version6"}, True, None))

    def test_the_flake_with_another_message_is_wrong(self):
        failed, flake, wrong = go_verdict(run({"Version6"}, {"Version6": ["uuid_test.go:817: time reversed", "x: duplicate uuid"]}), frozenset())
        self.assertFalse(flake)
        self.assertIn("Version6", wrong)

    def test_another_failed_test_is_wrong_and_named(self):
        failed, flake, wrong = go_verdict(run({"T3"}, {"T3": ["uuid_test.go:5: got 1"]}), frozenset())
        self.assertEqual(failed, {"T3"})
        self.assertIn("T3", wrong)
        self.assertIn("got 1", wrong)

    def test_the_flake_together_with_another_failure_is_wrong(self):
        self.assertIsNotNone(go_verdict(run({"Version6", "T3"}, FLAKE), frozenset())[2])

    def test_a_missing_test_is_wrong(self):
        self.assertIsNotNone(go_verdict(run(drop=1), frozenset())[2])

    def test_a_cut_output_is_wrong(self):
        self.assertIsNotNone(go_verdict(run(end=[]), frozenset())[2])
        self.assertIsNotNone(go_verdict("", frozenset())[2])

    def test_a_pass_that_says_fail_at_the_end_is_wrong(self):
        self.assertIsNotNone(go_verdict(run(end=["FAIL", "FAIL\tgithub.com/google/uuid\t0.01s"]), frozenset())[2])

    def test_the_broken_project_fails_exactly_its_tests(self):
        self.assertEqual(go_verdict(run(BROKEN), BROKEN), (set(BROKEN), False, None))
        self.assertIsNotNone(go_verdict(run(BROKEN - {"DCE"}), BROKEN)[2])
        self.assertIsNotNone(go_verdict(run(BROKEN | {"T1"}), BROKEN)[2])

    def test_a_subtest_line_is_no_top_level_test(self):
        failed, _, wrong = go_verdict(run(), frozenset())
        self.assertNotIn("T0/sub", failed)
        self.assertIsNone(wrong)


if __name__ == "__main__":
    unittest.main()
