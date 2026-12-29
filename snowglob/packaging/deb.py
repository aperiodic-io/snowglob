#!/usr/bin/env python3
"""Make a Debian package without Debian's tools, byte for byte repeatable.

usage: deb.py STAGE ARCH VERSION EPOCH OUT.deb

The binaries are static, so it depends on nothing and fits every release of Debian and Ubuntu. Installing makes
the user `snowglob` and starts nothing. An update leaves the running server alone: the next restart of the service lets
the old program save its machines and starts the new one. Removing keeps /var/lib/snowglob, also with `purge`.
"""
import gzip, hashlib, io, os, sys, tarfile

POSTINST = """#!/bin/sh
set -e
if [ "$1" = configure ]; then
    if command -v systemd-sysusers > /dev/null; then systemd-sysusers snowglob.conf
    elif ! getent passwd snowglob > /dev/null; then useradd --system --home-dir /var/lib/snowglob --shell /usr/sbin/nologin snowglob; fi
    if [ -d /run/systemd/system ]; then
        systemctl daemon-reload
        if [ -z "$2" ]; then echo "snowglob is installed. Start it: systemctl enable --now snowglob"
        elif systemctl -q is-active snowglob; then echo "The old snowglob is still running. Back up, then: systemctl restart snowglob"; fi
    fi
fi
"""
PRERM = """#!/bin/sh
set -e
if [ "$1" = remove ] && [ -d /run/systemd/system ]; then systemctl disable --now snowglob || true; fi
"""


def tar(files, epoch):
    b = io.BytesIO()
    with tarfile.open(fileobj=b, mode="w", format=tarfile.USTAR_FORMAT) as t:
        dirs = set()
        for name, data, mode in files:
            parts = name.split("/")[:-1]
            for d in ("/".join(parts[:i + 1]) for i in range(len(parts))):
                if d not in dirs:
                    dirs.add(d)
                    i = tarfile.TarInfo("./" + d)
                    i.type, i.mode, i.mtime = tarfile.DIRTYPE, 0o755, epoch
                    t.addfile(i)
            i = tarfile.TarInfo("./" + name)
            i.size, i.mode, i.mtime = len(data), mode, epoch
            t.addfile(i, io.BytesIO(data))
    z = io.BytesIO()
    with gzip.GzipFile(fileobj=z, mode="wb", mtime=0, compresslevel=9) as g:
        g.write(b.getvalue())
    return z.getvalue()


def main(stage, arch, version, epoch, out):
    epoch = int(epoch)
    read = lambda n: open(os.path.join(stage, n), "rb").read()
    files = [("usr/bin/" + n, read(n), 0o755) for n in ("snowglob",)]
    files += [
        ("usr/lib/systemd/system/snowglob.service", read("systemd/snowglob.service"), 0o644),
        ("usr/lib/sysusers.d/snowglob.conf", read("systemd/snowglob.sysusers.conf"), 0o644),
        ("usr/share/doc/snowglob/README.md", read("README.md"), 0o644),
        ("usr/share/doc/snowglob/copyright", read("THIRD-PARTY.txt"), 0o644),
        ("usr/share/doc/snowglob/sbom.cdx.json", read("sbom.cdx.json"), 0o644),
    ]
    control = f"""Package: snowglob
Version: {version}
Architecture: {({"x86_64": "amd64", "aarch64": "arm64"})[arch]}
Maintainer: snowglob
Installed-Size: {sum(len(f[1]) for f in files) // 1024}
Section: admin
Priority: optional
Description: Linux machines that can be copied in milliseconds
 Runs whole Linux programs in small machines, without KVM and without root.
"""
    sums = "".join(f"{hashlib.md5(d).hexdigest()}  {n}\n" for n, d, _ in files)
    members = [
        ("debian-binary", b"2.0\n"),
        ("control.tar.gz", tar([("control", control.encode(), 0o644), ("md5sums", sums.encode(), 0o644), ("postinst", POSTINST.encode(), 0o755), ("prerm", PRERM.encode(), 0o755)], epoch)),
        ("data.tar.gz", tar(files, epoch)),
    ]
    with open(out, "wb") as f:
        f.write(b"!<arch>\n")
        for name, data in members:
            f.write(f"{name:<16}{epoch:<12}{0:<6}{0:<6}{100644:<8}{len(data):<10}`\n".encode() + data + b"\n" * (len(data) % 2))
    print(f"{out}: snowglob {version} {arch}, {os.path.getsize(out) >> 10} KiB")


if __name__ == "__main__":
    if len(sys.argv) != 6:
        sys.exit(__doc__)
    main(*sys.argv[1:])
