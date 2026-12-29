#!/usr/bin/env python3
"""Build the TCG guests: unpacked kernel, tiny initramfs (init + 6 modules), squashfs of the same root filesystem.
usage: vm_build.py CACHE_DIR"""
import gzip, os, re, shutil, subprocess, sys, zlib

C = os.path.abspath(sys.argv[1])
MODS = "drivers/virtio/virtio drivers/virtio/virtio_ring drivers/virtio/virtio_mmio drivers/block/virtio_blk drivers/char/virtio_console fs/squashfs/squashfs fs/overlayfs/overlay".split()


def kernel(arch, blob):
    """Decompress ahead of time: unpacking a distribution kernel under emulation would dominate the boot."""
    want = (lambda d: d[:4] == b"\x7fELF") if arch == "x86_64" else (lambda d: d[0x38:0x3c] == b"RSC\x05")
    if want(blob):
        return blob
    for m in re.finditer(rb"\x1f\x8b\x08", blob):
        try:
            d = zlib.decompressobj(31).decompress(blob[m.start():])
        except zlib.error:
            continue
        if want(d):
            return d
    for m in re.finditer(rb"\x28\xb5\x2f\xfd", blob):
        r = subprocess.run(["zstd", "-dcq"], input=blob[m.start():], capture_output=True)
        if want(r.stdout):
            return r.stdout
    sys.exit(f"{arch}: cannot unpack kernel, head {blob[:4]!r}")


for arch in ("x86_64", "riscv64"):
    v = f"{C}/vm/{arch}"
    lib = f"{v}/k/lib/modules"
    lib += "/" + os.listdir(lib)[0]
    with open(f"{v}/k/boot/vmlinuz-lts", "rb") as f, open(f"{v}/kernel", "wb") as o:
        o.write(kernel(arch, f.read()))
    deps = dict(l.strip().split(":", 1) for l in open(f"{lib}/modules.dep"))
    order = []

    def add(m):
        for d in reversed(deps[m].split()):
            add(d)
        if m not in order:
            order.append(m)
    for m in MODS:
        for full in deps:
            if full.startswith(f"kernel/{m}.ko"):
                add(full)
    root = f"{v}/initrd"
    shutil.rmtree(root, ignore_errors=True)
    os.makedirs(root + "/m")
    names = []
    for m in order:
        n = "/m/" + os.path.basename(m).replace(".gz", "")
        raw = open(f"{lib}/{m}", "rb").read()
        open(root + n, "wb").write(gzip.decompress(raw) if m.endswith(".gz") else raw)
        names.append(n)
    open(root + "/modules", "w").write("\n".join(names) + "\n")
    shutil.copy(f"{C}/guest/{arch}/init", root + "/init")
    files = subprocess.run(["find", "."], cwd=root, capture_output=True).stdout
    with open(f"{v}/initrd.img", "wb") as o:
        subprocess.run(["cpio", "-o", "-H", "newc", "--quiet"], cwd=root, input=files, stdout=o, check=True)
    for img in ("rootfs", "pg"):
        if os.path.isdir(f"{C}/{img}/{arch}"):
            out = f"{v}/{img}.sqfs"
            if os.path.exists(out):
                os.unlink(out)
            subprocess.run(["mksquashfs", f"{C}/{img}/{arch}", out, "-comp", "lz4", "-no-progress", "-quiet"], check=True, stdout=subprocess.DEVNULL)
    print(arch, "modules:", " ".join(os.path.basename(n) for n in names), "kernel", os.path.getsize(f"{v}/kernel") >> 20, "MiB")
