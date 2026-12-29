#!/usr/bin/env python3
"""Download the layers of a Docker Hub image as uncompressed tar files, checked against its digest.

usage: image-layers.py REPO REFERENCE ARCH DEST     (REFERENCE: a tag or, for repeatable tests, sha256:...)

Only reads public images; nothing is unpacked or run. Prints the index digest to pin.
"""
import hashlib, json, os, sys, urllib.request, zlib

ACCEPT = ("application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, "
          "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json")


def main(repo, ref, arch, dest):
    done = os.path.join(dest, "digest")
    if ref.startswith("sha256:") and os.path.exists(done) and open(done).read() == ref:
        return print(ref)
    auth = f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{repo}:pull"
    token = json.load(urllib.request.urlopen(auth))["token"]

    def get(kind, name):
        r = urllib.request.Request(f"https://registry-1.docker.io/v2/{repo}/{kind}/{name}",
                                   headers={"Authorization": "Bearer " + token, "Accept": ACCEPT})
        data = urllib.request.urlopen(r).read()
        digest = "sha256:" + hashlib.sha256(data).hexdigest()
        if name.startswith("sha256:") and digest != name:
            sys.exit(f"{name}: got {digest}")
        return data, digest

    index, digest = get("manifests", ref)
    m = next(m for m in json.loads(index)["manifests"] if m["platform"]["architecture"] == arch)
    os.makedirs(dest, exist_ok=True)
    for i, layer in enumerate(json.loads(get("manifests", m["digest"])[0])["layers"]):
        data = get("blobs", layer["digest"])[0]
        if layer["mediaType"].endswith("gzip"):
            data = zlib.decompress(data, 31)
        elif not layer["mediaType"].endswith("tar"):
            sys.exit("unsupported layer type " + layer["mediaType"])
        with open(os.path.join(dest, f"{i:02}.tar"), "wb") as f:
            f.write(data)
    with open(done, "w") as f:
        f.write(digest)
    print(digest)


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    main(*sys.argv[1:])
