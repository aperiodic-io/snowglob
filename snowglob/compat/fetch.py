#!/usr/bin/env python3
"""Download the pinned inputs of the suite into .cache/ and unpack the guest roots into build/.

  fetch.py [musl] [images] [cpython] [linux]     (default: musl images cpython)

musl     Alpine's musl-dev, the sysroot for the static musl C tests
images   python:3.12-alpine for linux/riscv64; its first layer alone is the busybox root
cpython  Lib/test of the same Python version (the image ships without it)
linux    a real riscv64 Linux kernel, only for adapters/linux (see README, "How we know")

Every file is checked against a sha256 written below. Needs only the Python standard library.
"""
import hashlib, io, json, os, pathlib, shutil, sys, tarfile, urllib.error, urllib.request

HERE = pathlib.Path(__file__).resolve().parent
CACHE, BUILD = HERE / ".cache", HERE / "build"

IMAGE = "library/python"
MANIFEST = "sha256:859a3069b0994f4cbb5dac2ddafc5617ce53fe02301c4613dd5ab934f1067acc"  # 3.12.16-alpine3.25
CPYTHON_VERSION = "3.12.16"
ALPINE = "https://dl-cdn.alpinelinux.org/alpine/v3.25/main/riscv64/"
LOCK = json.loads((HERE / "fetch.lock").read_text())


def sha(b):
    return hashlib.sha256(b).hexdigest()


def get(url, digest, headers=None):
    CACHE.mkdir(exist_ok=True)
    f = CACHE / digest
    if f.exists() and sha(f.read_bytes()) == digest:
        return f.read_bytes()
    print("fetch", url, file=sys.stderr)
    data = urllib.request.urlopen(urllib.request.Request(url, headers=headers or {}), timeout=120).read()
    if sha(data) != digest:
        sys.exit(f"{url}: sha256 is {sha(data)}, expected {digest}")
    tmp = f.with_suffix(".tmp")
    tmp.write_bytes(data)
    tmp.rename(f)
    return data


def fresh(p):
    shutil.rmtree(p, ignore_errors=True)
    p.mkdir(parents=True)
    return p


def apk(name, dest, want):
    """An .apk is concatenated gzip streams of tar; Python's tarfile reads through them."""
    e = LOCK["apk"][name]
    try:
        data = get(ALPINE + e["file"], e["sha256"])
    except urllib.error.HTTPError as err:
        sys.exit(f"{e['file']}: {err}. Alpine drops superseded package builds; put the current "
                 f"file name and its sha256 in fetch.lock.")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz", ignore_zeros=True) as t:
        for m in t:
            if want(m.name):
                t.extract(m, dest, filter="tar")


def musl():
    d = fresh(BUILD / "sysroot-musl")
    apk("musl-dev", d, lambda n: n.startswith("usr/"))


def layers():
    tok = [None]

    def auth():
        if not tok[0]:
            u = f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{IMAGE}:pull"
            tok[0] = json.load(urllib.request.urlopen(u, timeout=60))["token"]
        return {"Authorization": "Bearer " + tok[0], "Accept": "application/vnd.oci.image.manifest.v1+json"}

    def blob(kind, digest):
        h = digest.split(":")[1]
        cached = (CACHE / h).exists()
        return get(f"https://registry-1.docker.io/v2/{IMAGE}/{kind}/{digest}", h, None if cached else auth())

    man = json.loads(blob("manifests", MANIFEST))
    return [blob("blobs", l["digest"]) for l in man["layers"]]


def unpack(blob, root):
    with tarfile.open(fileobj=io.BytesIO(blob)) as t:
        for m in t:
            base = os.path.basename(m.name)
            parent = root / os.path.dirname(m.name)
            if base == ".wh..wh..opq":
                for c in list(parent.iterdir()):
                    shutil.rmtree(c) if c.is_dir() and not c.is_symlink() else c.unlink()
                continue
            if base.startswith(".wh."):
                p = parent / base[4:]
                if p.is_dir() and not p.is_symlink():
                    shutil.rmtree(p)
                elif p.is_symlink() or p.exists():
                    p.unlink()
                continue
            p = root / m.name
            if (p.is_symlink() or p.exists()) and not m.isdir():
                p.unlink()
            t.extract(m, root, filter="tar")


def images():
    ls = layers()
    for name, use in (("alpine", ls[:1]), ("python", ls)):
        root = fresh(BUILD / "roots" / name)
        for l in use:
            unpack(l, root)
        print("root", root.relative_to(HERE), file=sys.stderr)


def cpython():
    e = LOCK["cpython"]
    data = get(f"https://www.python.org/ftp/python/{CPYTHON_VERSION}/Python-{CPYTHON_VERSION}.tar.xz", e["sha256"])
    dest = fresh(BUILD / "cpython")
    pre = f"Python-{CPYTHON_VERSION}/Lib/test/"
    with tarfile.open(fileobj=io.BytesIO(data)) as t:
        for m in t:
            if m.name.startswith(pre):
                m.name = "test/" + m.name[len(pre):]
                t.extract(m, dest, filter="data")


def linux():
    apk("linux-lts", fresh(BUILD / "linux"), lambda n: n.startswith(("boot/", "lib/modules/")))


if __name__ == "__main__":
    for what in sys.argv[1:] or ["musl", "images", "cpython"]:
        {"musl": musl, "images": images, "cpython": cpython, "linux": linux}[what]()
