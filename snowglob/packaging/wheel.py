#!/usr/bin/env python3
"""Make a wheel of one of our Python packages without setuptools or a network, byte for byte repeatable.

usage: wheel.py PROJECT-DIR EPOCH OUT-DIR
"""
import base64, hashlib, os, sys, time, tomllib, zipfile


def main(project, epoch, out):
    p = tomllib.load(open(os.path.join(project, "pyproject.toml"), "rb"))["project"]
    root = os.path.join(project, "src") if os.path.isdir(os.path.join(project, "src")) else project
    files = {}
    for base, dirs, names in os.walk(root):
        dirs[:] = [d for d in dirs if d != "__pycache__" and (base != root or os.path.exists(os.path.join(root, d, "__init__.py")))]
        for n in names if base != root else []:
            path = os.path.join(base, n)
            files[os.path.relpath(path, root)] = open(path, "rb").read()
    name = f"{p['name'].replace('-', '_')}-{p['version']}"
    info = name + ".dist-info/"
    lines = ["Metadata-Version: 2.1", f"Name: {p['name']}", f"Version: {p['version']}", f"Summary: {p['description']}", f"Requires-Python: {p['requires-python']}"]
    lines += [f"Classifier: {c}" for c in p["classifiers"]] + [f"Requires-Dist: {d}" for d in p["dependencies"]]
    files[info + "METADATA"] = "\n".join(lines + [""]).encode()
    files[info + "WHEEL"] = b"Wheel-Version: 1.0\nGenerator: snowglob\nRoot-Is-Purelib: true\nTag: py3-none-any\n"
    if "scripts" in p:
        files[info + "entry_points.txt"] = "".join(["[console_scripts]\n"] + [f"{k} = {v}\n" for k, v in p["scripts"].items()]).encode()
    digest = lambda b: base64.urlsafe_b64encode(hashlib.sha256(b).digest()).rstrip(b"=").decode()
    record = "".join(f"{n},sha256={digest(b)},{len(b)}\n" for n, b in sorted(files.items()))
    files[info + "RECORD"] = (record + info + "RECORD,,\n").encode()
    path = os.path.join(out, name + "-py3-none-any.whl")
    when = time.gmtime(int(epoch))[:6]
    with zipfile.ZipFile(path, "w", zipfile.ZIP_STORED) as z:
        for n, b in sorted(files.items(), key=lambda f: (f[0].startswith(info), f[0])):
            i = zipfile.ZipInfo(n, when)
            i.create_system, i.external_attr = 3, 0o100644 << 16
            z.writestr(i, b)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
