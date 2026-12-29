"""An image larger than 4 GiB, and the same questions to files beyond 4 GiB on Linux and in snowglob.

large.py image BLOBS MANIFEST MIB   add a layer with one file of MIB MiB and 10,001 bytes to an image in a cache of blobs; prints its digest
large.py files DIR                  reads and writes right across 4 GiB in a new file in DIR, and what came of them
large.py read FILE MIB [EVERY]      is every page of the file what `image` wrote? Prints how many were looked at
"""
import ctypes, errno, gzip, hashlib, json, mmap, os, struct, sys, tarfile

G4 = 1 << 32
PAGE = 4096


def page(i):
    """No two are equal, none is empty, and what 32 bits leave of a position is not enough to make one."""
    return struct.pack("<Q", i * 0x9E3779B97F4A7C15 + 1 & (1 << 64) - 1) * 512


def image(blobs, manifest, mib):
    d = os.path.join(blobs, "sha256")
    get = lambda h: open(os.path.join(d, h.split(":")[-1]), "rb").read()

    class Out:
        """A blob on its way into the cache."""

        def __init__(self):
            self.f, self.h, self.n = open(os.path.join(d, ".large"), "wb"), hashlib.sha256(), 0

        def write(self, b):
            self.f.write(b), self.h.update(b)
            self.n += len(b)
            return len(b)

        flush = lambda self: None

        def done(self):
            self.f.close()
            os.rename(self.f.name, os.path.join(d, self.h.hexdigest()))
            return "sha256:" + self.h.hexdigest(), self.n

    def put(b):
        o = Out()
        o.write(b)
        return o.done()

    out, plain = Out(), hashlib.sha256()
    z = gzip.GzipFile(fileobj=out, mode="wb", compresslevel=1, mtime=0)

    def add(b):
        plain.update(b), z.write(b)

    size = mib * 1048576 + 10001
    t = tarfile.TarInfo("large")
    t.size = size
    add(t.tobuf(tarfile.PAX_FORMAT))
    left = size
    for at in range(0, size, 1 << 20):
        b = b"".join(page(at // PAGE + i) for i in range(256))[:left]
        add(b)
        left -= len(b)
    add(bytes(-size % 512))
    t = tarfile.TarInfo("after-large")
    t.size = 5
    add(t.tobuf() + b"there".ljust(512, b"\0") + bytes(1024))
    z.close()
    layer, n = out.done()

    m = json.loads(get(manifest))
    c = json.loads(get(m["config"]["digest"]))
    c["rootfs"]["diff_ids"].append("sha256:" + plain.hexdigest())
    h, k = put(json.dumps(c).encode())
    m["config"].update(digest=h, size=k)
    m["layers"].append({"mediaType": "application/vnd.oci.image.layer.v1.tar+gzip", "digest": layer, "size": n})
    print(put(json.dumps(m).encode())[0])


def read(name, mib, every):
    size = mib * 1048576 + 10001
    f = os.open(name, os.O_RDONLY)
    assert os.fstat(f).st_size == size, os.fstat(f)
    n, some = 0, list(range(0, size // PAGE + 1, every)) + [G4 // PAGE - 1, G4 // PAGE, size // PAGE]
    for i in some:
        want = page(i)[: size - i * PAGE]
        got = os.pread(f, PAGE, i * PAGE)
        assert got == want, "page %d: %s instead of %s" % (i, got[:8], want[:8])
        n += 1
    m = mmap.mmap(f, 0, prot=mmap.PROT_READ)
    for i in some[-20:]:
        assert m[i * PAGE : i * PAGE + PAGE] == page(i)[: size - i * PAGE], "page %d, mapped" % i
    print(n, "pages")


def files(d):
    name, other = os.path.join(d, "f"), os.path.join(d, "g")
    f = os.open(name, os.O_RDWR | os.O_CREAT | os.O_TRUNC)
    libc = ctypes.CDLL(None, use_errno=True)

    def say(what, r):
        print(what, hashlib.sha256(r).hexdigest()[:16] if isinstance(r, bytes) and len(r) > 40 else r)

    def tell(what, g, *a):
        try:
            say(what, g(*a))
        except OSError as e:
            say(what, errno.errorcode[e.errno])

    def now(what):
        s = os.fstat(f)
        say(what, (s.st_size, s.st_blocks))

    for at in (G4 - 5000, G4 - 1, G4, G4 + 4095, 2 * G4 - 3, (1 << 31) - 2, 7):
        tell("write %d" % at, os.pwrite, f, struct.pack("<Q", at) * 700, at)
        now("size")
    for at in (0, 4090, (1 << 31) - 9, G4 - 6000, G4 - 1, G4, G4 + 7000, 2 * G4 - 8, 2 * G4 + 5597, 3 * G4):
        tell("read %d" % at, os.pread, f, 9000, at)
    tell("lseek", os.lseek, f, G4 - 3, 0)
    tell("read on", os.read, f, 100)
    tell("where", os.lseek, f, 0, 1)
    tell("from the end", os.lseek, f, -G4 - 5, 2)
    for at in (0, 8192, 1 << 31, G4 - 9000, G4, G4 + 40000):
        # Which holes a file system knows is its own affair. What it calls one has to be one, and has to be where we asked or behind it.
        data, hole = os.lseek(f, at, os.SEEK_DATA), os.lseek(f, at, os.SEEK_HOLE)
        say("holes from %d" % at, data >= at <= hole and not any(os.pread(f, min(data - at, 1 << 20), at)))
    m = mmap.mmap(f, 3 * PAGE, offset=G4 - PAGE)
    say("mapped", m[:])
    m[PAGE - 4 : PAGE + 4] = b"mapped.."
    m.flush()
    say("after it", os.pread(f, 40, G4 - 20))
    m.close()
    fallocate = lambda mode, at, n: libc.fallocate(f, mode, ctypes.c_long(at), ctypes.c_long(n)) and ctypes.get_errno()
    say("punch", fallocate(3, G4 - 2 * PAGE, 3 * PAGE))
    now("size")
    say("around", os.pread(f, 6 * PAGE, G4 - 3 * PAGE))
    say("allocate", (fallocate(1, 2 * G4 + (1 << 30), 5 * PAGE), os.fstat(f).st_size))
    g = os.open(other, os.O_RDWR | os.O_CREAT | os.O_TRUNC)
    os.pwrite(f, b"copy me" * 1000, G4 - 3500)
    say("copy_file_range", os.copy_file_range(f, g, 9000, G4 - 5000, G4 - 77))
    say("sendfile", (os.lseek(g, 2 * G4 - 50, 0), os.sendfile(g, f, G4 - 4000, 8000)))
    s = os.fstat(g)
    say("the copy", (s.st_size, os.pread(g, 9100, G4 - 100), os.pread(g, 9000, 2 * G4 - 100)).__repr__().encode())
    a = os.open(other, os.O_WRONLY | os.O_APPEND)
    os.write(a, b"at the end")
    say("appended", (os.fstat(g).st_size, os.pread(g, 20, os.fstat(g).st_size - 15)))
    for n in (G4 + 1, G4, G4 - 1, 3 * G4, 5):
        os.ftruncate(f, n)
        now("truncated")
        say("its end", os.pread(f, 100, max(0, n - 60)))
    os.close(g), os.close(a), os.close(f)
    with open(name, "r+b") as f2:
        f2.seek(G4 + 10)
        f2.write(b"line\n" * 3)
        f2.seek(G4 + 12)
        say("buffered", f2.read())
    say("stat", os.stat(name).st_size)


if __name__ == "__main__":
    a = sys.argv[2:]
    if sys.argv[1] == "image":
        image(a[0], a[1], int(a[2]))
    elif sys.argv[1] == "read":
        read(a[0], int(a[1]), int((a + ["1"])[2]))
    else:
        files(a[0])
