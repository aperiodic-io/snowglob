# The native engine in the server

Status: 2026-12-24 evening, works behind a switch, on a branch since removed. Base taken in: `541eb4d` and the part of `223de2e` about
too few processes. The next one is taken in as `one-kernel.md` describes.
Build: `cargo build --release -p mote-server --no-default-features --features native --target-dir target-native`, and put its `mote` beside the other as `mote-native`.
All numbers are from one virtual machine (4 CPUs, Xeon 2.60 GHz, Linux 6.18, no KVM); they are preliminary unless marked otherwise.

## Answer

**One HTTP call now starts, runs, forks, snapshots and rewinds a native amd64 sandbox in the real server.** `mote --engine native` (or `MOTE_ENGINE=native`) starts the program `mote-native`
that lies beside `mote`. It is the same source with a cargo feature: no new trait, no second kernel, no second HTTP API.

* **It does what the present engines do.** On `234251a`: server tests (36) and unit tests (25), tests on real images (14) and SDK conformance (171 tests, 18 skipped, 0 failures; native with 4 CPUs per sandbox) pass on native and on the JIT, conformance on native also with the store `tree`. The JIT's replay was last compared on `53fa096`.
* **It works for several tenants**, one kernel process each, as an ordinary user without capabilities and in a container with Docker's default seccomp profile and all capabilities dropped.
* **Computing is 8 to 15 times as fast as on the JIT and about as fast as in Docker. Short commands are slower than on the JIT:** a call takes 2.3 to 3.3 ms (JIT 1.6 to 2.0), and starting many small programs takes about three times as long as in Docker.
* **What it lacks for a private beta with trusted code** is about 10 to 15 working days, more than half of it outbound network, which no engine of the server has yet. The list is below. Nothing on the list needs a change of design.

**Largest remaining risk:** guest code runs on the bare CPU, so the wall is seccomp and the host's kernel, tried on eight more host kernels under emulation only ([host-kernels.md](host-kernels.md)). Second: a small process that starts tenants has file rules (Landlock) but no seccomp filter,
because tenants would inherit it and a parent's `KILL` outranks the trap that the confined processes live on. It reads from the front only; the front itself, which takes all connections, has its filter.

## Boundary

The server already saw a machine as a value (`server/src/vm.rs`: `Vm`) and what runs it as something a worker owns (`Slot`). The native engine fits there: `run` puts the machine into N CPUs, lets it run until it is idle, has an
event, is wanted or has used its turn, stops all CPUs and takes it out again. At rest it is a plain value, so files, fork, history, checkpoints and ports did not change.

| | Decision | Why |
|---|---|---|
| Choice of engine | cargo feature `native` in `mem`, `cpu`, `fs`, `kernel`, `server`; two programs | the guest's instruction set decides registers, signal frames, layouts and call numbers. A choice at run time puts a branch into each |
| Trait between kernel and engine | none | it would have about 20 methods with one user each: shadow mappings, limbo of frames and several CPUs reach into the kernel |
| Confined processes | belong to one machine and one guest user; kept 10 s after use, 1024 in all, 256 per machine | reuse between machines let a hostile guest damage the next one (`inside.py`: 5 of 5 killed before, 0 of 5 now). A fresh process costs 1.1 ms more |
| Exact replay | not in the native build; `--durability delta` (default) or `off`, `replay` is refused with a message | several CPUs and the bare clock are not repeatable. With one CPU it could return as an option |
| Templates | same recipe, image pulled for linux/amd64 | the present files of the two builds refuse each other by their version string |

General improvements from `kernel.patch` are in for all engines: atomic futex words, strings copied before they are looked at, the log of moved file pages. Behind the feature: `amd64.rs`, `smp.rs`, `ahead.rs`, `follow.rs`, `pool.rs`,
frames in a memfd, limbo. Two hunks must never reach the present engines, because their code cache relies on the opposite: `alias_ok` always true, and no `ToExec`/`ToWrite` notes.

## Taking in a new base

    arch/engine/take-base.sh OLD NEW      # the base's commit that we have, and the one to take

It builds both states of the base (crates with patch, plus the files beside it), and merges what changed between them into our crates file by file. It commits nothing. Tried twice:

| from, to | changed lines in the base | result |
|---|---|---|
| state before the capabilities, `87d4ea3` | 321 | 16 files, 3 conflicts, all in lists of imports. The same result as my merge by hand |
| `87d4ea3`, `2abf0cc` | 147 | 6 files, 5 conflicts, most of them code of ours that had moved. Taken over by hand from the printed difference; about half an hour with tests |

**So it is a help and not a machine**: every place where we differ costs again each time. The cure is to end the second copy. Once the base's `pk` builds on `mote/crates` with the feature, there is no `kernel.patch` and an ordinary merge does it (size below).
Then run `hostile.py`, `inside.py`, `tenants.py` and the server tests.

