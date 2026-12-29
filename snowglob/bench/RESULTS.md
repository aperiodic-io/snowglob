# Results

*A report from before the engines for RISC-V programs were taken out of snowglob in December 2026 ([removal.md](../docs/lab/removal.md)). Its figures for snowglob, and programs it names that ran on them, belong to commit f9de542c and earlier.*

Competitors to snowglob on one VM without KVM. Snowglob itself is **not** in these tables: its engine is not finished.
Method and caveats: [README.md](README.md). Tables are generated from the JSON in `results/`; only the text under "Reading" is
written by hand.

## Reading

All of this is about one 4-vCPU VM; see the caveats before quoting it. Times are medians unless stated.

**Where each approach wins.** For a static program that only prints a line, the in-process RISC-V emulators and Blink start in 1.5-3.3 ms,
bubblewrap in 3.6 ms, wasmtime in 4.4 ms, crun in 6.9 ms, runc in 20 ms, gVisor in 45 ms, and a TCG virtual machine in 1.7-2.6 s.
That lead is spent quickly once there is work to do. libriscv with ahead-of-time translation, the best RISC-V case here, beats bubblewrap up
to about 2 ms of native work, crun up to about 23 ms, and gVisor up to about 130 ms. Interpreters lose to crun after 0.2-1.3 ms.
From 100 ms on, everything that runs native code is within about a third of native and start-up no longer matters.

**CPU.** Translating RISC-V costs, against native: qemu-user 1.8x on integers, 1.2x on pointer chasing, 2.7x on branches, 5.3x on floating point,
19x on memcpy. libriscv with gcc translation gets 1.1x, 1.5x, 1.6x, 1.0x and 26x, after minutes of compiling. The memcpy column is mostly wide
native moves against 8-byte loads and stores. Kernels flatter emulators: whole programs under qemu-user were 7.9x slower (sqlite) and 26x slower
(Python and the shell loop). gVisor runs CPU work at native speed but pays 28x on trivial system calls and 16x on fork.

**Warm starts.** Forking a warm Python answers in 1.1 ms, against 12 ms for a native cold start. Every restore that adds isolation is far slower:
CRIU 48 ms, gVisor 62 ms, TCG snapshots 217-227 ms. Under containers a cold Python (crun 20 ms, bubblewrap 16 ms) beats all of these restores.

**Branch and explore.** With 64 MiB of state, a libriscv clone and a `fork()` both reach the changed result in 1.2 ms; Risky needs 5 ms, checkpoint
restores 69-176 ms. Rebuilding this particular state natively takes only 18 ms, because it is just written memory; real state (a warmed database)
costs more to rebuild and favours cloning more.

**Density.** An idle Python costs about 4 MiB natively, 4-5 MiB in bubblewrap or crun, 16 MiB in gVisor, 31 MiB under qemu-user and 130-270 MiB as a
TCG machine. 1,000 fit in this VM for native, bubblewrap, crun, runc, CRIU and wasmtime; not for gVisor (659), Blink (404) or
the machines (under 100). qemu-user reached 239 in the 90 s allowed, limited by CPU.
Risky's `sleep` returns at once, so its idle instances spin and keep all four CPUs busy.

**Load.** At 100 starts/s every sandbox that starts in under 5 ms keeps p99 below 8 ms. crun reaches 78 ms and runc saturates the machine
(p99 3.2 s), as does libriscv's asmjit build, which finishes compiling before it lets the process exit. With four CPU hogs and two memory streams, p99 at
20 starts/s rises to 8-40 ms for the light ones, native processes included: on a full host the scheduler decides the tail, not the sandbox.

**Host CPU per task.** One echo costs 0.18 ms native, 2-6 ms in most emulators, wasmtime and bubblewrap, 14 ms in crun, 78 ms in gVisor. For 100 ms of work
the order turns around: native 113 ms, bubblewrap 133 ms, crun 144 ms, qemu-user 155 ms, gVisor 215 ms, libriscv's interpreter 528 ms.

### Where a snowglob-like design would lose

This is inferred from the emulators above; nothing here measured snowglob.

* **CPU-bound work.** Any RISC-V translator pays for the ISA change. From about 10-25 ms of native work, crun finished first against the
  RISC-V systems measured here (bubblewrap from about 2 ms); against gVisor the line is at 130-160 ms. Floating point, bulk copies and crypto are the worst cases.
* **Cold Python and Postgres.** qemu-user needs 451 ms for `print('hi')` and 344 ms for the first Postgres answer; crun needs 20 and 53 ms.
  A fast machine start does not help there. Only cloning a warm state does, so the first start of each new image is slow and needs preparing.
* **The bar for warm starts is `fork()`**: 1.1 ms for Python, 1.2 ms for a 64 MiB branch, 1.3 ms of CPU. It gives no isolation, but it is what a
  clone will be compared with.
* **Containers are hard to beat on density.** They share the host kernel and page cache. A machine with its own kernel has to share guest kernel and
  file pages between instances, or it lands near gVisor's 16 MiB or worse.
* **Compatibility.** Native-ISA competitors run x86-64 images; a riscv64-only system depends on a riscv64 build existing.
* **Energy.** Translation overhead is CPU time, paid on every second of work.

Two of the JIT budgets in `docs/PERF.md` would not meet that file's own condition of beating qemu-riscv64 everywhere: the budgets are 2x native
for integers and 2.5x for pointer chasing, and qemu-user measured 1.8x and 1.2x here. (The chase kernel's time includes building its table, which
pulls its ratio towards 1.) For branches, qemu-user's 2.7x is just inside the 3x budget as well.

Such a design has room where the tables have a gap: stronger isolation than a shared kernel, starting in single-digit milliseconds or less, for work
that is short or mostly waiting. Here the systems that put another kernel between guest and host needed at least 45 ms cold and 62 ms warm.

## Host

<!-- gen:host -->

Intel(R) Xeon(R) Processor @ 2.10GHz, 4 vCPUs, 15.7 GiB, itself a virtual machine: yes, KVM: no. Ubuntu 24.04.5 LTS, Linux 6.18.44-fc-v5705. CPUs busy before the run: 0.0. Run of 2026-12-24T08:07:55Z, 122 minutes, seed 1, commit 97327da026. Second run for density, load, energy: from full-1b.json, 2026-12-24T10:13:06Z, commit b287772893, CPUs busy before it: 0.005.

