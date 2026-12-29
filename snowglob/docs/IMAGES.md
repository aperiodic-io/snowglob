# Which popular images run on riscv64

*Kept as a report. The engines for RISC-V programs (JIT and interpreter), exact replay and ARM hosts were taken out in December 2026: snowglob runs `linux/amd64` images now, and which of those work is in [arch-popular-images.md](lab/arch-popular-images.md).*

Checked in December 2026 on Docker Hub: the 60 most pulled official images, plus images and tools that developers and agents use often.
"Available" means that the registry has a `linux/riscv64` manifest. ISA levels come from the attributes of every ELF file in the image and,
where a smoke test exists, from running it under qemu-user on a CPU without V (`snowglob/runtimes/smoke.py`). Data: `snowglob/runtimes/survey.jsonl`, made
by `survey.py`; pinned manifests: `roots.toml`.

## Summary

* **36 of 60** have riscv64: 31 as `latest`, 5 only under other tags. 24 have none, among them `node`, `mysql`, `mongo`, `mariadb` and `elasticsearch`.
* **RV64GC is enough for all of them except `ubuntu:latest`** (26.04), whose binaries need RVA23 including V. It stops with SIGILL on snowglob.
  `ubuntu:24.04` is RV64GC. Ubuntu-based images will move to 26.04 with time, so V is a matter of when, not if.
* Some libraries carry V code and choose at run time (libpixman, libgcrypt, SLEEF in Temurin, OpenBLAS). They work without V.
* No image needs RVA22 as a minimum.
* PyPI has few riscv64 wheels for numeric packages. The RISE project's index fills the gap.

## Official images with riscv64

| image | tag | base | level |
|---|---|---|---|
| adminer, alpine, bash, composer, docker, registry, traefik | latest | Alpine 3.25 | RV64GC |
| caddy | latest | Alpine 3.24 | RV64GC |
| rabbitmq | management-alpine | Alpine 3.25 | RV64GC |
| busybox, hello-world | latest | none | RV64GC |
| debian, drupal, golang, haproxy, httpd, matomo, memcached, nginx, php, phpmyadmin, postgres, redis, wordpress | latest | Debian 13 | RV64GC |
| buildpack-deps, nextcloud, perl, python, ruby, rust | latest | Debian 13 | RV64GC, optional V in libpixman |
| solr | latest | Ubuntu 24.04 | RV64GC, optional V in Java's libsleef |
| eclipse-temurin, gradle, tomcat | `*-noble` | Ubuntu 24.04 | RV64GC, optional V in Java's libsleef (Java 25) |
| maven | `*-temurin-17-noble` | Ubuntu 24.04 | RV64GC |
| **ubuntu** | latest | Ubuntu 26.04 | **RVA23, needs V** |

Also available: `rockylinux`, `almalinux:10-kitten`, `groovy`, `joomla`, `redmine`, `dart`, `prom/prometheus`, `alpine/git` (all RV64GC; `alpine/git` has optional V in libgcrypt).

## Official images without riscv64, and the best source

"Not found" means that we found no build, not that none exists. Checked in `latest` and the 100 newest tags.

| image | best source for riscv64 | tried here |
|---|---|---|
| node | unofficial-builds.nodejs.org, v24 LTS (glibc). Its builds from 26.1 on exist only with pointer compression (4 GiB heap). Alpine `nodejs` 26, Debian 13 `nodejs` 20, sid 24 | yes |
| mariadb | Alpine 3.25 `mariadb` 11.8, Debian 13 `mariadb-server` 11.8 | no |
| mysql | Debian sid `mysql-server` 9.7; otherwise MariaDB | no |
| percona | none found; MariaDB or MySQL packages | no |
| openjdk | deprecated upstream; `eclipse-temurin:*-noble`, Alpine `openjdk21`, `openjdk25` | yes |
| eclipse-mosquitto | Alpine `mosquitto` 2.1, Debian 2.0 | no |
| nats | Debian `nats-server` 2.10 (sid 2.15); static Go, easy to build | no |
| telegraf | official tarball `linux_riscv64` at dl.influxdata.com | no |
| influxdb | Debian `influxdb` 1.6 only, old | no |
| zookeeper | Debian `zookeeper` 3.9; Java, so also the Apache tarball on Temurin | no |
| cassandra, neo4j, logstash, elasticsearch, sonarqube | not found. Java programs, so a generic tarball on Temurin may work; bundled native libraries are the risk | no |
| kibana, ghost | not found; Node programs, need Node 24 as above and rebuilt native modules | no |
| amazonlinux, fedora | not found for these images; `rockylinux` or `almalinux:10-kitten` are the nearest | yes |
| mongo, couchdb, kong, chronograf, teamspeak | not found | – |

## Tools and extensions

| tool | image has riscv64 | best source | tried here |
|---|---|---|---|
| Node | no | see above | yes |
| Bun (`oven/bun`) | no | Arch Linux RISC-V, `bun` 1.4. This build runs JavaScript in the interpreter, without JIT | yes |
| Deno (`denoland/deno`) | no | Arch Linux RISC-V, `deno` 2.9 | yes |
| uv (`astral-sh/uv`) | no | riscv64 wheel on PyPI: `pip install uv`; Alpine `uv` | yes |
| Chromium (headless images) | no | Arch Linux RISC-V, `chromium` 159; openSUSE's riscv port has 155 | yes |
| pgvector (`pgvector/pgvector`) | no | in `postgres:17`: `apt-get install postgresql-17-pgvector` 0.8.0 from Debian. Alpine has 0.8.7 | yes |
| PostGIS (`postgis/postgis`) | no | same way: `postgresql-17-postgis-3` 3.5. Alpine has 3.7 | yes |
| TimescaleDB | no | Alpine `postgresql-timescaledb` 2.32 | no |
| DuckDB (`duckdb/duckdb`) | no | Python wheel from the RISE index; Debian sid has the command line tool | yes (wheel) |
| gcc | no | `buildpack-deps`, Alpine or Debian packages | yes |
| Valkey, Grafana, MinIO | no | Alpine packages | no |
| Erlang, Elixir, R, GHC, PyPy | no | Debian packages; Alpine for Erlang, Elixir, R | Erlang, in rabbitmq |
| Swift, Julia, ClickHouse, Qdrant | no | not found in Alpine or Debian | – |

The PGDG archive (apt.postgresql.org) has no riscv64, so extensions come from Debian and only for Debian's own major version, 17. The official
image's Postgres 17 loads them. For Postgres 18 only Debian sid and Alpine have packages.

### Python wheels

| on PyPI for riscv64 | only at pypi.riseproject.dev |
|---|---|
| uv, psycopg2-binary, pydantic-core, lxml, aiohttp | numpy, pandas, scipy, pyarrow, cryptography, pillow, duckdb |

`pip` prefers a newer source package over an older wheel and then compiles for a long time. Use `--only-binary :all:`:

```sh
pip install --only-binary :all: --extra-index-url https://pypi.riseproject.dev/simple/ numpy pandas
```

## Advice for templates

* Base images: Debian 13 or Alpine. For Ubuntu pin `24.04`.
* Ship our own `node`, `bun`, `deno`, `chromium` and `pgvector`/`postgis` images: these are the ones users will ask for and not find.
  Arch Linux RISC-V is a rolling community port, so pin and mirror what we take from it.
* The Arch and Ubuntu 26.04 C library is newer than 2.42 and depends on the terminal fix in `snowglob/runtimes/kernel-fixes.patch`.

How these images do on snowglob is in `snowglob/runtimes/README.md`; networking for `pip install` and friends in `snowglob/docs/NETWORK.md`.
