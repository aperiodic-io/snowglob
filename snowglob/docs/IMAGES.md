# Images

snowglob runs `linux/amd64` images only. The engines for RISC-V programs (JIT and interpreter), exact replay and ARM hosts were taken out in December 2026.

## Choosing a base image

* **Debian 13** (`debian:latest`) and **Alpine** (`alpine:latest`) are the best-supported bases. Both are small and have the packages developers and agents ask for.
* **Ubuntu**: pin `24.04` (`ubuntu:24.04`). `ubuntu:latest` moves to newer releases that may need CPU features snowglob does not provide.
* Images for `arm64` only do not work; snowglob runs on amd64 Linux only.

## Pulling images

* Public images from Docker Hub work without credentials. Private registries are added with `snowglob registry add HOST`.
* A missing public image answers 401 from Docker Hub, which snowglob reports as "no such repository, or it needs credentials" — check the image name and tag first.
* `SNOWGLOB_DOCKER_MIRROR=HOST` fetches Docker Hub's public images from a mirror you trust, such as `mirror.gcr.io`.

## What to watch for

* **Size**: `--image-mib` limits the largest image, unpacked (32 GiB by default, 4 GiB with `--multi` or `--demo`).
* **Packages**: `apt-get install` and `apk add` work inside a machine if the network policy allows it; see [NETWORK.md](NETWORK.md).
* **Python wheels**: `pip install` works for amd64 wheels from PyPI; see [NETWORK.md](NETWORK.md) for the network policy.

How images do on snowglob is in `snowglob/runtimes/README.md`; networking for `pip install` and friends in [NETWORK.md](NETWORK.md).
