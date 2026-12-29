# Candidate B: native amd64 code in a confined process, under our own kernel

## Formal verification of the native engine: where it stands

On a branch since removed, joined with the main branch (1b6a5840, without the JIT) on 25 December 2026.

| What | State | Commit |
|---|---|---|
| **Repair:** `madvise` over a wide range wiped the books of the pool of small mappings, and later mappings lay over memory in use | cleared by the second review, on the main branch | fd5c4a0b |
| place.rs: nobody else has the same place, and it was wiped | proven for one thread; approved by a second reviewer, `number` was its condition | e334147c, ef8fd071 |
| pagestate.rs: the one door to private pages, with a search for second doors | approved by a second reviewer with `still`, as of 96f676c8; `place` came after that | 79bd5fe4, ef8fd071 |
| A machine that runs can't be copied | cleared by the second review | 3aa465e1 |
| **`catch_up` compares rights, not only frames:** a page that got shared since lost its frame's owner, but not the right to write that a table of ours remembered | tests below; cleared by the first review as of 96f676c8 (826c274c) | ef8fd071, 96f676c8 |
| The model, and a real run that goes its way | approved without prepared processes, plans, going back and pages on the disk. With them, approved by a second reviewer on 26 December after eleven faults of its own: 21 planted faults found; which sizes were searched to the end is in its table | [pages](../../verify/pages/README.md) |
| The book: while tests run, a second record says who has mapped what | finds nothing in the hostile suite, and three real mistakes put back into the engine; **nobody else has looked at it yet** | [book](../../verify/book/README.md) |

