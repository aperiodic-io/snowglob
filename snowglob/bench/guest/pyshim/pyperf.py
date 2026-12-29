"""Stand-in for the pyperf module: runs each pyperformance workload `loops` times in this process and prints a digest of
the result. Timing is done by the harness on the host clock; the benchmark sources themselves are unmodified."""
import argparse, binascii, time
perf_counter = time.perf_counter


class Runner:
    def __init__(self, *a, **k):
        self.argparser, self.metadata, self.loops = argparse.ArgumentParser(), {}, 1

    def parse_args(self, args=None):
        self.args = self.argparser.parse_args(args or [])
        return self.args

    def bench_time_func(self, name, func, *args, **kw):
        func(self.loops, *args)  # returns elapsed time: nothing to check but its own asserts
        print(name, "ran")

    def bench_func(self, name, func, *args, **kw):
        for _ in range(self.loops):
            r = func(*args)
        print(name, "ran", format(binascii.crc32(repr(r).encode()), "08x"))
