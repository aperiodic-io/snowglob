#!/usr/bin/env python3
"""Fetch and build what soak.py puts into its machines: setup.py DIR. Needs Go and the network, and no Docker.

DIR/shop          the prepared app of app/, static
DIR/redis.tar.gz  redis-server and redis-cli of redis:7.2-alpine with their libraries (BSD-3-Clause), for a stock postgres:17-alpine
DIR/xml.tar.gz    xmltodict (MIT) with its tests, the Python project that agents work on
DIR/uuid.tar.gz   github.com/google/uuid (BSD-3-Clause) with its tests, the Go project
Nothing of these programs is in the repository.
"""
import gzip, hashlib, io, json, os, subprocess, sys, tarfile, urllib.request, zipfile

MIRROR = "https://mirror.gcr.io/v2"
REDIS = "sha256:a2c8f9d7c49c74ebd2945e3798c71606545c5f0d90d03e9ec4a2bb8d4f56df36"
XML = ("https://files.pythonhosted.org/packages/39/0d/40df5be1e684bbaecdb9d1e0e40d5d482465de6b00cbb92b84ee5d243c7f/xmltodict-0.13.0.tar.gz",
       "341595a488e3e01a85a9d8911d8912fd922ede5fecc4dce437eb4b6c8d037e56")
UUID = ("https://proxy.golang.org/github.com/google/uuid/@v/v1.6.0.zip", "d0f02f377217f42702e259684e06441edbf5140dddcc34ba9bea56038b38a6ed")


def fetch(url, sha, headers={}):
    b = urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=120).read()
    got = hashlib.sha256(b).hexdigest()
    if got != sha:
        sys.exit(f"{url}: sha256 is {got}, not {sha}")
    return b


def pack(path, files):
    """The same bytes for the same files: name -> (mode, data or link target)."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w") as t:
        for name in sorted(files):
            mode, data = files[name]
            i = tarfile.TarInfo(name)
            i.mode = mode
            if isinstance(data, str):
                i.type, i.linkname = tarfile.SYMTYPE, data
                t.addfile(i)
            else:
                i.size = len(data)
                t.addfile(i, io.BytesIO(data))
    with open(path, "wb") as f, gzip.GzipFile("", "wb", mtime=0, fileobj=f) as z:
        z.write(raw.getvalue())


def redis():
    repo = "library/redis"
    tok = json.load(urllib.request.urlopen(f"{MIRROR}/token?scope=repository:{repo}:pull&service=mirror.gcr.io"))["token"]
    h = {"Authorization": "Bearer " + tok, "Accept": "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json"}
    m = json.loads(fetch(f"{MIRROR}/{repo}/manifests/{REDIS}", REDIS[7:], h))
    out = {}
    for l in m["layers"]:
        b = fetch(f"{MIRROR}/{repo}/blobs/{l['digest']}", l["digest"][7:], h)
        with tarfile.open(fileobj=io.BytesIO(b)) as t:
            for i in t:
                # libssl and libcrypto are in the Postgres image, but maybe of another version: these get a folder of their own.
                base = os.path.basename(i.name)
                if i.name in ("usr/local/bin/redis-server", "usr/local/bin/redis-cli"):
                    out["opt/redis/" + base] = (0o755, t.extractfile(i).read())
                elif i.isfile() and base.startswith(("libssl.so", "libcrypto.so")):
                    out["opt/redis/lib/" + base] = (0o755, t.extractfile(i).read())
    return out


def main(d):
    here = os.path.dirname(os.path.abspath(__file__))
    os.makedirs(d, exist_ok=True)
    d = os.path.abspath(d)
    if not os.path.exists(d + "/shop"):
        # Nothing else of the environment: it may hold secrets, and this builds the code of others.
        env = {k: v for k, v in os.environ.items() if k in ("PATH", "HOME", "HTTPS_PROXY", "NO_PROXY", "SSL_CERT_FILE")} | {"CGO_ENABLED": "0"}
        subprocess.run(["go", "build", "-trimpath", "-ldflags=-s -w", "-o", d + "/shop", "."], cwd=here + "/app", check=True, env=env)
    if not os.path.exists(d + "/redis.tar.gz"):
        pack(d + "/redis.tar.gz", redis())
    if not os.path.exists(d + "/xml.tar.gz"):
        with tarfile.open(fileobj=io.BytesIO(fetch(*XML))) as t:
            pack(d + "/xml.tar.gz", {i.name.split("/", 1)[1]: (0o644, t.extractfile(i).read()) for i in t if i.isfile() and "__pycache__" not in i.name and i.name.split("/")[1] in ("xmltodict.py", "tests", "LICENSE")})
    if not os.path.exists(d + "/uuid.tar.gz"):
        z = zipfile.ZipFile(io.BytesIO(fetch(*UUID)))
        pack(d + "/uuid.tar.gz", {n.split("@v1.6.0/", 1)[1]: (0o644, z.read(n)) for n in z.namelist() if "/.github/" not in n})
    for f in sorted(os.listdir(d)):
        print(f, os.path.getsize(f"{d}/{f}"))


if __name__ == "__main__":
    main(sys.argv[1])
