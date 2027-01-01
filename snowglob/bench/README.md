# snowglob comparison benchmarks

Runs competitors to snowglob on one machine without KVM, checks every output, and writes the results as JSON and Markdown.
Snowglob's own engine isn't measured here; its adapter would be one more, and the one there was (`bench/embed`) went with the engines for RISC-V programs in
December 2026. Results: [RESULTS.md](RESULTS.md).

## Run it

Needs root on an x86-64 Ubuntu 24.04 machine (chroot, runc, CRIU, binfmt_misc), a Rust toolchain, Node 22, about 10 GB of disk.

```sh
./setup.sh                                   # fetch, check hashes, build into .cache/ (30-40 min; 25 of them are libriscv's gcc translation)
./setup.sh STEP...                           # redo single steps
./bench.py list                              # competitors, workloads, and why something is unavailable
./bench.py run --quick --name smoke          # smoke test; not for publication
./bench.py run --name NAME                   # everything, on an otherwise idle machine (about 1.5 h)
./bench.py run -c native,gvisor,snowglob -w cold,sweep
./bench.py report results/NAME.json --into RESULTS.md    # refresh the generated tables
./bench.py report A.json B.json --into RESULTS.md        # branch, density, load, energy from B, the rest from A
```

All third-party inputs are pinned in `pins.env` and `downloads.txt` (Docker images by digest, sources by commit, files by SHA-256).
The Ubuntu packages (QEMU, bubblewrap, crun) are whatever the archive serves; their versions are recorded in every result file.

## Plug in snowglob

* CLI: `SNOWGLOB_CMD="/path/to/snowglob run --rootfs {root} --" ./bench.py run -c native,snowglob`. The guest command is appended; `{root}` is
  the riscv64 root filesystem in `.cache/rootfs/riscv64`. Stdout must be the guest's stdout, the exit status the guest's.
* HTTP: start the server with a template made from the same root filesystem (it must contain `/bench`), then
  `SNOWGLOB_URL=http://127.0.0.1:PORT SNOWGLOB_KEY=... SNOWGLOB_TEMPLATE=... ./bench.py run -c native,snowglob-http`. Follows
  `docs/HTTP_API.md`. `selftest.py` exercises this adapter against a mock server; it has not met the real one.
* Another competitor: subclass `Adapter` in `adapters.py`, implement `launch(guest)`, add it to `ALL`. `branch()` is optional.

## Files

| file | job |
|---|---|
| `bench.py` | order, repetition, density, load, energy, result file |
| `adapters.py` | one class per competitor |
| `workloads.py` | what runs, how often, and the right answer |
| `runner.c` | starts processes or connections and times them |
| `report.py` | JSON to Markdown; every number in a table comes from the JSON |
| `guest/` | guest programs; `kern.c` is one source for x86-64, riscv64 and wasm32 |
| `embed/` | drivers that fork libriscv and Risky machines in process |
| `results/` | raw data of published runs |
| `gvisor-dogfood.sh`, `GVISOR.md` | the CI job `dogfood` bare, in snowglob and in gVisor, and what one run of it gave |
| `AUDIT_TRAIL.md` | measured storage for copy-on-write workspace snapshots, with and without resampling |

The published numbers come from two runs. In `full-1` the density group ran into the memory cgroup's limit and thrashed, so the run was
stopped there; its other groups had finished. `full-1b` repeats density, load and energy with that fixed. In both files the *reason*
text for programs libriscv-aot cannot run was corrected afterwards; no measurement was edited.

## Method

* **Clock.** Always the host's `CLOCK_MONOTONIC`, in a small C process that spawns with `vfork`. Guest clocks are never trusted.
  CPU kernels print a line before and after the work, so work and start-up are separated without asking the guest for the time.
* **Metrics.** *First*: spawn to first byte of output. *Exit*: until the process was reaped. *Work*: first to last line.
  *Teardown*: last output until every descendant is gone. For Postgres, the moment the answer appears, not the banner.