| competitor | guest ISA | start | isolation | version | one-time preparation | available |
|---|---|---|---|---|---|---|
| native | x86-64 | cold | none (chroot) |  |  | yes |
| fork-warm | x86-64 | warm | none (address space) |  |  | yes |
| criu-restore | x86-64 | warm | PID namespace, shared kernel | Version: 4.3.1 GitID: 3ce556b | 0.096 s | yes |
| bubblewrap | x86-64 | cold | namespaces, shared kernel | bubblewrap 0.9.0 |  | yes |
| crun | x86-64 | cold | namespaces, cgroup, seccomp; shared kernel | crun version 1.14.1 |  | yes |
| runc | x86-64 | cold | namespaces, cgroup, seccomp; shared kernel | runc version 1.5.3 |  | yes |
| gvisor | x86-64 | cold | user-space kernel (systrap) | runsc version release-20261221.0 systrap |  | yes |
| gvisor-restore | x86-64 | warm | user-space kernel (systrap) | runsc version release-20261221.0 systrap | 0.194 s | yes |
| wasmtime | wasm32 | cold | wasm sandbox, one process each | wasmtime 52.0.1 (f2806c6e8 2026-12-22) |  | yes |
| pglite | wasm32 | cold | V8 isolate in one node process | PGlite 0.6.4, node v22.24.0 | 0.422 s | yes |
| qemu-user | riscv64 | cold | none (emulated syscalls reach the host kernel) | qemu-riscv64 version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.20) |  | yes |
| libriscv | riscv64 | cold | in-process sandbox | git 910a549, interpreter |  | yes |
| libriscv-asmjit | riscv64 | cold | in-process sandbox | git 910a549, asmjit |  | yes |
| libriscv-aot | riscv64 | cold | in-process sandbox | git 910a549, gcc-translated, cached |  | yes |
| risky-interp | riscv64 | cold | in-process sandbox with capability checks | git 38464b0, predecoded interpreter |  | yes |
| risky-jit | riscv64 | cold | in-process sandbox with capability checks | git 38464b0, JIT |  | yes |
| blink | x86-64 | cold | none (emulated syscalls reach the host kernel) | git 5d4016b |  | yes |
| tcg-microvm | x86-64 | cold | emulated machine, own kernel | QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.20) |  | yes |
| tcg-virt-rv64 | riscv64 | cold | emulated machine, own kernel | QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.20) |  | yes |
| tcg-microvm-restore | x86-64 | warm | emulated machine, own kernel | QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.20) | 3.751 s | yes |
| tcg-virt-rv64-restore | riscv64 | warm | emulated machine, own kernel | QEMU emulator version 8.2.2 (Debian 1:8.2.2+ds-0ubuntu1.20) | 8.797 s | yes |
| snowglob | riscv64 | cold | software MMU, own kernel |  |  | engine not available yet (set SNOWGLOB_CMD) |
| snowglob-http | riscv64 | warm | software MMU, own kernel |  |  | engine not available yet (set SNOWGLOB_URL) |

<!-- /gen:host -->

## Start to first useful output

<!-- gen:cold -->

**cold-static**: 60 KB static binary prints a line

| competitor | min | p50 | p95 | p99 | n | exit p50 | CPU p50 | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fork-warm (warm) | 90 µs | 132 µs | 324 µs | 562 µs | 300 | 161 µs | – |  |
| native | 78 µs | 140 µs | 322 µs | 568 µs | 300 | 168 µs | 145 µs |  |
| blink | 1.10 ms | 1.48 ms | 2.03 ms | 2.86 ms | 300 | 1.78 ms | 1.70 ms |  |
| risky-interp | 1.51 ms | 1.96 ms | 2.44 ms | 2.75 ms | 300 | 2.12 ms | 2.05 ms |  |
| libriscv | 2.09 ms | 2.66 ms | 3.16 ms | 3.55 ms | 300 | 2.83 ms | 2.77 ms |  |
| libriscv-aot | 2.29 ms | 2.99 ms | 4.00 ms | 5.50 ms | 300 | 3.22 ms | 3.13 ms |  |
| qemu-user | 2.51 ms | 3.30 ms | 3.80 ms | 4.53 ms | 300 | 3.86 ms | 3.85 ms |  |
| libriscv-asmjit | 2.59 ms | 3.33 ms | 3.94 ms | 4.50 ms | 174 | 43.9 ms | 44.1 ms |  |
| bubblewrap | 2.65 ms | 3.57 ms | 4.29 ms | 5.26 ms | 300 | 3.92 ms | 3.89 ms |  |
| risky-jit | 3.29 ms | 4.03 ms | 5.05 ms | 7.63 ms | 300 | 5.11 ms | 4.93 ms |  |
| wasmtime | 3.33 ms | 4.40 ms | 5.95 ms | 6.97 ms | 300 | 5.53 ms | 6.24 ms |  |
| crun | 5.30 ms | 6.85 ms | 8.59 ms | 16.2 ms | 300 | 8.47 ms | 7.55 ms |  |
| runc | 14.7 ms | 20.4 ms | 36.1 ms | 42.7 ms | 300 | 22.6 ms | 29.1 ms |  |
| gvisor | 28.2 ms | 45.3 ms | 56.5 ms | 64.7 ms | 167 | 49.2 ms | 64.2 ms |  |
| tcg-virt-rv64 | 1.45 s | 1.70 s | 2.05 s | 2.08 s* | 21 | 1.71 s | 1.78 s |  |
| tcg-microvm | 2.20 s | 2.57 s | 3.21 s | 3.21 s* | 15 | 2.58 s | 2.65 s |  |

Not applicable: criu-restore, gvisor-restore, pglite, tcg-microvm-restore, tcg-virt-rv64-restore.

**cold-sh**: busybox `sh -c 'echo hi'`

| competitor | min | p50 | p95 | p99 | n | exit p50 | CPU p50 | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 176 µs | 334 µs | 704 µs | 1.02 ms | 200 | 378 µs | 342 µs |  |
| bubblewrap | 2.98 ms | 3.87 ms | 4.75 ms | 6.00 ms | 200 | 4.28 ms | 4.25 ms |  |
| blink | 3.87 ms | 4.88 ms | 6.15 ms | 7.01 ms | 200 | 5.47 ms | 5.37 ms |  |
| crun | 4.85 ms | 6.65 ms | 8.53 ms | 29.9 ms | 200 | 8.23 ms | 7.50 ms |  |
| qemu-user | 11.0 ms | 12.5 ms | 16.4 ms | 19.0 ms | 200 | 14.0 ms | 13.8 ms |  |
| runc | 14.5 ms | 20.3 ms | 36.9 ms | 43.6 ms | 200 | 22.3 ms | 29.0 ms |  |
| gvisor | 31.2 ms | 48.3 ms | 62.5 ms | 68.9 ms | 152 | 53.3 ms | 66.6 ms |  |
| tcg-virt-rv64 | 1.50 s | 1.58 s | 1.82 s | 2.18 s* | 22 | 1.60 s | 1.66 s |  |
| tcg-microvm | 2.29 s | 2.58 s | 3.28 s | 3.28 s* | 15 | 2.61 s | 2.65 s |  |

Not applicable: fork-warm, criu-restore, gvisor-restore, wasmtime, pglite, libriscv, libriscv-asmjit, libriscv-aot, risky-interp, risky-jit, tcg-microvm-restore, tcg-virt-rv64-restore.

**cold-python**: `python3 -c "print('hi')"`

| competitor | min | p50 | p95 | p99 | n | exit p50 | CPU p50 | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fork-warm (warm) | 740 µs | 1.13 ms | 1.77 ms | 2.96 ms | 100 | 1.34 ms | – |  |
| native | 9.56 ms | 12.4 ms | 15.4 ms | 15.8 ms | 100 | 15.2 ms | 15.0 ms |  |
| bubblewrap | 12.5 ms | 15.6 ms | 18.8 ms | 21.7 ms | 100 | 18.9 ms | 18.6 ms |  |
| crun | 16.0 ms | 20.1 ms | 40.1 ms | 49.3 ms | 100 | 25.6 ms | 23.3 ms |  |
| wasmtime | 17.2 ms | 21.2 ms | 26.1 ms | 28.5 ms | 100 | 26.6 ms | 27.4 ms |  |
| runc | 26.2 ms | 39.2 ms | 50.3 ms | 61.8 ms | 100 | 44.6 ms | 43.7 ms |  |
| criu-restore (warm) | 36.8 ms | 47.7 ms | 57.3 ms | 66.4 ms | 100 | 49.3 ms | 33.0 ms |  |
| gvisor-restore (warm) | 50.6 ms | 62.0 ms | 72.7 ms | 78.2 ms | 100 | 67.2 ms | 93.9 ms |  |
| gvisor | 75.9 ms | 93.3 ms | 109 ms | 120 ms* | 91 | 113 ms | 149 ms |  |
| blink | 133 ms | 151 ms | 216 ms | 250 ms* | 58 | 173 ms | 171 ms |  |
| tcg-virt-rv64-restore (warm) | 181 ms | 217 ms | 280 ms | 300 ms* | 38 | 290 ms | 282 ms |  |
| tcg-microvm-restore (warm) | 202 ms | 227 ms | 302 ms | 314 ms* | 35 | 289 ms | 284 ms |  |
| qemu-user | 381 ms | 451 ms | 607 ms | 684 ms* | 22 | 485 ms | 484 ms |  |
| tcg-virt-rv64 | 2.73 s | 3.13 s | 3.56 s | 3.56 s* | 15 | 3.22 s | 3.35 s |  |
| tcg-microvm | 2.87 s | 3.59 s | 4.74 s | 4.74 s* | 13 | 3.69 s | 3.77 s |  |