## Measurements

Times over HTTP on release builds with one CPU per sandbox, 60 rounds, engines alternating, medians in ms (`latency.py`). Two runs on the same day; the second is the final build.
Everything that switches between processes was slower in the second, for all three. Builds of both times, compared directly, do not differ, so it was the machine.

| | native | JIT | Docker |
|---|---|---|---|
| create | 0.84, 0.89 | 0.86, 0.89 | |
| first exec | 2.3, 3.3 | 1.7, 2.0 | |
| exec `echo` | 2.3, 2.7 | 1.6, 1.9 | |
| exec a program | 3.1, 4.2 | 2.0, 2.3 | |
| python in the running interpreter | 11.5, 12.9 | 3.5, 4.0 | |
| fork | 16.8, 19.0 | 13.1, 14.1 | |
| first exec in a fork | 3.3, 4.9 | 2.5, 2.9 | |
| snapshot | 1.5, 1.8 | 0.7, 0.8 | |
| rewind | 1.5, 1.9 | 0.6, 0.7 | |
| first exec after rewind | 4.4, 5.5 | 2.0, 2.4 | |
| delete | 0.8, 0.8 | 0.6, 0.7 | |
| work: python, 3 M additions | 365, 361 | 3049, 5362 | 384, 335 |
| work: 200 programs started | 202, 238 | 342, 564 | 75, 78 |
| work: `stat` of 20,000 files | 125, 155 | 228, 242 | 29, 30 |
| work: 64 MiB written | 57, 54 | 132, 152 | 19, 21 |

`fork` is a call that returns when the copy can be used; most of its time is common to both engines.

| Question | Result |
|---|---|
| Waiting sandboxes (50, `memory.py`, one run) | no processor time (0.0 ms per s), no confined processes of their own after 10 s; 9 spare ones are kept. Our own memory grows by about 0.1 MiB each |
| Fork of a busy sandbox | 35 to 48 ms, with three busy threads 167 to 211 (JIT 33 to 51) |
| Hostile programs over HTTP, 4 CPUs (`hostile.py`) | 0 wrong in 9 attacks and 84 copies taken during four of them. Control: with a pool taken away without claiming it, `replace` finds 6 to 11 bad processes in each of 3 runs; 0 without the change |
| Tenants (`tenants.py`) | 0 wrong on the host as uid 1000 without capabilities; the same in a container as uid 1001, all capabilities dropped, Docker's default seccomp |
| One tenant's processes, kernel process or their parent killed | its sandboxes come back from the log in about 0.4 s; the others notice nothing |
| Present engines after the change | workspace 353 passed, 0 failed (tests that need images skip there); conformance as before; server tests 19 of 19. Tests on real images: before the last base was taken in, all 13 passed on the JIT (release build; in a debug build on a busy machine the Postgres one ran into its 90 s limit) and the 4 I ran on the interpreter. **On the final state 6 of 13 and 1 of 4 passed; the other 10 could not start**, because Docker Hub refused the image |

## Defects found on the way

| Defect | Where | Now |
|---|---|---|
| `fork` of a busy sandbox waits until its work is over | server, all engines | fixed, test `a_busy_copy_does_not_hold_up_the_fork` |
| a burst of jobs can leave all workers waiting for each other | server, all engines | fixed (`Mode::Job`) |
| 50 Postgres forks: 10 to 22 s, because processes changed hands | native | 1.3 s |
| the parent of the confined processes dies: each call counts as a crash and eats the undo history | native | the tenant's process ends and is started again, nothing lost |
| damage by a hostile guest passes through reused processes | base | fixed here, sent to the owner |
| free guest memory never went back to the host: 362 MiB of guest pages stayed after 50 sandboxes were deleted | native | 157 MiB (114 of it the template), given back in blocks of 256 KiB; unit test |
| the limit on processor time counted time by the clock: three busy threads got 3 times the limit | native | all CPUs count, our own work too: ends after 1.0 s instead of 3.0 (`cpu.py`) |
| processes prepared for a plan were found by its address | base | the server never used them; deleted here |
| files in memory (`/dev/shm`, memfd, shared memory) were not counted: one machine could take the host's memory | all engines | count as the machine's memory; test in `abi.rs` |
| 6,400,000 mappings in a machine of 64 MiB took about 300 MB of ours | all engines | the list of mappings counts too; before and after in one test |
| the thread that changes mappings might make any `mmap` and `madvise` | base | its filter knows the arguments: frames only, below the guest's end; one test line for each rule |
| a machine that crashed and went back was not stored in delta mode | server | fixed, tests `a_crash_of_a_machine_costs_nothing_else_*` |
| data of another layout was read, or refused without advice | server | the name of a layout comes from its fields and types (`layout.rs`); another one is refused, nothing is touched, and the message says what to do |

