# Which architecture should mote have?

Status: **decided, see [recommendation.md](recommendation.md)**; this page is the evidence. Experiments on the open points go on. Proofs come later ([plan](verification-plan.md)).

## The problem

mote forks a whole Linux machine in microseconds, needs no KVM and replays exactly. It pays with CPU speed: in the first agent
benchmarks pure Python takes 4 to 5 s against 0.5 s natively and one pytest run 2 s against 0.4 s. In a complete agent task nearly all the
waiting is that. Databases show the same: saving is faster than with Postgres templates, running the statements is slower.
So the question is not how to make the present core a little faster, but **which core gives cheap forks and near-native speed
together, without KVM**, or how two of them share one kernel and one kind of state.

## What the winner must do

| | Need | Target | Today (noisy or preliminary) |
|---|---|---|---|
| N1 | agent command: `python3 -c`, `pytest -q` of a small project | at most 1.5x native | about 5x |
| N2 | CPU-bound Python | at most 2x native | 8 to 10x |
| N3 | fork, rewind of a machine with Python and Postgres running | at most 1 ms, and at most 5 ms durable | microseconds in memory, about 200 ms durable |
| N4 | new client of a forked Postgres, connect to first answer, for the template's user and database | at most 1 ms | 0.7 ms patched, 3.8 ms stock (CPU time) |
| N5 | sleeping machine or unused fork | at most 1 MB beyond its own dirty pages | about 4 to 5 MB per used Postgres fork |
| N6 | untrusted code: no path to the host kernel's full system call surface, no shared memory with other tenants | two independent walls | checker of machine code; seccomp and Landlock per tenant |
| N7 | runs in an ordinary container: no KVM, no root, no special kernel options | must | yes |
| N8 | unmodified images | the common amd64 ones as well | riscv64 only: 36 of 60 popular images have one |
| N9 | exact replay | wanted; may be an option that costs speed | yes |
| N10 | headless Chromium as a copy of a running browser | ready for DevTools in 10 ms, first small local page in 80 ms, page load at most 1.3x native, 10 MB per untouched copy | prototype: 4.5 to 7.5 ms, 119 to 128 ms, 1.2x on one CPU and about 2x against four, about 3.5 MB |

## Candidates

* **A. Today's core, pushed.** RISC-V guest, software TLB, better compiler: larger regions, and code compiled ahead of time and
  thoroughly when a template is built.
* **B. Native execution under our kernel.** amd64 guest code runs directly in a confined host process; every system call is caught and
  answered by our kernel, never by the host. Memory comes from our frames through `mmap`. As gVisor does it, but with our persistent state.
* **C. Same-instruction translation.** amd64 code copied and patched (memory, system calls, indirect jumps), in our process, no trap per system call.
* **D. Host MMU instead of software TLB.** Any of the above with guest addresses mapped by the host: no check per access, but a fork must
  protect and remap pages.
* **E. Two engines, one state.** Start and fork in software, move a machine to native execution once it computes, and back when it sleeps.
* Across all: **the unit of isolation** (process per tenant, per machine, per fork) and **the form of durable state** (log of inputs, page deltas, both).

## Verdicts so far

**The engines for RISC-V programs and exact replay are gone (25 December 2026, decided by the owner).** Taken out together: the JIT and its verifier, the interpreter,
`--engine jit|interp`, `--durability replay`, and with them RISC-V images, hosts with arm64 and exact repetition (N9). The last commit that has them is **f9de542c**.
Reasons: candidate B met the other needs with unmodified amd64 images; 24 of the 60 most pulled images have no riscv64 build; each change to the kernel had to be right for two engines,
which can't even be linked together; and a reviewer has about 17,500 lines fewer to read in `crates/jit`, `verify` and `cpu`. What it costs: a failure can't be repeated from its inputs, there is no second, more isolated
choice, and an arm64 host can run nothing. Rows below that speak of candidate A, of replay or of "both engines" are history. What lost its test, what replaced it and what a stored directory does now:
[removal.md](removal.md).


- **A, today's engine pushed further: out as the main engine** ([arch-software.md](arch-software.md)). With a software TLB it cannot reach N1 or N2 even if all code is compiled ahead of time by LLVM: `print(1)` 2.9x,
  pytest 3.6x, a CPU loop 7.0x with the check alone, 3.7x, 4.3x and 8.9x with everything; today's compiler, warm, about 6x, 6.5x and 14x. The TLB is the limit, not RISC-V, which needs only 1.03x to 1.14x as many
  instructions. With guest memory mapped by the host instead: 1.5x, 1.7x and 2.3x at best. All are upper bounds that trust the guest's calling convention and use linker information ordinary images lack;
  `SELECT 1/0` hangs the translated Postgres. **Kept for** exact replay and guests of another architecture; ahead-of-time code with host-mapped memory is the fallback if native code cannot be contained.
- **B, native execution: leads.** Unmodified amd64 Python 3.13 and single-process PostgreSQL 16 ran under a small kernel of our own, in confined host
  processes, as an ordinary user under Docker's default filter ([arch-isolation.md](arch-isolation.md)): CPU work 1.0x native, `python3 -c` 1.1 to 1.6x, a fork
  of a frozen Python answers in 1.6 to 1.8 ms, of Postgres in about 3 ms (0.94 ms prepared ahead). System calls are the price: 2.0 to 3.7 us each.
  Open: threads, many processes, memory shared between processes (a real Postgres server, Chromium), sockets, durable forks, hostile guests against a full kernel.
- **Unit of isolation: one confined host process per guest process, our kernel in one broker process per tenant**, one CPU for both sides, templates
  never shared between tenants (cache timing shows what a neighbour read).
- **E, two engines: not worth it.** It works between equal instruction sets only, and there a frozen native process is already fast enough.
- **The real mote kernel runs natively** ([arch-native.md](arch-native.md), 23 experiments): with a patch of about 930 lines it runs unmodified busybox, git, Python 3.12 with pytest and stock Postgres 17,
  as an ordinary user under Docker's list of allowed calls. N1 on the line (`python3 -c` 1.39x to 1.57x, pytest 1.36x to 1.43x; `git status` 3.4x), N2 met (1.0x), N3 nearly (first answer in a Postgres
  fork 1.2 to 1.4 ms on a session the template had open, with processes prepared), N5, N7 and N8 met as far as tried. Exact replay works as an option, 1.5x to 3x slower.
  A new connection takes 10.8 ms here and 2.7 to 3.1 natively, so N4 needs a session prepared before the fork that takes the client (see Postgres below).
  Next: private pages copied by the host, the wall without system calls below, and the agent benchmark.
