# Agent sessions, scripted

What an AI agent does in a sandbox, without the model: look around, edit files, run Python, pytest, git and Postgres, delete
the wrong thing, rewind, try three fixes in parallel, keep one. The same 22 commands and three branches on every backend; every output is
compared with a reference run (`expected.json`). Results: [architecture notes](../../docs/lab/architecture.md), raw data in `results/`.

```sh
./setup.sh                                          # root, x86-64 Ubuntu 24.04; builds snowglob, fetches the rest into .cache/
./agentbench.py run native runc gvisor snowglob -n 1 --rounds 3 --think 0.1
./agentbench.py run gvisor-ckpt snowglob -n 10          # think time 1 s
./agentbench.py cross native gvisor-ckpt snowglob       # steps of growing size, for the break-even points
./report.py results/a results/b                     # tables from the JSON
```

Nothing else may run on the machine. A lock keeps two runs apart; load, CPU model, commit and running compilers go into every result file.

## Backends

| name | sandbox | rewind and branches |
|---|---|---|
| `native` | processes in a chroot on an overlay. **No isolation** | by hand |
| `bwrap` | the same in bubblewrap's namespaces, no user namespace, no seccomp filter | by hand |
| `runc` | container with a short capability list, no seccomp filter | by hand |
| `gvisor` | runsc with systrap, no KVM; cold start | by hand |
| `gvisor-ckpt` | the same, started from a checkpoint in which Postgres runs | `runsc checkpoint` and `restore`: processes and memory included |
| `snowglob` | fork of a prepared session over HTTP, durable log on (the default) | `undo`, `fork` |
| `snowglob-nolog` | the same with `--durability off` | the same |
| `mote-interp` | the same as `snowglob` with the interpreter instead of the JIT | the same |

**By hand** is what a careful engineer does without snapshots: `cp -a` of the project and `CREATE DATABASE ... TEMPLATE` before a risky step, and
one directory and database per branch. It restores files and rows only, not processes or anything outside the project, and
it needs to know beforehand which step is risky. snowglob's `undo` does not.

## What favours whom

* **For the alternatives:** all their files are on tmpfs, while default snowglob also writes a durable log to disk. A resident command runner
  (`guest/execd.c`) saves them `runc exec`, `runsc exec` or a new bwrap per command; it is reached through a pipe, snowglob through HTTP and JSON.
  Containers run without seccomp filters. They checkpoint once, at the right moment.
* **For snowglob:** a fork starts from a running Postgres, while the containers have to start theirs. `gvisor-ckpt` is the fair comparison there.
* **The base session** for snowglob is stock `postgres:17-alpine` with the tools unpacked into it through the API, because templates can only be made from
  registry images. The tools (65 MB) are therefore part of what a durable fork writes. An image with the tools baked in would write less.

## Method

* Same image and packages for both ISAs (`pins.env`; package versions in the result files). All use snowglob's Postgres settings (`postgres/snowglob.conf`).
* **Create** ends at the first answer to `echo ok`, not at the API's reply. With N sandboxes, all N are requested at once.
* **Think time** between commands is uniform in 0.5-1.5 times the given value, from fixed seeds. At 100 sandboxes the four CPUs are saturated on
  every backend, so latencies there include waiting for a CPU.
* **CPU** is everything charged to the backend's cgroup, server and helper processes included, the harness excluded.
* **Memory** is what the cgroup is charged minus the page cache of real files, per sandbox, against the state before the first one. tmpfs, kernel
  memory and gVisor's own processes count. The root file system shared by all is excluded for everybody.
* The first session after each start is thrown away for every backend (`first` in the JSON). For snowglob it includes compiling hot code.
* Percentiles are nearest-rank. With few samples p99 is close to the maximum.
* Two passes in opposite order, so drift of the machine does not always hit the same backend.

## Not run here, and why

* **Firecracker, Cloud Hypervisor, anything with KVM:** this machine has no `/dev/kvm`. The break-even tables use a *published* restore
  time (24.5 ms, see [ALTERNATIVES.md](../../docs/ALTERNATIVES.md), bare metal, other hardware) plus our native step times. That is a model, not a measurement.
* **snowglob with the durable log at 100 sandboxes:** only creation. Each fork writes a full copy, and 100 sessions with three branches could fill the disk.
* **CRIU** for the containers: not set up. It would give runc a way to rewind processes.
* **A real model.** Commands are fixed, so nothing here says how many steps an agent needs.
* **Network** (`pip install`, `git clone`), Node, compilers: not in the session.
* **The kernel crate without the server:** skipped, because the server already runs whole sessions, and users pay for HTTP too.

## The set `real`: Django

The sessions of [agent-workload.md](../../docs/lab/agent-workload.md) on Django 6.1.4 (BSD-3-Clause, from its PyPI source archive, pinned by SHA-256). It is the
yardstick for architectures; the 22-command session above is older and smaller.

```sh
./setup.sh && ./setup_real.sh                     # once; the second builds the two roots with Django in /work
./real.py run native gvisor snowglob --quick --rounds 3   # fix, app, short search; prints the score table
./real.py run native gvisor snowglob                  # adds long and data, and the full search
./real.py run native ./my_adapter --quick         # a prototype, see PROTOCOL.md; example_adapter.py is a small one
./setup_nk.sh DIR && ./real.py run .cache/nk-adapter --quick   # snowglob's kernel over native code; DIR: snowglob/arch/native at fde3e91
```

Changed against the spec: no call of `long` is longer than about 10 s natively, so its eight heavy test runs carry 45% of its time, not 85%. The number and
mix of calls are as specified. With the specified ones the session took over 4 minutes natively.

## Other programs: the set `tools`

`real` is frozen and leans on Python and busybox. `tools` (`tools_sessions.py`) does the same kind of work with GNU grep, ripgrep, npm, TypeScript, Jest and Go,
without rewinds. It is reported next to `real`, never mixed into its score.

```sh
./setup_real.sh && ./setup_tools.sh                         # x86-64 only
./setup_bk.sh CHECKOUT/snowglob/arch/base                       # the common base of the native-execution prototype; setup_nk.sh: the older one-CPU version
for i in 1 2 3; do BENCH_ROOT=tools ./real.py run native .cache/bk-adapter --out results/x/r$i; done; ./tools_score.py results/x
./density.py .cache/bk-adapter gvisor --worked              # 10, 50, 200 sandboxes, most of them waiting
./callcount.py native --out calls.json                      # system calls of Go, tsc and Jest by result
```

A directory `r1-1cpu` next to `r1` holds the same run of native held to one CPU (`taskset -c 2`).

`fork_bench.py BACKEND...` copies sandboxes with live processes; `memgrow.py BACKEND` repeats work and watches the memory. TimeTravelContainer:
build `ttc` and `ttcd` with `bazel build -c opt //runsc/ttc:ttc //runsc/ttcd:ttcd`, put both into `.cache/ttc/`, and use `./ttc_adapter.py` as the backend.

**`setup.sh` installs `runc` through apt, which removes `docker-ce` and `containerd.io` where they are installed.** Docker works again after both are installed anew.
