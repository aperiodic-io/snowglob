# One kernel: how the common base moves onto mote/crates

Status: **merged on 25 December 2026** (9fde091, on the main branch as 13b81c7); steps 1 to 3 done, `arch/base` is frozen. This page is the plan as it was. Approved by the coordinating session and agreed with the engine session; both sets of changes are in the text.

**Today the same kernel exists twice:** `mote/crates` (server, JIT, and an older base behind the feature `native`) and `mote/arch/base` (crates of ae06422 with `kernel.patch`, `src/`, `stub/`).
Changed lines against ae06422, additions and removals:

| crate | base (train, with conformance) | main | engine branch |
|---|---|---|---|
| kernel | 3,019 | 856 | 1,045 |
| mem | 688 | 114 | 133 |
| fs | 200 | 139 | 262 |
| cpu (without the base's `src/` and `stub/`) | 59 | 87 | 87 |

## The moment

Not a day but a commit: **X, the train's commit that carries "list through"**: native's copied descriptors and gathered output, the log's end, conformance. Namespaces are in it only if the review has cleared them by then.
Whatever still waits for a review (namespaces, writes without a stop, 2 MB areas, Postgres' FIN wake-up) comes as a patch on `mote/crates` afterwards. The hash of X goes to every session with an open patch. From X on:

* `mote/arch/base` takes nothing new. A security fix has priority over the freeze and goes into both until step 4.
* Until step 3 is green, `mem`, `cpu`, `fs`, `kernel` in `mote/crates` are frozen except for the integration work. The engine work goes on in `server` and `net`; its two open pieces that touch the crates (hooks for outbound network, one type for a place) come as patches.
* Patches of others that are not in X wait and are made against `mote/crates` after step 3.

## Steps, each a commit on a branch of its own, each can be taken back alone

| | what moves | direction | what decides |
|---|---|---|---|
| 1 | engine's own changes to the four crates (layout number 2 of fs, memory limit of files, filter of the thread that changes mappings) | engine to main first, so that there is one other side (e29f250 is on its way) | engine's tests |
| 2 | the difference of the base between engine's last base (541eb4d, plus a part of 223de2e) and X, by `arch/engine/take-base.sh`, conflicts by hand. In four commits: mem; fs and cpu; kernel without `smp.rs`; `smp.rs` | base to crates, all behind `native` where the JIT must not see it | after each commit both builds compile; `cargo test` of the four crates; JIT gate `scripts/perf-gate.sh` within 3% |
| 3 | `pk`, `agent`, `guest/`, `test.sh` | base to `mote/crates/pk` and `mote/tests/native`, built on the crates with the feature | the whole `test.sh`, with every control failing as before; server tests, SDK conformance, `hostile.py`, `inside.py`, `tenants.py`, `crowd.py` (512, 1,024 and 8,192 files), `recover.py`, `real.rs` on both engines; `abi.rs` with its cross compiler; `replay.sh --machine`; the five sessions of realrepos that used to fail; speed below |
| 4 | `kernel.patch`, `mk.sh`, `save.sh`, `src/`, `stub/` are deleted | | a search finds no user of them; the lab's folders name X as their base |

**Speed that decides step 3**, X against the new state, alternating, at least 5 rounds, by processor time: 1,000 short programs, Postgres, one Go build, `pk output`, and the copy figures (Python and Postgres, 1 and 8 copies). A loss above 3% that repeats stops the step.

## What must not cross over

* To the JIT: `alias_ok` always true, and no `ToExec`/`ToWrite` notes; its code cache relies on the opposite. Exact replay: nothing that reads a host clock or counts CPUs may run without the feature.
* To the base: nothing of the server. A machine stays a value; `pk` must go on working without it.
* Stored machines: the name of the layout is the engine session's hash in the server's header, over the stored fields, their types and the functions that write (`crates/server/layout.rs`). An old store is refused by name and not touched; `MAGIC` in `codec.rs` is only a second check.

## Known to be hard

* Files that the engine split differently: `follow.rs`, `ahead.rs`, `pool.rs`, `layout.rs`, `slots_native.rs`, `run.rs`. The proposal: the crates' division stays, the base's content goes into it.
* Gifts, seccomp, inotify and namespaces add state that `native` alone must not change for the JIT: they are kernel features for both, answers in advance only for `native`.
* `smp.rs` differs most (host threads for all machines, resting, gathered output). There the base's file replaces the crates' one, and the engine session's calls to it are adapted, not the other way round. The server must still be able to take a machine out as a value at any moment and put it back, stop it within milliseconds from another thread, and have no threads per machine at rest.
* The engine session's side wins in `slots_native.rs` (`relief`, `give_back`, `take`), in the number of places from the limit of open files, and in `Stub::none()`: a process that is refused ends alone.

## The JIT after step 2

9d2095e against f15d788, Xeon 2.60 GHz, 4 CPUs, nothing else running. `perf-gate.sh` (5 rounds) saw no regression, but its own noise bound was 1.2 to 3.5 times, so it could not have seen 3%.
Therefore the doubtful cases again, in short runs in random order, ratio of pairs with a 95% interval:

| case | before | after | ratio | rounds |
|---|--:|--:|---|--:|
| `warm_select` | 49.1 us | 49.2 us | 1.020 [0.988, 1.036] | 22 |
| `wake_connect` | 3.81 ms | 3.83 ms | 1.012 [0.960, 1.059] | 22 |
| `wake_open` | 126 us | 128 us | 1.019 [0.960, 1.060] | 22 |
| `sh_echo` | 221 us | 227 us | 1.041 [1.008, 1.065] | 25 |
| `clone` | 0.17 us | 0.25 us | 1.44 [1.42, 1.56] | 15 |

The last two are real losses and fixed amounts. `sh_echo` makes a new machine for each run, and a new machine now has tables for namespaces and mounts (callgrind: 38,600 instructions more per run, 53 more allocations, nearly all of them there). A copy has nine more tables to refer to, each one count up and, when it goes, one down: 18 atomic operations, which fits the 0.08 us (computed, not measured one by one). One shared pointer for all of them would win most of it back; after the merge.
Accepted as the price of namespaces: calls and queries show no loss, and a copy stays below its budget of 1 us.

**When to stop:** if step 2 has taken more than 6 hours of work, or the JIT gate cannot be held, what is in the way is reported instead of going on.

**Not estimated:** the time. The last base taken in had 147 changed lines, 5 conflicts, and cost about half an hour; this one has more than twenty times as many.

## Corrections

* The message of 1a7aa9f calls the refused logins over ssh (`/proc/self/loginuid`) a regression of the joined kernel. They are older: X refuses the same two calls, the base's step s22 did not (both run with `guest/own/loginuid.c`).

## The second train: repairs on top of the merge (25 December 2026)

Code state 4c221d2. **The full round ran on f209f44**, the commit before it; 4c221d2 adds two lines (set-user-ID and set-group-ID bits go when the root of a user namespace writes, or anybody calls `fallocate`) and got the parts it touches.

| what | on | result |
|---|---|---|
| `test.sh`, all parts | f209f44 | 244 pass, 1 fail, none skipped |
| cpu, server (native, JIT), `real.rs` (28 tests with images) on both, and with `PK_MAPPED=1` | f209f44 | 0 failed |
| SDK conformance, native and JIT | f209f44 | 171 tests each, 0 failures, 18 skipped |
| `hostile`, `inside`, `tenants`, `crowd` (512, 1,024, 8,192 files) | f209f44 | 0 wrong |
| `recover` | f209f44 | 0 lost of 100 |
| `replay` | f209f44 | 35 comparisons identical |
| `test.sh own caps spaces` | 4c221d2 | 91 pass, 0 fail |
| `own/setid.c`, 1 and 4 CPUs | 4c221d2 | 0 wrong; 9fde091: 13 |
| conformance's `namespace.c` against Linux | 4c221d2 | 368 of 3,576 differing lines gone, none new |
| cpu, server (native, JIT), `real.rs` | 4c221d2 | 0 failed |

The one failure is the test's limit of 40 s: five machines that want 1,000 processes, with a kernel that does not know the limit of files. With 150 s it passes 10 of 10 on 9fde091 (13 to 40 s) and 10 of 10 on f209f44 (15 to 37 s), no machine lost. The limit is raised in the next train.

Speed, f209f44 against 9fde091, 15 alternating rounds, Xeon 2.60 GHz, 4 CPUs, nothing else running (load 1.9 at the start), median of the pairs with a 95% interval:

| case | new / old |
|---|---|
| 1,000 short programs, wall | 0.989 [0.914, 1.025] |
| Postgres, wall | 1.001 [0.963, 1.012] |
| Postgres, reads/s (more is better) | 0.961 [0.851, 1.076] |
| Postgres, writes/s (more is better) | 1.009 [0.894, 1.087] |
| Go build, wall | 0.973 [0.928, 1.010] |
| `pk output`, wall | 1.001 [0.993, 1.010] |
| 8 copies of 100 MB, first answer | 0.966 [0.847, 1.055] |
| 8 copies of 100 MB, all answered | 1.025 [0.924, 1.060] |

No loss beyond the noise, but for Postgres' reads the noise is too large to exclude 5%.

**Not tested:** arm64, musl, other host kernels, speed of 4c221d2 itself. Found on the way: `scripts/replay.sh` warns that the transcript of the golden machine is not the recorded one, already on 9fde091: `GUEST_VERSION` was not raised with the merge. Logs are not in danger, they are refused by the fingerprint of the sources.

## The third train (25 December 2026)

Code state 5f2e1aa1, on main as afabd6ac. What it brings:

* **Copies:** OpenSSL, Node and Bun start afresh in every copy, `/dev/sysgenid` tells programs that they run in one, and the API names programs that are known to repeat their random numbers ([SECRETS_IN_COPIES.md](../SECRETS_IN_COPIES.md)). A clock never goes back in a copy.
* **The wall:** a server that was taken over can't act on other processes of its user, and gives up root's rights when it starts as root.
* **Limits:** what the confined processes of all machines map is counted; memory that the C library holds goes back once a minute.
* **Ends:** a stop in order keeps what a machine did for clients on the network; a client that leaves a stream stops only its own command.
* **Faults of the kernel:** who sleeps on an epoll in an epoll wakes; a child made with `CLONE_PARENT` doesn't choose its parent's signal; a short control message and four sums at the edge of the numbers.

**Taken back before the merge:** overflow checks in release builds (431a27ea). They turned sums that wrapped without harm into the end of the customer's process, and any guest could reach some of them. They come back when random calls find no more of these.

| what | on | result |
|---|---|---|
| cpu, server native, `real.rs` (32 tests with images), unit tests of kernel, mem and fs | 5f2e1aa1 | 0 failed, 1 skipped (it needs the published Python client) |
| `test.sh evil control caps own` | 5f2e1aa1 | 178 pass, 0 fail, 0 skipped |
| `test.sh`, all parts | 8f181d69 | 2 fail, both controls that ended with a panic (`signal.rs`) before they could find anything; repaired since, they find foreign data now |
| server and `real.rs`, JIT | 8f181d69 | 1 failed: the test's own fault (below) |
| `real.rs` with `PK_MAPPED=1` | 8f181d69 | 1 failed: below that limit Node with four busy threads crawls; from 16 MB on it passes |
| SDK conformance, native and JIT | 8f181d69 | 0 failures, 18 skipped |
| `hostile`, `inside`, `tenants`, `crowd` (512, 1,024, 8,192 files) | 8f181d69 | 0 wrong |
| `recover` | 8f181d69 | 0 lost of 100 |
| `replay` | 8f181d69 | comparisons identical, the version of the guest is a new one (6) |

**The test's own fault** (`draws.py`): the file that stops the program was gone for 30 ms, and a thread that looks once in a millisecond could miss that and wait for ever. Each moment has a file of its own now. With the JIT engine the old script got stuck in round 1 and 2, the new one passed 6 of 6.

**Not tested on 5f2e1aa1 itself:** whatever stands above with 8f181d69. Between the two are seven repairs in the kernel, one in cpu and the overflow checks taken back. Not tested at all: arm64, musl, other host kernels.

Speed, 5f2e1aa1 against f209f44 (the second train), alternating, Xeon 2.80 GHz, 4 CPUs, nothing beside it (load 0.4 to 1.6 at the start). Median of the pairs with a 95% interval; 15 rounds, Postgres 40:

| case | new / old |
|---|---|
| 1,000 short programs, wall | 0.998 [0.970, 1.053] |
| Postgres, wall | 1.003 [0.998, 1.016] |
| Postgres, reads/s (more is better) | 0.999 [0.957, 1.046] |
| Postgres, writes/s (more is better) | 0.987 [0.955, 1.032] |
| Go build, wall | 0.985 [0.954, 1.008] |
| `pk output`, wall | 1.002 [0.965, 1.029] |
| 1 copy of 10 MB, answered | 0.667 [0.577, 0.714] (2.9 to 1.8 ms) |
| 8 copies of 10 MB, all answered | 0.967 [0.918, 1.000] |
| 1 copy of 100 MB, answered | 0.924 [0.896, 1.000] |
| 8 copies of 100 MB, all answered | 1.022 [0.982, 1.075] |

No loss beyond the noise. The interval of the last row reaches 7.5%, so a loss above 5% isn't excluded there. The first 15 rounds of Postgres had said 0.927 [0.881, 1.035] for the writes; the 40 rounds, run afterwards by themselves, replace that. The same 40 rounds for the second train, f209f44 against 9fde091 (small tests ran beside a part of them): reads 1.054 [0.983, 1.115], writes 0.970 [0.939, 1.039], wall 0.998.
## Train 3b (25 December 2026)

Tested as f9de542c, on main as a1a715e0. The last one with the JIT engine, which was no longer tested in it. What it brings:

* **Storage:** what a client got before an ordinary stop is there after it; a deletion that fails is tried again and isn't forgotten when the log is cut; a log file that can't be deleted costs nothing that comes after it.
* **Kernel and cpu:** busy programs survive when the host stops the server and lets it go on; a call number past every table is refused; a fork or clone that fails leaves nothing behind; parents' death signals as on Linux.
* **Console and registry client:** S1 to S3 and S5, I1 to I3 of the [outside review](outside-review.md).
* **Memory:** the kept states of a session share one list of moved pages, and pages are copied as they are stored.

| what | result |
|---|---|
| cpu, server with real images (32 of 32), unit tests of kernel, mem, fs, store | 0 failed, 1 skipped (it needs the published Python client) |
| `test.sh`, all parts | 293 pass, 9 fail: two faults of the tests, below |
| SDK conformance | 172 tests, 0 failures, 18 skipped |
| `hostile`, `inside`, `tenants`, `crowd` (512, 1,024, 8,192 files) | 0 wrong |
| `recover` | 0 lost of 100 |
| `killstop.py`: the server is killed while it stops, with a sound disk and one that fails now and then | 0 wrong in 12 kills; without the repair it loses data. The first review repeated it, also with kills while a checkpoint is written: 0 wrong |

**The two faults of the tests.** `pk pause` needs 45 s on this machine and was ended after 40: seven cases without a harmed program (limit raised in 85af803a; the second review ran them three times on its own machine, all green). `early.c` sent its signal 3 ms after the start, whether the call waited or not; on a busy host the signal came first, and `pause` waited for ever. The old test hung on Linux as well, in 2 of 12 runs with 16 busy loops. It failed alike on f9de542c (4 of 166) and 5f2e1aa1 (3 of 166); with the signal sent once the call waits, 0 of 294 and 0 of 297 (8092d712).

**Not tested:** `test.sh` as a whole again after these two repairs (only the cases concerned), arm64, musl, other host kernels.

Speed, f9de542c against 5f2e1aa1, alternating, 15 rounds, Xeon 2.80 GHz, 4 CPUs; the load average was still 4.8 at the start, from the test before. Median of the pairs with a 95% interval:

| case | better is | new / old |
|---|---|---|
| 1,000 short programs, wall | less | 1.013 [0.977, 1.054] |
| Postgres, wall | less | 1.005 [0.992, 1.015] |
| Postgres, reads/s | more | 0.991 [0.925, 0.999] |
| Postgres, writes/s | more | 1.041 [1.014, 1.055] |
| Go build, wall | less | 0.971 [0.951, 0.999] |
| `pk output`, wall | less | 0.996 [0.974, 1.019] |
| 1 copy of 10 MB, answered | less | 1.050 [0.731, 1.158] (medians 2.3 and 2.1 ms) |
| 8 copies of 10 MB, all answered | less | 0.984 [0.930, 1.085] |
| 1 copy of 100 MB, answered | less | 1.031 [0.984, 1.106] |
| 8 copies of 100 MB, all answered | less | 0.967 [0.933, 1.013] |

No loss above 5% is shown. The intervals of the reads, of the short programs and of single copies reach beyond 5%, so one isn't excluded there.

## The round after train 3b: one engine (25 December 2026)

67e191e2, on main as 9d89c341. The round ran on 52f2e072; the two differ only in the repaired save test. What it brings: the JIT, the RISC-V interpreter and
`--durability replay` are gone ([removal.md](removal.md)); a damaged record of a machine is refused; limits of work and time while an image is unpacked (I4 of the
[outside review](outside-review.md)); advice about memory no longer wipes the books of small areas, which could give a program wrong data.

| what | result |
|---|---|
| cpu, server with real images (32 of 32), unit tests of mem, fs, store, kernel | 1 failed: `each_call_to_the_disk_fails_tree`, the known fault of the store `tree` with an outdated read (KNOWN_ISSUES.md). The save test is told below |
| `test.sh`, all parts | 296 pass, 3 fail: two lacked a file in this machine's setup (run again with it: 0 of 1,500 damaged records do harm, the control bites); one control found nothing by chance (it bites in 12 of 14 runs) |
| `hostile`, `inside`, `tenants`, `crowd` (512, 1,024, 8,192 files) | 0 wrong |
| `recover` | 0 lost of 100 |

**The save test** (`save_and_restore_anywhere`) failed in the round, and under load also on f9de542c, in 12 of 35 runs. All of it was the test: two programs that
trusted fixed times, and a machine that got no time to run between two saves on a busy host. Repaired: 0 of 36 on both. It still finds a planted lost timeout and a
planted wrong answer. `test.sh` as a whole wasn't run again.

Speed against f9de542c, alternating, 15 rounds, Xeon 2.80 GHz, 4 CPUs, load average 4.2 at the start from the test before. Median of the pairs with a 95% interval:

| case | better is | new / old |
|---|---|---|
| 1,000 short programs, wall | less | 1.003 [0.957, 1.031] |
| Postgres, wall | less | 1.003 [0.994, 1.012] |
| Postgres, reads/s | more | 1.032 [0.992, 1.034] |
| Postgres, writes/s | more | 0.988 [0.965, 1.004] |
| Go build, wall | less | 1.010 [0.993, 1.049] |
| `pk output`, wall | less | 0.983 [0.956, 0.989] |
| 1 copy of 10 MB, answered, 300 copies per start, 20 starts | less | 1.007 [0.955, 1.015] (p50 2.27 and 2.23 ms; p99 0.942 [0.842, 1.082]) |
| 8 copies of 10 MB, all answered | less | 1.018 [0.949, 1.041] |
| 1 copy of 100 MB, answered | less | 0.992 [0.919, 1.016] |
| 8 copies of 100 MB, all answered | less | 0.981 [0.945, 1.009] |

**A loss that was none:** with 10 copies per start and times rounded to 0.1 ms, one copy of 10 MB seemed slower, 1.146 [1.029, 1.229] in 40 rounds, 1.095 and 1.050 with
versions in between. With 300 copies per start, in microseconds, it isn't. So the interval of a coarse ruler says less than it seems to. Not excluded: a small loss in the very
first copies after a start. `pk copies` takes the number of copies as its fifth argument now.

## The round with large images (25 December 2026)

e8f5570d. The round ran on 3db49b95; the only difference is one more test. What it brings:

* images of up to 32 GiB and `mote image load` (sweep, `arch/sweep/patches/large`); with `--multi` and `--demo` still 4 GiB, unless the operator says otherwise;
* free pages that lie between others in use go back to the host, and a page that takes long to read holds up only who wants it (faults, patch 4 and 69ce3eac);
* six repairs of faults' (f675053e to 8fee6883). They came with it because large images are the first thing in the server that uses pages which stay on the disk
  until somebody looks: without 8fee6883 a machine that rests before a timer could read zeroes there. Seen with `pk unread`, not tried with the server;
* `poolrace.c`, the test of the small memory areas.

The storage layout keeps its name, 717dbdad8b6f166a; copies of sessions and images above 4 GiB carry `state/large-`, which older versions refuse ([RELEASE.md](../RELEASE.md)).

| what | result |
|---|---|
| cpu, mem, fs, store, kernel, server, with real images (35 of 35, one image of 4,200 MiB) | 0 failed. The known fault of the store `tree` with an outdated read didn't show; it isn't repaired |
| `oci`, not run in the round (added later) | all 7 tests in `local.rs` failed: their images were for riscv64, which is refused since the removal. Repaired in the test, 7 of 7 |
| `test.sh`, all parts | 306 pass, 0 fail |
| `hostile`, `inside`, `tenants`, `crowd` (512, 1,024, 8,192 files) | 0 wrong |
| `recover` | 0 lost of 100 |

Not tried: `load.rs` (two tests, need Docker), an image near 32 GiB, a large image with `--store tree` after a kill.

Speed against 52f2e072, alternating, 15 rounds, Xeon 2.80 GHz, 4 CPUs, load average 4.6 at the start from the test before. Median of the pairs with a 95% interval:

| case | better is | new / old |
|---|---|---|
| 1,000 short programs, wall | less | 1.004 [0.992, 1.007] |
| Postgres, wall | less | 1.002 [1.002, 1.005] |
| Postgres, reads/s | more | 1.007 [0.998, 1.017] |
| Postgres, writes/s | more | 1.006 [0.989, 1.011] |
| Go build, wall | less | 1.013 [1.003, 1.016] |
| `pk output`, wall | less | 1.001 [0.992, 1.012] |
| 1 copy of 10 MB, answered, 300 copies per start, 24 starts | less | 0.990 [0.976, 1.008] (p50 1.69 and 1.68 ms; p99 0.955 [0.844, 1.064]) |
| 8 copies of 10 MB, all answered | less | 1.022 [0.981, 1.080] |
| 1 copy of 100 MB, answered | less | 0.987 [0.963, 1.019] |
| 8 copies of 100 MB, all answered | less | 0.988 [0.967, 0.991] |

The Go build is slower by about 1%, which is more than the noise and less than the 5% that count as a regression. Not looked into.

## The fourth train (25 December 2026)

906fdedf, on main 219b81c5. All of it is repairs that were attacked one by one, and then once more as the joined whole. What it brings:

* **host kernels** (76094422, 3edf27c6, 0c92c65e): no call of the server names a foreign process; workers are ended and interrupted through pipes of their own.
  The front makes no sockets, the parent of the confined processes and the broker have filters of their own;
* **engine** (N1, N2, N4, N5): its N3, a reused process number that is ended, is superseded by the pipes above; of its repair only the test is here;
* **rare failures** (8e06d87f): limits no way goes around, and whoever holds the most gives back;
* **state** (5d5fc543): a lost state is never forgotten, and every writer counts for the name of the layout;
* **conformance** (ef602fe7, 7a90937c): what is counted is never less than the host has; a descriptor on its way over a UNIX stream is handed out once;
* **difffuzz and images** (8a5428cc, 710744b9, 0062e9ee): `ptrace`, the queue of a listener, multicast, and many answers that were not those of Linux;
* `mote image load -` reads the standard input, as the help says.

**Older stored machines are refused** and left alone ([RELEASE.md](../RELEASE.md)).

What the join itself broke, found while joining: a large image was stored in one directory and read from another (git had joined both changes without a
conflict; every session failed with 503); two tests no longer reached what they are for, because another part now refuses earlier
(`rights_are_handed_out_once`, `a_state_that_was_never_stored_is_not_forgotten`). First review found one more: a stored signal of a tracer beyond 64 was believed.

**Known limits.** A machine can cost the host its limit plus 4/16. The tables of processes and threads, open files, record locks, semaphores, mounts
and epoll items are limited by number only and charged neither to the machine nor to the tenant. The text of a file in `/proc` is made at once when it
is opened, 4 to 7 ms for a large one, with the kernel's lock held. Overflow checks stay off in release builds, as before.

**More open files.** Each confined process now needs a pair of pipes for each CPU, by which its worker is ended without naming a process: 2 x CPUs + 3 open
files instead of CPUs + 3, so 11 instead of 7 with 4 CPUs. Where the limit for open files decides how many there can be, that is a third fewer.

| what (906fdedf, Xeon 2.80 GHz, 4 CPUs, Linux 6.18) | result |
|---|---|
| cpu 23; server 91, 60 and the small ones; with real images 41 of 41; every other crate | 0 failed but for `mote-kernel --lib` |
| `mote-kernel --lib` | ended with code 70 in 13 of 22 runs, 6 of 6 pass with `--test-threads=1`: the parent of the confined processes ends with the thread that started it, here that of one test. A server starts it on its main thread. The repair of the test comes next |
| `test.sh`, all parts, with `trace` and `sockets` (20,000 random sequences) | 346 pass, 1 fail |
| the one: `crowd` with `PK_FILES=0`, "no machine is lost" | the test took a program that was ended for a lost machine. It now starts another program in each: 0 of 60 machines lost in 12 runs, one greedy program and in 8 of the runs one of the neighbour ended, as the test allows where our kernel doesn't know the limit |
| planted faults, on d5dd55c0 | 7 of 7 noticed |
| `sdk/conformance` against the real server | 172 tests, 0 failed, 18 skipped. It needs an admin token now: other keys make no keys any more (52b98305) |
| `hostile`, `inside`, `tenants` | 0 wrong |
| a directory of the version before, `--store files` and `tree` | refused with the reason, no file changed, the old version goes on with it |

**Red in `check.sh full`:** `filters` (`pread64` is missing in the table, on main too since the large images), `places` (two lines that the formatter cut
differently) and `sums` (79 sums nobody entered as read). The repairs are written and come next. It didn't build for musl (`PRIO_PROCESS` has another type
there); repaired after the round, compiled, no archive made.

**Not run on it:** Kani and the proof of the filters (host kernels ran both on its branch), `load.rs` with Docker, a run of hours. 

**Speed** of 906fdedf against fdc71d12 (main before it), the kernel by itself, 15 alternating rounds, nothing else running, same machine. The ratio is the
median of the pairs, below 1 is faster except for reads and writes; in brackets its 95 % range.

| what | before | now | ratio |
|---|---|---|---|
| programs, s | 4.37 | 4.31 | 0.980 [0.973, 1.028] |
| Postgres, s | 10.93 | 10.81 | 0.982 [0.966, 0.998] |
| Postgres, reads/s | 9253 | 9413 | 1.020 [0.948, 1.059] |
| Postgres, writes/s | 2245 | 2154 | 0.964 [0.943, 1.009] |
| Go build, s | 29.78 | 30.32 | 1.005 [0.982, 1.023] |
| much output, s | 7.96 | 8.16 | 1.027 [0.972, 1.037] |
| much output, CPU s | 8.79 | 9.20 | 1.032 [0.999, 1.050] |
| a program holds 10 MB; until its copy answers, ms; until all of eight do, ms | 2.24, 12.19 | 2.23, 11.79 | 0.919 [0.824, 1.001], 0.947 [0.900, 1.076] |
| the same with 100 MB | 12.73, 47.56 | 13.26, 49.96 | 0.974 [0.936, 1.040], 1.021 [0.939, 1.075] |

No loss above 5 %. **To watch:** the CPU time of much output, which is close to a real loss, and Postgres' writes. The script is not in the repository yet.

## The big step: 51f7cdaf, 26 December 2026

Install's branch, the walls as types, native's and faults' repairs, conformance's kernel changes and the queue's own, joined over two smaller landings
(62a16fc7, 344f0815). Tested on a machine with 4 CPUs (Xeon, 2.3 or 2.8 GHz as the host gives it), no KVM, no Docker.

**Green:** the queue's steps (569 tests, nothing excused), 42 of 42 tests with real images, 318 attack programs (on 03cc5395, the same kernel code) and the ten
of the part `trace`, `filters` and its planted faults, `trouble`, `outside`, `disk`, `cheats`, `queue`. **Not run here:** Kani, Verus, `heart`, the part `model`.

**What only the steps outside the queue showed:** the table of the system call filters had stayed behind the joined code (60907343; the queue runs that check for
high changes from c0977425 on). Eleven other failures were our own: the disk of the test machine was full, and `trouble`, `outside` and seven real tests say so
only in their logs.

**Older machines are refused:** `state/6` became `state/8` with the shares of the disk (RELEASE.md). `upgrade.py` from 344f0815 ends with that refusal, and
the files are left alone.

**Memory taken by one customer** (`packaging/memory.py`, 1,536 MiB, 50 writers): in 4 of 11 runs one command of the neighbour ended for lack of memory, in one
Linux had to end 48 processes. On 344f0815 the same attack ends the server in 3 of 3. Open, see KNOWN_ISSUES.md.

**Speed** against 344f0815, both built with `--features hostile`, 15 alternating pairs, load 2.7 to 3.5 when it began, 2.3 GHz. Ratio: median of the pairs, 95 %.

| what | before | now | ratio |
|---|---|---|---|
| programs, s | 2.31 | 2.35 | 0.997 [0.962, 1.022] |
| Postgres, reads/s | 33733 | 32592 | 0.986 [0.896, 1.013] |
| **Postgres, writes/s** | 7166 | 6778 | **0.949 [0.932, 0.982]** |
| the same again, 25 pairs | 6981 | 6579 | **0.952 [0.921, 0.976]** |
| Go build, s; CPU s | 14.13, 36.51 | 14.43, 37.14 | 1.026 [0.970, 1.043], 1.034 [0.976, 1.057] |
| much output, s | 4.21 | 4.25 | 1.014 [0.994, 1.033] |
| 10 MB: one copy answers, ms; all of eight, ms | 1.16, 5.73 | 1.11, 5.66 | 0.973 [0.907, 1.002], 0.993 [0.969, 1.043] |
| 100 MB: the same | 6.69, 24.32 | 6.91, 25.03 | 1.037 [0.976, 1.049], 1.001 [0.939, 1.032] |

The loss in writes is real and at our limit; which part costs it is being looked for. How far two equal builds lie apart was not measured: the script takes
both sides for one if their path is the same.

## The repair of the pool: ff783107, 26 December 2026

2d258880 (a closed pool of small mappings could look like an open one, and hand out memory in use) joined with the big step, alone. By hand: where both sides had changed the books of a pool, the
lengths start at word `WORDS`, as the word `closed` left them. The queue now also compares the filters with their table for each high change.

| Checked | Result |
|---|---|
| `poolstale` without the repair, 4 CPUs | 0 of 5 pass |
| with it, 1, 2 and 4 CPUs | 30 of 30 |
| `poolrace`, 4 CPUs | 40 of 40 |
| attack programs, `quick`, on d7fc2df0 (the same kernel code) | 331 pass, none failed |
| queue on ff783107: clippy, places, sums, all suites, filters and their planted faults | ok |

Not run here: Kani, Verus, the TLC model of the pool (no tools), real images on this join. Two attempts to land failed before, neither for the repair: main had moved, and with a
`CARGO_TARGET_DIR` the check of the filters looked for the program in `target/`, where there was none. Had an old one been there, it would have checked that.

## PostgreSQL's writes: the 5 % aren't confirmed (26 December 2026)

[pgwrites.py](../../bench/pgwrites.py), 25 rounds, builds by turns, Xeon 2.3 GHz with 4 cores, load 0.6 to 1.8 at the start. Relative to 344f0815, median of the rounds with a 95 % range:

| Build | Writes, 07:18 (disturbed) | Writes, 08:50 (quiet) | Reads, 08:50 |
|---|---|---|---|
| 344f0815 again, a copy | 1.026 [0.999, 1.058] | 0.971 [0.929, 1.021] | 0.972 [0.922, 1.036] |
| + installation, 25a390f5 | 1.025 [0.989, 1.065] | | |
| + walls and proofs, 9f3d260a | 1.000 [0.948, 1.049] | | |
| + the rest but one, 81d806f2 | 1.002 [0.986, 1.024] | | |
| the big step, 223889b3 | 0.999 [0.972, 1.025] | 0.944 [0.902, 0.977] | 0.970 [0.936, 1.043] |
| + the pool's repair, d7fc2df0 | 1.023 [0.964, 1.062] | 0.982 [0.959, 1.003] | 0.986 [0.955, 1.016] |
| + the next round, 46223776 | | 0.973 [0.909, 0.990] | 1.014 [0.951, 1.039] |

In the first run I compiled beside it for some minutes. The second one taken with both twins of the old build as the measure: the big step 0.963 [0.927, 0.985], with the pool's repair 0.997 [0.961, 1.019], the
next round 0.967 [0.947, 1.014], all of them 0.985 [0.959, 1.000]. Two equal builds lie up to 3 % apart, so a loss of 5 % can't be shown with 25 rounds, nor one of 2 % ruled out. The next round adds none that can be seen: 0.995
[0.923, 1.032] of the build before it.

## Rounds 3 and 4, landed together as dea16571 (26 December 2026)

Twelve changes, stored format ..0015: the step 2c of the engine and 2b part 1, walls of the filters' table, repairs of memory, storage and network, five answers as Linux gives them, the nice value of each thread, and the parent of the confined processes on a thread that lasts.

| What | Result |
|---|---|
| Queue on the join with 7c726495: clippy, places, sums, all suites, filters and their planted faults | ok, 1,052 s |
| Attack programs, `quick`, on 6c9569a7 (the same but for one line of table.txt) | 333 pass, none failed |
| Tests with real images, on 71b6e73c | 46 of 46 |
| `trouble.py` and `outside`, on 6c9569a7 | ok |
| `memory.py`, on 46223776 (round 3 only) | 10 of 10, before 4 of 11 failed |

Not run: Kani, Verus, TLC (no tools here); `memory.py` and PostgreSQL on both rounds together.

**It took six attempts, and what stopped them:**

1. The test of 2a6f6735 ends the whole test program of the server, 25 of 25 (exit 70): Linux ends the parent of the confined processes with the thread that started it. b1bf2bea is the repair. With both, 25 of 25 pass; with `PK_BYCALLER=1` 5 of 5 end.
2. The check of the filters found a thread that its table didn't know, and 9 image tests failed on a disk that I had let run full.
3. Main had moved during the run, with code in a file of the round.
4. The clearance named a commit that lacks the base of the change; the queue can't count from there.
5. cargo replaced `target/release/mote` while the check of the filters started its server: a fault of mote, not of the check. A running server with `--multi` and `--network` can't start helpers after its file was replaced. Repaired in a change of its own.
6. Landed.

**A mistake of mine:** I joined round 4 on a state of round 3 from before 2a6f6735, so dea16571 has step 2c without its repair: every slice protects all writable pages again (faults measured 59,000 `mprotect` a second with 20 jobs). Faults found it, not I; my first proof of point 1 ran without the test in question. dea16571 isn't released for main; 43425ae4 is, with that repair (e4df025a) and the one of point 5 (659a9abd).

On those two: the queue ok (962 s); attack programs trace, own, programs 89 pass; 7 tests with real images (rules, postgres and the like) pass. **The message of the join is wrong in one point:** it names `forks` as run before. It wasn't, for want of `CI_ROOT`; it ran after the landing, 4 of 4 pass. Not measured: faults' 59,000 `mprotect` a second again with the repair.

## Known faults of the merged kernel

* **`setfsuid` and `setfsgid` answer and change nothing** (`dispatch.rs`, seen with a program that starts as root and lowers itself to 1000: it still opens root's files). That is against our rule "never silently wrong". A file server that serves each user with their rights through these calls (samba, nfs-ganesha) serves everybody as root of its machine. The host and other machines are not concerned. There is no errno to refuse with, as on Linux the calls never fail; a program that asks again which id holds, `setfsuid(-1)`, hears the truth. The repair is conformance's patches with `fs_ids` (6530ff4, 96eb34b).
  **They must come in one train with 55b4c7a.** Without it an ordinary user becomes root for files with `unshare(CLONE_NEWUSER)` and `setfsuid(0)`. Neither main (13b81c7) nor this branch has that hole.
* A SIGCONT that comes before a stop is complete tells the parent `CLD_CONTINUED`; Linux says `CLD_STOPPED`. By reading Linux, not tried.
* Not tested here: a machine that goes back a step while its store is full. The test for it on the state session's branch needs that branch's store.