**`catch_up`.** Three of its unit tests failed on the code before (rights to a page of a process, of a file, and of a file of a copied machine); they are in follow.rs. Found by reading; no program is known that reaches it.
Run on 5db5670e; after that only an allocation in `catch_up` went, and the parts machines and own were run again (91 pass; this said "gifts, copies, reads" too until 26 December, but `test.sh` has no such parts, ran nothing for them and said so nowhere): `tests/native/test.sh "" quick` 255 pass, none failed, 5 not run (forks, pytest, OpenSSL twice, Postgres: they want Docker's containers); unit and server tests, and the 32 with real images, pass. Not run: the 6 tests that want a template cache or the SDK.
Speed against 1b6a5840, in turns, with the cases of `perf-gate.py` and folders in place of its containers (Go and tsc missing), 11 rounds, new/old with its 95% interval:

| | | | |
|---|---|---|---|
| 1,000 short programs | 0.98 (0.96 to 1.00) | Postgres read | 1.00 (0.97 to 1.03) |
| make -j4 | 0.97 (0.92 to 1.03) | Postgres write | 1.02 (0.99 to 1.05) |
| 200,000 writes | 0.99 (0.98 to 1.00) | 8 copies of 100 MB | 0.93 (0.90 to 0.97) |
| poll and socket | 1.00 (0.98 to 1.03) | small mappings, 1 and 4 CPUs | +1.2%, −1.0% (median of 11 pairs) |

`perf-gate.py`'s server case, 21 rounds: undo 1.00 (0.97 to 1.03), checkout with 100 MB 1.02 (1.00 to 1.04), first answer after it 1.03 (1.01 to 1.05): perhaps 2% slower, and a loss of 5% is excluded. Main against itself, the same way: 0.98, 1.00, 1.00. 5db5670e itself had 1.04 (1.01 to 1.06) at the checkout. It allocated a list on every change of address space, which is gone; whether that was the cause, these numbers don't show.

**Joined with large images** (9ad293d4), whose pages are read when somebody first wants them. Such a page arrives in the frame that stood for it, so its place doesn't change and there is no move that `catch_up` could miss. What must hold is that nobody has the frame mapped before.

* The join by itself would have read a page from the disk whenever it is only moved (`mremap`, a machine laid out anew), as `Pages::put` gives out where it lies. Main's test `a_plan_leaves_cold_pages_out` failed on it. `Pages::place` doesn't ask; `moving_reads_no_cold_page` is new.
* `pk late` puts every page of a machine on the "disk", from where it comes up to 0.4 ms after it is first wanted, while its threads, copies that share the frames and 30 returns to a stored state want it. On 1 and 4 CPUs 7 of 7 runs were right, with 8,600 to 17,700 pages each that came late. Control, `PK_COLDMAP=1`, our kernel maps such frames without asking: 7 of 7 wrong, after 2 or 3 returns.

Run on 2939b15e (with main at 3345bc4e): `cargo test --release --workspace` 442 pass, the 36 tests with real images pass, `test.sh "" quick` 277 pass and 5 not run (they want Docker's containers). In the full run `stopsoon`, one list of numbers in namespaces, the snapshots of programs in namespaces and the model's replay failed while a model search of mine used all CPUs; repeated without it they pass (`stopsoon` takes 7 s instead of 38). Speed against that main wasn't measured; the join below was.

**Joined with train 4** (906fdedf, now on main), 10ae4355. Behaviour is unchanged but for `Mm::peak`, which counts pages that are there, as train 4 wants it.

* Run on it: `cargo test --release --workspace` passes, so do the 42 tests with real images; `test.sh "" quick` 302 pass, 5 not run (Docker), 1 fails and one of mine took too few samples. With the book (`PK_BOOK=1`) 300 pass, the same one fails.
* **Corrected on 26 December: ten tests were missing in that, and in every run until 4eef68eb.** Train 4 brought a part `trace` of `test.sh` (guests that trace each other), and mine had the same name and stood first; the shell takes the first, and nothing said so. Mine is called `model` now, and `test.sh` refuses to start with two parts of one name. Run by themselves on 4eef68eb, the ten pass.
* **The one that fails is on 906fdedf as well**, with its own kernel: random sequences on sockets, seed 360 (the day of the year, so nobody had run it): on a `seqpacket` pair whose buffer is full, taking one message of 1 byte lets the waiting sender of 100 bytes go on; on Linux it goes on waiting. For conformance.
* The first run failed in more places, because my folder of test programs was older than train 4.
* `poolrace` crashed once. Its fault: it could wipe the stack of its own second thread. With a pause before that thread it crashes on Linux too (4 of 5); repaired (f2c30e71), it doesn't, and finds a kernel from before fd5c4a0b in 12 of 12 runs.
* `pk late` asked for 15 rounds, which it can't reach with the book, where a round takes three times as long. Now 8; the control fails within 3.
* **`heart.py` had a hole:** a specification on a loop was credited to the function after it, so one without a specification wasn't noticed there. Repaired; the planted fault for it got past the old search. No function of place.rs or pagestate.rs had slipped through.

Speed against 906fdedf, 7 rounds, new/old with its 95% interval (*measured*): 1,000 short programs 0.99 (0.98 to 1.00), make -j4 1.00 (0.96 to 1.03), Postgres set up and end 0.95 (0.87 to 1.04), 8 copies of 100 MB 0.97 (0.94 to 1.01), poll and socket 1.00 (0.98 to 1.02). **Not decided:** Postgres read 1.02 (0.93 to 1.12) and write 1.02 (0.95 to 1.10), a loss above 5% isn't excluded there.

Patches named further down under `mote/arch/native` are not on main; they lie on this branch, as of 753a1dc4.

**The book found no fault, but two of my tools were wrong.** `test.sh "" quick` ran with it, 251 pass; what failed, and why, is below. Besides, two tests saw a line that begins with "ok" where they want none (the book's own; changed), and one control, PK_OLDREAD=1 with `reads 20` on 4 CPUs, finds less with the book on as the run is slower: 5 of 5 without it, 2 of 5 with it.
* It first said "frame given back" of processes prepared in advance (`pk again`, 4 CPUs). A frame had come back to the same place before the process first ran; our kernel compares numbers there and is right. The book now begins with the first run.
* The replay of a real run by the model (part `trace`, now `model`) refused 4 of 12 good runs, with the book and without. A write is written down after our kernel looked whether the page is shared; a CPU that gave its frames back between the two seemed to have been in time. The model now has until the end of that section. The four runs are accepted, and the two controls are still refused, 3 of 3 times each.
* `pk unread` said that wrong bytes came out, in some of its runs under load, with the book and without. That was a real fault, and not ours alone: main at 1b6a5840 had it as well (11 of 14 runs beside other machines, 96f676c8 6 of 14). A process prepared in advance was shown pages that nobody had read from the disk yet. The "faults" session had found and repaired it before (22dda967); it is in this branch since the join. Statement (d) of the book looks for this kind.

**A wrong report of mine:** `execrace` on 1 CPU doesn't hang. It takes 102 s here, 64 s on Linux tied to one CPU.

**The second review also reported a crash with two threads** (its item 39). Rebuilt from its description, that is the program's own doing: it wipes everything between its lowest and highest small area, and with our pool a new area lies below the other thread's stack, so the stack is wiped too. The span covered the stack in 6 of 6 crashes; leaving out such spans, 0 of 6. Linux happens to put the area elsewhere. `guest/own/poolrace.c` does the same without touching a stack: it crashed before the repair in 6 of 6 runs, and in none of 6 after it.

**Open, by reading only:** the closed page of books stays mapped so that a thread that still knows the old address finds it closed. If the program wipes or replaces that page, and another thread has run all the time without a stop, that thread could take the zeros for open books. No test hits it; the same is possible with `munmap` since the pool exists. A way out: our kernel remembers closed books and leaves them out.

**How to run it**, from `mote/`: `verify/tools.sh` once, then `python3 verify/heart.py [--plant]`, `python3 verify/pages/run.py`; `cargo build --release -p pk --features hostile` and `tests/native/test.sh "" own` (needs the container `xcc` with the programs of `guest/setup.sh`).

Status: finished on 2026-12-24. Throwaway code in `mote/arch/native`, raw output in its `results/`.
Every number is **measured** unless it says *preliminary* (few samples, or one run) or *calculated*. Times are p50 unless they say p99.
Host: 4 vCPUs at 2.8 GHz, itself a VM, Linux 6.18, no KVM. The same test varies by up to 2x between runs here; ratios vary less, because
ours and native alternate in one run, on one CPU.

## The answer

1. **It works.** `crates/kernel`, with a patch of 25 files (+927, −128 lines, among them the four crates below it), runs unmodified amd64 busybox, bash, git, Python 3.12 with pytest,
   and stock `postgres:17-alpine` with all its processes and shared memory. No root, no KVM, no capability, under Docker's seccomp profile.
2. **Speed is there for agents.** `python3 -c` 1.4 to 1.6x native, imports 1.4x, pytest 1.4x, a CPU loop 1.0x. Programs that mostly make system calls are 3 to 4x slower.
3. **Rewind with processes is there.** Python 0.5 to 3.5 ms, Postgres 1.9 ms; with the first answer 1.0 to 12.8 ms and 4.3 ms. Cloning the machine itself takes 4 us.
4. **A fork answers in 1.2 to 1.4 ms, not yet under 1**, on a Postgres connection that the template had open, and only with spare processes filled in advance. Without them: 4.6 ms.
5. **A new Postgres connection within 1 ms is out of reach for any kernel**: stock Postgres needs 2.7 to 3.1 ms natively. Ours needs 10.8. N4 can only be met by forking a connected session.
6. **Exact replay is possible after all**, as an option, for programs that do not spin without system calls.
7. The guest talks to the host kernel directly (page faults, signals, two system calls). Whether N6 accepts that decides this candidate.

## Against the targets

| | Target | Result | |
|---|---|---|---|
| N1 | `python3 -c`, pytest ≤ 1.5x | 1.39, 1.43, 1.47, 1.57 in four runs; pytest 1.36 to 1.43 | met for pytest, on the line for `-c` |
| N2 | CPU-bound Python ≤ 2x | 1.0x | met |
| N3 | fork or rewind with Python and Postgres ≤ 1 ms | clone 4 us; rewind 0.46 (Python, small step), 1.9 (Postgres); first answer in a fork 1.2 | nearly. Durability not tested: state worker |
| N4 | new connection to a forked Postgres ≤ 1 ms | 10.8 ms; on a session of the template 1.2 | not met; natively 2.7 to 3.1 |
| N5 | sleeper ≤ 1 MB beyond its own pages | about 0.2 MB: 128 KiB page tables, 8 KiB private, 319 mappings (*calculated* at 60 KiB). Its own pages: 1.3 MB | met |
| N6 | two walls, no path to the full host | first wall built and tried. Second (Landlock) not built here, see `arch-isolation.md` | open: host kernel |
| N7 | ordinary container | uid 65534, no capabilities, Docker's list of calls: same speed | met |
| N8 | unmodified amd64 images | six kinds of programs, two images | met so far |
| N9 | exact replay | 6 of 6 runs identical with a virtual clock | as an option, see below |

## How it is built

* **Kernel process.** Holds the machine, all frames (one memfd) and our kernel.
* **One confined process per guest address space**, 115 lines without libc. It has five mappings of ours, one descriptor (the frames) and two threads.
  * The *guest* thread may make two host calls, each from one instruction address only: `rt_sigreturn`, and *stop*, which seccomp turns into a message to our kernel.
    A system call, fault or illegal instruction becomes a signal, whose handler stops. The host then guarantees that the thread stands still until we answer.
  * The *helper* thread changes mappings. It reads commands from a page this process cannot write and keeps everything in registers. Its filter allows `mmap`, `munmap`, `mprotect`, `madvise`, stop.
* **The confined process's page table is a cache**, used as our kernel used its software TLB. It may be dropped at any time; faults fill it again. That one idea made the port small.
* **A template is laid out**: pages of each mapping get consecutive frames, so a process starts with 100 to 300 large mappings and the host serves read faults by itself.
* **Spares** are processes that already map the template. **Learned writes**: a trial fork shows which pages are written first; later forks get them copied in one batch.

## Agent commands against the same binaries run natively

| | native | ours | ratio | system calls / faults of ours |
|---|--:|--:|--:|--:|
| `python3 -c 'print(1)'` | 24.3 ms | 34.7 | 1.43 | 527 / 137 |
| CPU loop | 1,394 ms | 1,412 | 1.01 | |
| 7 larger imports | 238 ms | 339 | 1.43 | 4,511 / 627 |
| pytest, 30 tests | 555 ms | 755 | 1.36 | 9,238 / 944 |
| `git log --stat -5` | 3.4 ms | 5.2 | 1.51 | 225 / 80 |
| `git status` | 8.3 ms | 28.3 | **3.4** | about 3,000 / 250 |
| `grep -rn` (one run) | 549 ms | 916 | 1.7 | 29,244 / 3,555 |
| 100 forks in a shell | 27 ms | 73 | **2.7** | 1,442 / 662 |
| 5,000 pipe round trips | 42 ms | 187 | **4.4** | 20,544 / 669 |
| 200,000 `getppid` | 102 ms | 1,241 | **12** | 5.7 us more per call |

## Postgres 17

| | native | ours |
|---|--:|--:|
| start to ready | 36 to 44 ms | 105 to 180 |
| `SELECT 1`, open connection | 0.04 to 0.05 ms | 0.06 to 0.12 |
| new connection and `SELECT 1` | 2.7 to 3.1 ms | 11 to 18 |
| fork, first answer on a session of the template | | **1.24, p99 1.5** (other runs 1.21 to 1.36; two slow ones 2.5) |
| the same, template laid out but no spares or learned writes | | 4.6, p99 6.5 |
| fork, new connection, first answer | | 10.8, p99 13 |
| migration: column, index, 1,000 rows | 32 to 37 ms | 78 to 93 |
| step of 199 rows, then rewind / with first answer | | 1.9 / 4.3, p99 2.5 / 8.9 |
| 50 live forks with a migration each | | all correct; 2.5 MB of own pages each |

Preparing costs 250 to 450 ms per template for the layout and about 5 ms per spare process. A fork that finds no spare pays the 4.6 ms.

## Rewind of a running Python, by size

| held / written per step | rewind | with first answer | new fork, prepared |
|---|--:|--:|--:|
| 1 MB / nothing | 0.46 ms | 0.99 | 1.8 |
| 50 / 1 MB | 0.65 | 3.9 | 2.4 |
| 50 / 10 MB | 0.81 | 5.1 | 1.8 |
| 300 / 50 MB | 3.5 | 12.8 | 5.6 |

The rewind grows with the pages mapped, because the lab code looks at each; comparing page trees should follow the change only (not tried).

## Experiments

| # | Hypothesis | Measured | Verdict |
|---|---|---|---|
| 1 | Another process can answer system calls cheaply | round trip on one CPU: seccomp message 2.6 us, `SIGSYS` + futex 4.4, ptrace 5.2, patched call + futex 2.7. On two CPUs 29.6, 32, –, – | Yes, if both share a CPU |
| 2 | Spinning on a second CPU helps | `SIGSYS` 1.7 us, patched call 0.20 to 0.22 | Yes, but costs a CPU per running machine. Only for idle hosts |
| 3 | Patching calls in place is needed | agent commands reach N1 without it | Not needed. Kept as an option for call-heavy programs |
| 4 | `userfaultfd` is the way to fill memory | 5.1 us a page, 4.1 to map a shared one; Docker's profile forbids it | **Dropped**: no faster than `mmap`, not available |
| 5 | A helper thread can map for a stopped guest | 5 us for a page in a loop, but **17 to 22 us in a real program** (cold caches, four process switches) | Works. Its price per fault is the main cost left |
| 6 | Runs of frames matter | per page: scattered 2.3 us, 16 in a row 0.25, 256 in a row 0.13. In Python 1,930 mapping calls became 247, 1.75x became 1.47x | Confirmed. The largest single gain |
| 7 | Larger read windows reduce faults | 553 faults became 416 to 491 | Little. Two thirds were first writes |
| 8 | Writing ahead of sequential writes does | 553 became 160 | Confirmed |
| 9 | A laid out template makes forks cheap | first answer on the template's session 19.6 ms with 800 mappings per process, 645 of them because of holes in shared memory; 4.6 with the holes filled and a change log per machine. Without any layout: not measured on that session | Confirmed, but only with both repairs |
| 10 | Spares and learned writes reach 1 ms | 4.6 became 2.5 (spares), 1.27 (page tables filled as well). Faults of our kernel: 56 became 5 | Nearly: 1.2 |
| 11 | More touched memory in reserve helps | no change | Refuted |
| 12 | Learned writes help a guest's own `fork` | new Postgres connection 22.3 ms became 17.6; 100 shell forks 95 became 73 | Confirmed, modest |
| 13 | A rewind can keep its processes | table above; without that, 4.5 to 5 ms for the first answer | Confirmed for small steps. For large ones a fresh fork is better |
| 14 | A clone costs the same at any size | 2 to 5 us from 1 to 300 MB | Confirmed |
| 15 | A machine survives becoming bytes at any point | 134 times in one run, every 5 ms, two threads computing with floats: same answer. Encode 0.4 ms, decode 0.2, 4 KB + 1,069 pages | Confirmed. FPU state is part of the registers we hold anyway |
| 16 | Forbidden calls are refused | 1,065 numbers all answered by the guest's kernel; also x32, `int 0x80`, the vsyscall page, and the stop and helper numbers from guest code | Confirmed, one exception: see below |
| 17 | The confined process holds nothing of the host | first look: vDSO and its data were still mapped, descriptors 0 to 2 open. **Our `munmap` had failed unnoticed.** Fixed and looked at again | Refuted, then true |
| 18 | It runs in an ordinary container | first try hung: **an error from an outer filter beats a message from ours**, so invented call numbers fail. With numbers that containers allow: same speed, Postgres included | Confirmed after a change |
| 19 | The host's 65,530 mappings suffice | a program that writes downwards from the top of a large mapping died after 256 MB | Refuted. We now drop all mappings at 30,000: 600 MB correct, but 26 us a page (one run) |
| 20 | Sleepers are small | 100 forks of Python: 0.2 MB each beyond own pages. Answer again after 1.2 ms, p99 3.2 | Confirmed |
| 21 | Replay is lost | ordinary clock: 3 runs, 3 results. Virtual clock and switches at system calls only: 6 runs, 1 result, with three threads, child processes, times and random bytes. Postgres works that way too | Refuted |
| 22 | A counter could place a preemption exactly | no performance counters here, and Docker forbids them | Refuted |
| 23 | Cycle counter and processor identity can be hidden | both trap and are answered by us; `python3 -c` still runs | Confirmed |

## What hostile code can still reach

**Open, found by the Postgres session: forks of one template repeat secrets.** OpenSSL renews its random state only when the process number changes, and in a fork it does not. Forks repeated login nonces and cancel keys. Their patch gives another number to OpenSSL only; this prototype has no fix, and other programs with random state of their own have the same problem.

I did not write attacks. This comes from the interface; the refusals were tried.

* **The host kernel**, through page faults, signal delivery, `rt_sigreturn`, the filter itself, and call **336 (uprobe)**, which Linux 6.18 lets past every filter
  (it answered "no such address"; 335 ends in `SIGILL`). A hole there defeats this wall. gVisor accepts the same.
* **Its own control page** (32 KiB). Our kernel reads registers and one address from it. Everything there is the guest's own state, and the address is checked. It must never be trusted for more.
* **Pages it may read**: only what its machine maps. But **all machines of the kernel process share one memfd**, and the helper can map any of it. One tenant per kernel process, always.
* **Registers and mask through `rt_sigreturn`**: it can wreck its own signal stack. The kernel notices and ends that process. An early version let the guest's own `rt_sigreturn` through to the host, which did just that to an honest program.
* **Time**: cycle counter and cache timing, unless we make the counter trap.
* Freed frames are unmapped before the guest runs again. That is sound only because the single guest thread is provably stopped. **With several guest threads on several CPUs, a page must be unmapped everywhere before it is reused.**

## Replay, sleep, snapshots, threads

* **Replay** needs: time that counts guest calls, a trapping cycle counter, one CPU, switches only at system calls. A guest that spins 5 s without a call is interrupted, and the run is marked as not repeatable. *Preliminary*: a mixed Python program took about 1.5x as long as with the ordinary clock, `SELECT 1` 3x.
* **Sleep**: a sleeper may even give up its processes. It then wakes like an unprepared fork, in 4.5 to 8 ms.
* **Threads** of a guest take turns on one CPU. Programs are correct, not parallel. Real parallelism needs a stop and unmap across CPUs, and I did not build or measure it.
* **Moving** to another host needs the same vector extensions, because register state is saved as the CPU lays it out.

## What it takes for `crates/kernel`

amd64 call numbers and structures, signal frames, ELF start; pages with an execute flag; a hook that offers neighbouring pages; a log of replaced file pages per machine;
64 to 256 kept address spaces instead of a few; time from the host clock. User memory access needed no change. The W^X rules for the compiler became unnecessary. The software TLB stays, for the kernel's own accesses.

## What I would build

1. This design, with **the host copying private pages**. Private memory is mapped copy-on-write from the sealed template, so a first write costs 1.6 us (`arch-isolation.md`, 07) instead of about 30 to 40 here.
   Our kernel collects changed pages only when it takes a snapshot. *Calculated*: a new Postgres connection falls from 10.8 to 5 or 6 ms, and first answers in forks below 1. Shared memory and files stay frames of our kernel, as here.
   The price: a snapshot must find and copy changed pages, 0.3 to 1 us each. **This is the next experiment**, because it gives up the O(1) clone of a running machine.
2. Templates with an open session, handed to the caller, as the answer to N4.
3. Laid out templates, spares and learned writes, as tried here.
4. Replay as a mode of the same engine.
5. One kernel process per tenant, with Landlock and its own filter around it as the second wall.

Compared with gVisor's systrap (from its documentation, not measured): the same trap and the same split. Different are the machine as a value that clones in microseconds,
templates laid out for mapping, processes filled before they are needed, and rewinding in place.

**Largest risk: the host kernel is directly under the guest.** The second wall protects files, network and neighbours, not against a hole in the host's memory or signal code. If N6 needs something other than the host kernel in front, B is out,
and no tuning changes that. The largest technical risk is parallel guest threads.

## Second round: the benchmark `real`, Chromium, changed pages

Same day, after the first report. 

Full set, measured, all outputs right (weighted mean, then sessions):

| build | host, rounds | mean | fix | long | data | app | search |
|---|---|---|---|---|---|---|---|
| 0b55bfe, before the pool | benchmark session, 2 | 1.72x | | 2.86x | | | |
| 927bd28, pool | benchmark session, 2 | 1.50x | 1.25x | 1.49x | 2.52x | 1.53x | 1.36x |
| 927bd28 | mine, 1 | 1.64x | 1.71x | 1.51x | 2.25x | 1.38x | 1.32x |
| 49f1750, a thread per session | mine, 1 | 1.54x | 1.34x | 1.50x | 2.31x | 1.44x | 1.68x |
| **a425c5f, write rights by the block** | mine, 1 | **1.34x** | 1.26x | 1.47x | 1.17x | 1.36x | **1.76x** |

**Why `data` was slow.** Not first touches of fresh memory: 32,000 of its 37,600 faults were writes to pages the machine owned already. A checkpoint makes all pages read-only. When that checkpoint is dropped there is nothing left
to copy, but the kernel gave the right to write back one page per stop. It now does so for the 2 MB around. Faults 37,600 to 4,850; `data` alone 1.9-2.2 s to 1.2-1.3 s, native 0.8 s (five runs each side or more), and 2.31x to 1.17x in the full set, one round each.
Larger runs at the first write to fresh memory (`NK_FRESH`, `NK_DENSE`) gave nothing measurable and stay off. The pool costs `data` nothing (three alternating pairs: 1.9-2.2 s without, 1.9-2.1 s with).


### Small mappings without our kernel

musl gets and returns small blocks with `mmap` and `munmap`. One grep over Django does that 1.1 million times. Each time cost us two calls, one fault and two mapping changes.
Making the mapping changes cheaper cannot be enough: two calls to our kernel alone cost about 10 us, more than the whole cycle natively (*calculated*).

So the signal handler inside the confined process answers them, from a **pool** of 128 pages (`stub/pool.h`, 40 lines). The pool is ordinary private memory of the guest, books included.
Our kernel sees one mapping, so clones, forks, encoding and the memory limit work as before. It only says when all pages of the pool are mapped writable; after a snapshot the next small `mmap` makes them so again, in one batch.

| | native | before | with the pool |
|---|--:|--:|--:|
| `mmap`, touch, `munmap` of one page (micro test) | 6.8 to 8.1 us | | 3.2 to 4.7 |
| `grep -rn 'def render' django` | 9.5, 10.2 s | 59 s (one run) | 7.5, 10.7 |
| mapping changes in it | | about 2 million | 443 |
| Postgres: rewind, two runs each | | 3.3, 3.3 ms | 1.3, 1.3 |

Fresh memory is slow on this host. On the benchmark session's host the same grep takes 1.6 s natively, so expect a worse ratio there.

* Tested with 16,000 random steps: map, unmap whole or in part, `mremap`, `mprotect`, `fork`, and every byte checked.
* **One difference to Linux:** returned memory can still be read until it is given out again. It then is zero. A program that relies on a fault after `munmap` of a small private block would not get it. No data crosses a process, because the pool belongs to one address space.
* Our kernel trusts nothing in the pool. A guest that spoils the books harms its own memory.
* It suits the wall of `arch-sameisa.md` too: no host call is involved.

**What can hostile code do with it that it could not before?** From the interface, not from attacks:

* **No new right.** It gets no host call, no new mapping and no frame. The pool's pages were its own, readable and writable, before. The handler runs with the guest's rights, on memory the guest could write anyway.
* The books are guest memory. Our kernel reads two words of them when it dissolves the pool, and only to choose which pages *of that range in that address space* to unmap. Any value is safe.
* The flag that offers the pool lies in the control page, which the guest can write. It can point the handler at any address of its own. The handler then does what the guest could do itself, or faults and the process dies. Our kernel does not read the flag back.
* New is **our** risk: more code in the confined process, 40 lines. A mistake there gives a guest wrong results, not another guest's data.
* The memory limit holds: all 128 pages are charged when the pool is made usable, used or not. That is up to 0.5 MB for each process that maps small blocks often.
* A program's own seccomp filter would not see calls the pool answers. Today our kernel refuses such filters (`EINVAL`), so nothing is bypassed. Once they are allowed, a process with a filter must get no pool (found by the Chromium session).
* It relies on one running thread per address space. With parallel threads it must be off or get a lock.

### Host-copied private pages: what they could still gain

*Calculated* from the counters of `real --quick`: of 83 s, 8 s are mapping changes and 2 s our kernel's fault work, while 1.8 million stops at 5 to 6 us are about 10 s. So on this set, private memory owned by the host gains 12 % at most.
It gives up the clone in microseconds. It would matter for first answers in forks and for Chromium. I have not built it.
If it is built: `madvise(MADV_WIPEONFORK)` and `MAP_DROPPABLE` must stay refused, as today. Otherwise forks of a machine would share secrets that the program believes are wiped (found by the Chromium session).

### The same fix in the common base

**Taken out again on 26 December: at most 1 % on real programs ([shortcuts.md](shortcuts.md)).** Ported to `mote/arch/base` (`NK_OWN=0` switches it off). A page is given back only if no other process, machine or live checkpoint holds a reference, and a reference counts until the page is unmapped everywhere; memory that is also executable is left out.
Tested: `evil unmap, dontneed, protect, fork, cow, pool, poolfork, scribble` with `PK_LAG` 0 and 100, all as they should be; the controls with `PK_NOLIMBO` fail as they must; `pk snap` with threads, `poolfork`, `fork` and a program that rewrites 64 MB: every kept copy unchanged.
`evil block` ends with the guest killed, as it must. The control `PK_TORN` fails as it must: no copy made without stopping the guest runs to its end (`exit None`), with and without the fix. New: `PK_DROP=1` makes `pk snap` drop most copies before the guest goes on. Faults there 15,000-16,000 without and 6,200-6,300 with the fix; with live copies the same number, as it must be.
**No gain in time shown there**: 15,746 passes without, 15,457 with (means of eight alternating pairs, overlapping). The gain on `data` is measured in the prototype only.

### Gifts: calls on an opened file answered inside the worker

**Removed on 26 December 2026:** they bring 10 % on `grep -r` and nothing shown elsewhere ([shortcuts.md](shortcuts.md)). What follows is how it was.

In `mote/arch/base` (`NK_GIFT=0` switches it off; rules in its README). When a program opens a file or directory for reading, our kernel also writes its facts, and contents up to 64 KB, into a page the worker can only read. The worker then answers `fstat`, `read`, `pread`, `getdents64`, `lseek`, some `fcntl` and `close` itself. An answer there costs about 1.7 us, a stop 5.8.

Measured, 4 CPUs, against native. The benchmark set `tools` is **one round each (preliminary)**, all outputs right; the native times differ by up to 11% between the two runs:

| | without gifts | with gifts |
|---|--:|--:|
| `tools` grep | 4.2 s, 2.33x | 2.9 s, 1.45x |
| `tools` web | 40.8 s, 1.53x | 39.5 s, 1.43x |
| `tools` go | 42.4 s, 1.94x | 36.7 s, 1.71x |
| git grep, its default threads (six rounds of 12) | 200 ms, 0.88x | **235 ms, 1.04x** |
| git grep, one thread (six rounds of 12) | 286 ms, 3.1x | 230 ms, 2.5x |

GNU grep over Django on one CPU: 5.06x without, 3.11x with; ripgrep 5.56x and 4.09x (median of 12).

* **Threaded git grep gets 18% slower, in all six rounds.** Its threads meet more often at git's own lock: with 4 threads, futex waits that really block go from 25,000 to 53,000 in 12 runs, while everything else but `open` and memory calls falls from 249,000 to 90,000. Each such wait puts a CPU to sleep and wakes it again. Native git is also slower with threads (226 against 92 ms).
* **`PK_POLL=50` wins it back**: an idle CPU looks for work for 50 us before it sleeps. Three rounds: 193 to 207 ms, against 233 to 247 with gifts alone and 192 to 200 without gifts; ripgrep is not slower. CPU time of our kernel process did not grow (workers not counted). It is off by default: **not tested with many machines on one host**, where waiting awake could cost others.
* `web` gains 3% in our own time, within what one round can vary.
* `real --quick`, one round with gifts: fix 1.26x, app 1.19x, search 0.62x. Search repeated twice: 0.62x and 0.71x. **Why native is slower there is not examined**, so this is no claim to be faster than Linux.

Tested: 24 random runs of 40,000 steps print the same as Linux on tmpfs; `gift race` (overwrite, resize, shared mapping, descriptors, locks) with `PK_LAG` 0 and 100, also under `pk snap`; all `evil` tests. With revocation off (`PK_KEEPGIFT=1`) the random runs and three of the five races fail as they must; the lock and mapping races pass even then, so they do not test revocation. Postgres: transactions on all tables, `kill -9`, recovery, then equal sums and `bt_index_check` on all 167 indexes, on 1 and 4 CPUs and with `PK_LAG=100`: right each time. Recordings do not see these calls, so gifts are off with `NK_REPLAY`.

**Checked independently** by the benchmark session on its own machine, 1bb740d, three alternating rounds beside native, 4 CPUs, 36 of 36 sessions right (raw data: `results/gifts` on its branch):

| `tools`, against native | mean | grep | web | go |
|---|--:|--:|--:|--:|
| without gifts | 1.73x | 2.07x | 1.56x | 1.60x |
| with gifts | 1.54x | 1.61x | 1.50x | 1.51x |
| with gifts, `PK_POLL=50` | 1.52x | 1.53x | 1.50x | 1.54x |

**The gain is sure for grep, only likely for web and go**, where the rounds overlap. The mean misses the bar of 1.5x by a little. `PK_POLL=50` makes no difference beyond the noise in this set.

**Three rounds on my machine**, 1bb740d, 4 CPUs, order alternating, each beside its own native run; 96 of 96 sessions right. Ratio to native, median (the three rounds), and our own seconds:

| | without gifts | with gifts | seconds without | seconds with |
|---|--:|--:|--:|--:|
| `tools` grep | 2.16x (2.28, 2.16, 1.71) | 1.84x (1.67, 1.84, 2.00) | 4.1, 4.1, 4.1 | 4.5, 3.5, 4.2 |
| `tools` web | 1.56x (1.57, 1.56, 1.35) | 1.36x (1.28, 1.54, 1.36) | 40, 42, 38 | 56, 45, 48 |
| `tools` go | 1.88x (1.88, 1.90, 1.69) | 1.39x (1.39, 1.56, 1.36) | 45, 44, 40 | 49, 40, 44 |
| `real` fix | 1.16x (1.09, 1.16, 1.32) | 1.06x (1.06, 1.19, 0.91) | 42, 33, 36 | 32, 35, 35 |
| `real` long | 1.40x (1.36, 1.40, 1.62) | 1.36x (1.21, 1.48, 1.36) | 267, 205, 227 | 215, 219, 215 |
| `real` data | 1.29x (1.50, 1.25, 1.29) | 1.25x (1.25, 1.38, 1.00) | 1.2, 1.0, 0.9 | 1.0, 1.1, 0.9 |
| `real` app | 1.31x (1.37, 1.16, 1.31) | 1.12x (1.12, 1.23, 0.84) | 12.1, 8.9, 8.9 | 8.2, 8.6, 7.2 |
| `real` search | 0.75x (0.72, 0.75, 0.84) | 0.60x (0.62, 0.60, 0.58) | 72, 61, 66 | 51, 51, 57 |
| `real`, weighted mean | 1.17x (1.17, 1.17, 1.31) | 1.07x (1.07, 1.20, 0.95) | | |

**Read this with care: the ratios flatter gifts.** This machine changes speed by up to 1.5x, and native happened to be slower beside gifts in all three `tools` rounds (web 44, 29, 36 s against 26, 27, 28). In our own seconds web and go gain nothing.
Both ways of looking agree only for `real` **search** (no overlap: 51-57 against 61-72 s) and app. For grep my rounds are too noisy; the independent check above and the counted calls carry that claim. No session is shown to be slower with gifts. Why native is slower than we are in search is still not examined.

**What is left in a GNU grep search.** Stops per search, mean of 8 searches in one machine with one CPU, on 1bb740d (counts, not times; taken while the benchmark ran). "0": fewer than 125.

| | fcntl | close | fstat | openat | read | getdents64 | newfstatat | sum |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| `def render` in `django`, without gifts | 10,625 | 9,933 | 9,921 | 7,263 | 6,935 | 5,323 | 2,655 | 52,655 |
| with gifts | 5,312 | 2,721 | 0 | 7,263 | 0 | 0 | 2,655 | **17,951** |
| names of files in `tests`, without | 3,025 | 4,112 | 4,105 | 3,347 | 4,581 | 1,517 | 755 | 21,442 |
| with gifts | 1,512 | 842 | 0 | 3,347 | 156 | 0 | 755 | **6,612** |

Two thirds need no stop any more. In `django` the rest is `openat` (7,263, of them about 2,650 directories) and four calls for each directory: `newfstatat`, `fcntl(F_DUPFD_CLOEXEC)`, `fcntl(F_SETFD)` on the copy, and the `close` of one of the two.

The two prices explain the time: 79 ms native + 17,951 x 5.8 us + 34,704 x 1.7 us = 242 ms; measured 247 (3.1x). So, **calculated only**, one CPU, each line added to the ones above:

| next step | saves | then |
|---|--:|--:|
| a gift also covers the copy of its descriptor (`F_SETFD`, `close`) | 22 ms | 2.8x |
| the copy itself is made in the worker | 11 ms | 2.6x |
| `openat` without a stop | 30 ms | 2.3x |
| `newfstatat` without a stop | 11 ms | 2.1x |
| no signal: patched call sites, 0.2 us a call (assumed) | 79 ms | 1.1x |

No step alone reaches 2x for this search, and the signal costs more than any one kind of call. `openat` in the worker is the hard one: it must know the names in advance and take the lowest free number.

`pgbench`, transactions per second, median of five alternating rounds of 5 s on 1bb740d (range in brackets): **no difference with or without gifts**, as expected, since Postgres keeps its files open.

| | native | without gifts | with gifts |
|---|--:|--:|--:|
| read, 4 CPUs | 34,322 (25,017-38,227) | 19,625 (17,403-25,509) | 20,285 (18,806-24,013) |
| write, 4 CPUs | 12,851 (10,537-14,879) | 4,605 (4,368-5,277) | 4,537 (4,153-4,985) |
| read, 1 CPU | 13,448 (11,811-13,690) | 6,054 (3,207-6,342) | 6,056 (3,213-6,188) |
| write, 1 CPU | 3,853 (3,743-3,977) | 1,491 (967-1,584) | 1,535 (1,035-1,556) |

On one CPU three of our ten runs reached only about half, with gifts and without. Not explained; native never did.

**Copied descriptors, too** (after the calculation above). GNU grep makes a copy of every directory's descriptor and sets its flag; the worker now answers both. The later close of the copy still stops, because by then the lane holds another gift.
Seven rounds in shuffled order, same program file, median of the rounds; "best" compares the best rounds:

| 1 CPU, times native | native | no gifts | gifts | gifts and copies | stops |
|---|--:|--:|--:|--:|--:|
| grep over django | 79.5 ms | 5.27x | 3.21x | **2.88x** (best 2.86x) | 18,370 to 13,077 |
| grep over tests | 34.6 ms | 4.86x | 2.94x | **2.74x** (best 2.84x) | 6,957 to 5,479 |
| git status | 147.7 ms | 3.59x | 3.00x | 2.95x | no change |
| rg over django | 74.1 ms | 5.51x | 4.20x | 4.16x | no change |

On 4 CPUs grep goes from 3.35x to 2.80x and from 3.09x to 2.76x. For git status and rg the difference is noise: they make no such copies. (rg on 4 CPUs: 1.83x without gifts, 1.27x with them.)
Correctness: 54 random sequences of 20,000 calls give the same as natively on tmpfs, 30 of them on 1 and 4 CPUs; three threads copying at once: 60,000 copies, 0 wrong; the control that never takes the number back: over 48,000 wrong in each of three runs.
My first control did not fail: it dropped the rule "only with one thread", which I had taken for the protection. It is not; taking the offer back is.

#### What a hostile worker gains from a gift

From the interface; each line has a test in `guest/giftevil.c`, run with 1 and 4 CPUs and `PK_LAG` 0 and 100. All pass.

| question | answer | test, and what makes it fail |
|---|---|---|
| What can it **write**? | One word per lane, in the control page it could write before. The gift pages are mapped read-only, and every call that would change or fill them goes to our kernel, which refuses | `write`: 0 of 304 stores, no `mprotect`, `munmap`, `mmap`, `mremap`, `madvise`, `read` or `fstat` reaches them. With the pages mapped writable, 304 of 304 go through (control built by the security session, not repeated here) |
| What can it **read**? | The gift pages of all lanes of its own process: facts and up to 64 KB of files that this process opened for reading. They stay there after `close`, until the next gift of that lane. Wiped before another address space gets the worker (exit, `exec`) and when a process changes its ids, groups or capabilities | `read`: 200 rounds with a file only root may read; the opener finds it 200 times, after `setresuid`, in another process and after `exec` 0 times. Without the wipe: 200 each |
| What does **our kernel believe**? | From the word: a position under 2^40, close-on-exec, closed, copied (to the number we offered, if it is still free: 3,000 forged copies were ordinary copies); only for the descriptor of the gift, and only if it still names the same file. Never a length, an address, contents or a descriptor number. In a directory only a position where an entry of our own listing ends | `forge`: 3,000 forged positions act as `lseek`, forged closes as `close`, positions between entries as nothing. Believing any directory position: 3,000 errors |
| **Kept** after it was revoked? | Our kernel forgets the gift at that moment and no longer reads the word. The worker may go on answering from the old page, but that lies only to the guest's own process | `forge`: 3,000 revoked and 3,000 closed gifts put back, with position and close: nothing moved or closed. If our kernel went on believing: 3,000 errors |
| Harm to **others**? | A process that shares the open file (after `fork`) sees what `lseek` could do to it anyway | `storm`: random words in all lanes against a process that shares nothing: about 30,000 rounds, 0 wrong. **No control makes it fail**: the security session put in three faults and it stayed green, because it does not go through the fast path. Rely on `vfork` and `forge` instead |

**A defect found by the owner of the base, now fixed; these tests had missed it.** A child of `vfork` or `posix_spawn` shares the worker but has its own descriptors. A CPU went on from parent to child with the parent's gift, so the child's `close(3)` closed the parent's file and its `read(3)` read it: wrong results in ordinary programs (Go, Node, Python), 170,000 in 3 s. A gift now belongs to a CPU, a worker **and a process**. `vfork`: 0 bad, with `PK_LAG` 0 and 100. The security session then checked the fixed version (1b87042) with other ways of sharing (`CLONE_VM` alone, `CLONE_FILES` alone, a child that changes its ids and root): no contents crossed over (`arch/review/results/gate/native2.md` on its branch). **The benchmark numbers above were measured before the fix**, with right outputs.

Two things to know. A program that opens a small file and reads one line now has all of it in its memory; it could have read it. **`chroot` and `chmod` do not wipe**: what was opened before stays readable to that process, until the next gift there. A program that opens a secret, closes it and then runs hostile code *in the same process with the same ids* would have to clear its own memory on Linux, but could not clear ours.

### More calls than natively in tsc and Jest

* **`futex`: no fault, and no gain found.** 14 edge cases answer as on Linux, on 1 and 4 CPUs, and `EAGAIN` occurs. The extra calls are wakes that find nobody; at least 43% come after a real wake, before the woken thread runs (our slice is 2 ms).
  That the base showed no `EAGAIN` for tsc on one CPU is **not fully explained**: natively, pinned to one CPU too, 15,500 of 53,000 calls end so (benchmark session). The late turn of the woken thread is the likely reason, not shown.
  Ending the slice at once, or 200 us after a wake, saves a third of the futex calls in every one of three rounds, but **no time that can be shown**: tsc on one CPU 11.8, 12.8, 14.7 s without, 11.0, 14.4, 13.6 with; native 7.5, 8.6, 7.5. Not adopted.
* **`mremap`: fixed.** musl looks for the end of the stack page by page. We mapped 8 MB at once, Linux only what was used: 2,047 calls for each start of Node. Now they end after 132 KB, or as far down as the stack was used (test `stack`, wrong without the fix).
  `node -e 0`: about 97 to 85 ms in 10 of 12 alternating rounds of 20 (native 46 to 61); in the first two rounds on one CPU it was slower, 110 and 138 ms, not explained. `/proc/PID/maps` still shows the whole 8 MB.

### Calls without a signal: an experiment, off

A gift answered through the signal costs 1.7 us. If a jump stands before the `syscall`, no signal is needed. Only places in musl and glibc whose bytes are known get one (`jumpsites.py`, 937 places in three files).

One call, ns, one CPU, middle of 15, three runs, *measured*:

| | natively | stop | gift by signal | gift by jump |
|---|--:|--:|--:|--:|
| `fstat` | 344 to 367 | 6,000 to 6,800 | 1,620 to 2,830 | **60 to 68** |
| `lseek` | 261 to 275 | 6,100 to 7,000 | 1,600 to 2,800 | **34 to 53** |
| `pread`, 16 bytes | 378 to 393 | 6,200 to 6,800 | 1,620 to 2,410 | **48 to 83** |

Whole programs, middle of seven shuffled rounds, times native, *measured*:

| | CPUs | no gifts | gifts | gifts by jump |
|---|--:|--:|--:|--:|
| `grep` over Django | 1 / 4 | 7.13 / 5.58 | 2.86 / 3.08 | **2.00 / 2.05** |
| `grep` over its tests | 1 / 4 | 5.65 / 5.19 | 3.16 / 2.91 | **1.89 / 2.08** |
| `git status` | 1 / 4 | 3.66 / 3.90 | 3.23 / 3.01 | 3.03 / 2.86 |
| `rg` | 1 / 4 | 5.61 / 2.08 | 4.22 / 1.31 | 3.94 / **1.08** |

* **pgbench gains nothing**: five shuffled pairs each on 1 and 4 CPUs overlap completely. Its calls are on sockets, which no gift answers.
* The number of stops is the same with and without jumps. What is left in `grep` and `git status` is stops, mostly opening files.
* Right so far: 15 seeds of `gift random` on 1 and 4 CPUs equal to native with 230,000 calls through jumps; `gift race`, `vfork`, `giftevil` with and without lag; taking no gift back is found through jumps too. A signal after every single
  instruction of the way (4,268 places and states): never half a call; eight planted mistakes, all found.
* **Verdict: the gain for `grep` is real, a third of its time. It is not ready to be on:** a program that reads its own code sees the jump, and an encoded image does not hold the slots.

### Many small writes to a command's output

Found by the session with real projects: 500,000 writes of one byte took 8.9 s, in gVisor 3.5 s. Each write woke the client, which took the lock and fetched one byte. Now a client that has just looked is left alone for 1 ms.
*Measured* with `pk output`, one byte per write, 200,000 writes, middle of three:

| | before | now |
|---|--:|--:|
| one write, 1 / 4 CPUs | 19.9 / 19.8 us | **6.7 / 6.7 us** |
| pieces the client gets | 153,000 | 1,500 |
| prompt without newline, 100 us after other output, 3 busy programs beside it, 4 CPUs: middle / 95 of 100 / longest of 200 | 0.18 / 0.31 / 6.07 ms | 1.23 / 1.32 / 5.89 ms |
| the same with nothing beside it | 0.16 / 0.21 / 1.80 | 0.17 / 0.22 / 1.64 |
| `dd if=/dev/zero bs=1 count=500000`, which also reads each byte; three runs | 16.3 to 17.2 s | 7.1 to 7.7 s (native 0.6 to 1.1) |

Nothing is lost or in another order, on two descriptors and when the writer is killed (40 of 40); a client that drops one piece is noticed, and gathering for 100 ms fails the prompt test. 

**Then without a stop.** The worker now takes small writes to the client and to pipes itself and our kernel fetches them at the next stop or look; `/dev/zero` is read inside the worker too. *Measured*, same tests:

| | at first | gathered | without a stop |
|---|--:|--:|--:|
| one write to the client, 1 / 4 CPUs | 19.9 / 19.8 us | 6.8 / 6.7 | **1.7 / 1.7** |
| the same, one writer among 30 other threads | not measured | 12.5 / 10.3 | **3.2 / 2.1** |
| `dd` of 500,000 single bytes, three runs | 16.3 to 17.2 s | 7.1 to 7.7 | **2.1** (gVisor 3.5 as reported by the other session, native 0.6 to 1.1) |
| `dd bs=1`, 300,000 bytes through a pipe, 1 / 4 CPUs, middle of five | | 2.9 / 3.8 s | 1.5 / 2.5 (native 0.43 / 0.35) |
| `echo` in a shell loop, 100,000 lines into a pipe, 1 / 4 CPUs | | 1.6 / 1.5 s | 0.8 / 1.1 (native 0.46 / 0.82) |
| 300 short pipelines, question and answer between two processes, pgbench | | | no difference that can be shown |

Prompts stay as fast (95 of 100 within 1.34 ms beside busy programs, 4 CPUs). Right so far: 25 seeds of random pipe calls, on 1 and 4 CPUs, equal to Linux and, near full pipes, equal to the kernel without offers; seven races with and without
lag; 3,000 forged counts; output of 80 commands that were killed or crashed by another thread; the quick suite, 72 of 73 (the one is the control that does not fail here). Taking no offer back is found by four of these tests.
Not run: Maven itself. Two old differences from Linux seen on the way are repaired: `F_GETFL` showed `O_LARGEFILE` for pipes and sockets, and a write to a pipe from a half-mapped buffer wrote bytes where Linux writes whole pages or
nothing (`guest/flags.c`: 16 kinds of descriptors and 42 writes, equal to Linux).

**`search` is faster than native because of the copies, not the disk.** The harness already keeps the native tree in memory (`/dev/shm`, with an overlay). Of 82 s natively, about 54 s are checkpoints (0.7 s each), rewinds (0.9 s) and
branches, made by copying directories; with us they take a millisecond or less. The test runs inside are **1.5 times slower** than native (0.90 against 0.60 s, middle of 66). So it says nothing about running programs. *Measured*, three rounds.

### On the train (base of `f0463a5`)

The branch stands on the train's base now, in three steps after the merge: copies of a descriptor, output gathered, small writes without a stop. The jump experiment is not in it (last in `5c5af23`). All *measured*, 4 CPUs unless said:

| | train | + gathered | + without a stop |
|---|--:|--:|--:|
| one-byte write to the client, 1 / 4 CPUs | not run | 7.9 / 8.0 us | 2.0 / 1.8 us |
| Postgres, reads and writes per second, middle of 14 rounds | 19,308 / 4,222 | not run in these rounds | 18,644 / 4,259 |
| `git status` and `grep` over Django in one run, middle of 3 | 724 ms | 713 ms | 670 ms |

Single Postgres runs scatter by about 20% to either side, so the 4% for reads is no finding, nor is it excluded. The last row scatters as much.

The port brought two faults, both ours, both found before anybody else ran it:

* **A process whose seccomp filter forbids `write` could write through an offer.** The train has filters, the old base had none. 186 to 190 of 200 processes did it; now none does, nor with a filter set by another thread (`gate`). An inotify watcher stops offers, too.
* **The worker took nothing at all, and 143 tests passed.** The limit for guest addresses was set too low (2^46; it is 0x700000000000), so every buffer on a stack was refused: right, but as slow as before. The build compares the two numbers now, and `pk output` counts stops.

Whole `test.sh`: 150 pass, 2 fail. Both are controls that ought to find something and find nothing on this machine, with the bare train just the same ("free memory is kept", "no limit on rounds"). Not run for want of Docker: pytest, OpenSSL's numbers, forks of Postgres.
The two steps before the last were built and tried with `pk output` (gathering) or not on their own (copies); the whole suite ran only on the last.

### Go on several CPUs: where the time goes

`go build cmd/gofmt` with an empty cache, Go 1.27.5, base c8b0df5, alternating with native in a chroot with `/tmp` in memory. *Measured*, middle of three, seconds; single runs scatter by 20% and more:

| | native | ours | factor |
|---|--:|--:|--:|
| 1 CPU | 20.7 | 24.9 | 1.20 |
| 4 CPUs | 7.6 | 10.2 | 1.34 |

CPU seconds on 4 CPUs, best of three runs: natively 19.2 for programs and 2.5 in the host's kernel, with us 24.5 and 6.6. By our own clocks, summed over the four CPUs (these overlap: faults are part of the time under the lock):

| what | s |
|---|--:|
| waiting for the kernel's lock (66,000 of 288,000 sections) | 2.4 |
| holding it | 2.7 |
| of this: page faults, 88,000 | 1.7 |
| changing mappings in the workers, 142,000 commands | 2.5 |

So no single thing explains the factor; the lock can give back a quarter of it at most.

**Lost idea: clear new pages before taking the lock** (`mote/arch/native/ready-c8b0df5.patch`, switch `PK_READY`). Each CPU's thread keeps up to 48 cleared pages. Six alternating rounds, middle: waiting for the lock 2.7 to 1.6 s, holding it 2.8 to 2.0,
and the build takes 11.6 against 11.8 s, which cannot be told from the scatter. Not taken in. It may be worth another look with more than four CPUs, which I cannot test here.
30% of the calls are `rt_sigaction` and `fcntl` (26,600 each); at about 6 us they are 0.3 of the 9 extra CPU seconds (*calculated*), so they are no way out either.

### Memory of ended processes

A second reviewer saw 45 MB in the control and command pages of an idle Postgres server. The cause: a place gave its pages back only when it was **used again**, so a server kept those of its busiest moment, about 77 KB for each place (*measured*: 200 ended programs
left 15.4 MB; 39 MB of control pages alone are then some 630 places, *calculated*). Now a thread wipes a place about 10 ms after its process has gone: 0 KB left. The wipe before the next use stays. `PK_LATEWIPE=1` is the control in `pk estate`.
Price for 1,500 short programs, 8 alternating rounds, middle: 2.55 against 2.56 s on one CPU, 2.59 against 2.62 on four: not to be told from the scatter.

### What is left of grep's factor: opening files (estimate)

`grep` over Django opens 4,598 files and 2,656 directories. With gifts it still stops about 13,000 times: 7,263 `openat`, 2,730 `close`, 2,655 `newfstatat`. Divided by the stops, the time above native is 6.6 us for each, so there is nothing else to win.
All *calculated*, one CPU, from 80 ms natively, 234 ms with gifts, 166 ms with jumps; an answered open is taken as 0.7 us of work plus 1.7 us if a signal is needed:

| answered inside the worker | with signals | with jumps |
|---|--:|--:|
| nothing more (measured) | 2.9x | 2.1x |
| `openat` of small files, given together with their directory | 2.7x | 1.7x |
| the directories, too: their `openat`, `newfstatat`, `close` | 2.3x | 1.2x |

* 88% of the files have at most 16 KB, 99% at most 64 KB; 2,642 of 2,656 directories hold at most 256 KB, on average 12 KB. So contents could be given by the directory.
* **It is not worth it with signals.** An open changes the descriptor table, so every such answer needs a number, a file that exists only in the worker's word until the next stop, and an order between several of them: the hardest gift so far, for 0.2x.
* I first proposed **names** instead: a directory with the `stat` of its entries answers `lstat` and opens of names that are not there. The count below speaks against it, and one of my reasons was wrong: of the 8,170 `open` of `git status` only 1,602 fail.

### Names: counted, not built

The bar was 25% of the calls for two kinds of tools. Counted from a native trace with full paths (`mote/arch/base/namecount.py`), as a share of the stops that are left with us today (*measured*, one CPU). "Listed": the process had listed the directory itself.
"Looked up": it had asked for some name in it before; this supposes that our kernel then hands over the whole directory, that this costs nothing, and that nothing in it changes, so it is an **upper bound**. The gain is *calculated* with 4.3 us for each stop that becomes an answer by signal.

| | stops | listed | looked up | share | gain at most | of our time |
|---|--:|--:|--:|--:|--:|--:|
| `git status` | 32,133 | 1,588 | 8,759 | 27% | 38 ms | 6% |
| `git diff` | 10,790 | 0 | 7,130 | 66% | 31 ms | 22% |
| `git grep` | 18,353 | 0 | 7,082 | 39% | 30 ms | 9% |
| `npm ci`, 244 packages, no network | 166,334 | 5,963 | 20,554 | 12% | 88 ms | 1.5% |
| `npm ls --all` | 25,314 | 253 | 5,872 | 23% | 25 ms | 1.7% |
| `tsc --version`, `eslint` on one file | 15,349 | 0 | 2,325 | 15% | 10 ms | 1.0% |
| `pip install` of Django, Flask, requests from files | 117,528 | 1,528 | 16,844 | 14% | 72 ms | 1.2% |
| `pip list` | 8,798 | 910 | 1,414 | 16% | 6 ms | 0.9% |
| Python imports Django | 10,327 | 1,228 | 1,802 | 17% | 8 ms | 1.0% |

The first count of plain searches was missing here: **ripgrep on one CPU** has 37% (9,839 of 26,336), because it asks for six names that are not there in each directory (`.git`, `.jj`, `.ignore` …). With four CPUs it walks in another way and has none.
"Looked up" is generous, too: it keeps every directory. If only the **last** directory is at hand, `git status` falls from 8,759 to 56, `git diff` from 7,130 to 36, `git grep` from 7,082 to 4,514 and `npm ls` from 5,872 to 1,937; ripgrep on one CPU keeps its number.

**Only git passes the bar on every number of CPUs, and only if many directories are kept, so names are not built.** For directories that a program has listed itself, the cheap form, hardly anything is left (1,588 of 32,133 for `git status`). Package managers would gain 2% at the very best.


### Several machines at once

One kernel process now runs machines on several threads, each with its own processor, engine and watchdog. The same Python job with 60 forks, all answers right, two to three runs:
one machine 1.4 s; 2 on 2 threads 1.6 s; 4 on 4 threads 1.8 and 2.3 s; 8 on 4 processors 4.9 s (one run). Two traps: a process set to die with its parent dies with the parent **thread**, and confined processes must move to the
processor of the kernel thread that uses them (without that, 4 took 10.6 s).

### Pages changed between two states

`Machine::changed_since(old)` lists them for all address spaces and files (shared memory is a file). It compares page trees, so the time follows the change. In one machine with Postgres, Python, git and Django; one run, list time is the middle of nine:

| step | pages | time |
|---|--:|--:|
| `python3 -c`, edit of a file | 0, 1 | under 0.001 ms |
| `git status` | 19 | 0.014 |
| one Django test module | 42 | 0.033 |
| `git commit` | 440 | 0.31 |
| `SELECT 1` on a new connection | 866 | 0.044 |
| update of 1,000 rows (with new table) / migration | 2,754 / 2,599 | 0.17 / 0.13 |
| start of Postgres | 4,378 | 0.32 |

After each step, the old state plus the listed pages was compared with every page of the new one: 10 of 10 equal. 5 to 45 % of the pages of a step are empty or gone, so they need not be stored.

### Headless Chromium

Version of the container's Playwright, `--no-sandbox --disable-gpu`, one local page with a script.

* **It runs.** The page's text is right, and the screenshot equals the native one byte for byte. 57 processes and threads.
* It needed two repairs, both real bugs: `exec` must clear the last page of a file to its end, and the link count of `/proc/PID/task` must follow the threads.
* 1.0 to 1.3 s (five runs, one CPU), natively 0.22 to 0.39 s (five runs, two CPUs).
* **25,600 of 46,000 calls are `clock_gettime`**, which natively stays in the process. A vDSO for amd64 would save about 0.15 s (*calculated*). The Chromium session builds one.
* Missing, but it goes on without them: `inotify`, netlink sockets, `rseq`, `clone3`, `pkey_alloc`, `name_to_handle_at`, Landlock. Its own sandbox was not tried: as root it refuses to start with it.
* 900 futex wakes and 450 waits: too few to answer inside the process.

### Two places to swap

How a confined thread stops (`src/enter.rs`, `stub/enter.h`) and who makes host calls for it (`src/calls.rs`, `stub/calls.h`) are one small file each, for the wall of `arch-sameisa.md`. All refused calls are refused as before.

### Searching: the budget

`grep -IrnE`, `rg -n` and `git grep -n` for `def render` in Django, on the train's 1021c45 with faults' patch (9eed568), 16 runs each in one machine so that starting the machine does not count, middle of five alternating rounds, ms for one search. *Measured*:

| | native, 1 CPU | ours | factor | native, 4 CPUs | ours | factor |
|---|--:|--:|--:|--:|--:|--:|
| grep | 84 | 254 | 3.0 | 74 | 238 | 3.2 |
| ripgrep | 74 | 348 | 4.7 | 67 | 91 | 1.36 |
| git grep | 98 | 274 | 2.8 | 281 | 258 | 0.92 |

The 1.8x of the benchmark is for whole commands and its own mix; this is the searching alone. Native `git grep` is three times slower with four CPUs than with one: its threads queue at git's own lock.

Where the difference goes on one CPU, for one search. Counts are *measured*; the times are *calculated* from prices measured with `callcost` (answer by signal 1.7 against 0.3 us natively; a stop with `getppid` 6.8 against 0.25), and the last line is what is left over:

| | grep | ripgrep | git grep |
|---|--:|--:|--:|
| difference, ms | 170 | 274 | 176 |
| calls answered in the worker, each 1.4 us dearer | 39,700: **56** | 22,300: 31 | 17,000: 24 |
| stops, each 6.5 us dearer | 12,881: **84** | 26,336: **173** | 18,028: **118** |
| page faults and mappings | 2 | 3 | 7 |
| left: opening files is more work for us than for Linux, copying of contents, caches | 28 | 67 | 27 |

* **Stops by call**: grep 7,263 `openat`, 2,713 `close`, 2,655 `newfstatat`; ripgrep 14,761 `stat`, 6,364 `open`, 2,483 `close`, 2,468 `getdents64`; `git grep` 10,349 `open`, 7,066 `lstat`.
* **The lock and wake-ups** do not count on one CPU. On four: ripgrep waits 27 ms for the lock, summed over four CPUs, with 35 wake-ups; `git grep` 139 ms with 24,384 `futex` and 3,258 wake-ups, and is not slower than native all the same.
* **Our kernel's own work** is flat: 40 to 79 ms under the lock, about 3 us for each stop, and no function has more than 3.4% of the samples.

What would win at least 10% of a tool's time, on one CPU, *calculated* and as upper bounds:

| | grep | ripgrep | git grep | verdict |
|---|--:|--:|--:|---|
| no signal for answered calls (jumps) | 22% | 9% | 9% | stays off: a program that reads its own code sees them |
| opening files in the worker | 13% | 9% | 19% | the hardest gift: descriptors that only the worker knows |
| names, many directories | 5% | 14% | 13% | see above |
| names, the last directory only | 1% | 14% | 8% | see above |
| a second gift at a time, so that `close` of directories is answered | 5% | 4% | 0 | below the bar |

None of these is worth its risk now. What the table did not have is the price of the stop itself:

### Calls on names without a signal

Until now a call raised `SIGSYS` in the worker, and the handler made a second call, which became the message to our kernel. For calls whose answer is only a number the first call can be the message itself, and the reply its result.
Alone (`mote/arch/native/direct/direct.c`) a stop costs 2.75 instead of 4.85 us (*measured*).

* **Which calls**: `open`, `openat`, `stat`, `lstat`, `newfstatat`, `statx`, `access`, `faccessat`, `faccessat2`, `readlink`, `readlinkat`. Not `read`, `close` and others that the worker often answers itself.
* **Registers**: the message has the number, the arguments and the address. If the thread goes on at once, nothing else is needed. If it is switched, gets a signal or must wait, `SIGURG` takes the call back, and the handler has all registers, as before the call. In the searches that happened 2 to 9 times in 180,000 to 380,000 such calls.
* **If a signal takes the call back after our kernel carried it out**, the result is put into the registers that come then; the call is not made twice.
* **Safety**: a lane's last filter now lets these 11 numbers pass, from any address, and only its first filter turns them into messages. Both are made from one list (`DIRECT` in `stub/abi.h`). If the first one missed a number, the host would carry out that call. **This needs a review before anyone takes it in.**
* Switch: `NK_DIRECT=0`. Control: `PK_PARTREGS=1` (registers not fetched) crashes the test.

Same binary, switch off and on in turn, medians, time for one search or one whole command. *Measured* on 1021c45 with faults' patch, 12 rounds, the last three rows 8. The last column is the median of the ratios of the pairs, not the ratio of the medians:

| | CPUs | signal, ms | direct, ms | ratio (range) |
|---|--:|--:|--:|--:|
| grep | 1 | 267 | 251 | 0.92 (0.85 to 1.01) |
| ripgrep | 1 | 384 | 329 | 0.88 (0.74 to 0.96) |
| ripgrep | 4 | 93 | 82 | 0.89 (0.80 to 1.05) |
| git grep | 1 | 306 | 273 | 0.84 (0.80 to 0.94) |
| git grep | 4 | 269 | 247 | 0.92 (0.66 to 1.07) |
| `git status` | 1 | 568 | 510 | 0.89 (0.79 to 1.08) |
| Python imports Django | 1 | 651 | 617 | 0.99 (0.77 to 1.22), no difference shown |
| `npm ls` | 1 | 1,191 | 1,186 | 1.01 (0.89 to 1.16), no difference shown |
| `npm ci` | 4 | 6,270 | 6,563 | 1.00 (0.87 to 1.18), no difference shown |

**Tests.** `guest/direct.c` checks every register a call must keep, on 1 and 4 CPUs, under a timer signal and with four threads; opens that wait or are interrupted; a program's own filter; and 200 programs killed in such calls. A path that only the host has is not found by any of the 11 calls.
The whole suite, first version: three controls found nothing (two because the root lacked programs, see below). The third (old translations after a fork) depends on luck: in repeats it found nothing in 2 of 7 runs without this change and in 1 of 7 with it. Other failures of that run came from my test root, which lacked programs, and from a loop variable in my own lines of `test.sh`; those tests were repeated and pass, the conformance programs with the switch on and off.
The full run in one go is below ("On the one kernel").

#### For the review

**The filters of a lane, before and after.** The helper's filter, the first process and all other settings are unchanged.

| Filter | Line | Before | Now |
|---|---|---|---|
| first (makes messages) | number is `NR_STOP` | message | the same |
| | | second test of the same number, without effect | gone |
| | number is one of the 11 | passes (the last filter traps it) | **message** |
| | anything else | passes | the same |
| last | not the 64-bit entry | trap | the same, still the first test |
| | number is `NR_STOP` | passes only from the instruction in `stop` | the same |
| | number is one of the 11 | trap | **passes, from any address** |
| | `rt_sigreturn` | passes only from the instruction in `restorer` | the same |
| | anything else | trap | the same |

The host takes the strictest answer of all filters: trap before message before pass. So the 11 numbers through the 32-bit entry still trap, and through the 64-bit entry they are always messages. Our kernel never sends the flag that would let the host go on with a call (`resume` always sends 0).
The filters are installed in the order first, last; between them the lane runs only our code, which makes none of the 11 calls. If our kernel process is gone, the host answers `ENOSYS`, and the worker dies with its parent.
Also changed: `SIGURG` has `SA_RESTART`. Without it a call taken back returns `EINTR` and its number is lost.

**What our kernel takes from where.**

* From the message, for these calls: number, six arguments, address. The host kernel fills it in from the thread's registers and copies it to us once; no thread of the guest can change it. Before, these words came from the frame in the control page, which every thread of the guest can write. The three wake-up facts of the frame (signal, code, fault) are constants here.
* From the frame, only when all registers are fetched: everything but result and address, which stay in our memory. The guest can spoil its own registers with it, as before.
* **The address in the message is no longer checked** against our own `stop` for these 11 numbers. Nothing is concluded from it: it becomes the guest's program counter.
* **Memory behind the arguments** is as open to other threads as before, whichever way the call comes. Names are copied once, and only the copy is looked at (`get_str`: "copy first, then look"). `statx`, `stat` and `readlink` only write to the guest.
* **`Lane::frame()`** had the sum that wraps, here too; the fix of 7ff46c4 is in the patch. The new code adds no sums with words of the guest.

**If the reply comes too late.**

| Case | What happens |
|---|---|
| a signal of ours took the call back while we carried it out | the reply fails with `ENOENT`; the next stop is the handler's, its registers get the result and the address after the call. The call is not made twice. Seen 2 times on 1 CPU and 28 on 4 in one run of the test |
| a signal takes it back before we have received it | receiving fails with `ENOENT`; if the listener is not hung up, we wait on, and the handler stops. Nothing was carried out |
| the worker was killed | the reply fails, receiving finds the listener hung up, the guest's process ends with `SIGKILL`, as before |
| the worker dies while registers are fetched | all registers become 0, so the thread cannot go on with half of them; then as above |
| an old number | numbers of messages only count up within a listener, so an old one never means a new call |
| the thread was ended by another one | the lane is freed from the call before anyone else gets it, also if nobody needs the registers |

**A program's own filter** is asked by our kernel with the number, the arguments and the address of the message, as before. The test has a filter that answers `stat` with an error; every other kind of answer is tested below.
**ptrace**: our kernel refuses it altogether (`EPERM`), so step 1 cannot meet this. **When ptrace comes**, a stop at a call needs all registers: it must call `whole()` first. A program that steps through itself with the trap flag gets its traps and the right result.
**Snapshots**: a machine is only copied when no thread is on a CPU, and taking one off fetches its registers. 100 snapshots during `direct`: all copies unchanged, those run to their end right. Stopping all took longer; measured and repaired below.

**After the first version**: the check in `frame()`, a counter (`late`), the stepping test and the snapshot test. After them `direct`, all snapshot tests and the build were repeated, not the rest of the suite.

Patch: `mote/arch/native/direct/direct.patch`, on 1021c45 after `faults.patch` (9eed568).

#### On the one kernel: moved to `mote/crates`

`mote/arch/native/direct/crates.patch` on b706324, also applies to 0180b9c. The tests are in `crates-tests.patch`, what `pk` needs to build on the crates in `crates-pk.patch`. Nothing in `mote/crates` is changed on this branch. All numbers here are *measured* on b706324, plain against patched, alternating, unless marked.

**New since the first version, for the review:**

1. **A lane that waits for us is no longer stopped by a signal** (`Stub::state`). `run` marks a lane as running; whoever wants it to stop and finds it waiting leaves a mark, and `run` does not let it go. Both write first and look then, on the same word, so one of them sees the other. The mark goes away under the kernel lock, when that CPU looks at what the others wanted. Off: `NK_MARKS=0`.
2. **When a machine is to stop, a CPU fetches missing registers before it takes the lock** (`fetch_early`), not one after the other under it. Off: `NK_EARLY=0`.
3. **An instruction without effect at the front of the lanes' and the listener's filters** (`QUICK`). See "starting", below.
4. `no_direct` is at offset 152 of `struct ctl`: 144 belongs to the gathering of output.
5. **A mistake of mine, found by the full run**: when the host refused to start a process, `is_direct()` reached into an empty list and our kernel panicked, 7 of 10 runs of `PK_FILES=0 pk crowd`. Now 0 of 10. The old base has the same test, but on the crates it had tested nothing (see below).
6. A consequence that stays: if something outside kills a worker while its thread waits in a direct call, the guest's process ends with `SIGKILL`. By signal, its registers were with us and it could start again elsewhere.

**A program's own filters** (`guest/ownfilter.c`, 320 lines, the same as on Linux with 1 and 4 CPUs, switch on and off): each of the 11 calls with `ERRNO` (5, 0, 65535), `TRAP`, `TRACE`, `KILL_THREAD`, `KILL_PROCESS`, `LOG`; what the `SIGSYS` handler sees (number, address, arguments, the kept registers, a result it sets itself); `SIGSYS` blocked and ignored; filters that look at address and arguments; several filters; `KILL_THREAD` in one thread of two; and a filter that another thread puts on all with `TSYNC` while four threads make such calls, 60 programs: afterwards no call gets through. The same with a deadly filter: 60 of 60 end.

**Who gets which call** (`who_gets_which_call` in `crates/cpu/src/native.rs`): numbers 0 to 600, the same with the x32 bit, and some at the edges, from guest memory (`syscall` and `int 0x80`), from all 54 places in our own code where a call can be made, and from the helper. The result is `stub/filter.txt`; the test fails if anything differs, and that is what a proof of the filters has to come to.

| From | Message | Host | Everything else |
|---|---|---|---|
| guest, `syscall` | the 11 | 335, 336 | signal |
| guest, `int 0x80` | none | none | signal |
| our code, `stop` | the 11 and `NR_STOP` | 335, 336 | signal |
| our code, `restorer` | the 11 | 15 (`rt_sigreturn`), 335, 336 | signal |
| our code, any other place | the 11 | 335, 336 | signal |
| helper, without arguments | its two | `mprotect`, `munmap`, 336 | death |

335 and 336 (`uretprobe`, `uprobe`) are not ours to decide: this Linux (6.18) asks no filter for them, also without our worker. From anywhere but the page it makes for its own probes they end in `SIGILL` and `ENXIO`. **A proof that says "no other call reaches the host" has to name these two.** Controls: the test fails with the list switched off, and with one number missing in the first filter it shows that number under "host".

**Stopping a machine.** The difference was real. 4 CPUs, 300 stops per round, 5 alternating rounds, median of the rounds, us:

| Guest | | before | first version | now |
|---|---|--:|--:|--:|
| 8 threads that only ask for names | p50 | 62 | 247 | 108 |
| | p99 | 1,234 | 2,128 | 1,701 |
| `direct` (names, signals, children) | p50 | 75 | 130 | 78 |
| 60 threads, few calls (`mt`) | p50 | 116 | 138 | 91 |

"First version" is from another round than the other two; there the switch off gave 82, 70 and 120. A later round on the finished patch: 82 → 166 and 144 → 105. So a program that does nothing else stops in about twice the time, ordinary ones a little faster than before. p99 varies too much to say more.

**Starting a confined process** had become slower, and nobody had seen it: 688 → 1,095 us (4 lanes). A program that opens a user namespace 1,200 times took 13% longer (21 of 24 pairs). When a filter is installed, Linux runs it once for each of about 900 call numbers, to remember which are always allowed. It gives up at the first load of anything but number and architecture, so such a load now comes first. A start takes **487 us, less than before this change**, and that program is level again (0.98). The table above is the same with and without it.

**Speed**, 10 alternating pairs, median of the ratios:

| | CPUs | before | after | ratio (range) |
|---|--:|--:|--:|--:|
| grep, one search, ms | 1 | 227 | 199 | 0.88 (0.82 to 0.95) |
| ripgrep | 1 | 316 | 272 | 0.87 (0.82 to 0.98) |
| ripgrep | 4 | 90 | 79 | 0.93 (0.72 to 0.98) |
| git grep | 1 | 278 | 238 | 0.86 (0.79 to 0.90) |
| git grep | 4 | 236 | 239 | 0.98 (0.85 to 1.21), no difference shown |
| `git status` | 1 | 495 | 460 | 0.92 (0.80 to 1.03) |
| `make -j4` | 4 | 2,528 | 2,226 | 0.96 (0.73 to 1.09), no difference shown |
| Postgres, reading, us per transaction | 4 | 71 | 67 | 0.96 (0.75 to 1.18), no difference shown |
| pytest, `npm ci`, `npm ls`, Django import | 1, 4 | | | 1.01, 0.99, 0.98, 1.01, no difference shown |

**What a call costs now**, 1 CPU, best of 15 × 2,000, median of 7 runs, ns:

| | Linux | signal | direct |
|---|--:|--:|--:|
| `stat` | 584 | 6,434 | 4,457 |
| `stat`, missing | 452 | 6,816 | 4,734 |
| `access` | 500 | 6,295 | 4,228 |
| `readlink` | 1,162 | 7,168 | 5,070 |
| open and close | 1,113 | 9,084 | 6,832 |
| `getpgid`, `futex` that wakes nobody, `fcntl` | 250 to 280 | 5,900 to 6,200 | the same, not direct |

**Which others could go this way.** Direct saves about 2.0 us. A call that then waits needs all its registers and costs more than by signal. *Calculated* upper bounds: calls by signal × 2.0 us, all on one CPU, over the time of the command:

| Call | Where it is frequent | At most |
|---|---|--:|
| `futex`, waking only | git grep on 4 CPUs (16 searches): 244,550 of 436,261 are waking; `npm ci`: 133,437 of 248,962 | 11%, 5%; by the time of all 4 CPUs a quarter of that |
| `sendto`, `recvfrom` | Postgres: 631,609 in 9.4 s | 13%; by the time of all 4 CPUs 3% |
| `mmap`, `munmap` | `git status`: 6,657 | 3% |
| `close` | grep: 48,860 in 3.9 s | 2.5% |
| `lseek` | pip: 15,413 in 5.9 s | 0.5% |

`futex` is the only one I would try: the filter can look at the operation and let only waking calls through. The memory word stays the guest's, as today. Not built. The others are not worth new rights in the filter.

**Controls that found nothing:**

| Control | Why | Now |
|---|---|---|
| free memory is kept | my small root had no `seq` or `dd`: no files were made, so test and control looked at nothing | with a complete root it bites every time (4 of 4); without the files the test says "not enough samples" |
| no limit on rounds under the lock | the small root had no `mkfifo`; and **on the crates the switch `PK_HERD` was lost, so the test had no herd even with it** | switch put back; bites 3 of 3; without a herd (less than half a CPU busy) "not enough samples" |
| old translations after a fork | luck | new program `readfork`, which goes straight for the mistake: 200 of 200 children in 6 of 6 runs, 0 without the switch. `reads` stays as a test |
| our kernel panics when it has no files left | found now: the crates are told the file limit by their caller, and `pk` did not. All three `crowd` tests ran far below any limit | `pk` tells it; bites |

**Tests that passed only on repeating**, and what was missing: `behind` (2 tests and its control): the program itself; "as on Linux: …" (all 35): the folder `/own`; "the same with a signal" (2): my loop variable. With a complete root (gcc:14, python:3.13 and postgres:17 from the registry, a stand-in for `docker` that only knows these folders) `guest/setup.sh` runs without error.

**The full run in one go** (`test.sh`, all parts, with the fork tests and Ubuntu's Postgres 16): **236 pass, none fails, 2 say "not enough samples"**: snapshots of `replace` with a lag of 100 us. Both do the same without the patch: with the delay the original starts 3 or 4 processes where the test wants more; its copies start 20 to 22. Two full runs before this one found the panic above, the missing file limit in `pk`, a root whose `/tmp` was closed to others (my unpacking), and a count of mounts that is one lower on the joined kernel (1,020).
The crates' own tests: engine (native) 5 pass; server (native) 73 pass and 1 fails, `a_store_that_would_not_store_is_refused`, also without the patch; kernel and engine with the JIT all pass.

**Not tested**: other processors and older hosts; more than 4 CPUs.

#### On the joined kernel of 0c29ffc

`mote/arch/native/direct/joined.patch`, crates and tests in one, on 0c29ffc (25 December, with the workers' second lock and places as a type). **This is the one to review and to take**; `crates.patch` is the state that the numbers above belong to. *Measured*, plain 0c29ffc against patched, alternating:

| | CPUs | before | after | ratio (range) |
|---|--:|--:|--:|--:|
| grep, one search, ms | 1 | 224 | 203 | 0.91 (0.88 to 0.95) |
| ripgrep | 1 | 299 | 257 | 0.87 (0.83 to 0.89) |
| ripgrep | 4 | 72 | 66 | 0.91 (0.88 to 0.97) |
| git grep | 1 | 242 | 201 | 0.83 (0.80 to 0.88) |
| `git status` | 1 | 445 | 418 | 0.94 (0.83 to 1.04) |
| pytest | 4 | 2,188 | 2,138 | 1.03 (0.94 to 1.09), slower in 6 of 8 pairs, faster in the medians: not decided |
| `npm ci` | 4 | 4,447 | 4,402 | 1.00 (0.91 to 1.03) |

Stopping all, p50: 60 → 118 us with 8 threads that only ask for names (p99 1,203 → 2,344), 116 → 97 with `mt` (p99 1,208 → 1,274). Starting a process: 450 to 546 us in three runs.

**Tests**: full run in one go 247 pass, 2 "not enough samples" as above, 1 failed: machines without a known file limit (`PK_FILES=0`), without any output. Its limit is 40 s; by itself it takes 18 to 33 s and ended well in 12 of 12 runs, 6 with and 6 without the patch. So I take it for the time limit, which is now 100 s; I did not see the failure again, nor prove its cause. After the last changes the parts `machines` and `control` were repeated, not the whole. `who_gets_which_call` gives the same table with the second lock. Engine 14 of 14; server all but `a_store_that_would_not_store_is_refused`; with the JIT all.

**From the same-instruction session.** Taken over, all as on Linux:

| Test | What it looks at | Result | Control |
|---|---|---|---|
| `stale` | code that other threads write, move and remap | 0 of 2.5 million calls ran old code, with and without delays | new, `PK_HASTE=1` (a thread goes on before its mappings have changed): bites 4 of 4, by old code or a crash |
| `fault` | registers and addresses that a handler sees | 99 lines the same, 1 and 4 CPUs | none here |
| `jit` | random code made at run time in several threads | 30 of 30 seeds | none; `PK_HASTE` does not disturb it |
| `view` | the wall's second view of a page | not taken: we have no such view, so it cannot fail | |

The other three ideas:

| Idea | Gain | Effort | Opens a hole? |
|---|---|---|---|
| deadlines that count only guest time | half of it is there: no deadline runs while a lane waits for us. But a lane that the host does not schedule for about 300 signals, 0.3 s or more, may be ended although it is innocent. With 100 busy programs beside a guest on 4 CPUs nothing was ended (one run to the end, 25 times slower; more load gave no result) | small: ask for the process's CPU time only before ending it | yes, without a second, longer limit: a guest that neither runs nor returns would hold up every stop. **Worth it, with that limit** |
| counted signals | none: our handler blocks all signals but two, which only faults raise, and the same signal waits at most once. A lane that waits for us now gets none at all | | no |
| learned pages shared between processes | none now: we change no code of the guest, so there is nothing to learn about it. Needed only if jumps instead of signals come back | large | the shared knowledge would be a new way between processes of a machine |

## Repeat it

`./mk.sh`, then `cd build && cargo build --release`. `nk agent [FILTER]`, `nk pg -p 3`, `nk rewind HELD_MB,WRITTEN_MB,TIMES`, `nk rewind bytes`, `nk rewind asleep100`, `nk changes ROOT`, `nk many THREADS`; `-c` picks the CPU.
`NK_POOL=0` switches the pool off. `-p`: 0 nothing prepared, 1 children start with their parent's mappings, 2 learned writes, 3 spares. `NK_REPLAY=1 NK_BLIND=1 NK_WALL=...` for replay. `micro/dock.c` is the container's filter, `micro/refused.c` the refused requests.
