#!/usr/bin/env python3
"""Register qemu-riscv64 for riscv64 ELF files (needed so a guest under qemu-user can exec other guest programs).

The kernel parses the \\x escapes itself. They must reach it literally: if a shell turns \\x00 into a real NUL the magic is
cut short, matches EVERY 64-bit ELF file, and nothing on the machine can be executed any more. Hence the self-check."""
import os, re, shutil, sys

NAME, DIR = "snowglob-bench-riscv64", "/proc/sys/fs/binfmt_misc"
MAGIC = r"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\xf3\x00"
MASK = r"\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff"


def decode(s):
    return re.sub(rb"\\x(..)", lambda m: bytes([int(m[1], 16)]), s.encode())


def main():
    if sys.argv[1:] == ["remove"]:
        with open(f"{DIR}/{NAME}", "w") as f:
            f.write("-1")
        return
    magic, mask = decode(MAGIC), decode(MASK)
    matches = lambda head: all((h & m) == (g & m) for h, g, m in zip(head, magic, mask))
    own = open(os.path.realpath(sys.executable), "rb").read(20)
    assert len(magic) == len(mask) == 20 and not matches(own), "pattern would capture host binaries"
    if not os.path.exists(DIR + "/register"):
        os.system(f"mount -t binfmt_misc none {DIR}")
    if not os.path.exists(f"{DIR}/{NAME}"):
        # F: the interpreter is opened now, so it also works inside a chroot (it must be static: no loader there)
        with open(DIR + "/register", "w") as f:
            f.write(f":{NAME}:M::{MAGIC}:{MASK}:{shutil.which('qemu-riscv64-static')}:F")


main()
