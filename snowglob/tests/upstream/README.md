# Upstream suites (manual, test-only)

This directory runs pinned upstream Linux test suites against **snowglob** in a disposable
environment. Nothing here is a product dependency; nothing here is part of `scripts/check.sh fast`
or `scripts/check.sh full`, and nothing runs on pull requests.

Run one suite (or all) locally after building the binary:

```sh
cargo build --locked --release -p snowglob-base-server --bin snowglob
python3 -I tests/upstream/run.py --suite gvisor-abi
python3 -I tests/upstream/run.py --suite all --prune-cache
```

`run.py` needs Python 3, `git`, `tar`, and a working Docker daemon. It fetches each pinned source
into `target/upstream-work`, builds a test image (`debian:13`, `python:3.12.16-alpine`, or
`postgres:17.12-alpine`), runs the same image natively as the baseline and inside snowglob, and
writes JSON/Markdown reports to `target/upstream-reports`. By default it removes the source,
image, container and snowglob server data after each suite; `--keep` keeps them for inspection and
`--prune-cache` also prunes Docker's build cache.

`--gate` makes a run fail if a test that passes natively does not pass on snowglob. Without
`--gate`, the run reports and exits 0 unless setup itself failed. Native failures are shown
separately and are not snowglob failures.

## The 10 suites

| Suite | Upstream pin | What it runs | Local result, 29 Dec 2026 (native → snowglob) |
|---|---|---|---|
| `gvisor-abi` | gVisor `95c0d9db` | 19 selected syscall test programs (read/write/open/dup/pipe/futex/epoll/eventfd/mmap/fork/exec/wait/timerfd/unlink/stat/getdents/prctl/pty/socket_unix_stream) | 9 pass, 5 fail, 5 timeout → 4 pass, 10 fail, 5 timeout; **5 regressions** |
| `open-posix` | LTP `f4654eea` | 137 selected Open POSIX `conformance` tests (pthread, fork, signal, mmap, timers, sem/mq) | 135 pass, 2 fail → 127 pass, 10 fail; **8 regressions** |
| `postgres-regress` | PostgreSQL `17.12` | 41-test `pg_regress` schedule (types, DDL/DML, errors, transactions, portals) | 41/41 pass → 39/41 pass; **1 regression** (2 tests), from the setup: see below |
| `kselftest-pidfd` | Linux `v6.18` (`7d0a66e4`) | 3 pidfd selftests (`pidfd_poll_test`, `pidfd_getfd_test`, `pidfd_wait`) | 3/3 pass → 1/3 pass; **2 regressions** |
| `ltp-syscalls` | LTP `f4654eea` | 70 selected syscall tests across files, mm, threads, timers, IPC, sockets, ids | 66 pass, 3 fail, 1 skip → same; 0 regressions |
| `cpython` | CPython `3.12.16` | 9 regression modules (`subprocess`, `signal`, `select`, `epoll`, `fork1`, `mmap`, `threading`, `pathlib`, `sqlite3`) | 9/9 → 9/9; 0 regressions |
| `pjdfstest` | pjdfstest `85a8aea9` | 191 filesystem test scripts (chmod, open, rename, link, unlink, mkdir/rmdir, symlink, truncate, chown, utimensat) | 189 pass, 1 fail, 1 timeout → same; 0 regressions |
| `sqlite` | SQLite `3.55.0` | 10 SQL/journal/WAL test files through `testfixture` | 8 pass, 2 fail → same; 0 regressions |
| `musl-libc-test` | libc-test `b7ec4679` | 140 functional and regression C tests | 117 pass, 22 fail, 1 timeout → 117 pass, 23 fail; 0 regressions |
| `fsx-rs` | fsx-rs `c194b7d4` | 5,000-operation filesystem exercise | pass → pass; 0 regressions |

Counts are one local run on Linux 6.8 with Docker; the pins and test lists are in
`manifest.json` and `cases/`. A count is not a security result; the suites check compatibility
and regression useful behavior, not snapshot isolation or tenant separation.

`rangetypes` and `multirangetypes` failed on snowglob because its template sets `random_page_cost = 1.1`
(`postgres/snowglob.conf`). The planner then reads some of their tables by an index, and queries without
`ORDER BY` give the same rows in another order. Native Postgres with that setting reorders them the same way.
`run.py` now starts Postgres with `-c random_page_cost=4`, the default the expected files assume, on both sides.

## Manual CI

`.github/workflows/upstream.yml` is `workflow_dispatch` only. It takes `suite` (one of the names
above or `all`), `baseline`, `gate`, and an optional `case_filter`. It builds the snowglob binary,
runs `tests/upstream/run.py`, uploads reports, and prunes Docker images/cache on the runner. It is
not triggered by pull requests, pushes, or a schedule.

## Pins and licences

`manifest.json` is the versioned pin list: upstream URL, exact revision, archive SHA-256 where a
tarball is used, and the upstream licence. Each source is fetched during the run; no upstream
source or test binary is committed or shipped. Keep notices with any evidence copied out of a
report. Several upstream suites are GPL-licensed and must remain build/test-only.
