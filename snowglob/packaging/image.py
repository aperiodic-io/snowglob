#!/usr/bin/env python3
"""Make a minimal container image without a container engine, byte for byte repeatable.

usage: image.py STAGE ARCH VERSION COMMIT EPOCH OUT.tar

One layer: the static binaries (CA certificates are built in), licences and SBOM, an empty /data, /data.network (for --network) and /tmp
owned by the unprivileged user 65532. The tar is an OCI layout that `docker load`, `podman load` and
`skopeo copy oci-archive:` read.
"""
import datetime, hashlib, io, json, os, sys, tarfile

UID = 65532


def main(stage, arch, version, commit, epoch, out):
    epoch = int(epoch)
    when = datetime.datetime.fromtimestamp(epoch, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    def entry(t, name, data=None, mode=0o644, uid=0):
        i = tarfile.TarInfo(name)
        i.mtime, i.mode, i.uid, i.gid = epoch, mode, uid, uid
        if data is None:
            i.type = tarfile.DIRTYPE
            return t.addfile(i)
        i.size = len(data)
        t.addfile(i, io.BytesIO(data))

    read = lambda n: open(os.path.join(stage, n), "rb").read()
    layer = io.BytesIO()
    with tarfile.open(fileobj=layer, mode="w", format=tarfile.USTAR_FORMAT) as t:
        entry(t, "data", mode=0o700, uid=UID)
        entry(t, "data.network", mode=0o700, uid=UID)
        for d in ("etc", "usr", "usr/bin", "usr/share", "usr/share/doc", "usr/share/doc/snowglob"):
            entry(t, d, mode=0o755)
        entry(t, "etc/passwd", f"root:x:0:0:root:/:/sbin/nologin\nsnowglob:x:{UID}:{UID}:snowglob:/data:/sbin/nologin\n".encode())
        entry(t, "etc/group", f"root:x:0:\nsnowglob:x:{UID}:\n".encode())
        entry(t, "tmp", mode=0o1777)
        for n in ("snowglob",):
            if os.path.exists(os.path.join(stage, n)):
                entry(t, "usr/bin/" + n, read(n), 0o755)
        for n in ("THIRD-PARTY.txt", "sbom.cdx.json"):
            entry(t, "usr/share/doc/snowglob/" + n, read(n))
    layer = layer.getvalue()
    sha = lambda b: hashlib.sha256(b).hexdigest()
    platform = {"architecture": {"x86_64": "amd64"}[arch], "os": "linux"}
    blobs = {}

    def blob(data, kind):
        data = data if isinstance(data, bytes) else json.dumps(data, sort_keys=True, separators=(",", ":")).encode()
        blobs[sha(data)] = data
        return {"mediaType": f"application/vnd.oci.image.{kind}", "digest": "sha256:" + sha(data), "size": len(data)}

    labels = {"org.opencontainers.image.version": version, "org.opencontainers.image.revision": commit, "org.opencontainers.image.title": "snowglob"}
    config = blob({
        **platform, "created": when,
        "config": {
            "User": f"{UID}:{UID}", "WorkingDir": "/data", "Volumes": {"/data": {}}, "ExposedPorts": {"8787/tcp": {}},
            "Entrypoint": ["/usr/bin/snowglob"], "Cmd": ["serve", "--listen", "0.0.0.0:8787", "--data", "/data"],
            "StopSignal": "SIGTERM", "Labels": labels,
        },
        "rootfs": {"type": "layers", "diff_ids": ["sha256:" + sha(layer)]},
        "history": [{"created": when, "created_by": "packaging/image.py"}],
    }, "config.v1+json")
    top = blob(layer, "layer.v1.tar")
    manifest = blob({"schemaVersion": 2, "mediaType": "application/vnd.oci.image.manifest.v1+json", "config": config, "layers": [top]}, "manifest.v1+json")
    tag = f"snowglob:{version}"
    manifest |= {"platform": platform, "annotations": {"io.containerd.image.name": "docker.io/library/" + tag, "org.opencontainers.image.ref.name": version}}
    path = lambda d: "blobs/sha256/" + d["digest"][7:]
    files = {
        "oci-layout": b'{"imageLayoutVersion":"1.0.0"}',
        "index.json": json.dumps({"schemaVersion": 2, "mediaType": "application/vnd.oci.image.index.v1+json", "manifests": [manifest]}).encode(),
        # For engines whose `load` predates OCI layouts.
        "manifest.json": json.dumps([{"Config": path(config), "RepoTags": [tag], "Layers": [path(top)]}]).encode(),
    }
    with tarfile.open(out, "w", format=tarfile.USTAR_FORMAT) as t:
        for d in ("blobs", "blobs/sha256"):
            entry(t, d, mode=0o755)
        for name, data in sorted({**files, **{"blobs/sha256/" + h: b for h, b in blobs.items()}}.items()):
            entry(t, name, data)
    print(f"{out}: {tag} {platform['architecture']}, {len(layer) >> 10} KiB")


if __name__ == "__main__":
    if len(sys.argv) != 7:
        sys.exit(__doc__)
    main(*sys.argv[1:])
