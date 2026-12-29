# What popular software needs from mote

*A report from before the engines for RISC-V programs were taken out of mote in December 2026 ([removal.md](../docs/lab/removal.md)). Its figures for mote, and programs it names that ran on them, belong to commit f9de542c and earlier.*

Real programs from stock riscv64 images, run on qemu-user as the reference and on mote itself, with every system call recorded.

| file | content |
|---|---|
| [../docs/IMAGES.md](../docs/IMAGES.md) | which images exist for riscv64, their ISA level, sources for the missing ones |
| [NETWORK.md](../docs/NETWORK.md) | design for outbound networking |
| `smoke.toml`, `results.csv` | 70 smoke tests as "command, expected output", and how they went |
| `demand.csv`, `demand.json` | demand matrix: feature x program, with call counts and mote's state |
| `ranking.csv` | missing features, ordered by what they unlock |
| `kernel-fixes.patch` | four tested fixes for `crates/kernel`, now `crates/crystal` and `crates/flurry`, for its owner to review |
| `survey.jsonl`, `probe.tsv`, `features.toml` | ISA survey; single features tried on both kernels; hand-checked states and groups |

## Results

Kernel at commit 669aa70, interpreter unless noted. `go` and the network tests were run on the patched kernel only.

| | passed |
|---|---|
| qemu-user, CPU limited to what mote has (no V) | 69 of 70 |
| mote as it is, without `go` and network tests | 51 of 62 |
| mote with `kernel-fixes.patch`, same tests | 61 of 62 |
| mote with the patch and the JIT, the traced programs without `go` | 22 of 22 |

* **Only `ubuntu:latest` stays broken** (needs V, also fails on the reference). `go build` passes with the patch but takes 737 s against 225 s on qemu.
  The seven network tests fail on mote, as expected, since it has no outbound network.
* Python with numpy, pandas, requests and DuckDB, pip and uv, Node and npm, Rust, Ruby, Perl, PHP, gcc and make, git, Redis, SQLite, nginx, Bun and
  Deno pass **unpatched**. So do pgvector and PostGIS in the official Postgres image.
* The kernel crate's own tests pass with the patch.
* Times in `results.csv` are single runs on a busy machine with 4 cores. In these short tasks the JIT was no faster than the interpreter.
* `mote/compat` covers Python's and the shell's behaviour in detail; that is not repeated here.

## What stops programs

| cause | who | state |
|---|---|---|
| ELF loader clears memory only up to `p_memsz`; Linux clears the whole last page, and glibc 2.39's `ld.so` allocates there | everything dynamic on Ubuntu 24.04 and RHEL 10: Java, Maven, Gradle, Tomcat, Solr | patch |
| no `TCGETS2`/`TCSETS2` ioctls, the only ones glibc uses from 2.42 on: `isatty` is false on every terminal | programs on Arch, and on Ubuntu 26.04 once V exists: no prompt, line editing or colours | patch |
| an `AF_INET6` UDP socket keeps its source address after `connect(AF_UNSPEC)` and has no v4-mapped one: `getaddrinfo` aborts | httpd | patch |
| link count of `/proc/PID/task` is not 2 + threads | Chromium aborts | patch |
| no V | `ubuntu:latest` | open |
| no outbound network | pip, uv, npm, git, curl against real servers | design |

## Missing features, ranked

Order: smoke tests that cannot pass without the feature, then how many of the 30 traced programs ask for it, then calls. **Ranks 7 and below block
nothing we tested**: programs notice the error and go on. They matter for speed, for sizing and as insurance.