- **A running stock Postgres can be forked, connected sessions and open transactions included** ([arch-postgres.md](arch-postgres.md), 30 experiments, preliminary), today by a library in user space, no root and no patch. A
  fork with a connected idle session takes 1.2 to 1.8 ms and then answers a **new client in 0.45 ms**, because that session takes it (template's user and database only; others 3.7 to 4.7 ms). Independent of data size: 50 light tests on
  1 GB take 0.17 s against 7.6 s with template databases (that figure from another machine). 229 of 229 regression and 20 of 20 isolation tests pass inside a fork; it runs in the official image under
  Docker's rules. **It is one wall, not two**, and its mistakes are silent: three were found although the regression tests passed. To be built into B's kernel: freeze at rest, never run the
  template again, a ready session per fork, background processes late.
  **The same on the native prototype** ([arch-postgres-native.md](arch-postgres-native.md), preliminary): a small state machine of ours answers the start-up message and hands over the logged-in session, 0.4 ms with `trust`,
  1.5 with SCRAM; everybody else gets Postgres's own login, 3.3 to 7.5 ms. It does so only for the same start-up message, address and password, and only while nothing has run in the fork. 50 light tests in
  parallel take 0.20 s with 10 MB and 0.24 with 100; 50 migrations 2.4 and 3.3 s. One after the other the library is still 1.4x to 1.8x faster, and at 1 GB only two servers of 4 GiB fitted here.
  Tests: logins 28/28, isolation 20/20, regression 227/229 (two need a shared file system). **A hole found and fixed: forks repeated SCRAM nonces and cancel keys, so a recorded login could be replayed in
  a sibling.** Nobody else has reviewed the hand-over. The library checks no password at all and is safe only with `trust`.
- **Durable state: store a machine as a small record of kernel state plus the pages unlike its template** ([arch-state.md](arch-state.md)), not whole images and not a log of inputs. States share pages, so a fork of
  a stored machine is one record, 0.07 ms. **Stock Postgres 17 with 10 processes on the native prototype survives:** killed with a transaction open behind a migration, it goes on over its own connection and
  commits; 50 forks are back in 0.63 to 0.73 s; 25 kills and 872 stores at random points inside a migration lost or broke nothing. **N3, durable:** met on every disk considered if the parent was already stored in the
  background (about 1.1 ms on network disks); with fresh changes 3.9 to 9.1 ms for 100 rows and 7 to 35 ms for a migration, depending on the disk. These disk times are emulated from published figures, since the
  disk here does not wait for flushes; power loss was not tested. Price: the first writes after a checkpoint, 11 ms instead of 4.8 for the next 100 rows. Finding changed pages without `userfaultfd`, which Docker
  forbids: 2.3 ms for 1,367 pages.
  **Storing in the background is cheap enough to be the normal case** (third round, one CPU, disks emulated): at a price of 5 % every 300 ms under full pgbench load, and for an agent session even every 30 ms without a
  measurable cost. Pages in use stay writable and the snapshot gets the copies: 100 rows after a checkpoint take 2.1 ms instead of 3.9. Price: a stop that grows with the pages in use, 0.3 ms for an agent, 14 ms under
  pgbench. Larger pieces are dead. 50 more kills, 3,651 acknowledged rows, none lost. **A bug to remember:** the running machine wrote into a stored snapshot while pgbench's own sums still agreed; only checksums of every
  snapshot page, taken twice, showed it. That test (`VERIFY=1`) belongs into the product.
  **On the common base with several CPUs** (fourth round): machines are stored while all their CPUs work, about 200 times per test program, 0 errors; 280 kills with three clients, about 25,000 acknowledged rows, none
  lost (125 of the kills are strong evidence). It costs more than on one CPU: pgbench 8 to 12 % at one checkpoint every 300 ms and about 16 % at 100 ms; four agent sessions 3 to 6 % at 300 ms, 5 to 8 % at 100 ms (six runs; a first single run said 1.6 %), so "nothing
  measurable" above holds for one CPU only. **Fifth round:** the snapshot is copied after the stop while the machine runs, so a busy pgbench stops 1.2 to 1.4 ms instead of 17 (agents 0.3 to 0.45), at the price of 17 to 18 % throughput instead of 12 at 300 ms. Also in Docker as uid 1000 without capabilities, 25 kills included; 60 more kills, none lost. A 1 GB database needs 3.7 s to come back, since it is read whole. Open: when the store is full the machine runs on without being stored. **Goals missed before that round:** the stop on a busy database was 12 to 18 ms and grew with the pages in use; a sleeping machine needs 7 ms to its first answer with its pages in the page cache (goal 5; about 50 before), from a disk not measured. Durable within 5 ms holds for small changes;
  busy pgbench takes 11 to 58 ms. Advice of that session: checkpoint after each agent command, and for databases an interval that keeps the standing still under a twentieth (not built).
- **Agents: processor speed first, then Python start-up, then cheap undo of files** ([arch-agent.md](arch-agent.md), 27 experiments, preliminary). A warm Python that is forked for each command takes a 36-call Django
  session from 3.9 to 4.8 s down to 2.8 to 2.9 s with native processes; today's mote needs 46 s. Without pauses for the model it gains almost nothing on a small repair task (1.5 to 1.7 s against 1.6 to 2.1); with
  pauses of 1 s, 0.7 against 1.5 to 2.0. **Ten faults with wrong answers or crashes were found and fixed; 201 of 201 Django labels had passed with nine of them still there.** So ordinary test suites do not prove such a cache
  right, and a fork server inside Python should not ship. **A stale
  warm image gives a wrong answer that looks right**, so our kernel has to record which files an image has read. Best form, tested since and not worth it yet (see below): frozen process images at `execve`, one before and one after the project's own
  modules, the second made again while the model thinks. Undo of files alone takes 1.1 ms without any forking machine; what only a forking machine can do is rewind live processes and Postgres with its
  connections. Dead: reusing answers (under 1 % of runs repeat unchanged), skipping file searches. If B fails on safety, the fallback is gVisor with warm Python.
- **Chromium** ([chromium.md](chromium.md)): copying a stand-in with the real layout, 8 processes and the pages DevTools
  needs, takes 5.2 ms; a new browser needs 37 to 53 ms, gVisor restores one in 99 ms without KVM. V8 writes new code without any system call, so W^X cannot be enforced from outside. Copies repeat
  `Math.random()`. **Chromium runs on mote's own kernel** (headless shell on the native prototype, preliminary, one CPU, **Chromium's own sandbox off**): a fork of the running browser with a
  loaded page, 12 processes and 122 threads, gives its first answer in 4.5 to 7.5 ms (p99 7 to 12) and a screenshot of that page in 40 to 52, holding about 3.5 MB. It uses 2 to 4 spare processes per fork, about 10 ms
  each to fill ahead. **Missed:** opening a page anew in a fork takes 119 to 128 ms against 80, and a new tab 103 ms against 49 for Linux on four CPUs (86 on one). Our kernel gives each fork its own `Math.random()` state, workers and other tabs included. `crypto.getRandomValues` and TLS keys are fresh in every fork (12 forks per
  case), **but only because our kernel refuses `MADV_WIPEONFORK`**: when it said yes without wiping, and the CPU's own randomness was hidden, all 12 forks sent the same TLS key share. A rule for every kernel we build. V8's hash seed and the memory addresses stay the same in all copies. Chromium's sandbox needs user, process and network namespaces, chroot and seccomp inside the guest, none of which our
  kernel has: until then use one machine per session, with no protection between sites inside it. Unmodified Playwright drives the forks. On a heavy page (13 MB of
  scripts, fonts, WebAssembly) a repeated load takes 1.21 to 1.27 s, Linux on one CPU 0.64 to 0.82 and gVisor 1.68 (one to three runs): so about 1.7x, not the 1.2x of the small page. **A whole browser session** (Playwright and Chromium inside, heavy page, three rounds, 927bd28 on
  one CPU) takes 5.0 s; Linux 8.5 s on one CPU and 3.7 on four, gVisor 17.4 and 10.4. Going back to a loaded, filled-in page takes 57 ms against 789 to 1,965 for the others, which had no checkpoint here and repeated the
  steps. Plain page loads are 1.3x to 1.4x Linux on one CPU, 2.1x on four. **Not messages but page faults and the single CPU are the danger**: real Chromium with 20 us added to every fault became 1.9x to 2.9x slower, on one CPU 1.8x, with both 4.1x; 2.6 us on every call cost 0 to 8 %.
- **B uses several CPUs, with the simplest design** ([arch-parallel.md](arch-parallel.md)): one lock around our kernel, guest code outside it, a guest thread as a set of registers, one host thread per CPU in each
  confined process. From 1 to 4 CPUs `make -j` gains 3.5x (native 3.7x), `pytest -n` 1.8x (2.0x), `pgbench` 3.2x (3.2x). On 4 CPUs make is 1.47x and pytest 1.22x behind native, **pgbench 4.7x (read) and 5.7x
  (write)**, much the same on one CPU: the price of each call, not of sharing. A freed frame is reused only after every running worker has unmapped it: 26 million hostile writes without a leak. Stopping 60
  threads takes 51 us. The lock is full at about 6 CPUs for Postgres, 13 for make (calculated). Needs Linux 6.6, or pinning.
  **The common base** (`arch/base`, one patch) joins this with the in-worker mappings; everything new builds on it, not on `arch/parallel`. On 1 and 4 CPUs make is 1.26x and 1.38x behind native, pytest 1.10x and 1.11x,
  pgbench 4.15x and 3.96x (read), 3.55x and 5.08x (write). **Joining showed a leak in `arch/parallel`:** after a fork, other threads of the child could read what the parent wrote later to a shared page, in 52 of 952
  children of a hostile test; 0 of 955 in the base. The wall is not in it yet.
  **Since then** (dd064c9): more than a third of a pgbench transaction was a mistake of ours, a pool filled with Postgres's cache blocks, which sent every query the slow way. pgbench is now 2.9x and 2.1x behind native
  (read, 1 and 4 CPUs) and 2.7x and 3.2x (write), a more realistic mix of queries 1.04x to 1.20x, make 1.09x and 1.16x. `real --quick` on 4 CPUs: 1.04x over three rounds, but that includes checkpoints and rewinds, where
  native is slow; the tools alone take 1.2x to 1.4x. Best possible for tiny queries: 1.5x to 1.7x (calculated). A Chromium tab with screenshot takes 65 to 72 ms, native 36 to 46.
- **Four workloads point at one cost: changing mappings and page faults** through our kernel: `grep` in `long` (1.1 million `mmap` calls), `git diff` behind the wall (19x), Chromium's pages, and first answers
  in forks. The host has to fill and copy ordinary private memory by itself. **Settled since:** in-worker `mmap` and write rights given back in runs solved most of it. The largest cost left is the price of each call.
- **N6 is only partly met by B.** Both walls (seccomp and Landlock) are enforced by the host kernel, which native guest code reaches through 9 calls and
  page faults. A bug there defeats both. gVisor makes the same choice. Decision pending.
- **Frozen images of a process at `execve`: correct, but not worth building now** ([arch-images.md](arch-images.md), preliminary). No wrong answer in 205 programs and 201 Django labels, and one start gets much faster (Python 16.2 to
  7.1 ms, numpy 135 to 31, `git diff` 36 to 2.7). But agents hardly ever repeat a command line: in `fix` 0 of 64 starts hit, and making the images slowed the session from 27.3 to 30.2 s. Expected gain 3 to 5 % of a session
  (calculated from public traces). Kept as a patch for fleets that run one task many times. What `fix` still loses has to come out of ordinary cold starts.
- **Waiting sandboxes need almost nothing** ([arch-density.md](arch-density.md); patches still on their way into the base): 1.63 MiB each with 5,000 of them that had worked before, against 14.4 to 14.9 in the base and 75.9 in gVisor (these
  two at 50), bar 5. About 8,900 fit on a host of 16 GiB (calculated). The first `true` after rest takes 0.72 ms (p99 1.45). Asleep in the store: 0.09 MiB of memory and 0.63 MiB on disk, first answer 3.1 ms (p99 5.8). 85 % of the waste
  had been tables for 256 processors per machine. **Largest risk:** sandboxes with a process that wakes every second stay at 5.6 MiB and never go to disk. Found on the way: a confined process passed to another tenant still held the last
  guest's registers (read from the code for the base, fix written); sleepers do not survive a restart yet.
