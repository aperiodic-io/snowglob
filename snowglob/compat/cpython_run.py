"""Run one module of CPython's own test suite and print a stable summary.

usage: cpython_run.py MODULE [-x PATTERN]... [-u RESOURCE]...
-x leaves out tests whose id contains PATTERN, -u enables one of regrtest's resources.
Printed: every test that failed, then the counts. The full report goes to stderr.
"""
import os, sys, unittest


def flat(s):
    for t in s:
        if isinstance(t, unittest.TestSuite):
            yield from flat(t)
        else:
            yield t


def main(name, *args):
    # Tests may print; only the summary belongs on the real stdout.
    report = os.fdopen(os.dup(1), "w")
    me = os.getpid()
    os.dup2(2, 1)
    from test import support
    support.verbose = 0
    opts = list(zip(args[::2], args[1::2]))
    support.use_resources = {v: None for o, v in opts if o == "-u"}
    skip = [v for o, v in opts if o == "-x"]
    tests = [t for t in flat(unittest.defaultTestLoader.loadTestsFromName("test." + name))
             if not any(p in t.id() for p in skip)]
    res = unittest.TextTestRunner(sys.stderr, verbosity=2).run(unittest.TestSuite(tests))
    if os.getpid() != me:  # a child of a test that failed before it could exec or exit
        os._exit(1)
    bad = sorted({str(getattr(t, "test_case", t).id()) for t, _ in res.failures + res.errors}
                 | {t.id() + " (unexpected success)" for t in res.unexpectedSuccesses})
    for b in bad:
        print("FAILED", b, file=report)
    print("ran", res.testsRun, "skipped", len(res.skipped), "failed", len(bad), file=report)
    report.flush()
    os._exit(bool(bad))


if __name__ == "__main__":  # multiprocessing imports this file again in its children
    main(*sys.argv[1:])
