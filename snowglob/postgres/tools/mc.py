"""Controller and reader for motecount.c's shared file."""
import collections, mmap, os, struct, sys

SLOTS, PROF, EVENTS = 8192, 1 << 20, 6 << 20
HDR, SLOT, PROFSZ, EV = 64, 40, 32, 56
OFF_SLOTS, OFF_PROF = HDR, HDR + SLOTS * SLOT
OFF_EV = OFF_PROF + PROF * PROFSZ
SIZE = OFF_EV + EVENTS * EV
READ, WRITE, EXEC, SYS, RET, MARK, FORK, START, EXE = range(1, 10)
KIND = {1: "read", 2: "write", 3: "exec"}
Event = collections.namedtuple("Event", "type slot icount a b c d epoch x")


def _word(i):
    return property(lambda s: struct.unpack_from("Q", s.m, 8 * i)[0],
                    lambda s, v: struct.pack_into("Q", s.m, 8 * i, v))


class Counter:
    epoch, nslots, nevents, flags, load_base = map(_word, range(5))

    def __init__(self, path, create=False, flags=0):
        if create:
            with open(path, "wb") as f:
                f.truncate(SIZE)
            os.chmod(path, 0o666)
        self.f = open(path, "r+b")
        self.m = mmap.mmap(self.f.fileno(), SIZE)
        if create:
            self.epoch, self.flags = 0, flags

    def slots(self):
        """slot -> (pid, insns, syscalls)"""
        out = {}
        for i in range(min(self.nslots, SLOTS)):
            pid, _, n, _, _, sc = struct.unpack_from("IIQQQQ", self.m, OFF_SLOTS + i * SLOT)
            out[i] = (pid, n, sc)
        return out

    def events(self, start=0, end=None):
        end = min(self.nevents if end is None else end, EVENTS)
        for i in range(start, end):
            t, s, ic, a, b, c, d, e, x = struct.unpack_from("IIQQQQQII", self.m, OFF_EV + i * EV)
            yield Event(t, s, ic, a, b, c, d, e, x)

    def profile(self, epoch):
        """(slot, pc) -> instructions, for one epoch"""
        out = {}
        raw = self.m[OFF_PROF:OFF_PROF + PROF * PROFSZ]
        for key, pc, slot, ep, n in struct.iter_unpack("QQIIQ", raw):
            if key and ep == epoch:
                out[(slot, pc)] = out.get((slot, pc), 0) + n
        return out


def marks(path):
    return [None] + [l.split()[1] for l in open(path)]


if __name__ == "__main__":
    Counter(sys.argv[1], create=True, flags=int(sys.argv[2]) if len(sys.argv) > 2 else 3)