Not applicable: pglite, libriscv, libriscv-asmjit, libriscv-aot, risky-interp, risky-jit.

**cold-sqlite**: static sqlite3 shell, one query over 1,000 generated rows

| competitor | min | p50 | p95 | p99 | n | exit p50 | CPU p50 | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 490 µs | 848 µs | 1.23 ms | 1.57 ms | 100 | 885 µs | 827 µs |  |
| bubblewrap | 3.16 ms | 4.25 ms | 5.46 ms | 5.68 ms | 100 | 4.72 ms | 4.54 ms |  |
| wasmtime | 4.35 ms | 5.52 ms | 6.88 ms | 8.22 ms | 100 | 6.85 ms | 7.70 ms |  |
| crun | 5.22 ms | 7.62 ms | 10.6 ms | 19.3 ms | 100 | 9.29 ms | 8.47 ms |  |
| blink | 14.6 ms | 17.5 ms | 23.6 ms | 23.9 ms | 100 | 19.2 ms | 18.9 ms |  |
| runc | 15.2 ms | 20.2 ms | 38.1 ms | 40.7 ms | 100 | 22.3 ms | 28.0 ms |  |
| libriscv-aot | 19.5 ms | 22.2 ms | 29.1 ms | 31.4 ms | 100 | 22.9 ms | 22.4 ms |  |
| libriscv | 23.3 ms | 25.9 ms | 32.9 ms | 35.8 ms | 100 | 26.5 ms | 26.3 ms |  |
| libriscv-asmjit | 26.2 ms | 32.7 ms | 38.0 ms | 38.0 ms* | 10 | 935 ms | 955 ms |  |
| qemu-user | 38.3 ms | 42.1 ms | 60.5 ms | 68.2 ms | 100 | 46.2 ms | 46.0 ms |  |
| gvisor | 32.1 ms | 54.1 ms | 67.1 ms | 72.8 ms | 100 | 59.6 ms | 74.7 ms |  |
| risky-interp | 52.8 ms | 64.0 ms | 80.7 ms | 88.4 ms | 100 | 65.0 ms | 64.4 ms |  |
| risky-jit | 133 ms | 145 ms | 187 ms | 218 ms* | 44 | 182 ms | 180 ms |  |
| tcg-virt-rv64 | 1.53 s | 1.82 s | 2.39 s | 2.47 s* | 21 | 1.84 s | 1.91 s |  |
| tcg-microvm | 2.38 s | 2.62 s | 3.03 s | 3.03 s* | 15 | 2.64 s | 2.70 s |  |

Not applicable: fork-warm, criu-restore, gvisor-restore, pglite, tcg-microvm-restore, tcg-virt-rv64-restore.

**cold-postgres**: single-user Postgres 19.0 on an existing data directory, first answer

| competitor | min | p50 | p95 | p99 | n | exit p50 | CPU p50 | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 28.3 ms | 32.3 ms | 37.0 ms | 41.1 ms* | 40 | 41.5 ms | 35.9 ms |  |
| bubblewrap | 32.6 ms | 38.9 ms | 47.3 ms | 58.3 ms* | 40 | 49.1 ms | 42.8 ms |  |
| crun | 35.3 ms | 53.1 ms | 65.3 ms | 82.9 ms* | 40 | 64.5 ms | 44.4 ms |  |
| runc | 47.5 ms | 63.7 ms | 87.0 ms | 98.3 ms* | 40 | 75.5 ms | 67.2 ms |  |
| gvisor | 228 ms | 268 ms | 301 ms | 304 ms* | 36 | 295 ms | 423 ms |  |
| pglite | 281 ms | 315 ms | 372 ms | 385 ms* | 26 | 406 ms | 720 ms |  |
| qemu-user | 313 ms | 344 ms | 400 ms | 401 ms* | 29 | 384 ms | 299 ms |  |
| tcg-virt-rv64 | 3.23 s | 3.42 s | 4.43 s | 4.43 s* | 12 | 3.70 s | 3.89 s |  |
| tcg-microvm | 3.65 s | 3.86 s | 4.56 s | 4.56 s* | 11 | 4.13 s | 4.27 s |  |

