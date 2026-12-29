# Linux compatibility suite

**mote can't run this suite any more.** Its programs and expected results are for riscv64, and the engines for them were taken out in December 2026
([removal.md](../docs/lab/removal.md)). It still runs on qemu-user and on a riscv64 kernel. Our kernel is compared with Linux by `crates/crystal/tests/abi.rs`
and the suites of [arch-conformance.md](../docs/lab/arch-conformance.md), with amd64 programs.

Tests with committed expected results for programs that mote must run unmodified. The kernel is not
needed to work on them: everything here also runs on qemu-user, and the expected results were taken
from a real riscv64 Linux kernel.

```sh
apt-get install gcc-riscv64-linux-gnu libc6-dev-riscv64-cross make qemu-user-static iproute2
./bundle          # fetch pinned inputs, build all test programs and image roots into build/
./run             # everything on qemu-user, table by area on stdout and in results/table.md
```

`./bundle --tar` also writes `build/mote-compat.tar.gz` with the finished roots, for machines without
a toolchain. Nothing under `build/`, `.cache/` or `results/` is committed.

## Running on mote

```sh
./run --adapter 'path/to/mote-adapter'            # all areas
./run --adapter ... c/files sh/pipelines          # only these areas and tests
./run --adapter ... --variant musl --timeout-scale 10 -j 2
```

`./run --list` prints all ids. For each failure `results/<id>.txt` has a diff against the expected
output, followed by the program's stderr. The exit status is 0 only if nothing failed.

### Adapter contract

    ADAPTER [--env K=V]... --cwd DIR ROOT PROGRAM [ARG]...

* `ROOT` is a directory on the host holding the image. It must stay unmodified: every run gets its
  own private, writable view of it, and runs happen in parallel.
* `PROGRAM` is looked up in `PATH` unless it contains a slash. Environment: `PATH` as in the Alpine
  images, `HOME=/root`, plus `--env`. `DIR` is created if missing.
* The program runs as root (uid 0, no supplementary groups needed), umask 022, all signals at their
  default action, host name `compat`, at most 1024 open files, 8 MiB stack, no core files, own session, not process 1.
* `/proc` is mounted; `/dev` has `null zero full random urandom tty ptmx pts shm fd stdin stdout
  stderr`; `/tmp` and `/dev/shm` are empty and world-writable; `lo` is up as 127.0.0.1 and ::1 with
  no other interface.
* stdin, stdout and stderr are passed through, only descriptors 0 to 2 are open, and the adapter
  exits with the program's status (128 + signal number if it was killed).
* On SIGKILL to its process group the adapter and the guest must go away.

The comparison covers stdout and the exit status. stderr is only shown.

## Statuses

| status | meaning |
|---|---|
| pass | same as real Linux |
| known | differs from Linux exactly as recorded for this adapter in `deviations.toml` |
| fail, timeout | anything else |
| new | no expected result is committed |

## How we know what is right

The task was to use qemu-user as the reference, but it translates system calls and signals itself and
is wrong in places. So the expected results come from an actual kernel:

* `./fetch.py linux && ./run --batch adapters/linux-vm` boots Alpine's riscv64 `linux-lts` under
  `qemu-system-riscv64` once and runs the tests in it, on the same binaries and roots. Only the CPU is
  emulated. This needs `qemu-system-misc` and `e2fsprogs`.
* `make native && ./run --native --adapter adapters/native` runs the C tests, compiled for x86-64,
  directly on the host kernel: a second opinion from another kernel version and architecture. Only
  `c/signals/faults` differs there, because part of it is compiled for riscv only.
* `deviations.toml` lists every test where qemu-user differs, why, and which of the two runs shows it.

## Areas

| area | content | root |
|---|---|---|
| `c/*` | 61 C programs, one topic each, as static glibc and static musl binaries | `build/roots/c`: only the programs, `/etc/passwd`, `/etc/group` |
| `sh` | busybox shell language and applets, `nc` and `wget` over loopback, users, `apk info` | first layer of the Python image: Alpine 3.25 |
| `py` | standard library imports, sqlite3, subprocess, threads, multiprocessing, asyncio, HTTP, files, numbers | `python:3.12-alpine`, pinned by digest |
| `cpython` | modules of CPython 3.12's own suite, listed in `cpython.txt` with the few tests left out and why; the output is the failed tests and the counts | the same, plus `Lib/test` from the source release |

For a kernel that just learned to start programs, a useful order is `c/files c/process c/pipes`,
`c/mmap c/signals`, `sh`, `c/threads c/events`, `py`, `cpython`.

The `cpython` counts include skipped tests. Python skips what the kernel does not offer (in
`test_socket`: SCTP, VSOCK, CAN and so on), so there a different count can also mean fewer or more
optional features than Alpine's kernel has. The reason for each skip is in `results/`.

`cpython` takes most of the time (tens of CPU minutes on qemu-user); `./run c sh` takes seconds.

## Adding a test

* C: `c/<area>/<name>.c`, starting with a one-line comment that says what it covers. `c/t.h` has the
  printing macros: `R(x)` prints the exact result or the errno name, `E(x)` only success or the errno
  name, `OK(x)` a condition. Each file is built with static glibc and static musl.
* Shell: `sh/<name>.sh`, run by busybox `sh`. Python: `py/<name>.py`.
* `timeout: N` in the first comment changes the time limit in seconds.
* Print no addresses, pids, times or descriptor numbers, and nothing that depends on which of two
  processes runs first. Check with `./run --repeat 10 <id>`.
* `./run --batch adapters/linux-vm --bless <id>` writes the expected result. **Read it** before
  committing. `<id>.musl.out` is written only when musl's result differs from glibc's.
* If qemu-user then differs, explain it in `deviations.toml` and run `./run --bless-deviation <id>`.