| # | feature | tests | programs | note |
|---|---|---|---|---|
| 1 | Outbound TCP and DNS | 7 | 0 | design in docs/NETWORK.md |
| 2 | ELF loader: zero to the end of the last page | 7 | 0 | glibc 2.39 of Ubuntu 24.04 and RHEL 10 crashes in ld.so; one line, in kernel-fixes.patch |
| 3 | Vector extension and the rest of RVA23 | 1 | 7 | ubuntu:latest stops with SIGILL without V; everything else picks vector code at run time and only runs slower |
| 4 | TCGETS2 terminal ioctls | 1 | 3 | glibc 2.42 and later has no other isatty or tcgetattr: terminals look like files, no line editing or colours; in kernel-fixes.patch |
| 5 | UDP connect on AF_INET6 sockets: v4-mapped source, AF_UNSPEC reset | 1 | 2 | glibc getaddrinfo aborts; in kernel-fixes.patch |
| 6 | /proc/PID/task link count is 2 + threads | 1 | 1 | Chromium counts its threads this way and aborts; in kernel-fixes.patch |
| 7 | riscv_hwprobe | 0 | 29 | glibc, Go, Java and others choose code by it and fall back to plain RV64GC; Chromium asks over 10,000 times |
| 8 | set_robust_list | 0 | 27 | glibc, at the start of every process and thread; matters for robust mutexes when their owner dies |
| 9 | rseq | 0 | 26 | glibc start-up; used for sched_getcpu and by allocators |
| 10 | clone3 | 0 | 20 | glibc falls back to clone |
| 11 | CPU count and topology in /sys/devices/system/cpu | 0 | 14 | glibc get_nprocs, thread pools and allocators; fall back to sched_getaffinity |
| 12 | cgroup v2 limits: /sys/fs/cgroup, cpu.max, memory.max | 0 | 12 | sizes of heaps and thread pools; without it programs use /proc/meminfo |
| 13 | prctl PR_SET_VMA (names of anonymous memory) | 0 | 9 | only for debugging; the reference host rejects it too |
| 14 | Transparent huge page files in /sys/kernel/mm | 0 | 4 | Java, Go, Bun, Redis; answer 'never' |
| 15 | madvise MADV_GUARD_INSTALL and MADV_POPULATE_WRITE | 0 | 4 | guard pages for thread stacks without splitting mappings; falls back to mprotect |
| 16 | NETLINK_ROUTE sockets | 0 | 4 | getifaddrs, glibc address sorting, libuv; read-only link and address dumps are enough |
| 17 | Small /proc and /sys files | 0 | 4 | constants |
| 18 | io_uring | 0 | 3 | libuv asks and falls back; many container runtimes block it, so ENOSYS is fine |
| 19 | NUMA policy: mbind | 0 | 2 | OpenBLAS in numpy; one node, so return 0 |
| 20 | splice | 0 | 2 | EINVAL today; Bun and Deno fall back to read and write |

Full list with programs and notes: `ranking.csv`.

Suggested order of work: the patch; `riscv_hwprobe` (Zba, Zbb, Zbs would be used at once); `/sys/devices/system/cpu/{online,possible}` and a cgroup v2 root with
`cpu.max` and `memory.max`, so that Java, Node and DuckDB size themselves right; then networking; then V.

## What the matrix shows

* **Threads**: Chromium 161, Java 39, npm 39, Rust 24, DuckDB 19. The Go compiler created 1110 in 256 processes, and its scheduler sent `SIGURG` 44,115 times to interrupt goroutines.
* **Processes** start through `vfork` nearly everywhere (`clone` with `CLONE_VFORK|CLONE_VM`).
* **Executable memory**: Java maps anonymous RWX; Node, npm, Deno and Chromium `mprotect` to RWX; uv `mprotect`s to RX. Nobody made a shared executable
  mapping, so memfd dual mapping, which mote refuses with `EACCES`, is not needed yet. This Bun build has no JIT.
* **Address space**: only Java and Bun reserved 1 GiB or more in one mapping. mote refuses 255 GiB, which Linux allows on Sv48.
* **Vector code** was used when offered by numpy, pandas, Node, Go, Bun, Deno and Chromium; Zba, Zbb and Zbs by Java, Go and Node. Counts are translated, not executed, instructions.
  All run without them.
* **Sockets**: `TCP_NODELAY`, `SO_KEEPALIVE` and the three `TCP_KEEP*` options are the common ones; all work.

## Running

Needs root, Python 3.11 and qemu-user registered with binfmt_misc (flags `PFC`). All roots take about 40 GB.

```sh
./fetch.py OUT [ROOT...]                                          # pinned images; some install packages from the Internet
./smoke.py --roots OUT                                            # on qemu-user, with mote's instruction set
(cd runner && cargo build --release)
./smoke.py --roots OUT --on mote [--jit] [TEST...]                # on mote
./smoke.py --roots OUT --net                                      # network tests

./smoke.py --roots OUT --tasks --trace TR && ./smoke.py --roots OUT --net --trace TR
./smoke.py --roots OUT --tasks --cpu max --isa isa.json
./demand.py TR --isa isa.json --mote results.json --out demand     # matrix and ranking
```

`probe.tsv` is `probe.py` run in the `pysci` root on both sides, with the paths of the matrix as arguments.

## Limits of this data

* One small task per program. Anything a task does not reach is absent; file watching (`inotify`) is the obvious gap.
* qemu-user 8.2 answers some calls itself (`clone3`, `rseq`, `riscv_hwprobe` differ from a new kernel), so programs may have taken fallback paths. Host files such as `/sys` come from the
  x86-64 host. Go and Java hit the time limit of the instruction count run, so their counts are partial.
* The Arch image was unpacked from a tarball with a few symlinks as plain copies, which its programs do not notice.
