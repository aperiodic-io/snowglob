#!/usr/bin/env python3
"""Pull one platform of a Docker Hub image (pinned by digest) and unpack it. Stdlib only, no daemon.

usage: fetch_image.py REPO INDEX_DIGEST ARCH DEST
"""
import hashlib, json, os, shutil, sys, tarfile, tempfile, urllib.request

ACCEPT = ", ".join([
    "application/vnd.oci.image.index.v1+json", "application/vnd.oci.image.manifest.v1+json",
    "application/vnd.docker.distribution.manifest.v2+json",
    "application/vnd.docker.distribution.manifest.list.v2+json"])


def remove(path):
    if os.path.isdir(path) and not os.path.islink(path):
        shutil.rmtree(path)
    elif os.path.lexists(path):
        os.unlink(path)


def main(repo, ref, arch, dest):
    url = f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{repo}:pull"
    token = json.load(urllib.request.urlopen(url))["token"]

    def get(kind, digest):
        req = urllib.request.Request(f"https://registry-1.docker.io/v2/{repo}/{kind}/{digest}",
                                     headers={"Authorization": "Bearer " + token, "Accept": ACCEPT})
        data = urllib.request.urlopen(req).read()
        got = "sha256:" + hashlib.sha256(data).hexdigest()
        if got != digest:
            sys.exit(f"digest mismatch: wanted {digest}, got {got}")
        return data

    index = json.loads(get("manifests", ref))
    digest = next(m["digest"] for m in index["manifests"] if m["platform"]["architecture"] == arch)
    manifest = json.loads(get("manifests", digest))
    os.makedirs(dest)
    for layer in manifest["layers"]:
        with tempfile.TemporaryFile() as f:
            f.write(get("blobs", layer["digest"]))
            f.seek(0)
            with tarfile.open(fileobj=f, mode="r:*") as tar:
                for m in tar.getmembers():
                    path = os.path.join(dest, m.name)
                    base = os.path.basename(m.name)
                    if base.startswith(".wh."):
                        remove(os.path.join(dest, os.path.dirname(m.name), base[4:]))
                        continue
                    if m.isdev():
                        continue
                    if not m.isdir():
                        remove(path)  # a layer replaces files and symlinks of the layers below it
                    # tarfile's "tar" filter refuses paths that leave dest, also through symlinks
                    tar.extract(m, dest, filter="tar")
    config = json.loads(get("blobs", manifest["config"]["digest"]))
    with open(dest.rstrip("/") + ".image.json", "w") as f:
        json.dump({"repo": repo, "index": ref, "arch": arch, "manifest": digest,
                   "env": config["config"].get("Env", [])}, f, indent=1)


if __name__ == "__main__":
    main(*sys.argv[1:])
