# The architecture of mote: recommendation

2026-12-24. All figures are measured on our own 4-CPU virtual machines without KVM, unless a line says otherwise. The evidence, with the runs behind it and the mistakes on the way,
is in [architecture.md](architecture.md); this page is the decision and the reasons for it.

## The decision

**Run amd64 Linux programs directly on the processor, in confined host processes, under a Linux kernel of our own in user space, whose whole state can be copied at any moment.** One design for both
goals, agent sandboxes and databases that are forked for tests. No KVM, no root, no special kernel options.

| Part | Decision |
|---|---|
| Execution | the program's own machine code, at full speed; each system call is caught and answered by our kernel, never by the host |
| Unit of isolation | one confined host process (seccomp and Landlock) per guest process; our kernel in one broker process per tenant, never shared between tenants |
| Memory | all frames in one memory file; a copy of a machine shares them until somebody writes |
| Copy, checkpoint, return | copying the kernel's state as a value; the memory follows page by page |
| Several CPUs | one lock around our kernel, guest code outside it |
| Frequent calls | small mappings are made inside the confined process; every other call goes to our kernel, those on opened files too since 26 December 2026 ([why](shortcuts.md)) |
| Used processes | never handed to another machine; replacements are prepared in idle time |
| Durable state | a machine is a small record plus the pages unlike its template; stored in the background, loaded on first touch |
| Postgres | stock and unmodified; one session kept ready per copy, only for a client that matches it exactly (being rebuilt: an unused one must not be visible to others) |
| Second engine | none. The RISC-V software engine was to stay for exact replay and as the more isolated choice; the owner decided in December 2026 to take it out, together with replay ([removal.md](removal.md)) |

## What it achieves

| | mote | gVisor | native |
|---|--:|--:|--:|
| Whole agent sessions, checkpoints and returns included | **1.1 to 1.2x** | 2.4x (older run) | 1 |
| The same sessions without them: the price of just running programs | **1.25 to 1.36x** | | 1 |
| Searches, web and Go tools | **1.59x**, worst 1.81x | 3.3x (older run) | 1 |
| Projects nobody had tuned for: right answers | **9 of 14**; after fixes **11 of 14** in all three rounds (12 in the first alone) | 12 of 14 | 14 of 14 |
| The same: time against native, over the right ones | 1.38x, after the fixes **1.42x** in three rounds, single ones 1.06x to 2.72x | about 2.0x | 1 |
| Busy sessions per hour on 4 CPUs, 8 at once | **253** | 81 | 326, without isolation |
| Memory of a waiting sandbox | 1.63 MiB | 75.9 MiB | |

| Copies until the first right answer | mote | TimeTravelContainer, the closest competitor |
|---|--:|--:|
| Python with 100 MiB, 1 / 8 copies | 13 / 47 ms | 76 / 233 ms |
| Postgres with a web app, 1 / 8 copies | 27 / 85 ms | 162 / 408 ms |
| Return to a checkpoint, Python / Postgres | 18 / 28 ms | 108 / 195 ms |

Making the copy itself takes 0.6 to 0.9 ms. The competitor is a finished product, ours still a prototype.

**Durability:** the store was cut at every point between two writes, with failing writes as well: over 230,000 disks, nothing that had been acknowledged was missing. A sleeping machine with a 1 GB database answers after 41 ms, 40 to 42 from a cold
cache (p99 56 to 81). Real disks are untested.

**Compatibility:** 82 of 87 real jobs in 24 popular images; Chromium with its own sandbox shows 20 of 20 pages; 814 of the 1,151 LTP tests that pass natively (with patches that are not all in the base yet).

**"50x better" holds for some things, not for all.** Memory of a waiting sandbox is about 45 times better than gVisor; copies and returns are about 5 to 7 times faster than the closest competitor's. Plain computing cannot be better than native, and isn't.

## What was tried and dropped

| Idea | Why not |
|---|---|
| A better compiler for the software engine | at best 1.5x to 9x native even if everything is compiled ahead of time; the software check of each memory access is the limit |
| Translating or masking all native code | 1.3x to 3.3x |
| Two engines that hand machines to each other | works between equal instruction sets only, where a frozen native process is already fast enough |
| Frozen program images at each start | right, but agents hardly repeat a command: 0 of 64 starts hit |
| A library that forks Postgres without our kernel | as fast, but only one wall, and its mistakes are silent; kept as a fallback |
| A fork server inside Python | 201 of 201 test labels passed with nine wrong answers still in it |
| Preparing many Postgres sessions or processes | no gain for new connections; idle sessions change what a client sees |
| Answering path calls in the worker | at most 13 to 15 % of `git status` |

## What it does not solve

1. **Strangers' code at full speed.** Both walls are enforced by the host's kernel, so one fault there defeats both. A wall that removes every instruction that could call the host works and costs little for most programs, but its rewriter
   changed results silently. Until only proven code is rewritten it stays out. **So at present: people's own code on the native engine, strangers' code on the software engine**, which is several times slower.
2. **Compatibility is the weakest point.** 5 of 14 held-out sessions were wrong, 2 after the fixes of 24 December (one round; both probably marked wrong by the setup, not proven). Fixed on known failures: only a second unseen set can say how much it is worth. Of 131 other programs 6 differ because of us, all of them services or tools. Four of the causes were missing or faulty pieces, not the design: two are fixed in the product, two open. The Java session (5.7x) is explained: 37 of its 38 million stops write
   one byte to the client. One such write went from 19.9 to 6.7 us since; writes without a stop are being built. The set runs again on the fixed state.
3. **Programs with very many small calls or processes** pay about 6 us for each stop: `git status` 1.8x to 2.3x, small Postgres reads several times native, a new Postgres connection 6.3 ms against 1.7.
4. **One lock per tenant** is full at about 6 CPUs for Postgres and 13 for `make` (calculated).
5. **All machines of a tenant end together** if our kernel fails. They come back from the store, once it is in the product.
6. **Suites that already isolate their tests with transactions do not get faster.** Forks win where tests commit, change the schema or break the server.

## What would change the decision

- **Databases for tests, narrower since 24 December:** Postgres 18 on a file system with reflinks copies 1 GB as fast as we do (0.105 against 0.10 s, [arch-cijob.md](arch-cijob.md)), and whole CI suites don't get faster in mote. The reason to choose us is the whole running app with its server, on any version and file system, isolated and without root. If testers don't need that, only agent sandboxes remain. Decided by the owner on 24 December: both goals stay equal; the second is measured as copies of a whole app with its server, against Postgres 18 with reflinks plus a freshly started app.
- The held-out set stays clearly below gVisor's right answers after the fixes: then compatibility, not speed, decides, and running on gVisor with our own copies has to be looked at again.
- The Java session turns out to be slow for a reason in the design.
- The second wall cannot be made right: the core stays, but strangers' code never runs at full speed.
- A real ARM machine shows faults of memory order that emulation hides. Under emulation the engine carries over with about 790 lines.

## What comes next

1. One kernel: the product (`mote/crates`) and the common base (`mote/arch/base`) become the same source. In the product: entrance limits, stricter filters, the new store, outbound network.
2. The held-out set again, then a second one nobody has seen.
3. A pilot for proofs, at most 12 hours ([plan](verification-plan.md)).
4. A real server and a real ARM machine, then a private beta with people's own code.
