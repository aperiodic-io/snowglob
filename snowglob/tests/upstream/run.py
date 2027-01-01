#!/usr/bin/env python3
"""Run pinned upstream Linux test suites against snowglob, manually.

  python3 -I tests/upstream/run.py --suite gvisor-abi
  python3 -I tests/upstream/run.py --suite all --baseline --gate
  python3 -I tests/upstream/run.py --suite sqlite --keep

Each suite is fetched at a pinned revision (manifest.json), built in Docker,
compared with the same image running natively (unless --no-baseline), and
reported as PASS/FAIL/SKIP/TIMEOUT per test.  Native failures are reported
separately; only a case that passes natively and not on snowglob is a
regression.  --gate makes regressions exit 1; without it the run reports.

The suite source trees, build contexts, images and snowglob server data are
removed after the run unless --keep is given.  Use --work to place temporary
files outside the repository.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import pathlib
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
import zipfile
from dataclasses import dataclass
from typing import Callable

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]  # snowglob/
MANIFEST = json.loads((HERE / "manifest.json").read_text())
SUITES = list(MANIFEST["suites"])
sys.path.insert(0, str(ROOT / "sdk/python/src"))
from snowglob import Snowglob, RequestTimeout  # noqa: E402

SNOWGLOB_BIN = pathlib.Path(os.environ.get("SNOWGLOB_BIN", ROOT / "target/release/snowglob"))
REPORTS = ROOT / "target/upstream-reports"
WORK_DEFAULT = ROOT / "target/upstream-work"


@dataclass
class Case:
    name: str
    command: str
    timeout: int = 25
    kind: str = "exit0"


@dataclass
class Built:
    image: str
    cases: list[Case]
    cases_lister: Callable[[str], list[Case]] | None = None


def say(msg: str) -> None:
    print(f"[upstream] {msg}", flush=True)


def disk_free() -> str:
    u = shutil.disk_usage(ROOT)
    return f"{u.free / (1 << 30):.1f} GiB free"


def run_cmd(cmd: list[str], *, cwd: pathlib.Path | None = None, timeout: int | None = None,
            log: pathlib.Path | None = None) -> subprocess.CompletedProcess:
    if log:
        log.parent.mkdir(parents=True, exist_ok=True)
        with log.open("w") as f:
            p = subprocess.run(cmd, cwd=cwd, stdout=f, stderr=subprocess.STDOUT, timeout=timeout)
        if p.returncode != 0:
            text = log.read_text(errors="replace").splitlines()
            raise RuntimeError(f"command failed ({p.returncode}): {' '.join(cmd)}\n" + "\n".join(text[-80:]))
        return p
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=timeout, check=True)


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def download(url: str, dest: pathlib.Path, digest: str | None = None) -> pathlib.Path:
    dest.parent.mkdir(parents=True, exist_ok=True)
    if dest.exists() and (digest is None or sha256_file(dest) == digest):
        return dest
    say(f"fetch {url}")
    tmp = dest.with_suffix(dest.suffix + ".tmp")
    with urllib.request.urlopen(url, timeout=180) as r, tmp.open("wb") as f:
        while True:
            b = r.read(1 << 20)
            if not b:
                break
            f.write(b)
    if digest is not None:
        got = sha256_file(tmp)
        if got != digest:
            tmp.unlink(missing_ok=True)
            raise RuntimeError(f"{url}: sha256 {got}, expected {digest}")
    tmp.replace(dest)
    return dest


def git_fetch(url: str, revision: str, dest: pathlib.Path) -> None:
    if dest.exists() and (dest / ".git").exists():
        try:
            head = run_cmd(["git", "-C", str(dest), "rev-parse", "HEAD"]).stdout.strip()
            if head == revision:
                return
        except Exception:
            pass
        shutil.rmtree(dest)
    if dest.exists():
        shutil.rmtree(dest)
    dest.mkdir(parents=True)
    say(f"fetch {url} @ {revision[:12]}")
    run_cmd(["git", "init", "-q"], cwd=dest)
    run_cmd(["git", "remote", "add", "origin", url], cwd=dest)
    run_cmd(["git", "fetch", "-q", "--depth", "1", "origin", revision], cwd=dest, timeout=600)
    run_cmd(["git", "checkout", "-q", "FETCH_HEAD"], cwd=dest)
    head = run_cmd(["git", "-C", str(dest), "rev-parse", "HEAD"]).stdout.strip()
    if head != revision:
        raise RuntimeError(f"{url}: checked out {head}, expected {revision}")


def write(path: pathlib.Path, text: str) -> pathlib.Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    return path


def cases_file(name: str) -> list[str]:
    return [l.strip() for l in (HERE / "cases" / f"{name}.txt").read_text().splitlines() if l.strip()]


def docker_build(ctx: pathlib.Path, tag: str, log: pathlib.Path, jobs: int) -> None:
    say(f"build image {tag}")
    run_cmd(["docker", "build", "--quiet", "--build-arg", f"JOBS={jobs}", "-t", tag, str(ctx)],
            log=log, timeout=2400)


def docker_query(image: str, shell: str) -> list[str]:
    p = run_cmd(["docker", "run", "--rm", image, "sh", "-c", shell])
    return [l for l in p.stdout.splitlines() if l.strip()]


def docker_rmi(tag: str) -> None:
    subprocess.run(["docker", "rmi", "-f", tag], capture_output=True)


def extract_tar(archive: pathlib.Path, dest: pathlib.Path, args: list[str]) -> None:
    dest.mkdir(parents=True, exist_ok=True)
    run_cmd(["tar", "-xf", str(archive), "-C", str(dest), *args], timeout=600)


def copy_tree(src: pathlib.Path, dst: pathlib.Path) -> None:
    if dst.exists():
        shutil.rmtree(dst)
    shutil.copytree(src, dst, symlinks=True)


def base_dockerfile(name: str) -> pathlib.Path:
    return HERE / "Dockerfile"


# ---- suite builders ---------------------------------------------------------------------------
def build_gvisor(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["gvisor-abi"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    git_fetch(m["upstream"], m["revision"], ctx / "gvisor")
    deps = ctx / "deps"
    deps.mkdir()
    for name, d in m["deps"].items():
        download(d["url"], deps / f"{name}.tar.gz", d["sha256"])
    shutil.copy2(HERE / "gvisor.py", ctx / "gvisor.py")
    copy_tree(HERE / "cases", ctx / "cases")
    names = " ".join(cases_file("gvisor"))
    write(ctx / "Dockerfile", f"""\