### Found by host calls that fail at random

`tests/fail` is a library loaded before libc. One call in 2 to 20 fails: files, threads, sockets, descriptors, giving memory back, and the engine's own (process handles, received descriptors, notifications). There is no trait for this in the
product: more than half of these calls are made by the standard library, so a trait would have wrapped the whole server and still missed the rest. Each row but the last has a test that fails without the fix.

| Defect | Where | Now |
|---|---|---|
| a confined process that was refused could stay for good, with its helper thread using a whole CPU | base | it ends itself; 8 processes are left at rest, before 10 to 24 |
| one refusal stopped new processes of every machine for a second: 1 to 2 commands per machine in 40 s | base | 20 ms, doubling up to 1 s: 10 to 14 per machine in 15 s (25 without failures) |
| a thread start that fails after a crash: no later crash could be repaired | base | waits up to 5 s, then the server ends and says why |
| one "too many open files" when the log begins a new file: nothing is acknowledged until a restart | server | the last file goes on |
| the store could not start a thread: the server and all its machines ended | store | does the work in turn |
| connections to services stayed open and silent; copies had services that nobody could reach | server | closed at once; listeners are tried again |
| a template whose build got no thread was "building" for ever, and no other could be built | server | "failed", with the reason |
| requests waited for a thread that nobody tried to start again | server | tried again every 20 ms |
| no thread at the start: a panic, or running without the thread that removes demo sessions | server | an error |
| the loop of the Unix socket ran without a pause when there were no descriptors | server | 5 ms pause, not tested |

Changes to filters: none was widened; the one of the helper thread was narrowed.

A machine that rests keeps its confined processes for 10 s, then they go. What cannot be given back cheaply (from reading, not measured): the machine itself, its list of logged pages, and with replay the inputs since the last checkpoint.

## Missing for a private beta (trusted code)

Sizes are estimates in working days of one session, not measured.

| | What | Size | Needed before the first user? |
|---|---|---|---|
| 1 | Install and update: `mote-native` in the release, container image and packages; a clear message if it is missing | 1 | yes |
| 2 | Images from a registry of our own | 0.5 | yes |
| 2b | Outbound network: next, new estimate then. The server has none on any engine (`docs/NETWORK.md`), so no `pip install` or `git clone` | 5 to 8 | yes for most uses |
| 3 | A second and third host kernel (5.15, 6.8) and an AMD processor. **Done under emulation**, see [host-kernels.md](host-kernels.md); real AMD hardware is open | 1 to 2 | yes |
| 4 | One day of real work without a stop, with memory, processes and files of the host watched | 1 | yes |
| 5 | Limit of the host's processes | done: machines share what there is, and a process that gets none ends alone. 5 machines that want 200 programs each, with 512, 1,024 and 8,192 files for the server: 0 wrong (`crowd.py`) | |
| 6 | A filter for the front | done, a small process starts the tenants | |
| 6b | A disk that failed: with log and files the server acknowledged nothing more until somebody restarted it | done: it goes on by itself, see [rare-failures.md](rare-failures.md#a-disk-that-fails) | |
| 7 | Memory that lies scattered: free pages in blocks that are partly used stay with us (part of the 157 MiB) | 2 | no |
| 8 | Speed of short commands and of program starts: work of the base | open | no |
| 9 | Tests of the native build in `scripts/check.sh` | 0.5 | yes |
| 10 | One copy of the base instead of two | 2 | no, but it pays at the next base |
| 11 | Exact replay with one CPU | 5 or more | no |

## Not done or only argued

* Tenants were tried with trusted and with our own hostile programs, not by an outside reviewer. The attacks are those of the base; that none succeeds is not a proof.
* A machine that crashes our kernel ends that machine only (tested by its limits), but a crash with the lock held in a way we have not seen is argued.
* No run longer than a few minutes.
* Docker Hub refused anonymous pulls at the end of the work (its token service answered with a page for people). To repeat when it is open again: `MOTE_REAL_DATA=DIR MOTE_ENGINE=jit cargo test --release -p mote-server --test real`, and with `interp`. On the native engine all 13 ran on the final base; only two edits for clippy (`procfs.rs`, `riscv.rs`) came after.
* A template whose image is refused fails to build. A beta should pull its images from a place of its own.
* The formatter and clippy gates of `scripts/check.sh` fail on the default branch already, mostly in files that this work did not touch; clippy has 84 findings here and 86 there.

How to repeat: `arch/engine/latency.py`, `tenants.py`, `hostile.py`, `inside.py`, `memory.py`, `cpu.py`; each says at its top what it needs.