Failed or not run: **blink** (exit status 1; stdout ''; stderr 'denied\nFATAL: signalfd() failed\n/blink.log: Permission denied\nFATAL: signalfd() failed\n/blink.log: Permission de…).

Not applicable: fork-warm, criu-restore, gvisor-restore, wasmtime, libriscv, libriscv-asmjit, libriscv-aot, risky-interp, risky-jit, tcg-microvm-restore, tcg-virt-rv64-restore.

<!-- /gen:cold -->

## Total time for D of native-equivalent work

Start, D of integer, branch, load and store work, exit. D is calibrated on the native build.

<!-- gen:sweep -->

| competitor | 10us | 100us | 1ms | 10ms | 100ms | 1s | 10s |
|---|---:|---:|---:|---:|---:|---:|---:|
| native | 247 µs | 387 µs | 1.49 ms | 10.9 ms | 119 ms | 1.01 s | 9.63 s |
| fork-warm | 277 µs (1.1x) | 396 µs (1.0x) | 1.54 ms (1.0x) | 10.9 ms (1.0x) | 101 ms (0.8x) | 1.02 s (1.0x) | 10.3 s (1.1x) |
| bubblewrap | 4.32 ms (17.5x) | 4.51 ms (11.6x) | 5.31 ms (3.6x) | 16.2 ms (1.5x) | 109 ms (0.9x) | 1.05 s (1.0x) | 9.91 s (1.0x) |
| crun | 8.81 ms (35.7x) | 8.62 ms (22.3x) | 10.0 ms (6.8x) | 21.1 ms (1.9x) | 129 ms (1.1x) | 1.05 s (1.0x) | 9.85 s (1.0x) |
| runc | 21.8 ms (88.2x) | 22.0 ms (56.7x) | 23.0 ms (15.4x) | 35.8 ms (3.3x) | 138 ms (1.2x) | 1.04 s (1.0x) | 10.5 s (1.1x) |
| gvisor | 51.1 ms (207.1x) | 50.9 ms (131.4x) | 55.2 ms (37.1x) | 66.7 ms (6.1x) | 157 ms (1.3x) | 1.05 s (1.0x) | 9.98 s (1.0x) |
| wasmtime | 5.48 ms (22.2x) | 5.50 ms (14.2x) | 6.91 ms (4.6x) | 17.9 ms (1.6x) | 120 ms (1.0x) | 1.18 s (1.2x) | 11.3 s (1.2x) |
| qemu-user | 5.63 ms (22.8x) | 5.66 ms (14.6x) | 6.66 ms (4.5x) | 20.8 ms (1.9x) | 147 ms (1.2x) | 1.36 s (1.3x) | 13.2 s (1.4x) |
| libriscv | 3.11 ms (12.6x) | 3.60 ms (9.3x) | 8.84 ms (5.9x) | 54.2 ms (5.0x) | 628 ms (5.3x) | 4.95 s (4.9x) | 54.1 s (5.6x) |
| libriscv-asmjit | 45.4 ms (184.2x) | 44.2 ms (114.1x) | 42.8 ms (28.8x) | 48.6 ms (4.5x) | 159 ms (1.3x) | 1.14 s (1.1x) | 12.1 s (1.3x) |
| libriscv-aot | 3.31 ms (13.4x) | 3.54 ms (9.1x) | 4.76 ms (3.2x) | 19.5 ms (1.8x) | 149 ms (1.2x) | 1.53 s (1.5x) | 14.7 s (1.5x) |
| risky-interp | 3.04 ms (12.3x) | 6.37 ms (16.4x) | 31.7 ms (21.3x) | 298 ms (27.4x) | 2.72 s (22.8x) | 27.9 s (27.7x) | – |
| risky-jit | 8.64 ms (35.0x) | 9.23 ms (23.8x) | 12.8 ms (8.6x) | 34.8 ms (3.2x) | 240 ms (2.0x) | 2.46 s (2.4x) | 30.4 s (3.2x) |
| blink | 2.44 ms (9.9x) | 2.89 ms (7.5x) | 5.79 ms (3.9x) | 37.7 ms (3.5x) | 358 ms (3.0x) | 3.34 s (3.3x) | 35.4 s (3.7x) |
| tcg-microvm | 2.55 s (10357.9x) | 2.56 s (6613.6x) | 2.72 s (1829.3x) | 2.41 s (221.9x) | 2.63 s (22.0x) | 3.91 s (3.9x) | 18.0 s (1.9x) |
| tcg-virt-rv64 | 1.74 s (7053.0x) | 1.61 s (4167.4x) | 1.80 s (1209.4x) | 1.69 s (155.4x) | 1.78 s (14.9x) | 3.13 s (3.1x) | 17.4 s (1.8x) |

<!-- /gen:sweep -->

<!-- gen:crossover -->

| native work | fastest isolated | second | third |
|---|---|---|---|
| 10us | risky-interp 3.04 ms | libriscv 3.11 ms | libriscv-aot 3.31 ms |
| 100us | libriscv-aot 3.54 ms | libriscv 3.60 ms | bubblewrap 4.51 ms |
| 1ms | libriscv-aot 4.76 ms | bubblewrap 5.31 ms | wasmtime 6.91 ms |
| 10ms | bubblewrap 16.2 ms | wasmtime 17.9 ms | libriscv-aot 19.5 ms |
| 100ms | bubblewrap 109 ms | wasmtime 120 ms | crun 129 ms |
| 1s | runc 1.04 s | bubblewrap 1.05 s | gvisor 1.05 s |
| 10s | crun 9.85 s | bubblewrap 9.91 s | gvisor 9.98 s |

Amount of native work up to which the row beats the column (total time, start and exit included):

| competitor | bubblewrap | crun | runc | gvisor |
|---|---:|---:|---:|---:|
| wasmtime | always slower | ≈ 239 ms | ≈ 333 ms | ≈ 500 ms |
| qemu-user | always slower | ≈ 12.9 ms | ≈ 78.2 ms | ≈ 159 ms |
| libriscv | ≈ 202 µs | ≈ 1.32 ms | ≈ 4.97 ms | ≈ 13.5 ms |
| libriscv-asmjit | always slower | always slower | always slower | ≈ 89.7 ms |
| libriscv-aot | ≈ 2.38 ms | ≈ 22.9 ms | ≈ 76.7 ms | ≈ 131 ms |
| risky-interp | ≈ 32 µs | ≈ 162 µs | ≈ 623 µs | ≈ 1.87 ms |
| risky-jit | always slower | ≈ 17 µs | ≈ 11.2 ms | ≈ 40.3 ms |
| blink | ≈ 687 µs | ≈ 3.08 ms | ≈ 9.21 ms | ≈ 25.6 ms |
| tcg-microvm | always slower | always slower | always slower | always slower |
| tcg-virt-rv64 | always slower | always slower | always slower | always slower |

<!-- /gen:crossover -->

## CPU kernels, start-up excluded

<!-- gen:cpu -->

| competitor | int | chase | branchy | float | memcpy | syscall | fork | pipe |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 197 ms | 116 ms | 175 ms | 159 ms | 107 ms | 45.5 ms | 21.7 ms | 122 ms |
| fork-warm | 203 ms (1.0x) | 142 ms (1.2x) | 182 ms (1.0x) | 156 ms (1.0x) | 101 ms (0.9x) | 41.3 ms (0.9x) | 22.2 ms (1.0x) | 124 ms (1.0x) |
| bubblewrap | 200 ms (1.0x) | 155 ms (1.3x) | 168 ms (1.0x) | 157 ms (1.0x) | 102 ms (1.0x) | 41.8 ms (0.9x) | 22.4 ms (1.0x) | 123 ms (1.0x) |
| crun | 209 ms (1.1x) | 127 ms (1.1x) | 196 ms (1.1x) | 158 ms (1.0x) | 102 ms (1.0x) | 43.9 ms (1.0x) | 22.4 ms (1.0x) | 131 ms (1.1x) |
| runc | 195 ms (1.0x) | 154 ms (1.3x) | 172 ms (1.0x) | 155 ms (1.0x) | 101 ms (1.0x) | 40.7 ms (0.9x) | 22.0 ms (1.0x) | 126 ms (1.0x) |
| gvisor | 198 ms (1.0x) | 146 ms (1.3x) | 175 ms (1.0x) | 155 ms (1.0x) | 99.8 ms (0.9x) | 1.27 s (27.9x) | 336 ms (15.5x) | 457 ms (3.8x) |
| wasmtime | 200 ms (1.0x) | 121 ms (1.0x) | 222 ms (1.3x) | 128 ms (0.8x) | 91.9 ms (0.9x) | 56.4 ms (1.2x) | – | – |
| qemu-user | 359 ms (1.8x) | 137 ms (1.2x) | 467 ms (2.7x) | 852 ms (5.3x) | 2.02 s (18.9x) | 123 ms (2.7x) | 195 ms (9.0x) | 136 ms (1.1x) |
| libriscv | 1.90 s (9.7x) | 178 ms (1.5x) | 940 ms (5.4x) | 654 ms (4.1x) | 10.7 s (100.3x) | 81.8 ms (1.8x) | – | – |
| libriscv-asmjit | 265 ms (1.3x) | 200 ms (1.7x) | 433 ms (2.5x) | 1.13 s (7.1x) | 1.58 s (14.8x) | 74.6 ms (1.6x) | – | – |
| libriscv-aot | 209 ms (1.1x) | 178 ms (1.5x) | 288 ms (1.6x) | 167 ms (1.0x) | 2.80 s (26.3x) | 57.3 ms (1.3x) | – | – |
| risky-interp | 16.7 s (84.7x) | 504 ms (4.4x) | 4.61 s (26.3x) | 2.88 s (18.0x) | 94.3 s (884.1x) | 234 ms (5.1x) | – | – |
| risky-jit | 1.04 s (5.3x) | 232 ms (2.0x) | 712 ms (4.1x) | 2.79 s (17.5x) | 5.60 s (52.5x) | 45.5 ms (1.0x) | – | – |
| blink | 1.30 s (6.6x) | 186 ms (1.6x) | 525 ms (3.0x) | 873 ms (5.5x) | 896 ms (8.4x) | 39.6 ms (0.9x) | 103 ms (4.7x) | 138 ms (1.1x) |
| tcg-microvm | 373 ms (1.9x) | 572 ms (4.9x) | 508 ms (2.9x) | 1.05 s (6.6x) | 2.23 s (20.9x) | 188 ms (4.1x) | 446 ms (20.6x) | 499 ms (4.1x) |
| tcg-virt-rv64 | 362 ms (1.8x) | 937 ms (8.1x) | 580 ms (3.3x) | 755 ms (4.7x) | 3.62 s (34.0x) | 570 ms (12.5x) | 460 ms (21.2x) | 607 ms (5.0x) |

<!-- /gen:cpu -->

## Real programs, start to last output

<!-- gen:real -->

| competitor | python | sqlite | gzip | shbuild |
|---|---:|---:|---:|---:|
| native | 316 ms | 175 ms | 167 ms | 78.1 ms |
| bubblewrap | 330 ms (1.0x) | 188 ms (1.1x) | 176 ms (1.1x) | 82.0 ms (1.0x) |
| crun | 329 ms (1.0x) | 203 ms (1.2x) | 192 ms (1.2x) | 93.2 ms (1.2x) |
| runc | 345 ms (1.1x) | 224 ms (1.3x) | 226 ms (1.4x) | 97.5 ms (1.2x) |
| gvisor | 612 ms (1.9x) | 585 ms (3.3x) | 265 ms (1.6x) | 665 ms (8.5x) |
| wasmtime | 827 ms (2.6x) | 268 ms (1.5x) | – | – |
| qemu-user | 8.12 s (25.7x) | 1.38 s (7.9x) | 409 ms (2.4x) | 2.05 s (26.2x) |
| libriscv | – | 4.33 s (24.8x) | – | – |
| libriscv-asmjit | – | 1.60 s (9.1x) | – | – |
| libriscv-aot | – | 1.13 s (6.5x) | – | – |
| risky-interp | – | 30.0 s (171.5x) | – | – |
| risky-jit | – | 11.3 s (64.8x) | – | – |
| blink | 4.44 s (14.1x) | 1.71 s (9.8x) | 711 ms (4.3x) | 768 ms (9.8x) |
| tcg-microvm | 11.9 s (37.7x) | 6.58 s (37.6x) | 3.57 s (21.4x) | 6.05 s (77.4x) |
| tcg-virt-rv64 | 26.2 s (83.0x) | 5.86 s (33.5x) | 2.49 s (14.9x) | 6.15 s (78.8x) |

<!-- /gen:real -->

## Branch and explore

<!-- gen:branch -->

State 64 MiB, 16 pages changed per variant, 20 variants per state.

| competitor | method | min | p50 | p95 | p99 | n | whole state read, p50 |
|---|---|---:|---:|---:|---:|---:|---:|
| libriscv | clone | 1.08 ms | 1.21 ms | 1.97 ms | 3.07 ms* | 60 | 1.86 ms |
| fork-warm | clone | 1.02 ms | 1.21 ms | 1.67 ms | 2.24 ms* | 60 | 8.60 ms |
| risky-interp | clone | 4.34 ms | 4.88 ms | 6.24 ms | 7.18 ms* | 60 | 7.61 ms |
| risky-jit | clone | 4.25 ms | 5.07 ms | 7.70 ms | 28.6 ms* | 60 | 6.69 ms |
| native | rebuild | 15.6 ms | 17.6 ms | 19.7 ms | 20.1 ms* | 60 | 18.0 ms |
| qemu-user | rebuild | 19.6 ms | 22.3 ms | 28.0 ms | 30.8 ms* | 60 | 22.7 ms |
| criu-restore | clone | 57.2 ms | 68.9 ms | 82.0 ms | 86.0 ms* | 60 | 69.4 ms |
| gvisor-restore | clone | 59.6 ms | 73.5 ms | 84.2 ms | 92.0 ms* | 60 | 76.9 ms |
| tcg-virt-rv64-restore | clone | 145 ms | 170 ms | 201 ms | 227 ms* | 60 | 179 ms |
| tcg-microvm-restore | clone | 156 ms | 176 ms | 215 ms | 239 ms* | 60 | 183 ms |

<!-- /gen:branch -->

## Density

<!-- gen:density -->

Idle Python interpreter (json, re imported), per instance:

| competitor | asked | running | host memory | PSS | start (4 at a time) | teardown | CPUs busy while idle | note |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 10 | 10 | 3.4 MiB | 4.7 MiB | 6.03 ms | 870 µs | 0.04 |  |
| native | 100 | 100 | 4.0 MiB | 4.3 MiB | 5.26 ms | 502 µs | 0.03 |  |
| native | 1000 | 1000 | 4.0 MiB | 4.3 MiB | 5.94 ms | 1.16 ms | 0.01 |  |
| fork-warm | 10 | 10 | 115 KiB | 1.8 MiB | 621 µs | – | 0.03 |  |
| fork-warm | 100 | 100 | 678 KiB | 803 KiB | 409 µs | – | 0.03 |  |
| fork-warm | 1000 | 1000 | 739 KiB | 703 KiB | 372 µs | – | 0.02 |  |
| criu-restore | 10 | 10 | 0 KiB | 7.6 MiB | 17.4 ms | 1.02 ms | 0.02 |  |
| criu-restore | 100 | 100 | 1.8 MiB | 6.8 MiB | 13.6 ms | 1.01 ms | 0.01 |  |
| criu-restore | 1000 | 1000 | 6.3 MiB | 6.7 MiB | 12.3 ms | 2.78 ms | 0.01 |  |
| bubblewrap | 10 | 10 | 0 KiB | 4.8 MiB | 11.3 ms | 1.23 ms | 0.02 |  |
| bubblewrap | 100 | 100 | 2.1 MiB | 4.5 MiB | 8.08 ms | 1.20 ms | 0.04 |  |
| bubblewrap | 1000 | 1000 | 4.3 MiB | 4.6 MiB | 8.94 ms | 4.41 ms | 0.05 |  |
| crun | 10 | 10 | 2.7 MiB | 5.2 MiB | 13.5 ms | 1.62 ms | 0.01 |  |
| crun | 100 | 100 | 5.6 MiB | 4.6 MiB | 9.09 ms | 1.27 ms | 0.03 |  |
| crun | 1000 | 1000 | 4.9 MiB | 4.6 MiB | 9.18 ms | 4.04 ms | 0.05 |  |
| runc | 10 | 10 | 0 KiB | 8.5 MiB | 23.8 ms | 1.30 ms | 0.03 |  |
| runc | 100 | 100 | 721 KiB | 7.6 MiB | 16.5 ms | 1.34 ms | 0.02 |  |
| runc | 1000 | 1000 | 7.8 MiB | 7.5 MiB | 17.7 ms | 4.15 ms | 0.04 |  |
| gvisor | 10 | 10 | 14.6 MiB | 22.7 MiB | 53.5 ms | 3.08 ms | 0.04 |  |
| gvisor | 100 | 100 | 15.4 MiB | 18.7 MiB | 53.2 ms | 2.77 ms | 0.05 |  |
| gvisor | 1000 | 659 | 15.7 MiB | 18.5 MiB | 53.7 ms | 7.51 ms | 0.06 | stopped: out of memory budget |
| gvisor-restore | 10 | 10 | 778 KiB | 22.1 MiB | 36.3 ms | 2.18 ms | 0.02 |  |
| gvisor-restore | 100 | 100 | 9.9 MiB | 18.7 MiB | 33.2 ms | 2.97 ms | 0.03 |  |
| gvisor-restore | 1000 | 472 | 16.8 MiB | 18.7 MiB | 35.8 ms | 5.77 ms | 0.05 | stopped: out of memory budget |
| wasmtime | 10 | 10 | 3.7 MiB | 9.9 MiB | 82.4 ms | 603 µs | 0.0 |  |
| wasmtime | 100 | 100 | 7.3 MiB | 7.9 MiB | 33.8 ms | 563 µs | 0.02 |  |
| wasmtime | 1000 | 1000 | 7.4 MiB | 7.7 MiB | 34.7 ms | 1.27 ms | 0.01 |  |
| qemu-user | 10 | 10 | 0 KiB | 32.0 MiB | 531 ms | 1.53 ms | 0.02 |  |
| qemu-user | 100 | 100 | 24.3 MiB | 31.3 MiB | 456 ms | 741 µs | 0.02 |  |
| qemu-user | 1000 | 239 | 31.5 MiB | 31.7 MiB | 377 ms | 748 µs | 0.4 | timeout |
| blink | 10 | 10 | 0 KiB | 23.3 MiB | 77.5 ms | 1.01 ms | 0.05 |  |
| blink | 100 | 100 | 22.2 MiB | 22.8 MiB | 66.4 ms | 758 µs | 0.02 |  |
| blink | 1000 | 404 | 22.7 MiB | 22.9 MiB | 64.7 ms | 1.06 ms | 0.02 | stopped: out of memory budget |
| tcg-microvm | 10 | 10 | 145.3 MiB | 208.8 MiB | 1.13 s | 1.59 ms | 0.2 |  |
| tcg-microvm | 100 | 48 | 208.2 MiB | 218.4 MiB | 1.22 s | 1.56 ms | 3.526 | stopped: out of memory budget |
| tcg-virt-rv64 | 10 | 10 | 202.5 MiB | 247.9 MiB | 2.54 s | 2.05 ms | 0.04 |  |
| tcg-virt-rv64 | 100 | 37 | 265.4 MiB | 265.8 MiB | 2.45 s | 1.61 ms | 3.057 | timeout |
| tcg-microvm-restore | 10 | 10 | 105.3 MiB | 126.5 MiB | 95.5 ms | 1.30 ms | 0.32 |  |
| tcg-microvm-restore | 100 | 83 | 128.6 MiB | 129.2 MiB | 89.2 ms | 1.04 ms | 1.509 | stopped: out of memory budget |
| tcg-virt-rv64-restore | 10 | 10 | 60.2 MiB | 152.9 MiB | 80.6 ms | 1.54 ms | 0.1 |  |
| tcg-virt-rv64-restore | 100 | 67 | 142.1 MiB | 158.0 MiB | 65.0 ms | 1.59 ms | 0.34 | stopped: out of memory budget |

No number: **pglite** (Postgres only); **libriscv** (its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run); **libriscv-asmjit** (its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run); **libriscv-aot** (its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run); **risky-interp** (its CLI has no file system and Risky has no processes, so image programs do not run); **risky-jit** (its CLI has no file system and Risky has no processes, so image programs do not run).

Idle static program, per instance:

| competitor | asked | running | host memory | PSS | start (4 at a time) | teardown | CPUs busy while idle | note |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 10 | 10 | 0 KiB | 28 KiB | 264 µs | 683 µs | 0.04 |  |
| native | 100 | 100 | 0 KiB | 23 KiB | 135 µs | 439 µs | 0.05 |  |
| native | 1000 | 1000 | 79 KiB | 23 KiB | 184 µs | 999 µs | 0.03 |  |
| fork-warm | 10 | 10 | 25 KiB | 1.1 MiB | 167 µs | – | 0.0 |  |
| fork-warm | 100 | 100 | 0 KiB | 120 KiB | 70 µs | – | 0.04 |  |
| fork-warm | 1000 | 1000 | 0 KiB | 16 KiB | 70 µs | – | 0.03 |  |
| bubblewrap | 10 | 10 | 392 KiB | 393 KiB | 1.90 ms | 1.04 ms | 0.03 |  |
| bubblewrap | 100 | 100 | 0 KiB | 270 KiB | 1.79 ms | 1.00 ms | 0.02 |  |
| bubblewrap | 1000 | 1000 | 585 KiB | 345 KiB | 1.75 ms | 3.73 ms | 0.08 |  |
| crun | 10 | 10 | 0 KiB | 577 KiB | 6.40 ms | 1.32 ms | 0.03 |  |
| crun | 100 | 100 | 0 KiB | 363 KiB | 5.01 ms | 1.10 ms | 0.03 |  |
| crun | 1000 | 1000 | 743 KiB | 337 KiB | 4.40 ms | 3.57 ms | 0.03 |  |
| runc | 10 | 10 | 0 KiB | 4.1 MiB | 13.4 ms | 2.61 ms | 0.03 |  |
| runc | 100 | 100 | 427 KiB | 3.3 MiB | 10.0 ms | 1.47 ms | 0.02 |  |
| runc | 1000 | 1000 | 3.6 MiB | 3.3 MiB | 11.9 ms | 4.62 ms | 0.05 |  |
| gvisor | 10 | 10 | 7.7 MiB | 13.5 MiB | 24.3 ms | 2.35 ms | 0.03 |  |
| gvisor | 100 | 100 | 9.4 MiB | 10.3 MiB | 20.3 ms | 2.54 ms | 0.05 |  |
| gvisor | 1000 | 779 | 10.9 MiB | 10.0 MiB | 24.8 ms | 7.90 ms | 0.08 | stopped: out of memory budget |
| wasmtime | 10 | 10 | 143 KiB | 3.3 MiB | 2.34 ms | 518 µs | 0.02 |  |
| wasmtime | 100 | 100 | 317 KiB | 2.1 MiB | 1.23 ms | 584 µs | 0.03 |  |
| wasmtime | 1000 | 1000 | 1.9 MiB | 1.9 MiB | 1.18 ms | 1.17 ms | 0.02 |  |
| qemu-user | 10 | 10 | 0 KiB | 3.4 MiB | 3.73 ms | 732 µs | 0.01 |  |
| qemu-user | 100 | 100 | 2.7 MiB | 3.2 MiB | 1.04 ms | 464 µs | 0.18 |  |
| qemu-user | 1000 | 1000 | 3.0 MiB | 3.2 MiB | 1.00 ms | 1.06 ms | 0.02 |  |
| libriscv | 10 | 10 | 0 KiB | 960 KiB | 1.24 ms | 686 µs | 0.04 |  |
| libriscv | 100 | 100 | 493 KiB | 650 KiB | 932 µs | 484 µs | 0.04 |  |
| libriscv | 1000 | 1000 | 672 KiB | 611 KiB | 917 µs | 1.06 ms | 0.03 |  |
| libriscv-asmjit | 10 | 10 | 0 KiB | 3.3 MiB | 9.78 ms | 592 µs | 0.03 |  |
| libriscv-asmjit | 100 | 100 | 918 KiB | 2.9 MiB | 9.76 ms | 548 µs | 0.04 |  |
| libriscv-asmjit | 1000 | 1000 | 2.3 MiB | 2.9 MiB | 11.9 ms | 1.05 ms | 0.07 |  |
| libriscv-aot | 10 | 10 | 0 KiB | 1.1 MiB | 1.36 ms | 731 µs | 0.03 |  |
| libriscv-aot | 100 | 100 | 207 KiB | 721 KiB | 1.09 ms | 532 µs | 0.06 |  |
| libriscv-aot | 1000 | 1000 | 382 KiB | 677 KiB | 1.10 ms | 1.11 ms | 0.11 |  |
| risky-interp | 10 | 10 | 73 KiB | 1.1 MiB | 2.47 ms | 784 µs | 3.989 |  |
| risky-interp | 100 | 100 | 664 KiB | 996 KiB | 10.9 ms | 400 µs | 3.993 |  |
| risky-interp | 1000 | 829 | 1005 KiB | 975 KiB | 109 ms | 872 µs | 4.0 | timeout |
| risky-jit | 10 | 10 | 0 KiB | 1.7 MiB | 4.75 ms | 710 µs | 3.925 |  |
| risky-jit | 100 | 100 | 160 KiB | 1.5 MiB | 14.5 ms | 408 µs | 4.008 |  |
| risky-jit | 1000 | 749 | 1.0 MiB | 1.5 MiB | 120 ms | 959 µs | 3.999 | timeout |
| blink | 10 | 10 | 0 KiB | 834 KiB | 598 µs | 631 µs | 0.05 |  |
| blink | 100 | 100 | 189 KiB | 699 KiB | 568 µs | 512 µs | 0.02 |  |
| blink | 1000 | 1000 | 747 KiB | 686 KiB | 598 µs | 958 µs | 0.02 |  |
| tcg-microvm | 10 | 10 | 133.5 MiB | 180.3 MiB | 881 ms | 1.63 ms | 0.11 |  |
| tcg-microvm | 100 | 59 | 174.9 MiB | 182.3 MiB | 872 ms | 1.39 ms | 3.077 | stopped: out of memory budget |
| tcg-virt-rv64 | 10 | 10 | 85.3 MiB | 189.2 MiB | 503 ms | 1.44 ms | 0.06 |  |
| tcg-virt-rv64 | 100 | 53 | 184.5 MiB | 196.7 MiB | 452 ms | 997 µs | 1.519 | stopped: out of memory budget |

No number: **criu-restore** (a checkpoint holds one prepared program; only the warm Python one is made); **gvisor-restore** (a checkpoint holds one prepared program; only the warm Python one is made); **pglite** (Postgres only); **tcg-microvm-restore** (a checkpoint holds one prepared program; only the warm Python one is made); **tcg-virt-rv64-restore** (a checkpoint holds one prepared program; only the warm Python one is made).

<!-- /gen:density -->

## Latency under open-loop load, with and without noisy neighbours

<!-- gen:load -->

| competitor | 20/s | 100/s | 400/s | 20/s noisy | 100/s noisy |
|---|---:|---:|---:|---:|---:|
| native | 688 µs / 1.31 ms | 526 µs / 1.04 ms | 431 µs / 1.09 ms | 2.30 ms / 14.1 ms | 2.24 ms / 19.1 ms |
| fork-warm | 769 µs / 1.62 ms | 567 µs / 919 µs | 451 µs / 797 µs | 2.77 ms / 7.84 ms | 2.38 ms / 10.2 ms |
| bubblewrap | 5.50 ms / 7.78 ms | 4.39 ms / 7.88 ms | 6.71 ms / 26.2 ms | 14.2 ms / 24.2 ms | 15.8 ms / 38.9 ms |
| crun | 21.9 ms / 47.2 ms | 29.5 ms / 77.9 ms | – | 42.2 ms / 59.5 ms | 234 ms / 762 ms |
| runc | 38.1 ms / 63.3 ms | 1.04 s / 3.22 s | – | 71.4 ms / 105 ms | 3.45 s / 5.83 s (203 lost) |
| gvisor | 56.8 ms / 83.8 ms | – | – | 104 ms / 169 ms | – |
| wasmtime | 5.50 ms / 7.08 ms | 4.34 ms / 6.34 ms | 4.50 ms / 16.7 ms | 10.8 ms / 22.9 ms | 10.4 ms / 28.9 ms |
| qemu-user | 3.87 ms / 7.44 ms | 3.63 ms / 4.92 ms | 3.48 ms / 8.98 ms | 5.62 ms / 13.1 ms | 7.16 ms / 90.2 ms |
| libriscv | 3.78 ms / 6.27 ms | 3.09 ms / 4.43 ms | 2.68 ms / 5.60 ms | 4.69 ms / 40.0 ms | 6.89 ms / 21.9 ms |
| libriscv-asmjit | 3.27 ms / 7.49 ms | 204 ms / 2.33 s (52 lost) | – | 5.96 ms / 15.4 ms | 923 ms / 2.59 s (50 lost) |
| libriscv-aot | 3.34 ms / 6.64 ms | 3.06 ms / 4.31 ms | 2.92 ms / 6.39 ms | 5.58 ms / 10.2 ms | 6.67 ms / 22.3 ms |
| risky-interp | 2.73 ms / 3.44 ms | 2.37 ms / 3.37 ms | 2.09 ms / 5.01 ms | 4.68 ms / 15.9 ms | 5.52 ms / 28.2 ms |
| risky-jit | 4.81 ms / 8.55 ms | 4.16 ms / 5.51 ms | 3.98 ms / 28.8 ms | 10.00 ms / 20.3 ms | 10.1 ms / 34.5 ms |
| blink | 2.22 ms / 2.86 ms | 1.85 ms / 2.59 ms | 1.80 ms / 3.77 ms | 3.65 ms / 14.3 ms | 3.53 ms / 16.8 ms |
| tcg-microvm | – | – | – | – | – |
| tcg-virt-rv64 | – | – | – | – | – |

No number: **tcg-virt-rv64** 20/s (not run: one start costs 1558 ms of CPU, so 4 CPUs sustain at most 3/s); **tcg-virt-rv64** 100/s (not run: one start costs 1617 ms of CPU, so 4 CPUs sustain at most 2/s); **tcg-virt-rv64** 400/s (not run: one start costs 1617 ms of CPU, so 4 CPUs sustain at most 2/s); **tcg-virt-rv64** 20/s noisy (not run: one start costs 1559 ms of CPU, so 4 CPUs sustain at most 3/s); **tcg-virt-rv64** 100/s noisy (not run: one start costs 1559 ms of CPU, so 4 CPUs sustain at most 3/s); **crun** 400/s (not run: one start costs 12 ms of CPU, so 4 CPUs sustain at most 333/s); **tcg-microvm** 20/s (not run: one start costs 2363 ms of CPU, so 4 CPUs sustain at most 2/s); **tcg-microvm** 100/s (not run: one start costs 2363 ms of CPU, so 4 CPUs sustain at most 2/s); **tcg-microvm** 400/s (not run: one start costs 2350 ms of CPU, so 4 CPUs sustain at most 2/s); **tcg-microvm** 20/s noisy (not run: one start costs 2621 ms of CPU, so 4 CPUs sustain at most 2/s); **tcg-microvm** 100/s noisy (not run: one start costs 2363 ms of CPU, so 4 CPUs sustain at most 2/s); **libriscv-asmjit** 400/s (not run: one start costs 40 ms of CPU, so 4 CPUs sustain at most 100/s); **runc** 400/s (not run: one start costs 32 ms of CPU, so 4 CPUs sustain at most 125/s); **gvisor** 100/s (not run: one start costs 60 ms of CPU, so 4 CPUs sustain at most 66/s); **gvisor** 400/s (not run: one start costs 65 ms of CPU, so 4 CPUs sustain at most 61/s); **gvisor** 100/s noisy (not run: one start costs 60 ms of CPU, so 4 CPUs sustain at most 66/s).

<!-- /gen:load -->

## Teardown after writing 256 MiB

<!-- gen:teardown -->

| competitor | min | p50 | p95 | p99 | n | exit p50 | CPU p50 | failed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| native | 2.75 ms | 3.30 ms | 6.20 ms | 6.20 ms* | 15 | 86.4 ms | 86.1 ms |  |
| bubblewrap | 3.51 ms | 3.99 ms | 6.98 ms | 6.98 ms* | 15 | 91.8 ms | 91.6 ms |  |
| risky-interp | 3.59 ms | 4.17 ms | 5.70 ms | 5.70 ms* | 15 | 394 ms | 394 ms |  |
| wasmtime | 4.17 ms | 5.16 ms | 6.97 ms | 6.97 ms* | 15 | 86.6 ms | 87.3 ms |  |
| libriscv-aot | 4.37 ms | 5.22 ms | 7.28 ms | 7.28 ms* | 15 | 101 ms | 98.9 ms |  |
| crun | 4.41 ms | 5.35 ms | 8.01 ms | 8.01 ms* | 15 | 99.5 ms | 83.7 ms |  |
| runc | 5.00 ms | 5.39 ms | 7.31 ms | 7.31 ms* | 15 | 115 ms | 117 ms |  |
| libriscv | 4.40 ms | 5.48 ms | 7.97 ms | 7.97 ms* | 15 | 146 ms | 142 ms |  |
| blink | 4.49 ms | 5.53 ms | 8.52 ms | 8.52 ms* | 15 | 125 ms | 123 ms |  |
| risky-jit | 4.79 ms | 5.70 ms | 8.49 ms | 8.49 ms* | 15 | 152 ms | 152 ms |  |
| libriscv-asmjit | 5.07 ms | 6.37 ms | 9.76 ms | 9.76 ms* | 15 | 106 ms | 144 ms |  |
| qemu-user | 5.53 ms | 7.24 ms | 13.2 ms | 13.2 ms* | 15 | 91.7 ms | 91.0 ms |  |
| gvisor | 25.8 ms | 31.9 ms | 37.1 ms | 37.1 ms* | 15 | 250 ms | 270 ms |  |
| tcg-microvm | 106 ms | 108 ms | 113 ms | 113 ms* | 4 | 3.74 s | 3.86 s |  |
| tcg-virt-rv64 | 148 ms | 162 ms | 195 ms | 195 ms* | 3 | 5.16 s | 5.41 s |  |

Not applicable: fork-warm, criu-restore, gvisor-restore, pglite, tcg-microvm-restore, tcg-virt-rv64-restore.

<!-- /gen:teardown -->

## CPU time per task, whole host

<!-- gen:energy -->

| competitor | echo | python print | 100 ms of work |
|---|---:|---:|---:|
| native | 181 µs (n=24227) | 14.9 ms (n=279) | 113 ms (n=38) |
| fork-warm | 169 µs (n=27346) | 1.27 ms (n=3199) | 110 ms (n=38) |
| criu-restore | – | 33.6 ms (n=76) | – |
| bubblewrap | 4.17 ms (n=924) | 18.5 ms (n=218) | 133 ms (n=34) |
| crun | 14.2 ms (n=287) | 36.3 ms (n=104) | 144 ms (n=27) |
| runc | 28.4 ms (n=156) | 58.9 ms (n=68) | 169 ms (n=25) |
| gvisor | 78.3 ms (n=63) | 158 ms (n=33) | 215 ms (n=22) |
| gvisor-restore | – | 98.2 ms (n=51) | – |
| wasmtime | 6.37 ms (n=755) | 24.5 ms (n=172) | 137 ms (n=34) |
| qemu-user | 3.50 ms (n=1158) | 527 ms (n=8) | 155 ms (n=27) |
| libriscv | 2.70 ms (n=1584) | – | 528 ms (n=8) |
| libriscv-asmjit | 58.3 ms (n=79) | – | 202 ms (n=27) |
| libriscv-aot | 3.38 ms (n=1269) | – | 159 ms (n=26) |
| risky-interp | 2.02 ms (n=2046) | – | 2.90 s (n=2) |
| risky-jit | 5.12 ms (n=819) | – | 268 ms (n=16) |
| blink | 1.77 ms (n=2372) | 170 ms (n=25) | 363 ms (n=12) |
| tcg-microvm | 2.34 s (n=2) | 3.05 s (n=2) | 2.66 s (n=2) |
| tcg-virt-rv64 | 1.66 s (n=3) | 3.18 s (n=2) | 1.85 s (n=3) |
| tcg-microvm-restore | – | 334 ms (n=13) | – |
| tcg-virt-rv64-restore | – | 315 ms (n=14) | – |

<!-- /gen:energy -->

## What does not apply, and why

<!-- gen:support -->

| competitor | not applicable to | reason |
|---|---|---|
| fork-warm | cold-sh, cold-sqlite, cold-postgres, real-python, real-sqlite, real-gzip, real-shbuild | the warm parent only holds the kernels and a Python interpreter |
| fork-warm | teardown-256m | a warm parent already holds the state; see branch and explore |
| criu-restore | cold-static, cold-sh, cold-sqlite, cold-postgres, teardown-256m, cpu-int, cpu-chase, cpu-branchy, cpu-float, cpu-memcpy, cpu-syscall, cpu-fork, cpu-pipe, real-python, real-sqlite, real-gzip, real-shbuild, work-10us, work-100us, work-1ms, work-10ms, work-100ms, work-1s, work-10s | a checkpoint holds one prepared program; only the warm Python one is made |
| gvisor-restore | cold-static, cold-sh, cold-sqlite, cold-postgres, teardown-256m, cpu-int, cpu-chase, cpu-branchy, cpu-float, cpu-memcpy, cpu-syscall, cpu-fork, cpu-pipe, real-python, real-sqlite, real-gzip, real-shbuild, work-10us, work-100us, work-1ms, work-10ms, work-100ms, work-1s, work-10s | a checkpoint holds one prepared program; only the warm Python one is made |
| wasmtime | cold-sh, cold-postgres, real-gzip, real-shbuild | no WASI build of this program (no fork/exec in WASI) |
| wasmtime | cpu-fork, cpu-pipe | WASI has no fork |
| pglite | cold-static, cold-sh, cold-python, cold-sqlite, teardown-256m, cpu-int, cpu-chase, cpu-branchy, cpu-float, cpu-memcpy, cpu-syscall, cpu-fork, cpu-pipe, real-python, real-sqlite, real-gzip, real-shbuild, work-10us, work-100us, work-1ms, work-10ms, work-100ms, work-1s, work-10s | Postgres only |
| libriscv | cold-sh, cold-python, cold-postgres, real-python, real-gzip, real-shbuild | its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run |
| libriscv | cpu-fork, cpu-pipe | one guest process only: no fork |
| libriscv-asmjit | cold-sh, cold-python, cold-postgres, real-python, real-gzip, real-shbuild | its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run |
| libriscv-asmjit | cpu-fork, cpu-pipe | one guest process only: no fork |
| libriscv-aot | cold-sh, cold-python, cold-postgres, real-python, real-gzip, real-shbuild | its CLI crashes in musl's dynamic loader (protection fault) and has no fork, so image programs do not run |
| libriscv-aot | cpu-fork, cpu-pipe | one guest process only: no fork |
| risky-interp | cold-sh, cold-python, cold-postgres, real-python, real-gzip, real-shbuild | its CLI has no file system and Risky has no processes, so image programs do not run |
| risky-interp | cpu-fork, cpu-pipe | one guest process only: no fork |
| risky-jit | cold-sh, cold-python, cold-postgres, real-python, real-gzip, real-shbuild | its CLI has no file system and Risky has no processes, so image programs do not run |
| risky-jit | cpu-fork, cpu-pipe | one guest process only: no fork |
| tcg-microvm-restore | cold-static, cold-sh, cold-sqlite, cold-postgres, teardown-256m, cpu-int, cpu-chase, cpu-branchy, cpu-float, cpu-memcpy, cpu-syscall, cpu-fork, cpu-pipe, real-python, real-sqlite, real-gzip, real-shbuild, work-10us, work-100us, work-1ms, work-10ms, work-100ms, work-1s, work-10s | a checkpoint holds one prepared program; only the warm Python one is made |
| tcg-virt-rv64-restore | cold-static, cold-sh, cold-sqlite, cold-postgres, teardown-256m, cpu-int, cpu-chase, cpu-branchy, cpu-float, cpu-memcpy, cpu-syscall, cpu-fork, cpu-pipe, real-python, real-sqlite, real-gzip, real-shbuild, work-10us, work-100us, work-1ms, work-10ms, work-100ms, work-1s, work-10s | a checkpoint holds one prepared program; only the warm Python one is made |

<!-- /gen:support -->