* **Order.** Five rounds. Each round shuffles all competitor x workload cells, so drift hits everybody. The seed is recorded.
* **Verification.** Every sample's output is compared with a reference answer. Kernel checksums come from a separate gcc build,
  sqlite's from its own `--verify` hash, gzip's by decompressing it. A wrong answer, a non-zero exit or a timeout is a failure:
  counted, reported with the reason, never timed.
* **No number without a run.** If 1 s of work already shows that 10 s would exceed the limit, the table says "not run" and why.
  Open-loop rates beyond what the CPUs can serve are skipped the same way.
* **Same programs.** `python:3.14-alpine` and `postgres:19-alpine`, the riscv64 image for emulators and snowglob and the x86-64 image
  for the rest; same versions. The kernels, sqlite3 and speedtest1 are static binaries from one compiler (zig cc: clang + musl).
* **Percentiles** are nearest-rank. With fewer than 100 samples p99 is close to the maximum and is marked `*`.
* **Open loop.** Poisson arrivals drawn in advance; latency counts from the scheduled arrival, so a stall is charged to every
  request it delays. Neighbours: four CPU hogs and two memory streams on four CPUs, at normal priority.
* **Density.** Drop in `MemAvailable` with N instances up (includes kernel memory, noisy for small N) and summed PSS (excludes it).
  Adding instances stops 1.5 GB before the machine or the memory cgroup is full, or after 90 s; the *running* column says how many made it.
* **Branch and explore.** A 64 MiB state in which every page is written; 20 variants change 16 pages each. Each variant's checksum
  covers the changed pages and, after `first`, one word of every page, so missing state cannot pass.
* **Energy proxy.** CPU seconds of the whole host per task from `/proc/stat`, minus the idle rate. It includes kernel work and
  daemons that per-process accounting misses. It is not joules: there is no power counter in this VM.

## Caveats

* The host is a VM. Page faults and process creation are slower than on bare metal, which hurts everything that forks, maps or
  boots. Compare competitors with each other, not with numbers published for other hardware.
* **Isolation differs.** Native, fork, qemu-user and Blink isolate nothing. Containers share the host kernel. libriscv and Risky ask
  for an outer sandbox around hostile code. Only gVisor and the full VMs put another kernel in between. Read speed next to that column.
* The per-workload column *CPU p50* counts reaped descendants only and is too low for gVisor, whose stub processes are not waited for.
  Use the whole-host table for CPU cost.
* The `memcpy` kernel uses the copy routine the compiler links in (zig's compiler-rt): 16-byte SSE moves on x86-64, 8-byte loads and
  stores on baseline riscv64. Part of that row's gap is the guest ISA, not the emulator.
* **"Warm" rows are not cold starts.** `fork-warm` and the `*-restore` rows start from prepared state; snowglob's clone belongs there.
* Docker's Python image ships no `.pyc` files. We compile them once in both root filesystems; otherwise every Python start on a
  read-only root would include compiling the standard library, which multiplies start time.
* Wasmtime runs CPython's WASI build of the same version, compiled ahead of time, one process per instance. Embedding many
  instances in one process would start faster and be denser. The `syscall` kernel becomes a host call there, not a system call.
* PGlite is Postgres in one wasm module under Node; the others run `postgres --single`. None of them is a server with a client.
* libriscv: three engines. `aot` uses gcc-compiled code from a cache; the compile time is excluded and is about 8 minutes for sqlite.
  Forking needs a build without the flat arena, so branch numbers come from a different build than CPU numbers.
* Risky's and libriscv's CLIs do not run the image programs, so those cells are empty. Their projects show Python with special
  builds; that would not be an unmodified image. Clones are sequential and in process.
* TCG guests use Alpine's general-purpose kernel, unpacked in advance. A trimmed kernel would boot faster. The microVM has no
  clock to calibrate against without KVM, so the TSC frequency is passed on its command line.
* The benchmark process hides the cgroup v2 mount from itself, because crun refuses hybrid hierarchies. The host is not changed.
* CRIU restores into a new PID namespace so that clones can coexist; `unshare` is part of its time. Its output file is replaced by
  the harness's pipe, and it is told what to run through a file it polls every 50 µs.
* Four vCPUs: density stops early for heavy competitors, and nothing here says how they scale on a large host.
