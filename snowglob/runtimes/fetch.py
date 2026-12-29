#!/usr/bin/env python3
"""Build the root filesystems of roots.toml: fetch.py OUT [NAME...]

Gives OUT/<name>/layers/NN.tar, which mote's `run` example and `runner` take, OUT/<name>/root for qemu-user,
and OUT/<name>/config.json. Needs root, because files keep their owners. Downloads are checked against digests.
"""
import gzip, hashlib, json, os, pathlib, shutil, subprocess, sys, tarfile, tomllib, urllib.request
from concurrent.futures import ThreadPoolExecutor
from survey import registry

HERE = pathlib.Path(__file__).resolve().parent


def unpack(tar, root):
    with tarfile.open(tar, mode="r:*") as t:
        for m in t:
            p = root / m.name
            base, parent = os.path.basename(m.name), root / os.path.dirname(m.name)
            if base == ".wh..wh..opq":
                for c in list(parent.iterdir()):
                    shutil.rmtree(c) if c.is_dir() and not c.is_symlink() else c.unlink()
                continue
            if base.startswith(".wh."):
                p = parent / base[4:]
                if p.is_dir() and not p.is_symlink():
                    shutil.rmtree(p)
                elif os.path.lexists(p):
                    p.unlink()
                continue
            if m.isdev():
                continue
            if os.path.lexists(p) and not m.isdir():
                shutil.rmtree(p) if p.is_dir() and not p.is_symlink() else p.unlink()
            t.extract(m, root, filter="tar")  # refuses paths that leave root


def sha(b):
    return hashlib.sha256(b).hexdigest()


def image(d, ref, digest):
    repo, _ = ref.rsplit(":", 1)
    get = registry(repo if "/" in repo else "library/" + repo)
    raw = get("manifests", digest).read()
    assert "sha256:" + sha(raw) == digest, "manifest digest"
    man = json.loads(raw)
    for i, l in enumerate(man["layers"]):
        blob = get("blobs", l["digest"]).read()
        assert "sha256:" + sha(blob) == l["digest"], "layer digest"
        f = d / "layers" / f"{i:02}.tar"
        f.write_bytes(gzip.decompress(blob) if blob[:2] == b"\x1f\x8b" else blob)  # mote_mold::Unpacker takes plain tar
        unpack(f, d / "root")
    return json.load(get("blobs", man["config"]["digest"]))["config"]


def build(out, name, r):
    d = out / name
    if (d / "config.json").exists():
        return name + " (cached)"
    shutil.rmtree(d, ignore_errors=True)
    (d / "layers").mkdir(parents=True)
    (d / "root").mkdir()
    cfg = image(d, r["image"], r["manifest"]) if "image" in r else {}
    if "tarball" in r:
        blob = urllib.request.urlopen(r["tarball"], timeout=600).read()
        assert sha(blob) == r["sha256"], "tarball digest"
        t = d / "tarball"
        t.write_bytes(blob)
        subprocess.run(["tar", "-C", d / "root" / r["into"], f"--strip-components={r['strip']}", "-xf", t], check=True)
        t.unlink()
    if "setup" in r:
        subprocess.run([HERE / "guest", "--rw", "--net", d / "root", "sh", "-c", r["setup"]], check=True)
    if "from" in r:  # one file made by a test in another root
        test = next(t for t in tomllib.loads((HERE / "smoke.toml").read_text())["test"] if t["id"] == r["test"])
        o = subprocess.run([HERE / "guest", out / r["from"] / "root", "sh", "-c", f"({test['run']}) >&2; cat {r['copy']}"],
                           check=True, stdout=subprocess.PIPE).stdout
        (d / "root" / r["to"]).write_bytes(o)
        (d / "root" / r["to"]).chmod(0o755)
    if {"tarball", "setup", "from"} & set(r):  # the tree is no longer the image's layers: one flat layer instead
        for f in (d / "layers").iterdir():
            f.unlink()
        subprocess.run(["tar", "-C", d / "root", "--numeric-owner", "-cf", d / "layers/00.tar", "."], check=True)
    (d / "config.json").write_text(json.dumps({"root": r, "config": cfg}, indent=1))
    return name


if __name__ == "__main__":
    out = pathlib.Path(sys.argv[1])
    roots = tomllib.loads((HERE / "roots.toml").read_text())
    names = sorted(sys.argv[2:] or roots, key=lambda n: "from" in roots[n])
    with ThreadPoolExecutor(3) as ex:
        for r in ex.map(lambda n: build(out, n, roots[n]), names):
            print(r, flush=True)