- **Used confined processes are never handed on** (541eb4d, [arch-parallel.md](arch-parallel.md#used-processes-are-not-handed-on)). Until then one whose guest had ended could go to any other machine, with marks the guest had left on the stack of our
  handler: after one hostile machine 60 of 60 ordinary processes of the next died; steering a stranger's process was argued, not tried. **No state of the base before 541eb4d may be used with more than one machine.** An independent attack on the fixed rule found no other channel (used-processes.md); without the wipe a later guest read 96,000 words of the one before. Now: reuse only in the same
  machine with the same rights, places wiped, new processes after going back. Price: `make` within the noise, but going back to a snapshot until the first answer 2.1 ms instead of 0.5 (30 MB) and 11.5 instead of 1.7 (300 MB).
  **Going back is fast again, and safe** (ae06422): a fresh process for the newest snapshot is prepared in idle time, first answer 0.63 to 0.73 ms with 30 MB and 0.75 to 0.81 with 300 MB, if about 20 ms lie between two returns (else 1.5 and 9 ms).
  One greedy guest can no longer end other machines: with few places a machine gives up idle processes of its own. **Wrong results before ae06422:** after a fork, `write()` from small blocks could send old contents (760 of 800 pages in the test).
  The longest a call holds the kernel's lock fell from 80 to 5 ms; `maps`, `fork` and `mremap` still take 10 to 14 ms per GB.
- **Forks of a seeded Postgres do not make suites faster that already isolate their tests** ([arch-cicd.md](arch-cicd.md), preliminary, three real projects, 2 CPUs): healthchecks 24 to 26 s its own way, 24 to 28 with a fork per worker, 63 to
  69 with one per test; graphile-worker 15 against 15 to 16; river 40 to 48 against 99 to 106. Rollback costs a test almost nothing and keeps its connection; a new connection takes 8 ms in a fork against 1.9, and two clients get no more
  per second than one. Forks win against TRUNCATE (17 to 20 s against 36, one worker), save migrations (4 s per run) and separate all 12 kinds of side effect tried, template copies 6, one database none. **So goal B is not "your suite gets
  faster" but "tests may commit, change or break the server", and probably whole jobs that start from a prepared machine (not measured yet).** Four defects of the base came out: shared memory torn apart, death after 2,048 confined processes,
  forks that show the template's time, a clock that loses 0.1 ms per second; patches with tests in `mote/arch/cicd/patches`.
- **Gifts are removed** (26 December 2026, [shortcuts.md](shortcuts.md)): calls on an opened file are answered by our kernel alone. It costs 7 % on `grep -r` (1.064 to 1.081), and nothing measurable on make, short programs, Postgres and pytest; figures for gifts further down are history.
- **The native engine runs in the real server** ([arch-engine.md](arch-engine.md); a cargo feature, `mote --engine native`): create from an image, exec, files, fork, snapshot, rewind, ports, several tenants with one kernel process each. Server tests
  19 of 19, SDK conformance 171 with 0 failures and 18 skipped, real images 13 of 13 on every engine. Computing is 8 to 15 times as fast as on the JIT and about Docker's speed; short calls are slower than on the JIT (2.3 to 3.3 ms against 1.6 to
  2.0). Used processes are never handed on, and the
  front has its filter back, since a process of its own starts the workers (118fab9; server tests 19 of 19 and real images 13 of 13 on it). **The running server was attacked** with one hostile tenant beside a normal one (engine-live.md): no way to the other tenant's sessions or files, fork bomb and full disk contained. Silent connections without a key slowed everybody from 2 ms to 4 to 7.5 s (p90); a budget per source address cures it, patch on its way into the server. `/dev/shm` does not count against a machine's memory limit yet. **For trusted code only until the second wall is in.** Build: `cargo build --release -p mote-server --no-default-features --features native`. Missing for a private beta: outbound network (the host side exists in `crates/net`, see [NETWORK.md](../NETWORK.md); kernel and server are not joined to it), packaging, more host kernels.
- **Faster program starts** ([arch-start.md](arch-start.md), patch passed its security review, but not yet on the base with the newer security fixes; users of one machine who must not learn about each other need `NK_GUESS=0`; 13 shuffled rounds, preliminary): our kernel remembers which page numbers a program touched, never contents. On 2 CPUs `sh` 1.61x to 1.06x native, `git
  status` 2.31x to 1.77x, Python 1.44x to 1.29x, gcc 1.73x to 1.67x; on one CPU `sh` 2.33x to 1.28x. A whole `fix` session stays at 1.17x with and without it. **Answering path calls in the worker is dropped:** at most 13 to 15 % of `git status`
  and 8 % of gcc (calculated). What is left there is the price of a stop: 217 per `git status`, 1,305 per gcc, about 6 us each.
- **What our kernel reads from a program's memory now has its own test** (`guest/reads.c` in the base): random memory states, 11 kinds of calls, compared with a model that Linux passes too. 0 wrong on 1 and 4 CPUs, with snapshots and returns; with the
  old write() fault switched back on it fails (6 of 6 runs of its author, and in a run of a second reviewer's). It finds that fault only 1 to 4 times in 5 s, so a much rarer one could pass; calls that read larger structures are not covered.
- **Popular images** ([arch-popular-images.md](arch-popular-images.md)): 87 real jobs in 24 images; 82 give native's answer with the session's fixes, 62 without (base af4d210, three rounds; the state without them one round). Median 1.31x native on 4 CPUs,
  1.44x on one. Open: gdb, strace and leak checks (no ptrace), bubblewrap (no namespaces), ThreadSanitizer for C. The fixes are not in the base yet and are being measured again on a newer one.
- **Durable state under kills, sixth round** ([arch-state.md](arch-state.md)): one machine with two agents, pgbench and a client, stored about every 300 ms; 110 random kills of the host process and 30 on a newer base, nothing acknowledged was lost, and the control
  that answers too early is caught. 52 snapshots of running programs equal the machine at the moment of the stop. Stop 0.28 ms p50, 1.4 p99; durable after 16 / 61 ms; a sleeping machine answers after 15 ms from a cold page cache. A killed process
  is not a power cut: real flushes and power loss are untested. **Later found by the session itself (fixed in a2d17c9):** a host that died while the log was being rewritten and a new state was still being written could lose machines acknowledged long before, 11 of 12 rounds
  of a targeted test, now 0 of 12; random kills never showed it. A full store now holds its answers until there is room (default), 120 kills around that without a loss.
  **Seventh round:** every write recorded and the store cut between any two, each write under way there, missing or torn: 212,000 disks opened, everything acknowledged was there for all machines; leaving out any one kind of flush is caught. Assumes whole 512-byte sectors and that a finished
  O_DSYNC write survives. Waking a 1 GB database by loading on first touch: first right answer 41 ms warm, 60 to 67 cold (43 to 44 with a list of pages, not shipped yet; 508 before); a query over the whole table 2.1 s instead of 1.2. Of 240 machines with damaged pages none gave a wrong answer.
  **Eighth round:** cutting while the store is created found a new store that could vanish whole (fixed); with one write in six failing as well, 234,796 disks, nothing acknowledged missing. Cold wake of the 1 GB database 40 to 42 ms p50, 56 to 81 p99; the scan 1.22 s instead of 1.88. Missed: 5 ms for a small sleeping machine (6 to 7).
- **Postgres, the price of a call, and one server for all CPUs** ([arch-postgres-calls.md](arch-postgres-calls.md), preliminary, on an older base): recv, send, lseek and small mmap answered inside the confined process bring short reads on 4 CPUs from 4.65x to 2.34x native,
  short writes from 4.76x to 2.91x, an ORM-like suite from 3.12x to 1.80x. A mix of queries of 1 to 50 ms is at 1.0 to 1.5x either way. One server holds a 1 GB database for 4 workers in 4.6 GB, where one server per worker group needed 8.0. It met the two holes in used
  processes on its own (another tenant's marks, places that never came back); both were already closed in the base. All forks of a tenant share this process, so whatever ends it ends them all.
- **Untouched memory as holes** (faults session, `arch/faults`, first figures, 2 to 3 rounds, with density's memory patch and the start patch): private memory nobody has touched is mapped 2 MB at a time as holes of the memory file, so the host fills pages without a stop. tsc
  1.7x to 1.07x native, Jest 1.45x to 1.16x, Go build 1.52x to about 1.25x, make and pytest about 8 % faster, pip little. Fault stops: Go 190,000 to 24,000. Price: going back in place 3 ms instead of 0.8, a snapshot's stop 20 % longer, a hostile fork loop a third
  slower. Open before it may enter the base: memory limits (our kernel no longer sees each page), that the next owner sees zeroes, the price of going back, the security review.
- **New Postgres connections: 6 to 8 ms, and preparing backends in advance does not help** (measured: 8.1 ms with 64 waiting backends, 8.8 without). The cost is about 1,400 pages, each mapped on its own while the backend logs in, 3.3 ms of it. Next: put the frames of
  shared regions in order when a template is frozen, so that one mapping covers them (proposed, not measured).
- **Large images are merged (25 December 2026, e8f5570d)**: up to 32 GiB unpacked (4 GiB with `--multi` and `--demo`), and `mote image load` for files of Docker, Podman and OCI. Their files stay on the disk until a machine looks at them. The suites that were run passed, real images 35 of 35, 306 kernel tests, nothing lost in 100 crashes; speed within the noise except the Go build, 1.3 % slower ([results](one-kernel.md)). Corrected the same evening: the round had left out `oci`, whose seven tests of `mote image load` all failed after the join, because their images were made for riscv64. The tests were wrong, not the code; they pass for amd64. A directory with such an image can't be opened by older versions ([RELEASE.md](../RELEASE.md)).
- **The JIT engine with its checker, the RISC-V interpreter and replay are gone (25 December 2026, 67e191e2)**: 304 files, 30,097 lines out, 4,606 in ([what went, and what lost its test](removal.md)). Only amd64 Linux is left. With it: stored machines with damaged records are refused, limits of time and work for unpacking images, small memory areas no longer given out twice, tests without their images say "ignored" and not "ok". Checked on 52f2e072: server suites without other failures than a known one of store `tree`, real images 32 of 32, test.sh 296 passed, 0 of 100 crashes lost work, attacks and crowds without wrong data. `save_and_restore_anywhere` failed once; the test was at fault three times over (two orders by time, one false hang), as f9de542c and partly Linux show too; repaired, 0 of 36 under load on both (67e191e2). A control ("old translations") found nothing in 2 of 14 runs, 0 of 14 before; taken for chance. Speed: no loss shown. Corrected the same day: one copy of 10 MB had seemed slower (2.00 instead of 1.75 ms); with 300 copies per start instead of 10 it is 1.007 (0.955 to 1.015), see [one-kernel.md](one-kernel.md).
- **Train 3b is merged (25 December 2026, 8092d712; product code as f9de542c). It is the last version with the JIT engine, the RISC-V interpreter and replay**; who needs them takes that commit. Contents: sign-in and demo keys of the console, the image loader's limits and addresses, a pause of the server, storage that lost work on a failing disk or during an ordinary stop, `clone` that could hang a customer's machines. Checked: server suites with real images 0 failed, test.sh 293 passed and 9 failed, all from limits of the tests themselves (repaired in 85af803a and 8092d712, run again one by one, not the whole), SDK 172 with 18 skipped, 0 of 100 crashes lost work. Speed against 5f2e1aa1, 15 rounds: no change above 5 % shown; copies scatter too widely to exclude a small loss.
- **One kernel is merged (25 December 2026, 9fde091 as 13b81c7).** Checked on that commit: 235 of 236 kernel tests (the one is a time limit), server suites and SDK conformance on both engines, nothing lost in 100 crashes, replay, no old contents in 489 runs (control 48 of 48). Speed against c572e0a within 5 %: 1,000 programs 1.001, Postgres 0.987, output 1.013; a real loss of 4 % for the first answer of 8 copies of 100 MB; reads of Postgres and a Go build scatter so widely that 10 % isn't excluded. Not a release: what follows first is listed in the merge commit.
- **One sandbox can hold far more host memory with outbound connections than stated** (second review, measured at 607caa5): 374 MiB with 200 connections to peers that don't read, against 24 MiB, since what waits in the host's send buffers isn't counted. Off by default and experimental; fix ordered. No bytes crossed between 50 live connections under churn, and the control did cross.
- **Memory: 446 of the 502 MiB of an idle postgres:17 are files of the image, of which it uses about 23** (state session, f6431d9). Read from the store on first use: 168 instead of 522 MiB per customer, 3.4 instead of 10.5 GB for 20; first read of 35 MiB with an empty cache 120 instead of 77 ms. To be built last in the storage work. Mapping the host's files instead would save more, but shows customers what others read.
- **Copies of a running Postgres over HTTP** (engine session, c763c18, not attacked yet): further ones 1.3 to 1.5 ms (40 to 42 before), 50 at once 60 to 68 ms (about 1,200), the first 34 to 39 with `tree`, about 100 with `files`.
- **Gifts with the wipe of used processes need care:** a plain merge of the two leaves a wipe of the wrong size, without a conflict; a later machine then found file contents an ended one had read, 60 of 120 looks in one run. Caught before it reached the base; the test for it is `pk estate`.
- **One kernel** ([arch-parallel.md](arch-parallel.md), `arch/one`): the base's checks now run on the product's own crates; 73 of 80 pass (engine branch 22a2ac2). **The product still has the fault of old contents after a fork** that the base lost with ae06422, and it panics when no confined
  process is to be had. Fixes under way. The base moves onto `mote/crates` when memory and gifts are in.
  **Open files are the real limit** (6 per confined process with 4 CPUs): on the product, 5 greedy machines at a limit of 4,096 or 20 at 20,000 are lost together, and an ordinary neighbour in 2 of 7 runs; all belong to one tenant. Fixed in the base (223de2e, 8 of 8) and in the product (4c6984d, repeated here with 1,024 and 4,096: nobody lost). The full 8,192 places need about 76,500.
- **Linux conformance** ([arch-conformance.md](arch-conformance.md), one round, 4 CPUs, of what passes natively): LTP 753 of 1,151 on the base, 814 with the session's patch; Open POSIX 1,369 / 1,379 of 1,505; libc-test 227 / 231 of 231; Go's library 5,952 / 5,955 of 5,986.
  12 racing tests of what is new here, ten rounds each: no difference from Linux. 19 silent wrong answers found, the frequent ones fixed in the patch, which is not in the base yet. The largest risk stays: silent answers no suite asks about.
- **Namespaces and mounts inside a sandbox** ([chromium.md](chromium.md), on the common base): Chromium runs with its own sandbox (20 of 20 pages right, a fresh browser 15 to 50 ms slower), `bwrap --unshare-all` works, 324 lines about what each wall shows equal Linux. Of 6,000 random mount
  sequences 9 differ, in a longer run 4 of 3,000, two of them unexamined. About 2,300 new lines in our kernel: not in the base before a security review. Not shown: that a renderer taken over by an attacker stays inside.
- **The price of the second wall today** (session's own three rounds, all outputs right, on an older base): whole sessions (`real --quick`) 1.03x with and without it; `tools` 2.06x with, 1.71x without, all of the difference in Node (web 2.52x against 1.43x). It stays out until only
  proven code is rewritten: one of today's Node faults again came from bytes that were guessed to be code.
- **First round on projects nobody had tuned for** (realrepos, set frozen beforehand, base f4b8d1e, 4 CPUs, one round): right answers native 14 of 14, gVisor 12, **ours 9**. Time against native over the right ones: ours 1.38x, gVisor 1.96x; over the 12 of ours that finished 1.48x.
  Wrong: two Go projects killed for memory (fixes since then, not yet tried on them), a call that answers ENOSYS in `ls` and perhaps in Python's directory copy, and a Java project with other output and 5.7x the time, cause open. From now on always quoted as right of all beside the time.
- **Reconnecting to Postgres:** ordering frames at the freeze made it slower (3.08 to 3.68 ms of mapping) and smaller shared_buffers change nothing: a login writes about 540 pages of its own in about 103 stops.
- **Proofs** come after the architecture is settled and there is one kernel: [the plan](verification-plan.md).
- **The common base in main is now f0463a5** (4fa7149 plus orphans, the images patches, guests' own seccomp filters, the faster start of programs, 1,000 short ones 1.18 to 0.89 s, and density's rest; its whole test.sh 143 of 143; built again here from scratch, nine of its checks and one control repeated; no speed figures yet, those below are of 4fa7149). It holds density's memory fixes, lock-abort, gifts, the open-files fix, the reserve. Postgres with 4 clients, medians of 5 alternating rounds, reads and writes per second:
  5df4d26 21,689 and 5,416, 4fa7149 23,040 and 5,078; one state varies up to 1.7 times between rounds, so neither gain nor loss is shown. The reserve alone shows no clear gain after a return.
- **Chromium beside Linux and Docker, its own sandbox on everywhere** (train 22 with the chromium session's patches, four CPUs, p50, answers checked; [chromium.md](chromium.md) section 3b): a copy of a ready browser answers after 13 ms and shows a new page after 101 ms at 7 to 9 MB; a new browser needs 136 ms and 47 to 62 MB on Linux. Back to a loaded page 52 against about 505 ms. **We lose** at a browser started from nothing (274 against 136 ms), at heavy pages (1.7x), at script (Speedometer 0.65 to 0.73 of Linux; objects and JSON 1.5 to 1.9x) and at pages per second of ten busy browsers (14.9 against 20.9).
- **Acknowledged data was lost in the product, and is not any more** (sweep's crash test on 5750a47: MariaDB 2,492 of 9,420 commits in 6 kills; lines shown in a stream after a sync, 3 of 3). Causes: `MAP_SYNC` was granted, and output of streams and of `mote run` did not wait. Fixed in 6b26ee5 with tests that failed first; the crash test on that commit is still to be repeated. **Open: what a commit costs.** One client with small inserts, one run on a busy machine: Postgres 110 commits/s and 1.5 MB written for each (Docker 2,292/s), MySQL 4.6/s and 64 MB (Docker 1,038/s). Until that is mended, our Postgres figures speak for starting, copying and reading, not for many small durable writes.
- **Fresh memory without stops** ([arch-faults.md](arch-faults.md), finished, base train 22, 4 CPUs, 3 rounds): untouched memory is mapped up to 2 MB at a time as holes of the frame file. `tools` 1.76x to **1.43x**, web 1.22x, Go 1.31x, grep unchanged at 1.8x. Price: going back in place 0.3 to 1.6 ms (to be brought down), too large a resident size reported.
  Not in the product: it follows the move to one kernel and a review, whose question is every place that asks whether a page is there.
- **The second wall on the newest base** (same-isa session, preliminary, one run each): pytest within the noise, Postgres 11% fewer reads and 16% fewer writes; four faults of its own found by running and fixed. Not attacked by the review yet.
- **Small queries of Postgres:** about 26 of 32 us above native are the sleep and wake-up between queries; the wait of up to 50 us before sleeping, already in base and product, takes about 16 of them (+22% queries with one client, measured without its gate -5% with 50). The 1.56x was measured without it.
- **arm64** ([arch-arm64.md](arch-arm64.md), finished): the engine carries over with 808 added lines, all shown in emulation only, 4 KiB pages only. The second wall is simpler there (46 lines, two holes known). Memory order and instruction cache are argued and model-checked, not proven by a processor: `real.sh` has to run on a real machine first. It found two faults of the common base, on amd64 too: the watchdog can sleep through a wake-up, the guest's clock can go back by up to 1.1 ms.
- **Whole CI jobs as copies of a prepared machine: no** ([arch-cijob.md](arch-cijob.md), preliminary): whole suites are slower than in a prepared image (56 against 70 s; 105 against 121 to 191 s), few tests of a slow-starting program 2.7x faster if the commit leaves the application alone. Set-up is 15 to 45% of public jobs, but an image removes nearly all of it.
  Copies of a 1 GB database: ours 0.10 s, `file_copy` on ext4 0.62 s, but **Postgres 18 on XFS with reflinks 0.105 s**. Fast copies of one database alone are therefore no reason to choose us; the whole running app with its server is. Two patches to take over: network interfaces, and room for scattered pages in long-lived processes.
- **What a busy host carries** (benchmark session, `real`, 4 CPUs, sessions without waits for a model, prototype 9f70f4b, two alternating rounds within 10%): sessions per hour with 4 / 8 at once: native processes 302 / 325, **ours 240 / 246**, TimeTravelContainer 86 / 81, gVisor 93 / 81. CPU per session 54 to 57 s ours, 142 to 173 the others. **Corrected: the 41 s given here for native processes were too low** (copying for branches ran outside the measured group, and native's peak memory may be too low for the same reason); a repeat with the whole machine profiled is under way. Rates and times stand.
- **The same on c572e0a, CPU time of the whole machine** (two alternating rounds): sessions per hour with 4 / 8 / 16 at once native 313 / 326 / 304, **ours 255 / 253 / 241**, so 78 to 81% of plain processes; CPU per session 43 / 44 / 47 s and 51 / 56 / 59 s; peak memory 8.5 / over 11 / over 11 GiB and 2.5 / 2.8 / 4.4. Take 16 as a trend. Of our extra 7.7 s at 4 at once, about 6 are crossings between program and kernel; without them a session would cost as much as native. Table: [RESULTS.md](../../bench/agent/RESULTS.md), section I.
  Peak memory 6.1 / 9.3 GiB native (it copies files for each branch), 2.5 / 2.8 ours, 2.1 / 2.3 gVisor, which needs least. 16 at once is a trend only: many sessions did not end within the run. Agents that mostly wait are measured next.
- **The same projects after the fixes** (realrepos, base 7efc329, one complete round, 4 CPUs, alternating; times preliminary): right native 14, gVisor 12, **ours 12**. Time against native over the right ones: ours 1.46x, gVisor 2.04x; seconds added up 1.32x and 1.85x. Worst for both is a small Rust library: 2.72x and 4.39x.
- **Corrected by all three rounds** (22:00 UTC, same base; a session counts only if it was right in every round): right native 14, gVisor 12, **ours 11**, so we are one below gVisor. New is a test of a TypeScript project with timers of 10 and 20 ms, wrong in one of three rounds; bad luck or our timers is open. The other two are Go and Java, wrong for both systems, probably because of `eth0`. Time against native: ours 1.42x over its 11, gVisor 1.99x over its 12; over all 14 it is 1.41x and 1.97x. Worst 2.72x and 4.39x. No crash in 126 runs.
- **Our scheduler wakes threads too late** (realrepos, one run, 4 CPUs): a woken thread goes to the end of the one queue. A 10 ms timer beside 20 / 40 computing processes is late by 10.5 / 21.9 ms at p50, native and gVisor by 0.1 to 0.4. A trial patch brings 1.4 ms at both; fairness and speed are not tested yet, and whether this failed the TypeScript test is open. [arch-realrepos.md](arch-realrepos.md)
- **Five databases, killed 20 times each on the merged kernel (0180b9c, native engine): no acknowledged row lost** (sweep session), with either store: MariaDB 0 of 2,301 / 2,049, MySQL 0 of 1,735 / 2,356, Postgres 0 of 3,722 / 3,660, MongoDB 0 of 2,264 / 3,034, Redis `always` 0 of 13,390 / 14,295 (store `files` / `tree`). 20 kills find a fault that hits one kill in 7 with 95 % certainty, not a rare one. Not tested: loss of power, a full disk, copies during a crash.
  **A program that never syncs loses more with us than on Linux when the server crashes:** Redis without syncs lost 94 to 100 % in rounds of 1 to 3 s, since the host doesn't keep its pages for us as it does for a killed process. Our rule promises only what is older than about 30 s: one kill after 120 s of writing lost nothing older than 21.7 s with store `files` and 30.0 s with `tree`.
- **Silent loss of data, in every state up to 1f9856a: `cat a >> b` overwrote the start of b** (found by the sweep session in an OpenLDAP image, measured with busybox and the coreutils of Debian 13): `sendfile` and `copy_file_range` ignored `O_APPEND` of the target (crates/kernel/src/io.rs) and wrote at position 0, where Linux refuses and the program then appends by itself. Required fix for the merge. Neither 1,200 cases of the sweep nor the first runs of the fuzzer had shown it: both now compare whole contents for every way of writing.
- **Copies on a busy host could share secret random numbers** (rare-failures session, `fifty_postgres_forks`, 2 of 2 loaded runs): the guest got 100 ms of wall time to draw new ones, now up to a second. Required fix for the merge; that a copy is never handed out without new numbers is still to be built.
- **Secret random numbers repeat in more cases than that; no beta before it is repaired** (same session, real server and images, programs running at the moment of the copy): all forks of a running **Node** draw the same `randomBytes`, UUIDs and private keys, since our kernel recognises OpenSSL only in a file called libcrypto; **undo and checkout** bring back the old random stream for every program (one of our own tests even expected that); Java's explicit `DRBG` repeats in every copy. Fine in forks: Python, Java's default. Not measured yet: the JIT engine, Go, Ruby, PHP, Chromium and others. Decision of the coordinating session: every kind of copy and return gets new numbers unless `exact` is asked for; `MADV_WIPEONFORK` is honoured in copies; what can't be reached is named. The merge into one kernel doesn't wait for it, because the old state has the same fault.
- **Same-instruction translation is finished as an experiment and stays one** ([arch-sameisa.md](arch-sameisa.md), 70baa7e): guest code is rewritten so that it can't make calls of the host at all, a third wall for hostile tenants. All its tests agree with Linux; cost preliminary, one round: agent sessions 1.11x native, tools 2.10x (without that wall 1.05 and 1.50). Ten faults of its own were found, four of them silently wrong results, and nobody else has attacked it. Decision of the coordinating session: not built into the product now; the second lock and narrower filters give a second wall at almost no cost.
- **Durable commits are our largest known weakness against Docker** (sweep session, same rounds with 4 clients, one row per commit, MariaDB): Docker acknowledged 143,977 rows, the merged kernel 2,301 (store `files`) and 2,049 (`tree`), about 60 times fewer. The machine was busy, and its disk is mounted without barriers, so that a flush costs Docker next to nothing; with a real flush the gap should be smaller, not measured. Cause not known yet; the state session looks for it, group commit first.
  Other databases, rounds of equal length (store `files`): Redis `always` 21 times fewer, MongoDB 51, Postgres 54, MySQL about 240 (calculated). Docker's containers lost nothing in 20 kills each either, not even Redis without syncs, since there the host keeps the pages.
  **2026-12-25, first part** ([arch-state.md](arch-state.md), "Eleventh round"; the session's own measurement, one client, middle of 5 alternating rounds, not yet in the product nor attacked): with the `tree` store Postgres 162 -> 283 commits/s, SQLite 241 -> 306, MySQL 18 -> 101; with `files` 155 -> 160, 212 -> 279, 9 -> 13. That is 12, 37 and 7 % of Docker's rate on this disk, so the bar of a third is reached by SQLite only. No loss in 18,958 commits over 120 kills and 826,000 cut disks. What is left comes from saving the whole state at each commit; saving only the files, as Docker does, would allow about 2,000/s (calculated) and will be built as an explicit mode with the weaker promise named.
- **Two faults in what survives a crash, on the main branch** (state session, test failed first, fixed in patch 9, go in right after the merge): with `delta` and `tree` a change of `sleep_through_timers` was acknowledged but not stored; with `replay` an undone change could be back after a crash (7 of 25 runs, 0 of 60 with the fix).
- **Copies and checkpoints in the middle of a crash: nothing lost, nothing mixed** (sweep session, 0180b9c, 60 kills, 30 per store, about 2,900 answered steps).
- **Protection against attacks through the CPU's predictors: on when one host serves several tenants, off for a single tenant** (decided by the coordinating session; not built into the engine yet). Measured outside of mote: +0.7 us per switch between processes, npm ci about +4 %, grep and pytest within the noise. SMT and the host's own processor can't be judged in our virtual machines.
- **Agents that mostly wait for their model: 50 sessions on 4 CPUs, gVisor 15** (benchmark session, prototype c572e0a before the merge, all outputs right; rule: p99 of light calls under twice the same calls alone). Plain processes 25, stopped at 50 by an 11 GiB limit of memory. Ours and gVisor are limited by the CPU, from about 3 of 4 busy on. Mostly one run of 4 minutes per step, p99 rests on few calls; the median light call at 50 takes 1.9 times as long as alone.
- **Sockets as on Linux: six patches, ready to be moved to the merged kernel** ([arch-sockets.md](arch-sockets.md), bf1b1fa, on the old base): Kong, Mosquitto and Caddy's HTTP/3 work; of 105,000 random sequences three differed beyond the written reasons (reasons widened afterwards, 12,000 run again), where 491 of 500 did before. Price: 0.2 to 2.6 % CPU time. Open: nobody has attacked it; a guest that fills all queues makes our process grow to 693 MB (249 before), which has to be counted against the machine's limit.
- **Our kernel answers every call of a guest but two**: new host kernels let 335 (uretprobe) and 336 (uprobe) past every seccomp filter and answer them themselves, here as natively with SIGILL and ENXIO (conformance session). No harm known; the security session looks into it.
- **MariaDB lost acknowledged rows in an old state (5750a47), cause known and cured** (sweep): `mmap` took `MAP_SYNC` and succeeded, which on Linux only persistent memory does, so MariaDB never asked for a sync: 2,492 of 9,420 rows missing after 6 kills. Refused now as on Linux: 0 of 418 in 3 kills on b456d0e. On the merged kernel it is refused as well; the crash tests there are running.
- **Chromium: Speedometer 0.77 of Linux instead of 0.66** (11.9 to 13.8, Linux 17.9; 8 alternating rounds, c572e0a, [chromium.md](chromium.md)): small pieces of memory that V8 gives back and uses again at once are filled with zeroes and stay mapped. Price: an active browser takes about 253 instead of 208 MB (Linux 273). Not reviewed, not on the merged kernel. A finer kernel lock would gain about 5 % of a page load and is not worth it now.
- **A guest can hang its machine for ever, in the merged kernel (not yet the product); fix ready** (second review, 903ee02, shown by running): a directory above 64 KiB gets a gift without its listing but with a length. With a position of the guest's choice our kernel walked through what an earlier file had left there, and an entry of length 0 never ended, with the machine's lock held: one host CPU busy, the machine can't be stopped; a machine beside it still answered. The first review had named this loop, and a second reviewer had wrongly dismissed it: the guest can't write there, but that doesn't make the contents a listing.
- **The patch for fresh memory had a leak, found by its own author and fixed** (faults session, 8db989f): near the memory limit, a page taken back from a child that had not run yet stayed in the plan prepared for it, so the child could read what others wrote there later. It never was in the product or the merged kernel. The review had called the patch sound; it had only read it, and not that path. The author's control fails 30 of 30, the fix passes 30 of 30.
  Both miss Java and the second Go project: the text of one network message (a weakness of the set), and for ours tests that fail natively pass, probably since only we show an eth0 (to be tried). 63 of gVisor's 710 lost seconds come from one script with many short connections. The set is known now; the next claim about unseen work comes from a second one.
- **131 programs, natively twice and here once** (sweep, base f14172f): 120 the same, 4 differ by the setup, 6 by us, 1 not judged. Python and npm packages 100 of 100, but only installed and imported; services 7 of 12. Seven causes, one crash (node-exporter: no CPU folders in /sys).
- **Postgres in memory:** each further declared startup costs about 9 MiB (125 before), but a base holds about 870 MiB, 796 of them the machine's own memory with the image's files; stock Postgres 65 MiB beside files the host can drop. Paid once per tenant. Two ways out are being compared.
- **The five failures on held-out projects have causes:** free frames never found again behind 1 GiB of files (a memory limit that did not hold; fixed in the product), xattr calls missing on amd64 (fixed in the product), SIOCGIFCONF missing (open), order of output and errors (open), and small writes: 500,000 of one byte take 0.4 s natively, 3.5 s in gVisor, 8.9 s here (open).
- **An idle ready Postgres session is visible:** DROP DATABASE fails while it is there, so it has to be ended before a client that doesn't take it is served. No pool of them. A new connection costs 5 to 8 ms; suites should reuse connections.
- **arm64, under emulation** (no times): the native engine carries over with about 790 lines; hello, busybox, Python with threads and git run unmodified. The host rewrites x0 after a trap for its restart codes, handled. Open: hostile guests, fork and snapshot, memory order, pages of 16 and 64 KiB, a real machine.
- **A new Postgres connection:** 6.3 ms p50 here, 1.7 natively, same machine and method; 0.17 for the first after a fork.
- **Many small writes** ([arch-native.md](arch-native.md), on the way into the base): each write woke the client; now it is left alone for 1 ms unless something else happens. One write 19.9 to 6.7 us; a prompt beside 3 busy programs appears after 1.23 ms in the middle, 5.89
  the longest of 200. The reported `dd` as a whole 16.3 to 17.2 s before, 7.1 to 7.7 after on that session's machine, since it also stops for each read of /dev/zero.
- **Calls without a signal** (experiment, off): a jump from known call sites instead of the filter's signal answers a call in 34 to 83 ns instead of about 1,650. `grep` over Django 2.9x to 2.0x native, `git status` 3.2x to 3.0x, Postgres nothing. Not to be switched on: a program that reads its own code sees the jump.
- **Leak checkers work** (ptrace, first step), and an independent attack found no way to another's process (ptrace1-attack.md). Open: storing a machine with a stopped thread.
- **Ready Postgres sessions must not be left over** (Postgres session, 7cca0e2): closing the unused ones before any client is answered makes `DROP DATABASE` and `pg_stat_activity` right, but costs the first client about 10 ms: matching 0.17 to 11.1 ms, not matching 6.4 to 17.9.
  Decision: one frozen base for each declared startup, each with one ready session, and one without; the first startup packet chooses. No pool, since a pool changes what clients see. If that isn't done in about 3 hours, ready sessions go.
- **Memory in 2 MB areas: attacked, sound** (faults-attack.md): no owner sees earlier bytes (990,000 pages, both leak controls caught), limits hold. Not in the base yet: giving memory back holds the machine's lock for 34 to 134 ms at worst, and reuse between two machines is untested.
- **How much of Linux** ([arch-conformance.md](arch-conformance.md), patch on its way into the base): of the cases that pass natively, LTP 744 to 797 of 1,151 (805 with the images patches), POSIX 1,369 to 1,379 of 1,505, libc-test 227 to 231 of 231. Of 345 LTP cases still failing (counted a little earlier): 231 refused honestly,
  39 set-up or time, 26 another errno, 9 wake late, 40 silently wrong, mostly for wrong arguments. Rule from now on: what the kernel doesn't know it refuses. Sleepers of 100 ms or more wake 1.9 ms late since resting machines give back their processes; to be woken ahead of the deadline.
- **Namespaces for Chromium's own sandbox: read by the review, no hole found** (chromium-ns-attack.md). The runs behind it are still the author's own; it goes into the base only after the review has built and attacked it itself.
- **Durable state, ninth round** ([arch-state.md](arch-state.md)): template pages carry a checksum checked at every read; 150 rounds with damaged templates 0 wrong answers, without the check 53 of 60. A directory flush that fails after the rename: 271,886 simulated disks, nothing acknowledged missing. Cold wake of 1 GB p50 35 to 39 ms, p99 45 to 56
  (processor time, cause partly open). 50 different machines at once from an empty cache all answer after 394 to 607 ms; 50 forks after a crash 221 to 306 ms (about 500 before). No real disk and no real loss of power yet. It is now built into the product, behind an option.
- **Entrance, memory files, stored layout, filter arguments** are closed in the product (engine session, e29f250): one thread holds every connection until a whole request is there (7 kinds of slow client, worst honest call 3 to 45 ms; a new connection now costs 455 to 530 us, before 294 to 381); /dev/shm, memfd and shared memory
  count as memory up to 3/4 of the limit; data of another layout is refused and left alone; mmap, munmap and mprotect of the confined process are checked by argument, 26 of 26 forbidden calls end it. Older data can't be read any more. Open: 65,530 mappings of a process cost about 2.3 MB of our heap, uncounted.
- **The market** changed: see [COMPETITION.md](../COMPETITION.md). Copying running machines is common now; without KVM, root and a special kernel it is still rare.
- **Writes without a stop** (native session, 0a416cc): small writes wait in memory of the confined worker and are fetched later. One write to the client 1.7 us (19.9 at the start of the day, 6.7 gathered), the `dd` of 500,000 bytes 2.1 s after 16 to 17 on that machine. Attacked by the review
  (native-writechannel-attack.md): sound, all controls bite; the snapshot tests still have to run with it.
- **Ready Postgres sessions, settled**: one frozen base for each declared startup, chosen at the first startup packet. Matching client 0.17 to 0.24 ms, others 6.4 to 7, nothing evicted, `DROP DATABASE` and session counts as in stock. Price: about 125 MiB for each base, to be reduced.
- **One kernel**: plan in [one-kernel.md](one-kernel.md), approved; the base freezes after gathered output, the log's end and conformance.
- **The second wall's rewriter changed results silently** ([arch-samecalc.md](arch-samecalc.md)): with the real three forbidden sequences, `expq(-95.2)` in the libquadmath numpy ships gave -2.46e+905 instead of 4.52e-42, and the byte check
  accepted the page. Main cause: constants in code segments rewritten as instructions (96,779 bytes in 30 of 3,340 files); five more mistakes with registers, segments, tiles and jump targets. One patch corrects all that were found: 0 differences
  in 1.47 million runs of planted code and in whole programs (OpenSSL, numpy, gcc, Postgres with LLVM, Node), nine deliberate mistakes noticed. **Rule: the wall goes nowhere without this patch and its tests.** Open: files without section
  headers (musl, stripped, packed), where tables can still be changed silently; programs that read their own code; short backtraces. All of it ran natively on rewritten files, not in the sandbox yet.
- **The common base, state of 3b6c99a** ([arch-parallel.md](arch-parallel.md)): 51 tests and 4 controls as expected; the hostile and snapshot tests, `make`, `pytest` and Postgres also in real Docker with the default profile as uid
  65534. Idle CPUs look for work for up to 50 us if that paid lately: Postgres with one client 5,900 to 12,600 reads and 1,950 to 2,900 writes per second; with 4 clients 5 % slower, and about 5 % for 10 to 50 busy machines.
  `go build` and tests 1.56x native on 4 CPUs (1.65x before). Three faults fixed: pages of snapshots kept for ever, unmaps missed after changes in the callback of `drive`, prepared processes mistaken for one another. Known
  and open: a guest can freeze its own machine through FIFO scheduling (fix written), and the time a hostile guest can hold our kernel's lock is not limited yet.
- **Our own kernel held against a first review** ([arch-review.md](arch-review.md), one session, on the common base): 40 million calls whose arguments change under the kernel's hands, two machines of which one hunts for
  the other's secrets in 1 million fresh pages, 931,000 pages compared with the kernel's own records: no crash, no leak, no contradiction. The control without delayed release of frames leaks 34,281 foreign words, so the
  tests can fail. Isolation inside a tenant rests on two things: frames are wiped when handed out, and released only after every running worker has unmapped them. No guest-reachable panic was found (72 places
  counted, over 40 million calls), but one under the kernel's lock would have hung all machines of that tenant for ever; with `lock-abort.patch` the tenant's process ends at once and can be recovered from the store.
  Memory reuse, gifts and the images patches passed the same attacks; a vfork fault in gifts was found by another session, not here. A review by ourselves, not from outside.
- **A wall for B that does not rely on the host's seccomp or Landlock works** ([arch-sameisa.md](arch-sameisa.md)): the worker holds no instruction that calls the host kernel, at any byte offset. A check of
  about ten lines decides whether a page may execute; it does not trust the patcher. Computing 1.00x to 1.05x, `python3 -c` 1.41x to 1.44x, pytest 1.19x, but `git diff` 19x until mapping changes are
  batched. 2 of 25 attacks got through at first; after four fixes none did, nor did 485,000 random mapping steps. All files of 25 popular images pass the check; only Python, git and
  Postgres were run. **It takes away system calls as a way to attack the host, not the host kernel:** page faults, exceptions and notifications remain, and only a VM would remove those.
  With several threads it was broken twice more; three rules close that: every thread stands still or waits in the kernel while the bytes are present, a page goes from writable to executable only by way of read-only,
  and no frame keeps a second writable address. No real threaded program was run. **Six holes in all: the rules must live in one place, and somebody else has to attack it.**
  Open: 12 of 1,335 pages of V8 code hold a forbidden sequence and are refused, so Node and Chromium need `--jitless` or a translator for those pages. Debian switches the vsyscall page off; the fallback
  costs 3.2 to 4.4 us a call against 2.1 to 3.1.
  Dead: translating all code (1.3x to 3.3x) and masking memory accesses (1.5x to 3.1x).
- **The wall runs in the real prototype and costs about 8 %** (on `arch/native` at 0b55bfe behind a switch, not in the common base yet; preliminary): `real --quick` 1.35x with it and 1.25x without, medians of four rounds, all
  outputs right; `git diff` 5.3x against 4.8x. Only checked private copies of code ever run and no worker can write them, so shared memory, second mappings and other processes cannot change what runs. 20 attacks and 41,000
  audits from outside were clean. **Node runs with its compiler**, using the processor's protection keys, in 3.1 s instead of 2.3 on a script that compiles much. Without the vsyscall page a gate with `int3` and ptrace is
  about as fast (the missing page was simulated). Largest risk: the patcher silently changes what a program computes. Not tried: several guest threads in a real kernel, Chromium, AMD.
- **Landlock is missing on some common hosts** (the same worker, read from kernel packages): Amazon Linux 2023 with 6.1 and Google's container OS with 6.6 and 6.12 are built without it (Amazon's 6.12 and 6.18 and Google's 6.18 have it). Without it B as planned has one wall,
  seccomp. So the wall without system calls is not only an option for hostile tenants: **on those hosts it is the way to a second wall.** It and seccomp still share the host's kernel.
  Corrected 2026-12-25 ([host-kernels.md](host-kernels.md)): the image of Amazon Linux 2023 with kernel 6.1.193 has Landlock, seen in its configuration and by running.

The benchmark in [agent-workload.md](agent-workload.md), three of its five sessions (`fix`, `app`, `search`), median of three rounds, all outputs right. Time in tools, native = 1; the bar is a mean of 1.5
and 2 for the worst session. Raw data in `mote/bench/agent/results/native-kernel`, code frozen at d0c93ea:

| | mean | fix | app | search | checkpoint / rewind |
|---|--:|--:|--:|--:|--:|
| **B: mote's kernel, native code (prototype)** | **1.38** | 1.39 | 1.37 | 1.38 | 0.21 / 0.34 ms |
| gVisor | 2.48 | 2.57 | 3.26 | 1.43 | 30 / 68 ms |
| mote, today's software engine (earlier, one round) | 5.97 | 7.15 | 5.29 | 3.49 | 1.2 / 0.9 ms |

**Over all five sessions B is on the bar for the mean and over it for the worst session** ([RESULTS.md](../../bench/agent/RESULTS.md); all outputs right; means of two rounds, gVisor one; B on one CPU):

| | mean | worst | fix | long | data | app | search |
|---|--:|--:|--:|--:|--:|--:|--:|
| B, 927bd28: small `mmap` and `munmap` answered in the confined process | **1.50** | 2.52 | 1.25 | 1.49 | 2.52 | 1.53 | 1.36 |
| B before that, 0b55bfe | 1.72 | 2.86 | 1.40 | 2.86 | 2.20 | 1.44 | 1.27 |
| gVisor | 2.42 | 3.51 | 2.35 | 2.40 | 2.26 | 3.51 | 1.73 |
| native, seconds | 1 | | 16.7 | 86.4 | 0.43 | 3.9 | 49.0 |

1.50 is within the noise of the bar. `data` is open: cells that touch much fresh memory lose 40 to 70 ms each; it is 0.43 s of work in all. Whether `data`, `app` and `search` really became 7 to 15 % slower is not known.
The old score came from one pattern of busybox `grep` that makes 1.1 million `mmap` calls.

**Newest state, e241bbe: `real` meets both bars even without the state calls, `tools` misses by little** (native, base and TimeTravelContainer alternating, three rounds on four CPUs, 72 of 72 sessions right, medians
against native; the benchmark session's figures, before gifts and before the memory patches):

| | mean | parts |
|---|--:|---|
| `real` | **1.09** | fix 1.17, long 1.24, data 1.24, app 1.05, search 0.57 |
| `real` without checkpoint, rewind and branch calls | **1.25** | fix 1.17, long 1.24, data 1.24, app 1.39, search 1.49 |
| `tools` | **1.64** | grep 2.06, web 1.39, go 1.55 |
| TimeTravelContainer, `real` / `tools` | 2.54 / 3.88 | worst app 4.27 / worst grep 8.12 |

**The memory that Go builds never gave back** (1.4 to 6.9 GB after one build) is cured by density's frame allocator, not by the fix for dropped snapshots: 1.4 to 1.75 GB, flat after a second build; the integration
session saw the same (1,272, 1,624, 1,626 MiB). It is step 5 of the base train.

**Live copies against the closest competitor** (three separate alternating runs, bd710a0, so before used processes stopped being handed on; ms until the right answer; the benchmark session's figures):

| | mote | mote with density | TimeTravelContainer | gVisor |
|---|--:|--:|--:|--:|
| Python with 100 MiB, 1 copy | 14 | 18 | 85 | 237 |
| the same, 8 copies, all answered | 51 | 42 | 245 | 629 |
| Postgres with a web app, 1 copy | 33 | 28 | 189 | 210 |
| the same, 8 copies, all answered | 91 | 84 | 439 | 567 |
| MiB per copy after its answer, Python / app | 2.9 / 8.5 | | 3.5 / 5.4 | 146 / 84 |

**With the security fix (541eb4d) forks are as fast**, two alternating runs, and these are the figures to quote: 13 ms (Python) and 27 (Postgres with web) for one copy, 47 and 85 for eight; TimeTravelContainer beside it 76 and
162, 233 and 408. Going back is not in this test; the rewinds inside `real` were measured before the fix, so its 1.09x may get somewhat worse. `tools` with density's memory patch: 1.68x (base beside it 1.72x), so still outside the bar;
most of the distance is five `grep` searches with 53,000 calls each at about 4 us extra.

**Gifts bring `tools` close to its bar** (1bb740d, measured by the benchmark session, not their author; three alternating rounds, 36 of 36 right): 1.54x with them, 1.73x without; grep 1.61 against 2.07, web 1.50 against 1.56, go 1.51 against
1.60. The worst session is inside its bar of 2 for the first time, the mean misses 1.5 by little. Certain for grep, only likely for web and go. Their author's own three rounds (96 of 96 right, on a host that changes speed by up to 1.5x): `real` 1.17x to 1.07x, `search` and `app` certain, the rest not; no session slower except threaded git grep. Not in the base yet.

**Memory fix and gifts together** (9f70f4b, three alternating rounds, every output right): `real` 1.19x (fix 1.38, long 1.39, data 1.31, app 1.01, search 0.55), 1.36x without checkpoint, rewind and branch (worst 1.42); `tools` 1.59x (grep 1.81,
web 1.54, go 1.45), so the worst session is inside its bar and the mean still misses 1.5. Not a step back from 1.09x: `fix` in turn on six builds and `long` on the oldest and newest show no difference; a ratio of three rounds is good to about 10 %.
Quote `real` as 1.1 to 1.2x, without state calls 1.25 to 1.36x.

**Going back to a checkpoint** (three alternating runs, Python with 100 MiB / Postgres with web): the return itself 2.7 / 4.7 ms with the security fix, 1.2 / 3.8 with the process prepared in advance (ae06422); until the first right answer 18 / 28 ms,
with ae06422 16.6 for Python, before the fix 12 / 25. TimeTravelContainer 108 / 195, four client starts included since it has no call for it.

The copy alone takes 0.7 to 0.9 ms against 26 to 109 ms by the competitor's own clock. Its memory is about equal; the earlier statement that it needs less was a mistake in measuring ours. Theirs is a finished gVisor, ours a prototype.

**Go is slower on one CPU too:** 1.33x on one, 1.34x on two, 1.55x on four (alternating; the earlier "as fast as native on one CPU" was wrong). Of 14 extra CPU seconds on four, 6.2 are our kernel's own code (the lock 1.5), 5.5 the
host's work for it (2.9 first touch of new memory), 3.0 changing mappings, 1.6 stops. With density's memory patch 1.39x.

**The state before that met the bars on `real`, not on `tools`** (2b801bd, against native on four, three alternating rounds, all outputs right, medians; the benchmark session's figures):

| | mean | parts |
|---|--:|---|
| `real` | **1.20** | fix 1.27, long 1.34, data 1.68, app 1.10, search 0.52 |
| `real` without checkpoint, rewind and branch calls | **1.37** | fix 1.27, long 1.34, data 1.68, app 1.44, search 1.35 |
| `tools` | **1.95** | grep 2.07, web 2.06, go 1.75 |

Always quote the second row with the first: native rewinds by copying files, which is slow, and the second row is the price of just running programs. One round had `data` at 2.09, so its bar of 2 is not safe yet; the fix
below, and one for a pool that filled up, are not in this version.

**Why `data` was slow** (found by the native session, not fresh memory as assumed here before): after a checkpoint is dropped, pages stay write-protected though nothing shares them, and our kernel gave the right to write
back one page per stop. Giving it back for the 2 MB around cuts 37,600 faults to 4,850 and `data` to about 1.55x (preliminary, single runs, not in the common base yet). Letting the host fill private memory was
therefore **not built**: calculated gain at most 12 % on `real`, and it would cost the microsecond clone.

**Other tools give a different picture.** The set `tools` (three alternating rounds, all outputs right, medians; the benchmark session's figures) runs 22 searches with GNU grep, ripgrep and git grep; npm, tsc and Jest;
and a Go build with tests. Bars as for `real`.

| | mean | grep | web | go |
|---|--:|--:|--:|--:|
| B, 927bd28 on one CPU, against native on four | **3.50** | 3.27 | 2.36 | 5.57 |
| the same against native on one | 2.28 | 3.97 | 1.60 | 1.86 |
| gVisor on four, against native on four | 3.29 | 7.00 | 2.40 | 2.12 |
| native on four, seconds | 1 | 1.10 | 15.0 | 14.6 |

So B misses both bars here and is slightly behind gVisor. A factor of 3 in Go is the single CPU; searches lose 4x at equal CPUs, probably the price of 0.9 million calls. The common base with four CPUs is being measured.

**Density:** 200 sandboxes that had each edited, committed and run Python take 0.4 GB, about 2.3 MiB each with the memory set aside at start; gVisor needs 71 to 75 MiB each and passed 9 GB at 120. With four active, a
small command takes 3.5 ms against 28 to 33; a test module 2.5 s against 1.8 to 2.1, since B had one CPU and gVisor four.
On the common base with four CPUs the test module takes 0.76 to 0.85 s, more than twice as fast as gVisor, and a small command 3.8 to 4.6 ms, but a sandbox holds **11.5 to 14.6 MiB**, over the bar of 5. Suspected: threads and
tables kept for each machine that has ever run.

Not shown by this: durability (the prototype stored nothing) and safety (no second wall). Kernel and guest have to
stay on one CPU: spread over several, the same sessions took 2.4 to 3.6 times as long. `git status`, small `psql` and `wget` calls are still 3 to 5 times slower than native.

## How they are judged

The same guest work on each: `python3 -c 'print(1)'`, `pytest -q` (mote/mcp/examples), a CPU loop in Python, `git status`, Postgres boot,
`SELECT 1` warm, new connection to a fork, 50 forks with a migration, a pipe ping-pong, a rewind. Against native on the same host, alternating. Per candidate:
time (p50, p99), memory per fork and per sleeper, what a hostile guest can reach, what runs in this container, lines of code, and what of
today's code survives. A candidate that misses N6 or N7 is out, however fast.

## Rules

* Many small experiments. Each has a hypothesis, a measurement and a one-line verdict. Try the one that could kill the idea first. Record losers.
* Throwaway code in `mote/arch/NAME/`, a workspace of its own. **No change to the product crates.**
* Say for every number whether it is measured, preliminary or calculated.
* Report: `docs/lab/arch-NAME.md` with the table of experiments, what it means for the decision, what you would build and its largest risk.

## Ideas to try, by worker

Each is at least one experiment. Add your own; drop one only with a reason in the report. Every engine idea is measured on both cases:
an agent's commands (Python, pytest, git, shell) and forked Postgres.

**native** (B). Syscalls caught by seccomp + `SIGSYS`, by syscall user dispatch, by ptrace, or by patching the `syscall` instruction in place; one
host process per guest process or per address space; frames in a memfd mapped privately; fork by remapping, by `userfaultfd`, or by host `fork` of a
frozen template process; signals, threads, vDSO; what the confined process can still reach.
**same-isa** (C, D). Copying translator for amd64; memory confined by segment base, by masking, by guard regions, by protection keys, or by a process of
its own; system call as a plain call; guest memory in a host window instead of a software TLB, for today's JIT too; cost of a fork as a function of dirty and mapped pages.
**software** (A). Ceiling of the present approach: hand-optimised or LLVM-compiled hot regions of Python and Postgres as an upper bound; ahead-of-time
compilation per template; traces; fewer TLB checks; huge pages in the TLB; host library calls for `memcpy`, SHA-256, CRC; two threads per machine.
**state** (for all engines). Fork as one log record; page deltas against the template; content-addressed pages; `O_DIRECT` and group commit; checkpoint in the background;
filesystem and memory in one store; snapshot of a native process set; recovery of 50 forks in 1 s; sleeping machines on disk; exact replay for each engine.
**isolation** (for all engines). Process per tenant, machine or fork; pre-forked and pooled confined processes; handing frames over by memfd and seals; protection keys;
cost of the second wall in start time, density and wake-up; moving a machine between engines at a system call boundary (E), and amd64 against riscv64 images for that.
**postgres**. The case itself, whatever the engine: stock server natively confined with copy-on-write data directory and shared memory; fork of a whole live process tree;
one postmaster serving many branches; branches at the page or WAL level below Postgres; single-process and embedded builds; templates of native Postgres as the baseline
to beat; suspended transactions; crash recovery against forked memory; 1 GB data sets; 50 migrations at once.
**agent**. The case itself: resident interpreters forked per command (`python`, `pytest`, `node`); answers reused when command and state are the same; branches run ahead of the
agent's choice; undo per command against undo per file; output, network and tool calls batched; many small commands in one request; Python startup without file system searches; 1,000 idle sandboxes.