FROM debian:13 AS build
ARG JOBS=4
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends ca-certificates cmake g++ make python3 >/dev/null && rm -rf /var/lib/apt/lists/*
COPY gvisor /src/gvisor
COPY deps /src/deps
COPY gvisor.py /src/gvisor.py
COPY cases/gvisor.txt /src/gvisor.txt
RUN set -e; mkdir -p /deps/src /deps/build /deps/prefix /out; \\
    for d in /src/deps/*.tar.gz; do tar -xzf "$d" -C /deps/src; done; \\
    cmake -S /deps/src/abseil-cpp-20260817.0 -B /deps/build/abseil -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/deps/prefix -DABSL_BUILD_TESTING=OFF -DABSL_ENABLE_INSTALL=ON -DCMAKE_POSITION_INDEPENDENT_CODE=ON >/tmp/absl.log 2>&1; \\
    cmake --build /deps/build/abseil -j"$JOBS" >>/tmp/absl.log 2>&1; cmake --install /deps/build/abseil >>/tmp/absl.log 2>&1; \\
    cmake -S /deps/src/googletest-1.18.0 -B /deps/build/gtest -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/deps/prefix -DBUILD_GMOCK=ON -DINSTALL_GTEST=ON -DCMAKE_POSITION_INDEPENDENT_CODE=ON >/tmp/gtest.log 2>&1; \\
    cmake --build /deps/build/gtest -j"$JOBS" >>/tmp/gtest.log 2>&1; cmake --install /deps/build/gtest >>/tmp/gtest.log 2>&1; \\
    cmake -S /deps/src/benchmark-1.10.0 -B /deps/build/bench -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/deps/prefix -DBENCHMARK_ENABLE_TESTING=OFF -DBENCHMARK_ENABLE_GTEST_TESTS=OFF -DCMAKE_POSITION_INDEPENDENT_CODE=ON >/tmp/bench.log 2>&1; \\
    cmake --build /deps/build/bench -j"$JOBS" >>/tmp/bench.log 2>&1; cmake --install /deps/build/bench >>/tmp/bench.log 2>&1; \\
    cd /src && python3 /src/gvisor.py -j "$JOBS" /src/gvisor /deps/prefix /out $(cat /src/gvisor.txt)
FROM debian:13
COPY --from=build /out/bin /opt/eval/gvisor
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    cases = [Case(n, f"/opt/eval/gvisor/{n} --gtest_brief=1", 25, "gvisor") for n in cases_file("gvisor")]
    return Built(image, cases)


def build_ltp(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["ltp-syscalls"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    git_fetch(m["upstream"], m["revision"], ctx / "ltp")
    copy_tree(HERE / "cases", ctx / "cases")
    write(ctx / "Dockerfile", """\
FROM debian:13 AS build
ARG JOBS=4
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends autoconf automake m4 make gcc libc6-dev pkg-config >/dev/null && rm -rf /var/lib/apt/lists/*
COPY ltp /src/ltp
COPY cases/ltp.txt /src/ltp-cases.txt
RUN set -e; cd /src/ltp; autoreconf -fi >/tmp/autoreconf.log 2>&1; ./configure --prefix=/opt/ltp --without-tirpc --without-numa >/tmp/configure.log 2>&1; \
    make -C lib -j"$JOBS" >/tmp/lib.log 2>&1; make -C testcases/kernel/syscalls -j"$JOBS" >/tmp/syscalls.log 2>&1; \
    mkdir -p /out; while read name path; do [ -z "$name" ] && continue; cp "/src/ltp/$path" "/out/$name"; done < /src/ltp-cases.txt
FROM debian:13
COPY --from=build /out /opt/eval/ltp
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    cases = []
    for line in cases_file("ltp"):
        name = line.split()[0]
        cases.append(Case(name, f"/opt/eval/ltp/{name}", 20, "ltp"))
    return Built(image, cases)


def build_pjdfstest(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["pjdfstest"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    git_fetch(m["upstream"], m["revision"], ctx / "pjdfstest")
    write(ctx / "Dockerfile", """\
FROM debian:13 AS build
ARG JOBS=4
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends autoconf automake make gcc libc6-dev >/dev/null && rm -rf /var/lib/apt/lists/*
COPY pjdfstest /src/pjdfstest
RUN cd /src/pjdfstest && autoreconf -ifs >/tmp/autoreconf.log 2>&1 && ./configure >/tmp/configure.log 2>&1 && make -j"$JOBS" pjdfstest >/tmp/build.log 2>&1
FROM debian:13
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends perl openssl >/dev/null && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/pjdfstest/pjdfstest /opt/eval/pjdfstest/pjdfstest
COPY --from=build /src/pjdfstest/tests /opt/eval/pjdfstest/tests
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    dirs = ["chmod", "open", "rename", "link", "unlink", "mkdir", "rmdir", "symlink", "truncate",
            "ftruncate", "chown", "utimensat"]
    paths = docker_query(image, "find " + " ".join(f"/opt/eval/pjdfstest/tests/{d}" for d in dirs)
                         + " -name '*.t' | sort")
    cases = [Case(p.split("/opt/eval/pjdfstest/tests/")[1], f"sh {p}", 40, "pjdfstest") for p in paths]
    return Built(image, cases)


def build_fsx(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["fsx-rs"]
    # Build outside the snowglob workspace: cargo otherwise rejects a checkout below another Cargo.toml.
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="snowglob-fsx-"))
    try:
        src = tmp / "fsx-rs"
        git_fetch(m["upstream"], m["revision"], src)
        say("cargo build fsx-rs")
        run_cmd(["cargo", "build", "--release", "-j", str(jobs)], cwd=src, timeout=600, log=work / "cargo.log")
        ctx = work / "ctx"
        ctx.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src / "target/release/fsx", ctx / "fsx")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    write(ctx / "Dockerfile", "FROM debian:13\nCOPY fsx /opt/eval/fsx\n")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    return Built(image, [Case("fsx-5000", "/opt/eval/fsx /tmp/t/fsx -N 5000 -S 1 -P /tmp/t", 30, "fsx")])


def build_libc_test(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["musl-libc-test"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    git_fetch(m["upstream"], m["revision"], ctx / "libc-test")
    write(ctx / "Dockerfile", """\
FROM debian:13 AS build
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends build-essential >/dev/null && rm -rf /var/lib/apt/lists/*
COPY libc-test /src/libc-test
RUN cd /src/libc-test && cp config.mak.def config.mak && make -j1 B=/build >/tmp/build.log 2>&1 || true
FROM debian:13
COPY --from=build /build /opt/eval/libc-test
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    paths = docker_query(image, "find /opt/eval/libc-test/functional /opt/eval/libc-test/regression -name '*.exe' ! -name '*-static.exe' | sort")
    cases = [Case(p.split("/opt/eval/libc-test/")[1], p, 20, "exit0") for p in paths]
    return Built(image, cases)


def build_open_posix(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["open-posix"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    git_fetch(m["upstream"], m["revision"], ctx / "ltp")
    copy_tree(HERE / "cases", ctx / "cases")
    write(ctx / "Dockerfile", """\
FROM debian:13 AS build
ARG JOBS=4
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends autoconf automake m4 make gcc libc6-dev pkg-config >/dev/null && rm -rf /var/lib/apt/lists/*
COPY ltp /src/ltp
RUN set -e; cd /src/ltp; autoreconf -fi >/tmp/autoreconf.log 2>&1; ./configure --without-tirpc --without-numa >/tmp/configure.log 2>&1; \
    cd testcases/open_posix_testsuite; ./configure --prefix=/opt/openposix >/tmp/config2.log 2>&1; make -j"$JOBS" conformance-all >/tmp/build.log 2>&1; \
    mkdir -p /out; find . -name '*.run-test' -executable -print0 | xargs -0 cp --parents -t /out
FROM debian:13
COPY --from=build /out /opt/eval/open_posix
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    cases = [Case(rel, f"/opt/eval/open_posix/{rel}", 25, "exit0") for rel in cases_file("open_posix")]
    return Built(image, cases)


def build_cpython(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["cpython"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    tarball = download(m["tarball"]["url"], work / "python.tgz", m["tarball"]["sha256"])
    extract_tar(tarball, ctx, ["--strip-components=2", "Python-3.12.16/Lib/test"])
    # tar leaves ctx/test; the next line keeps the Docker build context small.
    write(ctx / "Dockerfile", """\
FROM python:3.12.16-alpine
COPY test /usr/local/lib/python3.12/test
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    cases = [Case(mname, f"python3 -m test {mname}", 50, "cpython") for mname in cases_file("cpython")]
    return Built(image, cases)


# random_page_cost=4, Postgres's default, on both sides: snowglob's template sets 1.1 (postgres/snowglob.conf), and with it the planner
# reads some tables of rangetypes and multirangetypes by their index. Queries without ORDER BY then give the same rows in another order,
# natively too, and pg_regress counts that as a failure.
PG_RUN = r"""set -e
rm -rf /tmp/pgdata /tmp/pgsock /tmp/pgreg
mkdir -p /tmp/pgdata /tmp/pgsock /tmp/pgreg
chown -R postgres:postgres /tmp/pgdata /tmp/pgsock /tmp/pgreg
su postgres -s /bin/sh -c 'initdb -D /tmp/pgdata -A trust > /tmp/init.log 2>&1 && pg_ctl -D /tmp/pgdata -o "-k /tmp/pgsock -h 127.0.0.1 -p 5432 -c random_page_cost=4" -l /tmp/pg.log start >/dev/null && cd /tmp/pgreg && /usr/local/lib/postgresql/pgxs/src/test/regress/pg_regress --inputdir=/regress --expecteddir=/regress --outputdir=/tmp/pgreg --bindir=/usr/local/bin --dlpath=/regress --schedule=/regress/schedule --no-locale --encoding=UTF8 --port=5432 --host=127.0.0.1 --user=postgres; rc=$?; echo PG_RC=$rc; pg_ctl -D /tmp/pgdata stop >/dev/null 2>&1; exit $rc'"""


def build_postgres(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["postgres-regress"]
    ctx = work / "ctx"
    reg = ctx / "regress"
    ctx.mkdir(parents=True, exist_ok=True)
    tarball = download(m["tarball"]["url"], work / "postgres.tar.bz2", m["tarball"]["sha256"])
    extract_tar(tarball, reg, ["--strip-components=4",
                               "postgresql-17.12/src/test/regress/sql",
                               "postgresql-17.12/src/test/regress/expected",
                               "postgresql-17.12/src/test/regress/data",
                               "postgresql-17.12/src/test/regress/parallel_schedule",
                               "postgresql-17.12/src/test/regress/resultmap"])
    extract_tar(tarball, ctx, ["--strip-components=4", "postgresql-17.12/src/test/regress/regress.c"])
    write(reg / "schedule", (HERE / "cases/postgres.schedule").read_text())
    write(ctx / "Dockerfile", """\
FROM postgres:17.12-alpine AS build
RUN apk add --no-cache gcc musl-dev
COPY regress.c /tmp/regress.c
RUN gcc -shared -fPIC -O2 -I/usr/local/include/postgresql/server -I/usr/local/include/postgresql/internal /tmp/regress.c -o /tmp/regress.so
FROM postgres:17.12-alpine
COPY regress /regress
COPY --from=build /tmp/regress.so /regress/regress.so
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    return Built(image, [Case("pg_regress-schedule", PG_RUN, 150, "postgres")])


def build_sqlite(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["sqlite"]
    ctx = work / "ctx"
    ctx.mkdir(parents=True, exist_ok=True)
    archive = download(m["tarball"]["url"], work / "sqlite.zip", m["tarball"]["sha256"])
    with zipfile.ZipFile(archive) as z:
        z.extractall(ctx)
    # The zip contains sqlite-src-3550000/; copy it beside the Dockerfile.
    extracted = ctx / "sqlite-src-3550000"
    if not extracted.exists():
        dirs = [p for p in ctx.iterdir() if p.is_dir() and p.name.startswith("sqlite-src")]
        if not dirs:
            raise RuntimeError("sqlite source directory not found")
        extracted = dirs[0]
    src = ctx / "src"
    extracted.rename(src)
    # zipfile does not restore Unix execute bits; SQLite's configure/autosetup scripts need them.
    for f in src.rglob("*"):
        if f.is_file():
            f.chmod(f.stat().st_mode | 0o111)
    write(ctx / "Dockerfile", """\
FROM debian:13 AS build
ARG JOBS=4
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends gcc make tcl-dev tcl >/dev/null && rm -rf /var/lib/apt/lists/*
COPY src /src
WORKDIR /src
RUN sh ./configure --disable-dependency-tracking >/tmp/configure.log 2>&1 && make -j"$JOBS" testfixture >/tmp/build.log 2>&1
FROM debian:13
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends tcl >/dev/null && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/testfixture /opt/eval/sqlite/testfixture
COPY --from=build /src/test /opt/eval/sqlite/test
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    cases = [Case(t, f"/opt/eval/sqlite/testfixture /opt/eval/sqlite/test/{t}.test", 30, "exit0")
             for t in cases_file("sqlite")]
    return Built(image, cases)


KSELFTEST_FILES = [
    "kselftest.h", "kselftest_harness.h", "lib.mk", "clone3/clone3_selftests.h",
    "pidfd/Makefile", "pidfd/config", "pidfd/pidfd.h", "pidfd/pidfd_bind_mount.c",
    "pidfd/pidfd_exec_helper.c", "pidfd/pidfd_fdinfo_test.c", "pidfd/pidfd_file_handle_test.c",
    "pidfd/pidfd_getfd_test.c", "pidfd/pidfd_info_test.c", "pidfd/pidfd_open_test.c",
    "pidfd/pidfd_poll_test.c", "pidfd/pidfd_setattr_test.c", "pidfd/pidfd_setns_test.c",
    "pidfd/pidfd_test.c", "pidfd/pidfd_wait.c", "pidfd/pidfd_xattr_test.c",
]


def build_kselftest(work: pathlib.Path, image: str, jobs: int) -> Built:
    m = MANIFEST["suites"]["kselftest-pidfd"]
    ctx = work / "ctx"
    base = "https://raw.githubusercontent.com/torvalds/linux/" + m["revision"] + "/tools/testing/selftests/"
    for f in KSELFTEST_FILES:
        download(base + f, ctx / "kselftest" / f)
    names = " ".join(cases_file("kselftest"))
    write(ctx / "Dockerfile", f"""\
FROM debian:13 AS build
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends gcc libc6-dev >/dev/null && rm -rf /var/lib/apt/lists/*
COPY kselftest /src
RUN set -e; mkdir -p /out; cd /src; for n in {names}; do gcc -O1 -pthread -I. -Ipidfd -o /out/$n pidfd/$n.c; done
FROM debian:13
COPY --from=build /out /opt/eval/kselftest
""")
    docker_build(ctx, image, work / "docker-build.log", jobs)
    cases = [Case(n, f"/opt/eval/kselftest/{n}", 20, "kselftest") for n in cases_file("kselftest")]
    return Built(image, cases)


BUILDERS: dict[str, Callable[[pathlib.Path, str, int], Built]] = {
    "gvisor-abi": build_gvisor,
    "ltp-syscalls": build_ltp,
    "musl-libc-test": build_libc_test,
    "open-posix": build_open_posix,
    "pjdfstest": build_pjdfstest,
    "fsx-rs": build_fsx,
    "kselftest-pidfd": build_kselftest,
    "cpython": build_cpython,
    "postgres-regress": build_postgres,
    "sqlite": build_sqlite,
}


# ---- result classification -------------------------------------------------------------------
def classify(kind: str, rc: int, out: str, timed: bool) -> str:
    if timed or rc == 124:
        return "timeout"
    if kind == "gvisor":
        return "pass" if rc == 0 and "[  FAILED  ]" not in out else "fail"
    if kind == "ltp":
        if rc == 32 or "TCONF" in out:
            return "skip"
        if re.search(r"\b(TFAIL|TBROK|FAIL\s+:|BROK\s+:)", out):
            return "fail"
        return "pass" if rc in (0, 4) else "fail"
    if kind == "pjdfstest":
        bad = len(re.findall(r"^not ok\b", out, re.M))
        good = len(re.findall(r"^ok\b", out, re.M))
        return "fail" if bad or rc != 0 or good == 0 else "pass"
    if kind == "fsx":
        return "pass" if rc == 0 and "A-OK" in out else "fail"
    if kind == "cpython":
        return "pass" if rc == 0 and "Result: SUCCESS" in out else "fail"
    if kind == "postgres":
        if re.search(r"^not ok\b", out, re.M):
            return "fail"
        return "pass" if rc == 0 and re.search(r"# All \d+ tests passed", out) else "fail"
    if kind == "kselftest":
        mt = re.search(r"# Totals: pass:(\d+) fail:(\d+) xfail:(\d+) xpass:(\d+) skip:(\d+) error:(\d+)", out)
        if mt:
            p, f, xf, xp, sk, err = map(int, mt.groups())
            return "pass" if f == 0 and err == 0 and p > 0 else "fail"
        return "pass" if rc == 0 else "fail"
    return "pass" if rc == 0 else "fail"


# ---- native baseline and snowglob execution ----------------------------------------------------
class Native:
    def __init__(self, image: str):
        self.name = f"snowglob-upstream-native-{os.getpid()}"
        subprocess.run(["docker", "rm", "-f", self.name], capture_output=True)
        # The guest root is a privileged machine of its own; the native reference
        # needs the same capabilities and must not be stopped by Docker's default seccomp profile.
        run_cmd(["docker", "run", "-d", "--name", self.name, "--cap-add=ALL",
                 "--security-opt", "seccomp=unconfined", "--entrypoint", "sh", image, "-c", "sleep infinity"])

    def run(self, script: str, timeout: int) -> tuple[int, str, bool]:
        try:
            p = subprocess.run(["docker", "exec", self.name, "sh", "-c", script],
                               capture_output=True, text=True, timeout=timeout + 15)
            return p.returncode, p.stdout + p.stderr, False
        except subprocess.TimeoutExpired as e:
            out = ""
            if e.stdout:
                out += e.stdout.decode(errors="replace") if isinstance(e.stdout, bytes) else e.stdout
            if e.stderr:
                out += e.stderr.decode(errors="replace") if isinstance(e.stderr, bytes) else e.stderr
            return 124, out, True

    def close(self) -> None:
        subprocess.run(["docker", "rm", "-f", self.name], capture_output=True)


def free_port() -> int:
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


class SnowglobServer:
    def __init__(self, image: str, work: pathlib.Path, cpus: int):
        self.data = work / "data"
        if self.data.exists():
            shutil.rmtree(self.data)
        self.data.mkdir(parents=True)
        self.log = work / "snowglob.log"
        self.port = free_port()
        say(f"load image into snowglob data dir {self.data}")
        save = subprocess.Popen(["docker", "save", image], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        load = subprocess.run([str(SNOWGLOB_BIN), "image", "load", "-", "--data", str(self.data)],
                              stdin=save.stdout, capture_output=True, text=True)
        if save.stdout:
            save.stdout.close()
        save.wait()
        if load.returncode != 0:
            raise RuntimeError("snowglob image load failed: " + (load.stdout + load.stderr)[-2000:])
        self.f = self.log.open("w")
        self.proc = subprocess.Popen([str(SNOWGLOB_BIN), "serve", "--listen", f"127.0.0.1:{self.port}",
                                      "--data", str(self.data), "--image", f"local:{image}",
                                      "--cpus", str(cpus), "--memory-mib", "1024", "--image-mib", "2048",
                                      "--disk-mib", "1024"], stdout=self.f, stderr=subprocess.STDOUT)
        self.key = ""
        deadline = time.time() + 240
        while time.time() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError("snowglob server ended:\n" + self.log.read_text(errors="replace")[-4000:])
            text = self.log.read_text(errors="replace")
            if "template default is ready" in text:
                # stdout is a file: the first keys are in the data directory, not in the log.
                keys = self.data / "initial-keys"
                m = re.search(r"^API key: (\S+)", keys.read_text() if keys.exists() else "", re.M)
                if m:
                    self.key = m.group(1)
                    self.client = Snowglob(f"http://127.0.0.1:{self.port}", self.key)
                    return
            if "template default failed" in text:
                raise RuntimeError("template failed:\n" + text[-4000:])
            time.sleep(0.2)
        raise RuntimeError("timed out waiting for snowglob template:\n" + self.log.read_text(errors="replace")[-4000:])

    def run_case(self, case: Case, m) -> tuple[int, str, bool]:
        script = f"rm -rf /tmp/t; mkdir -p /tmp/t; cd /tmp/t; timeout {case.timeout} sh -c {shlex.quote(case.command)}"
        try:
            r = m.exec(script, timeout=case.timeout + 25)
            return r.exit_code, r.output, bool(r.timed_out)
        except RequestTimeout as e:
            return 124, repr(e), True
        except Exception as e:
            return 125, repr(e), "timeout" in repr(e).lower()

    def close(self) -> None:
        try:
            self.proc.terminate()
            self.proc.wait(timeout=10)
        except Exception:
            self.proc.kill()
            self.proc.wait()
        try:
            self.f.close()
        except Exception:
            pass


# ---- one suite -------------------------------------------------------------------------------
def run_suite(name: str, work_root: pathlib.Path, *, baseline: bool, keep: bool, jobs: int,
               only_case: str | None = None, prune_cache: bool = False) -> dict:
    work = work_root / name
    if work.exists() and not keep:
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)
    image = f"snowglob-upstream-{name}:local"
    t0 = time.time()
    say(f"=== {name}: {MANIFEST['suites'][name]['title']} ===")
    say(f"disk before: {disk_free()}")
    rows: list[dict] = []
    native = None
    server = None
    try:
        built = BUILDERS[name](work, image, jobs)
        cases = built.cases
        if only_case:
            cases = [c for c in cases if only_case in c.name]
            if not cases:
                raise RuntimeError(f"no case matches {only_case!r}")
        if baseline:
            say("start native baseline container")
            native = Native(image)
        say("start snowglob server")
        server = SnowglobServer(image, work, cpus=min(4, os.cpu_count() or 1))
        with server.client.machine() as m:
            for case in cases:
                script = f"rm -rf /tmp/t; mkdir -p /tmp/t; cd /tmp/t; timeout {case.timeout} sh -c {shlex.quote(case.command)}"
                nstat, nrc, nsec = "-", 0, 0.0
                if native:
                    nt0 = time.time()
                    nrc, nout, ntimed = native.run(script, case.timeout)
                    nsec = round(time.time() - nt0, 3)
                    nstat = classify(case.kind, nrc, nout, ntimed)
                st0 = time.time()
                src, sout, stimed = server.run_case(case, m)
                ssec = round(time.time() - st0, 3)
                sstat = classify(case.kind, src, sout, stimed)
                rows.append({"case": case.name, "native": nstat, "snowglob": sstat,
                             "native_rc": nrc, "snowglob_rc": src,
                             "native_sec": nsec, "snowglob_sec": ssec})
                print(f"{name:16} {case.name:46} native={nstat:7} snowglob={sstat:7}", flush=True)
    finally:
        if server:
            server.close()
        if native:
            native.close()
        if not keep:
            shutil.rmtree(work, ignore_errors=True)
            docker_rmi(image)
            if prune_cache:
                subprocess.run(["docker", "builder", "prune", "-f"], capture_output=True)
        say(f"disk after: {disk_free()}")

    # summaries
    from collections import Counter
    summary = {"suite": name, "image": image, "seconds": round(time.time() - t0, 1), "cases": rows,
               "native": dict(Counter(r["native"] for r in rows)),
               "snowglob": dict(Counter(r["snowglob"] for r in rows))}
    if baseline:
        regressions = [r["case"] for r in rows if r["native"] == "pass" and r["snowglob"] != "pass"]
        improvements = [r["case"] for r in rows if r["native"] != "pass" and r["snowglob"] == "pass"]
        summary["regressions"] = regressions
        summary["native_not_pass_snowglob_pass"] = improvements
        say(f"summary: native={summary['native']} snowglob={summary['snowglob']}")
        say(f"regressions (native pass, snowglob not): {len(regressions)} {regressions[:20]}")
        say(f"native-not-pass, snowglob-pass: {len(improvements)} {improvements[:20]}")
    else:
        summary["regressions"] = [r["case"] for r in rows if r["snowglob"] != "pass"]
        summary["native_not_pass_snowglob_pass"] = []
        say(f"summary (no native baseline): snowglob={summary['snowglob']}")
    return summary

def write_report(results: list[dict]) -> pathlib.Path:
    REPORTS.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S", time.gmtime())
    name = "-".join(r["suite"] for r in results) if len(results) <= 2 else "all"
    jpath = REPORTS / f"{name}-{stamp}.json"
    mpath = REPORTS / f"{name}-{stamp}.md"
    jpath.write_text(json.dumps(results, indent=1))
    lines = ["# Upstream suite report", "", f"UTC: {stamp}", ""]
    for r in results:
        lines += [f"## {r['suite']}", "",
                  f"Native: {r['native']}  ",
                  f"Snowglob: {r['snowglob']}  ",
                  f"Regressions: {len(r['regressions'])}  ",
                  f"Time: {r['seconds']} s", ""]
        if r["regressions"]:
            lines += ["Regressions (native pass, snowglob not): " + ", ".join(r["regressions"]), ""]
        lines += ["| case | native | snowglob | native s | snowglob s |", "|---|---|---|---:|---:|"]
        for row in r["cases"]:
            lines.append(f"| {row['case']} | {row['native']} | {row['snowglob']} | {row['native_sec']} | {row['snowglob_sec']} |")
        lines.append("")
    mpath.write_text("\n".join(lines))
    say(f"report: {jpath}")
    say(f"report: {mpath}")
    return jpath


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--suite", choices=SUITES + ["all"], default="all")
    ap.add_argument("--no-baseline", action="store_true", help="do not run the native Docker baseline")
    ap.add_argument("--baseline", action="store_true", help="run the native Docker baseline (default unless --no-baseline)")
    ap.add_argument("--gate", action="store_true", help="exit 1 if a native-pass test does not pass on snowglob")
    ap.add_argument("--keep", action="store_true", help="keep build context, image and snowglob data for inspection")
    ap.add_argument("--work", type=pathlib.Path, default=WORK_DEFAULT)
    ap.add_argument("--jobs", type=int, default=min(8, os.cpu_count() or 4))
    ap.add_argument("--case", default=None, help="run only cases whose name contains this substring")
    ap.add_argument("--prune-cache", action="store_true", help="also run docker builder prune after each suite")
    a = ap.parse_args()
    if not SNOWGLOB_BIN.is_file():
        print(f"error: snowglob binary not found: {SNOWGLOB_BIN}; build with cargo build --release -p snowglob-base-server --bin snowglob", file=sys.stderr)
        return 2
    want = SUITES if a.suite == "all" else [a.suite]
    baseline = not a.no_baseline
    results = []
    failed_infra = 0
    for name in want:
        try:
            results.append(run_suite(name, a.work, baseline=baseline, keep=a.keep, jobs=a.jobs,
                                     only_case=a.case, prune_cache=a.prune_cache))
        except Exception as e:
            failed_infra += 1
            print(f"[upstream] {name}: FAILED TO RUN: {e}", file=sys.stderr, flush=True)
            if a.suite != "all":
                raise
    if results:
        write_report(results)
    regressions = sum(len(r["regressions"]) for r in results)
    if failed_infra:
        print(f"[upstream] {failed_infra} suite(s) failed to run", file=sys.stderr)
        return 2
    if a.gate and regressions:
        print(f"[upstream] {regressions} regression(s); gate is on", file=sys.stderr)
        return 1
    print(f"[upstream] done: {len(results)} suite(s), {regressions} regression(s) native-pass -> snowglob-not-pass; gate={'on' if a.gate else 'off'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
