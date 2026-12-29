# The durable form of a machine, its forks and its history

## State on the evening of 25 December

**D1 and D2 are repaired, for main, on this branch** (c9bfa5d5, ef6d1441), each with a test that failed first and a control; the second review attacked both (item 46), and what it found is repaired as well. The
series itself has neither yet and gets both when it is fitted to main. **"A deleted session is back" was the test, not the server:** see
[rare-failures.md](rare-failures.md), number 4. What follows was written before that, at the pause.


**Done.** The storage series, 13 patches in `mote/arch/state/product` (c089140; finished tree 91cb4f73, all suites pass). Patches 1 to 9 were reviewed once, by reading (961631a). **Patches 10 to 13 have not been attacked by anybody else and wait for that.** The default for databases stays "whole machine" until such an attack and a soak run.

**Known faults that the series still has:**
* **D1 (repaired since on this branch, not in the series). Acknowledged data can be lost** (store `tree`): the list of states that could not be stored forgets the oldest beyond 100,000 (`g.lost` in `crates/server/src/stored.rs`, end of `write`), and after that `commit()` says yes to a state that was never stored. Found by the outside review. Don't raise the number: a failed state must never count as stored, for example by ranges, or by an oldest position below which the answer is "not known". Test: make the limit a constant that can be lowered, fill the disk, ask for the oldest.
* **A restart loses the sharing of copies, not begun:** `load` in `stored.rs` makes a new frame for each page of each session, so a host with many copies may not come up again. Wanted: one frame for each block, and a test that memory after a restart is at most 1.2 times that before.
* The sections below were written before these two were taken in; "none lost" there means the cases tested, and D1 is not one of them.

**Not begun either:** D2 (repaired since; the hash of the stored layout has to cover `outbound.rs`, `dns.rs` and every other file whose format is stored) and D3 (`insist()` has to end). Not confirmed as handled in the series: the damage found by faults (an older or shortened `store/data` or `log-0` starts without a word; a missing `SUPER` leaves `store.new-*` behind), a rewritten log with fewer than two readable batches, sessions that can't be read and must answer with an error, `parallel`'s two checkout patches. New: one outdated read can cost acknowledged data in `tree` (`mote/docs/KNOWN_ISSUES.md` on main).

**Next, in this order:** D1 and D2 as small commits on `f9de542c` or newer, tests first; the sharing after a restart; the deleted session that came back (300 native runs that record each answer, with a control); the list above; the attack on 10 to 13; then image files on first use (item 4, not begun).

**How to run it:** `sh mote/arch/state/product/mk.sh DIR` builds the tree; after commits there, `sh mote/arch/state/product/save.sh DIR`. Suites: `cargo build --release -p mote-server --no-default-features --features native --bins --examples`, then `MOTE_ENGINE=native [MOTE_STORE=tree] cargo test --release` with the same options; `MOTE_REAL_DATA=DIR` for real images. Touch the sources first if two worktrees share a target directory.

**Answer.** Store a machine as a *state*: a small record of kernel state plus the pages that differ from its template. States share pages. A fork is
one record that points to a state. No replay is needed, so it works for native code. Measured with real programs: a fork of a stored parent is durable in
0.06 ms, a fork right after a migration in 3 to 3.5 ms (p50), 50 native Postgres in the middle of a transaction are back 0.9 s after a crash, and nothing
acknowledged was lost in 393 kills.

**Fourteenth round, many clients and real flushes** (last section): with 16 clients on a disk whose flush takes 1 ms, databases now reach 16 to 56 % of Docker's rate while all of the machine survives a crash of the host (5 to 13 % before), SQLite nearly three times Docker's. A new, weaker mode that keeps only their files reaches 58 to 76 %, and meets the goal of a third for all four. Without the cost of a flush, and with 64 Postgres clients, we stay far behind.
**Thirteenth round, one series for the product** (section before): the storage changes on top of install, integration and rare failures, as nine commits for `git am`. Joining them showed two more ways to lose acknowledged data, both fixed: one came from the joining, the other needs a disk that lies.
**Twelfth round, image files in memory** (section before): most of what an idle machine holds are files of its image that nobody reads. Reading them on first use takes Postgres from 522 to 168 MiB for each tenant and Python from 1,148 to 152. Recommended over a mapped file, which lets one tenant see which library pages another one uses.
**Eleventh round, what a small commit costs** (section before): a commit of Postgres writes 38 KiB instead of 576, SQLite 21 instead of 1,007, MySQL 317 instead of 2,529, at 1.3 to 5.7 times the rate. The bar, half of Docker's rate, is missed: 12 % for Postgres, 37 % for SQLite, 7 % for MySQL. A design that can reach it, and what it gives up. Two faults on main are fixed: a setting that was acknowledged and lost, and a step back that was seen and lost.
**Ninth round, damaged templates, 50 machines at once** (section before): a damaged template page ends only the machines that need it; 50 different sleeping machines, 5 of them with 1 GB, all answer within 0.4 to 0.6 s from an empty cache; 50 forks are back 0.22 to 0.31 s after a crash.
**Eighth round, failing writes, creation, cold starts, Docker** (section before): 304,000 possible disks after failing writes and a loss of power, nothing acknowledged missing; a 1 GB database answers in 40 ms with a cold cache; a proposal for the product.
**Seventh round, full disks, large databases, damage** (section before): a full store stops a machine or lets it go on with a warning, as the operator chose; 144 kills around that lost nothing that counted as stored.
A machine with a 1 GB database gives its first right answer 41 ms after waking (508 before), 60 to 63 ms if the disk's cache is empty. A damaged page ends that one machine and never gave a wrong answer.
Loss of power was replayed at every point where the store writes, 212,000 possible disks: nothing acknowledged was missing.
**A bug that lost acknowledged machines was found and fixed. It came with writing contents and record in one wait, so the version merged before has it** (#62).

**Sixth round, all in one machine** (section before the last): two agents, pgbench and a client in one machine, stored about every 300 ms and killed 110 times at random. Everything that had been stored was there each time, and all of them went on working.
The kill, fork and wake tests now use the fast way of loading. With the store's file not in memory a sleeping machine answers after 15 ms instead of 7.

**Fifth round, a short stop**: a checkpoint now stops a busy pgbench for 1.2 to 1.4 ms instead of 17, agents for 0.3 to 0.45 instead of 1.8. The price for the database is throughput: 17 to 18% instead of 12 at one checkpoint every 300 ms. Agents and small transactions pay nothing measurable.
It works in Docker as an ordinary user under the default seccomp profile, and with a database of 1 GB; loading that one again took 3.7 s (solved in the seventh round: it need not be loaded to answer).

**Fourth round, on the common base** (section before the last): the store works with machines on several CPUs, stopped and stored while all of them are busy. 280 kills with three clients at once, 25,463 acknowledged rows, none lost; 150 of the kills are of the kind that reliably shows an answer sent too early.
On 4 CPUs storing costs more than on one: pgbench 8 to 12% every 300 ms, four agent sessions at once 4 to 6% every 300 ms and 5 to 7% every 100 ms.
A sleeping machine answers after 7 ms (goal 5), 50 before. Most of the rest was a leak in the common base: pages of finished machines were never given back.

**Third round** (section before the last, one CPU): storing stock Postgres 17 in the background costs 4% under pgbench every 300 ms, and nothing measurable in an agent session every 30 ms.
So "the parent is already stored" is the normal case for agents, and within about a third of a second for a busy database. Small changes are now durable in 2 to 3 ms, also on an (emulated) 1 ms network disk.

**Second round, on the native prototype**: stock Postgres 17 with all its processes survives the same treatment: ten processes, four sessions, one
transaction open behind a migration, killed and continued; 50 forks of it answer 0.65 s after the start. The final word on N3 is there too: **a fork of a stored
parent is durable within 5 ms on every disk considered; a parent with fresh changes only on fast disks and for small changes.**

Code: `mote/arch/state/` (store `src/tree.rs`, native processes `src/nat.rs`). Numbers are **measured** on this container unless marked otherwise.
4 vCPUs, ext4, about 2 GB/s. **The disk is mounted `nobarrier`: a real flush costs nothing here and will cost more elsewhere.** Kills are SIGKILL and torn
log writes, not power loss. The machine measured: Postgres 16 with 200,000 rows, a resident Python, a git project; 34,000 written pages.

## Experiments

| # | Hypothesis | Result | Verdict |
|---|---|---|---|
| 1 | One agent command changes thousands of pages | 6 to 19 pages after `python3 -c`, reads, `git status`, an edit, pytest, a commit; 45 after `SELECT 1`; 107 `UPDATE`; 925 migration; 1,753 a snippet that builds 20,000 dicts. Hardly any are zero. Of those unlike a page at the same place most differ in at most 8 words | false: changes are tiny |
| 2 | Today's 200 ms are the disk | every fork point stores every page unlike its first template: 134 to 142 MB, 162 to 187 ms in the same form here | the form is wrong |
| 3 | Store only pages changed since the last durable state, as changed words | 0.06 to 0.7 ms ordinary commands, 1.4 to 2.9 transaction, migration; 6.8 for the 20,000 dicts (finding the pages not included) | **winner** |
| 4 | zstd before the write helps | 3 to 19 times fewer bytes on large deltas, but slower: 8.4 ms against 2.9 (migration) | loses here; later, in the background; to be measured again on slow disks |
| 5 | With a durable parent a fork is one record | 1 fork 0.07 ms (p50), 50 forks 0.06, 1,000 forks 0.33; 4, 4 and 24 KiB | **winner** |
| 6 | Fork and the parent's 922 changed pages together | 1 / 50 / 1,000 forks: 3.5 / 3.0 / 3.7 ms p50, worst of 60: 21 / 4.4 / 27; 2.9 MiB | p50 meets 5 ms, the tail does not always |
| 7 | Another way of writing is faster | `O_DIRECT\|O_DSYNC` into zero-filled files wins or ties from 4 KiB to 16 MiB; `fallocate` alone up to 2.4x slower, new file + rename 2 to 11x; io_uring no gain | keep mote-store's method |
| 8 | Page contents may go into the log | small commits beside 16 MiB writes: p50 45 ms, p99 179 | dead: contents beside the log, only references in it |
| 9 | Contents beside the log keep small commits fast | p99 0.9 ms alone, 7 ms beside 16 MiB writes; 2.3 when those are cut into 1 MiB pieces, 1.5 with 64 KiB (then large ones take 3x as long) | yes, if background writes go in pieces |
| 10 | Free space by whole 32 MiB segments | out of space within seconds: one living page keeps a segment | dead; free map of 4 KiB blocks with counts, no cleaner needed |
| 11 | Content-addressed pages save much | of 3,748 changed pages 6% existed elsewhere. The template itself: 45% duplicates. Two forks that run the same migration: 1,627 of 1,631 pages equal. blake3 2 us per page, crc32c 0.7 | not on the fork path; worth it for templates and for siblings in a background pass |
| 12 | 1,000 kept checkpoints of 45 pages slow things down | 0.3 ms for the first 100, 0.6 for the last; log 4 MiB, 91 MiB of pages; opened in 34 ms; all but one given up: 7 MiB left | alive. The index in memory takes 195 KiB per kept checkpoint: too much, see below |
| 13 | 50 machines back in 1 s | 14 ms to open the store + 0.21 s until all have their 3,100 pages copied in memory; with 1,000 machines on disk 0.40 s to open (files dropped from our page cache) | **yes** (26 to 96 s today) |
| 14 | Which pages were written since the last checkpoint? 10,000 written since the template, 1,000 since | `userfaultfd` in user-mode-only form with asynchronous write protection + `PAGEMAP_SCAN`: **0.12 ms**, 0.8 us per first write. Compare with a copy: 7.1 ms. Checksums 8.7. Remap written pages from a file: 33. Protect + signal: 7.7 us per write | first choice; comparing is the fallback |
| 15 | Fork of memory shared by several processes (Postgres' buffers) | no host mapping is both shared and copy-on-write. Copy 64 MB: 28 ms. Map the parent's read-only and copy at the first write: 0.03 ms, then 9 to 16 us per page (430 pages of a migration: 4 to 6 ms) | works, but costs; see risks |
| 16 | Wake by reading, or by mapping the store's file? | 1,230 own pages, not in the page cache: read 4.5 ms; map and load on demand 1.1 ms until it runs, 4.2 until all are read | map |
| 17 | The template should lie in a memfd | 2,000 random first reads: memfd 2.2 to 3.0 ms, file on ext4 0.25 ms, as it gets 2 MB mappings. It can also be evicted and survives a crash | a read-only file, not a memfd |
| 18 | A native process can be stored and made again | Python killed, 50 made from the disk: each runs after 2.2 ms (p99 2.7), first answer after 3.0. All give the original's answers, random numbers included | alive |
| 19 | It can be stored while it computes, without replay | about 340 pages per checkpoint: durable after 5.6 ms (p50; p99 14 and 50 in two runs beside each other). Paused 3.6 ms, of which 2.5 ms are ptrace asking the host for state that our kernel would have; without them about 1.1 (calculated) | alive |
| 20 | Real Postgres in mid-transaction | 725 pages of memory and 27 of files; 50 forks durable 4.1 to 4.4 ms after capture and comparison, which took 22 and 15 ms because every written page was copied, not only the new ones: #14 was not used here. After SIGKILL all 50 are back and have each scanned the table 0.9 s after the start, one after the other. Half committed, half rolled back, all sums right | alive (single-user mode, one process) |
| 21 | Today's riscv64 machine fits the same store | Postgres 17: 83 pages after `SELECT 1`, 1.1 ms durable; `UPDATE` 280, 2.3; migration 1,268, 7.1; nothing changed 0.5. 3.5 to 5 KB of kernel state (zstd). Woken from disk in 11 ms, it goes on with the client's open connection | the store does not depend on the engine |
| 22 | Sleepers are cheap | 20,000 forks durable in 4 ms; a new process that knows them all, 2,000 with 45 pages of their own: 5 KB of memory each, store opened in 0.09 s | far below N5's 1 MB |
| 23 | A stored native machine can move to another processor | programs keep what `cpuid` told them. The host lets ordinary users trap `cpuid` (9 us per call), so we can show every machine the same features. `xgetbv` does not trap. Not tried: a real move | open, must be decided before the first native template is stored |
| 24 | Replay as an option costs nothing when off | a logged input nobody waits for: 0.11 to 0.15 us, no disk wait. Native code cannot replay; the software engine can, from the same states | keep inputs as an optional log beside the states, never the only form |

Runs 9, 11 to 13 and 15 to 19 vary by up to 2x between passes; the container is shared.

## Kill tests of the best two

* **The store** (`kill`): six threads checkpoint, fork, also from old states, delete and rewrite the log; SIGKILL at a random moment, half the time plus a
  torn log write. 300 kills, 158,546 acknowledged operations, none lost, 10.8 million pages compared.
* **Native process on the store** (`natkill`): a running Python is checkpointed every few ms and its output leaves only when the state behind it is durable; everything is
  killed and goes on from the disk. 93 kills over two runs: output always that of an undisturbed run, nothing told was lost.
* **Do they see bugs?** Seven were planted: answer before the write, blocks freed too early, references to a lost state, no checksum of the tail, record before contents, a forgotten
  page in 200, output before the disk. All caught, two only after the test was improved (a reference in the test itself hid the early freeing; torn batches were first written too crudely).
* A first long native run stopped because the Python ended just as it was to be frozen. That was a race in the test program; fixed, then repeated.

## When may an answer leave?

| Event | Wait for the disk? | Cost |
|---|---|---|
| Command that changed nothing worth keeping (over 75%, from agent-workload.md) | no | finding it out: 0.1 ms scan + the file system's change counter |
| Command that changed files or a live process | yes, before the answer | 0.06 to 0.7 ms beside a command of 28 ms or more: early answers are not worth their risk |
| Named fork, checkpoint, rewind | yes | one record; plus the parent's changes, if the background has not stored them yet |
| Forks for tests | no: only the seeded parent. After a crash the test runs again | 0.1 us |
| `COMMIT` in a database that is kept | yes: pages since the last state | about 0.6 ms for one `UPDATE` (#3) |
| Bytes to the network from a kept machine | yes, or a crash takes back what others have seen | as above |

The order in the log carries dependencies: a fork may be answered before it is durable, and can never survive without its parent.

## Against the needs

| | |
|---|---|
| N1, N2 | not touched. Watching writes costs 0.8 us per page written for the first time after a checkpoint |
| N3 fork and rewind durable in 5 ms | **p50 met**: 0.06 ms with a stored parent, 3 to 3.7 with a migration to store. Tail 4 to 27 ms. Without the background checkpoint a very large change (20,000 dicts) takes 7 ms |
| N4 | not measured |
| N5 | **met** for sleepers and unused forks: 5 KB; their pages are on disk |
| N6 | one store and one key space per tenant, no sharing of pages between tenants. Pages carry checksums against accidents, not against attackers |
| N7 | store, mapping, `PAGEMAP_SCAN` and `userfaultfd` tried as an ordinary user or needing no right. Docker's default profile forbids `userfaultfd` (found by the native session), so comparing with a copy is the normal case: #29. Overlayfs and ptrace belong to the prototype only |
| N8 | format independent of the instruction set: tried with amd64 processes and a riscv64 machine |
| N9 | optional, software engine only |

## What I would build

1. **States that share pages.** Template: one read-only file, sorted page keys. State: parent, kernel state, changed pages, each as words unlike the *template's* page or whole. So no chains, and at most one
   read per page. Log with references only, contents beside it, 4 KiB blocks with counts.
   In mote-store terms: keep its log, group commit, replication and simulator tests; replace the file per session by a shared page area, so that a fork can refer to its parent's pages.
2. **A checkpoint after every command that changed something**, in the background: stop, find (0.1 ms), copy (about 1 ms per 1,000 pages), go on, write. Most forks then are one record.
3. **Wake by mapping** template and whole pages from their files. The state stays referenced as long as a process maps it, or its blocks would be used again under it.
4. **Kernel state as a value with its own version number**, in no engine's terms: mappings, descriptors, signals, and per thread registers and the *used* parts of XSAVE. Pages given back must be recorded as
   gone. So must the `brk` value: without it the first thawed Pythons crashed when they gave memory back.
5. **Deletion**: dropping the last reference frees the blocks, after the deletion is durable. Duplicate search only inside a tenant, in the background; between tenants it would tell one what another has.
6. **Kept checkpoints** should not hold an index in memory (#12): 25 bytes per page in the log are enough until one is used.

**For the server now, without any new engine:** #21 shows today's machine durable in 1 to 7 ms with these states.

## Risks, the largest first

1. **What a checkpoint costs a busy database.** The first writes after it (#27) are solved for small sets (#32), but the stop grows with the pages in use: 14 ms under pgbench every 300 ms (#35), and that with a database of only about 75 MB (calculated).
2. **Slow disks.** Durable forks of a changed parent miss 5 ms on common network disks (#30). Real flushes and power loss could not be tried here.
3. **The tail.** 4 to 27 ms at worst with 922 pages. Pieces of 1 MiB and a limit for background writes are the first remedy.
4. A stored native machine depends on processor features (#23).
5. 1 GB data sets were not tried. Cost follows changed pages, so forks should not notice, but the log's rewrite and the index grow with states.
6. Consistent only at the moment of the stop: threads in a system call must be brought to its border by our kernel. The prototype handles one thread and restarts the call.

## Reproduce

In `mote/arch/state`: `cargo build --release`, then with `B=target/release`, a scratch directory `T` on the disk and captures in `S`:
`scripts/scenes.sh S`; `$B/cap step S/0-base S/1-nothing ...` (#1); `$B/forkio T S/0-base ...` (#2 to 5); `$B/io T` (#7); `$B/forks T S` (#5, 6, 13); `$B/more T S` (#8, 9, 11, 12, 22, 24; `CHUNK_KIB`); `$B/wake T S` (#16);
`$B/nat T` (#18); `$B/natkill T 45` (#19; `PLANT=lose|early`); `$B/natpg T /dev/shm/x` (#20, root); `$B/kill T 100`; `scripts/mutants.sh T 1|2`. `c/*.c` with `cc -O2 -msse4.2`: `dirty` (#14), `shared` (#15), `tmpl` (#17), `cpuid` (#23). `eng/` (#21) needs the
image from `scripts/image-layers.py library/postgres 17-alpine riscv64`.

## Second round: stock multi-process Postgres 17 on the native prototype

`mote/arch/state/nk` puts the machine of `mote/arch/native` (0b55bfe) into the store. The prototype is used as it is; its frames get numbers, and a page known from the last checkpoint is not written again.
Postgres 17.12 from the stock image, 20,000 + 20,000 rows, template of 85,351 pages. Measured here unless marked.

| # | Question | Result | Verdict |
|---|---|---|---|
| 25 | Several sessions, one transaction open, a migration behind it: store, SIGKILL during further work, bring back | 10 processes, 4,157 pages unlike the template, 5 to 10 KB of kernel state. New host process: first answer after 0.3 s, of which 0.27 s load and prepare the template. The transaction continues on its own connection and commits; the others do not see it before; a prepared statement and a temporary table are still there; a new session agrees | **alive** |
| 26 | 50 forks of it, after another kill | all 50 have answered 0.63 to 0.73 s after the start (6 runs), because they share one state that is read and decoded once; 1.5 s if each is read for itself. 25 commit, 25 roll back, all sums right | **yes**, for forks of one state |
| 27 | What does a checkpoint cost, and the first writes after it? | the machine stops for **0.003 ms** (a clone). The next `UPDATE` of 100 rows: 11 ms instead of 4.8 (p50; four runs 6 to 8 ms more). 75 more faults, 243 pages copied: about 50 us per fault, 16 us per page. Copying the pages of earlier writes in one batch: 3 to 4 ms more instead, but then 680 pages count as new and the checkpoint takes 6 ms instead of 4.5 | the cost of a checkpoint is here, not in the stop |
| 28 | Stored at any point, not only between statements? | 872 times at random points inside a migration: stored, thrown away, continued from the store; every sum right, and an open transaction of a second session too | alive |
| 29 | Without `userfaultfd`: private pages copied by the host (`c/private.c`, a program of its own; 64 MB mapped, 40 mappings) | see below | alive |
| 30 | Disks on which a write really takes time | see below | decides N3 |
| 31 | Acknowledged rows | one row per statement, told only when the machine holding it is durable: 25 kills at random moments, each start from the state the last one left, 494 rows, none lost. Telling before the disk: caught, 5 of 12 kills lose a row | alive |

Compared with the postgres session's lazy copies of shared memory (16 KiB for 12 us, their figure): 3 us per 4 KiB page if all four are needed, against our 16. Most of our price is the fault
(stop, message, new mapping), not the copy. Larger pieces are the obvious next step for the native kernel; not tried.

**#29, a snapshot of host-copied private pages**, ms p50:

| Pages written | find (`PAGEMAP_SCAN`) | copy out | compare with the last copy | or: map the copies again | then writing them again |
|---|---|---|---|---|---|
| 139 | 0.46 | 0.10 | 0.04 | 0.24 | 0.25 |
| 270 | 0.35 | 0.20 | 0.09 | 0.47 | 0.50 |
| 1,367 | 0.30 | 1.2 | 0.76 | 2.1 | 2.5 |
| 4,967 | 0.60 | 5.4 | 3.2 | 7.3 | 9.6 |

The host itself lists the pages a process wrote (they are anonymous, the template's are not), so the first snapshot needs no comparison. Later ones do: find, copy and compare cost about 1.5 us for every page written *since
the mapping was made*, while the process is stopped. Mapping the copies again makes the next list exact but costs more and leaves one mapping per run (40 become 2,283). So: compare, up to roughly 2,000 pages per process (about 3 ms, calculated); map again
only when a process has collected more, or at a rewind. Works as uid 65534 too. In a container with Docker's profile it was not run.

**#30, disks.** The root disk has a write cache but is mounted `nobarrier`, and the sandbox refuses to open the device, so **no real flush could be measured here**. Published figures:
AWS gp3 at queue depth 1, 4 KiB with `fdatasync`: 0.87 to 0.93 ms p50, 0.95 to 1.07 p99 ([a vendor's test, November 2026](https://backedblock.io/blog/fio-vs-gp3)), 125 MiB/s unless one pays for more ([AWS](https://docs.aws.amazon.com/ebs/latest/userguide/general-purpose.html));
durable 8 KiB writes p99 1 ms on zonal network disks, 2 ms regional, 0.04 ms "SSD" ([napkin-math, late 2026](https://github.com/sirupsen/napkin-math)); io2 "designed for" under 0.5 ms at 16 KiB, up to 4,000 MiB/s ([AWS](https://docs.aws.amazon.com/ebs/latest/userguide/provisioned-iops.html)).
The store can slow its own writes to such figures (`DISK=us,MiB/s`). So the disks in this table are **emulated**, the rest is measured. Durable after, ms; "100 rows" is p50 / worst of 30, `SELECT 1` and migration are single runs:

| Disk | fork of a stored parent, 1 / 1,000 | `SELECT 1` | 100 rows | migration (1,390 pages) |
|---|---|---|---|---|
| this one | 0.1 / 0.3 | 3.4 | 4.6 / 6.5 | 7 to 9 |
| 0.5 ms, 4,000 MiB/s (io2) | 0.6 / 0.7 | 2.4 | 3.9 / 7.2 | 7 |
| 1 ms, 1,000 MiB/s (network disk, paid up) | 1.2 / 1.3 | 4.2 | 5.4 / 6.8 | 10 |
| 0.9 ms, 125 MiB/s (gp3 as it comes) | 1.1 / 1.3 | 6.2 | 9.1 / 15 | 35 |
| the same, pages packed with lz4 | 1.1 / 1.3 | 5.1 | 7.0 / 11 | 24 |

* 50 forks together cost what one costs (1.06 to 1.16 ms on the network disks): group commit makes the disk's latency a price per batch.
* Bytes, not flushes, are the problem of cheap disks. This corrects #4. The changed words of the migration's 1,390 pages, packed together with zstd, are 408 KiB instead of 5,560 (4 ms on one core); of `SELECT 1` 25 instead of 628.
  Per page, as the store does it now (`PACK=lz4|zstd`), the gain is 2 to 5 times. lz4 costs little; zstd per page is not worth its time. Packing in groups was only measured for size.
* The remaining 4 ms are ours, not the disk's: about 1.5 to 2 ms to encode kernel state that mostly did not change since the last checkpoint, 1 to 2 ms for the pages.
* Contents and record are written one after the other. Writing both at once would save one latency, 0.5 to 1 ms (calculated); recovery then must check the contents of the last batches. Not built.

**The final word on N3.** Fork and rewind points in memory: 0.003 ms, met. Durable, parent already stored: about 1.1 ms on network disks, met everywhere, for 1,000 forks as well. Durable with fresh changes: met at p50 for ordinary statements on
fast disks, just missed on a 1 ms network disk (5.4), clearly missed on gp3 as it comes and for any migration (7 ms and more). So the promise should read: *the fork itself is durable within 5 ms if the parent was stored in the background; otherwise the parent's own
changes come on top*, and background checkpoints decide how often that happens. They are not free: see #27.

**Also learned**
* The log's length decides the start: 1 MiB opens in 8 ms, 33 MiB in 400 ms. Rewrite it at about 8 MiB (then about 0.1 s, calculated).
* `Frame::extent` in the prototype never uses freed frames again. Loading machines with it ran this container out of memory; single frames do not.
* A machine thrown away every 2 ms hardly advances: a fresh one spends that time filling its page tables. Forks and rewinds are cheap, but not free, for the next few ms.
* 85,351 pages of template take 0.17 s to load and 0.09 s to prepare. As a mapped file (#17) that would go away; it needs the prototype's frames to come from files, not tried.

**After changing the store** (parallel writes, packing): 80 kills, 46,572 acknowledged operations, none lost, with and without lz4; all planted bugs of `mutants.sh` caught again.

**Still not tried:** a real flush or power loss, 1 GB of data, Postgres under parallel load while checkpoints run, a move to another processor.

**What I would do next:** first writes in larger pieces, and pages copied ahead compared before they are stored; then encode only what changed since the last checkpoint; then contents and record in one wait.

Reproduce (in commit 73585b5): `nk/mk.sh`; `cargo build --release` in `mote/arch/state/nk`; `B=nk/target/release/arch-state-nk`; `$B T template`; `scripts/nkrun.sh $B T run|back` (kills when durable); `$B T forks`; `$B T mid`; `scripts/ack.py $B T 25 1` (`PLANT=1`);
`scripts/disks.sh $B TEMPLATE WORK "900,125 1000,1000" "none lz4"`; `PLAN=2 AHEAD=1 scripts/nkrun.sh $B T` (#27); `cc -O2 c/private.c` (#29). `c/flush.c` measures real flushes where the block device may be opened.

## Third round: what storing in the background costs

Same machine as in the second round. The prototype is copied and changed by `nk/proto.patch`; `mote/arch/native` itself is untouched. **The machine is now bound to one processor**, as in the native session's runs, which makes it about twice as fast;
so compare within this section only. Measured unless marked.

| # | Question | Result | Verdict |
|---|---|---|---|
| 32 | First writes after a checkpoint (`UPDATE` of 100 rows, p50; 1.9 ms without a checkpoint before it) | see below. Larger pieces: no gain. **Pages in use stay writable and the snapshot gets the copies: 2.1 ms instead of 3.9** | larger pieces **dead**, copying **alive** |
| 33 | Encode only what changed since the last checkpoint | kernel state 0.2 to 0.6 ms instead of 1.2 to 2.2; at most 16 records in a chain, 8 decoded in 3.2 ms | alive |
| 34 | Contents and record in one wait | see below: 0.3 to 1.4 ms less for small changes. A start checks the contents of the states that had not all been confirmed, and cuts the log at the first bad one | alive |
| 35 | How often may the background store? | see below: pgbench **every 300 ms**, agent session **every 30 ms or more often** | decides N3's wording |
| 36 | Finding changed pages inside Docker's filter (`micro/dock.c`, uid 65534) | works, no call refused. 270 pages: find 0.49, copy 0.24, compare 0.14 ms (outside 0.31, 0.19, 0.10); 4,967 pages: 1.1, 6.3, 3.5 (0.6, 5.3, 3.1). The difference is about the noise between runs | alive |

**#32.** A checkpoint shares all pages, so each first write is a fault, a copy and a new mapping. Host-side copying ahead saves faults, not time, because most copies are not needed:

| Way | after a checkpoint / otherwise, ms p50 | faults | copied, but unchanged |
|---|---|---|---|
| 4 KiB per fault | 3.9 / 1.9 | 93 | 144 |
| 16 KiB | 4.0 / 1.8 | 81 | 241 |
| 64 KiB | 5.5 / 2.5 | 72 | 524 |
| pages written recently, within 64 KiB | 4.7 / 2.0 | 60 | 336 |
| **snapshot gets copies, pages in use stay writable** | **2.1 / 1.9** | **20** | 17 |

The last way turns the work round. While the machine stands still, every page that is mapped writable is compared with the last snapshot; if it changed, the snapshot gets a copy. The machine keeps its frames and mappings. A page that stayed the same
for 8 checkpoints is protected again. Price: the stop is 0.5 ms here instead of 0.002, about 2 us per page in use. For the native kernel with host-copied private pages this is the same procedure as #29, and it needs no faults at all.

**#35.** Pairs of time windows with and without checkpoints in random order, storing on the other processors; slower = fewer system calls per ms, mean and standard error. pgbench: 4 clients, scale 5 (500,000 accounts), 660 to 710 transactions/s,
all in memory, so nothing hides the cost. Agent session: a shell writes 400 files, and runs grep, sed, sort, tar, gzip, diff and a query to the resident Postgres.

| Every | pgbench, copying | pgbench, sharing and faulting | stop, p50 / worst | durable after, p50 / worst | pages stored |
|---|---|---|---|---|---|
| 1,000 ms | 1.5% +- 5.4 | 12% +- 11 | 22 / 51 ms | 42 / 145 ms | 3,251 |
| **300 ms** | **4.2% +- 1.8** | 14% +- 3.1 | 14 / 25 | 24 / 136 | 1,418 |
| 200 ms | 9.4% +- 1.8 | | 10 / 19 | 19 / 93 | 947 |
| 100 ms | 16% +- 1.9 | 27% +- 1.8 | 6.8 / 33 | 14 / 140 | 797 |
| 30 ms | 25% +- 3.1 | 55% +- 2.1 | 3.8 / 33 | 9.0 / 211 | 450 |

| Every | agent, copying | agent, sharing and faulting | stop, p50 / worst | durable after, p50 / worst | pages stored |
|---|---|---|---|---|---|
| 100 ms | -3.5% +- 3.2 | 2.8% +- 2.2 | 0.31 / 2.6 ms | 3.1 / 21 ms | 172 |
| 30 ms | -1.5% +- 2.4 | 2.0% +- 2.6 | 0.27 / 2.9 | 2.5 / 82 | 112 |

* So for agents a checkpoint after every command, or 30 times a second, costs nothing this test can see (it cannot exclude about 3%).
* Under pgbench the limit of 5% lies near 300 ms, with the uncertainty shown: two standard errors reach from 1 to 8%. The stop alone is 14 of 300 ms, 4.7%, which fits. The 1,000 ms row is too noisy to show that rarer is cheaper; its stop alone is 2.2% (calculated).
* Half the stop is reading 6,000 pages (24 MB) that lie cold in memory. Checksums instead of comparing: no faster. Three threads: stop 5.7 instead of 8.3 ms, but no visible gain for pgbench. A rule for busy databases: next checkpoint after 20 times the last stop (calculated, not tried).
* The storing thread's own processor time is not in these figures.
* A client of the database sees the stop as a delay of 14 ms, three times a second. That may matter more than the 4%.
* Coming back depends on what differs from the template: this state after pgbench has 109,725 pages (430 MB) and takes 1.3 s to read. Such a machine should become a template of its own.

**#34, one wait against two**, durable after, ms; single runs, "100 rows" p50 / worst of 30. The disks are **emulated** as in #30:

| Disk | `SELECT 1` | one row | 100 rows | migration (1,130 pages) |
|---|---|---|---|---|
| 0.5 ms, 4,000 MiB/s | 1.7 (two waits 2.0) | 2.5 (3.3) | 2.1 / 3.8 (2.7 / 5.3) | 7.0 (7.9) |
| 1 ms, 1,000 MiB/s | 2.2 (3.3) | 3.7 (4.6) | 2.6 / 5.3 (3.8 / 6.6) | 9.0 (11) |
| 0.9 ms, 125 MiB/s (gp3 as it comes) | 3.3 (4.7) | 7.9 (8.9) | 4.8 / 12 (5.9 / 13) | 33 (34) |

**N3 again.** Fresh changes of ordinary statements now meet 5 ms at p50 on fast and on 1 ms network disks, the latter missed in the second round; one updated row on gp3 and any migration still do not. The adopted wording stands: *within 5 ms if the parent was stored in the background,
otherwise its own changes come on top.* For agents that is the rule, not luck. For a database under full load the parent is at most 0.3 s old, and a fork of *now* has to store about 1,400 pages: 24 ms at p50.

**Two mistakes found while testing, both in the copying checkpoint**
* If all pages of an idle process had become protected again, the snapshot shared the whole address space object, and the test "is this page ours alone" looked only inside it. The running machine then wrote into the snapshot. The tests until then had passed: 50 forks, the open transaction, pgbench's
  own sums; only checksums of every page of every snapshot, taken twice, showed it. **Whoever builds this needs that test.** After the fix: 1,412 checkpoints, no writable page belongs to a snapshot, 290 compared with the stopped machine page by page. The tables were measured after the fix, except the
  columns "sharing and faulting", which do not use this code. The remarks on checksums and three threads are from before it.
* Checksums filed under a frame's number could give the wrong page after the frame was used again. Found by reading; replaced by comparing bytes.

**Kill tests of the new code.** 25 kills with sharing (1,398 acknowledged rows) and 25 with copying (2,253): none lost; answering early is caught (2 of 12 kills lose a row). A migration stored and continued 86 times at random points: all sums right. Store alone: 75 kills, three modes; with one wait also with contents up to
20 ms late. `mutants.sh 1|2|3`: all seven planted bugs caught, among them "answer without the contents" and "no look at the contents at the start". 50 forks after a kill: 0.47 s.

**Not done:** finding changed pages on the native prototype with memory that the host fills and copies itself; that version did not exist yet (at 0b55bfe). Real flushes, power loss, a larger database.

**Next:** the same on that version; a stop that does not grow with the pages in use (compare while the machine runs, look again only at what changed meanwhile); a rule for when a changed machine becomes its own template.

Reproduce (in commit aa1128e): `nk/mk.sh`, build in `nk`, `$B T template`, then on a copy of `T`: `[COPY=1] [PIECE=4|16] [WARM=16] scripts/nkrun.sh $B T` (#32); `TWO_WAITS=1 FULL=1` for the old ways (#33, 34); `WIN=2 SECS=60 [CLONE=1] $B T bench pgbench|agent 300 100 30` (#35), with `VERIFY=1` for the test of the snapshots and `PLANT_KEEP=1` for its test;
`[COPY=1] scripts/ack.py $B T 25 3`; `dock LIST c/private 300 40` (#36).

## Fourth round: the common base, several CPUs

`mote/arch/state/sm` takes the place of `nk`: a copy of `mote/arch/base` with `sm/proto.patch` (about 270 lines: encoding against an earlier state of the same machine, and the checkpoint that keeps pages writable).
The store itself is unchanged. A checkpoint is `Smp::freeze`, copy, `thaw`; encoding and writing follow on another thread. Measured here, 4 vCPUs, which guest and storing thread share.

| # | Question | Result | Verdict |
|---|---|---|---|
| 37 | Does everything survive the move? | 10 processes, open transaction, migration: kill and continue; 50 forks answer 0.50 to 0.63 s after a kill, on 1 and on 4 CPUs | alive |
| 38 | Stored while 4 CPUs work | programs that check themselves (40 threads; the pool for small mappings, also with forks; copy on write; unmapping; protection): stored about 200 times each while running, four stored copies of each loaded again and run to their end: 0 errors. The same with memory commands delayed on purpose (`PK_LAG=100`) | alive |
| 39 | A migration beside two busy sessions, stored at 435 random points, half of the time thrown away and continued from the store | all sums right | alive |
| 40 | Three clients at once, each told only when a machine with its row is durable | 280 kills, 25,463 rows, none lost; 100 of them with contents up to 10 ms late, 20 without the copying checkpoint. Only the 150 with `STEP=1` are strong evidence, see below | alive |
| 41 | What storing costs on several CPUs | table below | worse than on one |
| 42 | Let the CPUs that stand still compare the pages | 4 CPUs: the stop falls from 17 to 19 ms to 12 (300 ms) and from 12 to 8 (100 ms) | alive, on by default |

**#41.** Slower by (mean and standard error), and stop p50. Pairs of windows as in #35; pgbench with 4 clients; the agent session of #35 once per CPU. All without #42 except the last row:

| CPUs | pgbench 1,000 ms | 300 ms | 100 ms | 30 ms | 100 ms, sharing and faulting |
|---|---|---|---|---|---|
| 1 | 4.8% +- 1.6 (25 ms) | 4.8 +- 4.7 (16) | 12 +- 2.0 (9.1) | 27 +- 2.0 (4.9) | 30 +- 1.9 |
| 2 | 7.8 +- 1.6 (27) | 5.9 +- 2.6 (19) | 18 +- 1.4 (9.9) | 35 +- 1.3 (5.7) | 39 +- 1.5 |
| 4 | 11 +- 3.1 (19) | 5.2, 14 and 11 in three runs (17 to 19) | 16, 17 and 22 (11 to 13) | 37 +- 1.5 (6.5) | 37 +- 1.4 |
| 4, all CPUs compare | | 9.7 and 6.1 (12) | 16 and 16 (8) | | |

| CPUs | agent sessions, 1,000 ms | 300 ms | 100 ms | 30 ms | 100 ms, sharing and faulting |
|---|---|---|---|---|---|
| 1 | 1.0% +- 2.0 (0.9 ms) | -3.7 +- 3.4 (0.7) | -5.9 +- 3.2 (0.6) | -5.5 +- 2.8 (0.6) | -6.5 +- 5.3 |
| 2 | 0.7 +- 2.5 (1.3) | -0.6 +- 2.8 (1.0) | 2.2 +- 2.5 (1.0) | 3.9 +- 2.8 (0.9) | 3.3 +- 2.2 |
| 4 | 2.1 +- 1.7 (2.1) | 1.6 +- 1.2 (1.7) | 5.6 +- 1.4 (1.8) | 15 +- 1.0 (1.8) | 12 +- 1.2 |

* **The third round's "nothing measurable for agents" holds for one busy CPU, not for four.** With four sessions at once the limit of 5% lies near 300 ms, for pgbench above it (repeats in #44; the 1.6% in the table was one lucky run); there the runs differ by more than their standard errors, so take 5 to 14% as the figure.
  In the 4-CPU rows the storing thread also takes time from the guest, because this host has no fifth processor.
* Minus signs mean noise of that size, not a gain.
* Durable after, p50: agents 2.6 to 13 ms, pgbench 10 to 63 ms.
* A rule instead of a fixed interval still seems right: after every command for an agent, and at most a twentieth of the time standing still for a database.

**What the base demanded**
* The base keeps counting a reference that was given up until every running lane has carried out its unmaps. So the pages the snapshot had just got copies of still looked shared, and all were protected again: safe, but the copying was for nothing (124 faults instead of 16). While all CPUs stand still the checkpoint may drop them at once
  (`leave_limbo`). That this is safe is argued from the rule, and #38 with `PK_LAG` passes; I did not build a version that drops them too early to show that #38 would notice.
* The pool stays usable only if all of its pages stay writable.

**A test that proved nothing, and why.** Told to answer before the disk, three overlapping clients lost a row in only 1 of 50 kills. A statement answered in this snapshot was mostly under way in the last one, and the restored machine simply finishes it.
That is a real property of storing whole machines, but it blinds the test. When all clients wait for each other (`STEP=1`), the same mistake is caught 12 times in 20 kills, 27 times with late contents (counted per client and start), and the correct order never in 150. The emulated disk (`DISK=`) does not help here: it writes first and waits then.

**On the newest base** (87d4ea3, real capabilities) the patch applies unchanged. Repeated there on 4 CPUs, all passed: kill and continue, 50 forks (0.59 s), 20 of the kills above, the early answer caught (6 times in 10 kills), three of the programs of #38, #39 (6 of 6), and 68 snapshots compared page by page.
The table of #41 and all other numbers are from the base before it (2b801bd). Processor: Intel Xeon, 2.1 GHz, 4 vCPUs. I did not run under Docker's seccomp profile or as an ordinary user in this round, and not the base's own test programs without the store.

### Waking, and two leaks

| # | Question | Result | Verdict |
|---|---|---|---|
| 43 | Why does getting 4,100 empty pages for a woken machine take 10 ms? | a thread of the host that has once called `Smp::with` never gives a page back. 90 wakes: 931,584 pages (3.6 GB) in use where 85,812 are right. With the fix exactly 85,812 | **defect in the common base**, fix in `sm/proto.patch` |
| 44 | Did the leak distort the cost table (#41)? | 3 runs each in turn, 4 CPUs, without the fix / with it. pgbench 300 ms: 10.4, 10.5, 8.0 / 12.3, 8.5, 7.9%; 100 ms: 17.9, 16.1, 19.8 / 15.8, 16.7, 16.9%. Agents 300 ms: 5.4, 2.8, 4.3 / 4.4, 5.9, 3.7%; 100 ms: 7.7, 7.3, 8.2 / 4.8, 6.0, 6.5% | hardly |
| 45 | How fast does a sleeping machine come back? | table below: 7 ms | goal of 5 missed |
| 46 | Does the list of pages of a stored machine stay as long as the machine is large? | no: 2,838 of 8,070 entries said "gone". Fixed: 5,168 | **defect in my store**, fixed |

**#45.** 4,141 own pages, template in memory, the store's file in the page cache, 40 wakes each, ms (p50), 4 CPUs, second of two runs:

| | pages to put them in | reading | decoding | start | first answer | all p50 | p99 |
|---|---|---|---|---|---|---|---|
| as stored while running (up to 7 records), one thread | 0.5 | 11.4 | 13.9 | 0.1 | 4.0 | 30.0 | 35.1 |
| one full record before sleep, one thread | 0.2 | 8.1 | 2.9 | 0.2 | 2.7 | 14.0 | 24.3 |
| the same, four threads read | 0.2 | 3.5 | 2.6 | 0.2 | 2.7 | 9.2 | 10.8 |
| the same, decoded meanwhile | 0.2 | both 3.9 | | 0.1 | 2.5 | **6.8** (7.0 in the first run) | 7.4 |

With 1 CPU in the guest 8.4 ms. Before the fixes the first row was at 49 to 52 ms. The full record costs about 20 ms of writing once, before sleep; nobody waits for it.
Decoding and the first answer alone take 5 ms, so reading only what is touched would just reach the goal (calculated) and needs pages without contents in the base. For machines that have used less memory it is reached sooner: reading grows with the pages. From a disk instead of the page cache it is slower; not measured.
This path is in the test `wake` only; `back` and `forks` still load the old way.

**#43.** `with` switches on, for the calling thread, that pages given up are kept until all CPUs have unmapped them. It never switches it off, and the next `with` begins a new list and forgets the old one: pages on it are lost, not late. The fix ends it after the unmaps.
`drive` hands its callback the machine as well and was covered only because of the defect; it now does the same as `with`. After the fix all of #38 with `PK_LAG=100`, #39, 25 kills of #40 and 82 snapshots compared page by page passed again. `wake` now fails if pages of finished machines stay in use, and does fail without the fix.
**#46.** Checked with the kill test of the store: 75 kills, 57,328 acknowledged operations, 80 rewrites of the log; a version that forgets deletions when rewriting is caught in 2 of 2 runs.

**Risks now.** The stop on a busy database is still the largest: 12 ms with 7,400 pages in use, and it grows with them. Then: a sleeping machine needs 7 ms to its first answer against the goal of 5, see #45. `Smp` machines also keep their threads; 50 forks run 4 at a time.

**Not done:** real flushes, power loss, databases over about 75 MB (calculated), the door's list of prepared sessions (`Rooms`, [arch-postgres-native.md](arch-postgres-native.md)) in the store. Machines woken more than once from one state are not given new randomness here; the product must do so (same report).

Reproduce: `sm/mk.sh`, `cargo build --release` in `sm`, `B=sm/target/release/arch-state-sm`, `CPUS=1|2|4`; `$B T template`, then on copies of `T`: `scripts/nkrun.sh $B T [run|back]`, `$B T forks` (#37); `$B T guest BIN 5 ARGS` with `mt` and `evil` of `base/guest` (#38); `$B T mid` (#39);
`[STEP=1] [PLANT=1] [DATA_LAG_US=10000] scripts/ack.py $B T 25 1` after `run` (#40); `[CLONE=1] [THREADS=1] SECS=30 $B T bench pgbench|agent 1000 300 100 30` (#41, 42); `VERIFY=1` and `PLANT_KEEP=1` as before; `$B T wake` after `run` (#43, 45); `kill DIR 25 5` from `src/bin` (#46).

## Fifth round: a short stop

All on 4 CPUs of the common base, host with 4 vCPUs (Intel Xeon, 2.1 GHz), so the storing threads take time from the guest. Numbers are measured unless marked.

**The idea.** Stop only to clone and to note which pages were writable. Everything is shared then, so the snapshot's pages cannot change. While the machine runs on, a helper compares or copies them for the snapshot, 128 at a time, and gives the machine the right to write again, before most of them are written (`Smp::snapshot`, `Smp::hand_back`).
Under the kernel's lock it checks for each page that the machine is its only owner by then and still has it in the same place.

| # | Question | Result | Verdict |
|---|---|---|---|
| 47 | Protect unchanged pages sooner, still copying during the stop | stop 9 to 11 ms at 300 ms, 3.5 to 5 at 100 ms, cost at 100 ms up to 30% | dead |
| 48 | Copy after the stop | table below | alive |
| 49 | Hand back every page in use? | no: about 19,000 changes of permission per checkpoint, 110 ms of the host kernel's time, pgbench 24 to 29% slower | only those written since the last snapshot, if more than 2,000 are in use |
| 50 | Small transactions | first update after a checkpoint / otherwise 2.8 / 2.1 ms, stop 0.3 ms. With the rule for many pages 4.5, with a plain clone 5.1, copying during the stop 2.8 but 1.2 ms of stop | below 2,000 pages keep quiet ones for 8 checkpoints |
| 51 | A rule that picks the interval: 20 us of loss per page written, at most 5% | agents: chooses about 0.3 s, costs 5.9 and 6.6%. pgbench: goes to its limit of 5 s and still costs 18% | works for agents, **fails for a database at full speed** |
| 52 | Docker, uid 1000, no capability, no new privileges, default seccomp profile | 8 programs with `PK_LAG=100`, migration, kill and continue, 50 forks (0.60 s), 25 kills with 3 clients, waking in 7.0 ms: all passed. This was the version before the 2,000-page rule of #49 and #50 | alive |
| 53 | A database of 1 GB (pgbench scale 65) | 1,000 ms: 10% slower, stop 2.3 ms; 3,000 ms: 30% slower, stop 3.0. Sums right in the stored machine. Loading it: 2.6 GB in 3.7 s and 0.4 s of decoding | the stop holds, coming back does not |

**#48**, three runs each in turn. Slower by / stop p50 / durable p50. "Helper" is the version that hands back only written pages:

| | copy during the stop | plain clone, writes fault | helper |
|---|---|---|---|
| pgbench, 1,000 ms | 5 to 12% / 32 ms / 75 ms | 12 to 16% / 1.3 / 34 | 10 to 13% / 2.4 / 146 |
| pgbench, 300 ms | 11 to 13% / 17 / 37 | 19 to 20% / 0.8 / 20 | 18% / 1.2 / 55 |
| pgbench, 100 ms | 19 to 22% / 9.8 / 21 | 38 to 44% / 0.5 / 9.5 | 31 to 36% / 0.9 / 24 |
| agents, 300 ms | 0 to 4% / 1.9 / 11 | 3 to 5% / 0.3 / 8.2 | 2 to 4% / 0.4 / 13 |
| agents, 100 ms | 5 to 8% / 1.8 / 8.3 | 8 to 10% / 0.3 / 6.6 | 6 to 10% / 0.4 / 11 |

* **For a large database the helper is only a little better than a plain clone**, and its snapshot is durable later, because the helper finishes before anything is written. Under 1 ms at 300 ms only the plain clone gets (0.8). p99 of the stop is 5 to 10 ms for the helper at 300 ms, 3 to 19 for the clone: I think lanes that wait for a processor, not shown.
* What I would build: the helper as it is now for agents and small transactions, where it wins clearly. For a database, copying during the stop where throughput counts, the helper where the pause counts.
* The pgbench figures of the same version differ between series of runs by more than their errors (#41, #44): compare only within a table.

**Is it safe?** Each snapshot is checked: with `VERIFY=1` no page of it may be writable for the machine, nor change later; 53 snapshots of the final version compared page by page, 82 of the one before it in Docker. With `PLANT_HAND=1` pages are handed back although a snapshot still holds them: caught under pgbench at once; the agent workload did not show it in 10 s.
Kills with the final version: 25 more, 2,701 rows, none lost. In Docker 25, 1,680 rows, none lost; the early answer (`PLANT=1`) is caught there 24 and 18 times in 25 kills each.
A first try of that control in Docker, 10 kills, had caught nothing: ten are too few.

**On the newest base** (merged into this branch, patch unchanged), all passed: kill and continue, 50 forks (0.55 s), 10 kills with 3 clients (1,344 rows, none lost), waking, three programs with `PK_LAG=100`, the migration, 69 snapshots compared, the planted mistake caught. pgbench every 300 ms: 14% +- 2.8, stop 1.4 ms.

**Risks now.** A large database: its stored form is read whole before it can answer. Pages loaded on first touch are the remedy for this and for the 7 ms of a sleeping machine, and need a change in the base. Then the throughput of a database that is stored while it works at full speed.
**A defect that remains:** when the store is full, the storing thread ends with an error and the machine goes on without being stored. The product must stop answering then. Found when 1 GB met the 4 GB file of the test.

**Not done:** an agent and a database in one machine, stored every 300 ms and killed at random over a long time; real flushes, power loss; `checkpoint` (copying during the stop) is still public on `Cpus` and trusts its caller that all lanes stand still.

Reproduce: as in the fourth round; `HAND=0` copies during the stop, `CLONE=1` shares only; `$B T bench pgbench|agent 0` lets the rule choose (`GOAL=5`, `COST=20`); `SHOW=1` prints the counters; `scripts/docker.sh T /state/sm/target/release/arch-state-sm /w ...` for #52; `DATA_GB=16 $B T template`, `SCALE=65 SECS=50 $B T bench pgbench 3000 1000` for #53.

## Sixth round: all in one machine, and a cold start

On the base at `b739bac`, 4 CPUs, same host. Repeated on the main branch at f605c81, patch unchanged, all passed: kill and continue, 50 forks (0.46 s), waking (7.1 ms), three programs with `PK_LAG=100`, 10 snapshots compared, 30 kills with 3 clients, 30 kills of #54.
The fix for the leak (#43) is part of the base now, my version of it is gone.

| # | Question | Result | Verdict |
|---|---|---|---|
| 54 | Agents, a database and a client in one machine, stored about every 300 ms, host killed at random | 110 kills, 340 times stored: rows told to the client, transactions of pgbench and rounds of the agents never fell behind what was durable, the bank added up at every start, both agents and pgbench still worked. 40 kills more before that, same result. Stop 0.28 ms p50, 1.4 p99; durable 16 / 61 ms | alive |
| 55 | Would that test notice an answer that is too early? | with contents delayed by 60 ms: 4 times in 40 kills | yes |
| 56 | The kill and fork tests with the fast loading | 15 kills with 3 clients, 1,954 rows, none lost; migration; 50 forks 0.45 s after a kill (0.50 to 0.63 before); a machine stored while running answers after 18 ms (30 before) | alive, the old way is gone |
| 57 | A sleeping machine whose pages are not in the page cache | 14.8 ms (p50 of 40), p99 18 to 25; in the cache 7.3. Reading takes 11 ms then | goal of 5 missed by more |
| 58 | Copying during the stop only through `Smp::checkpoint`, which parks all CPUs and checks it | passes with `PK_LAG=100`. Without parking (`PLANT_RUNNING=1`) the stored copies hang: threads that were running are not in them | alive |

* **#57** is this host's virtual disk. The host below it may still have had the data in memory, so a real disk can be slower. Loading on first touch would help here most: 11 of 15 ms are reading.
* **#58 does not settle one point**: dropping kept pages early (`leave_limbo`) is wrong while a CPU runs, but in the control the running machine stayed right and only its copies were broken. The rule is now enforced by an assertion; no test shows a violation by its own symptom. The default way (`Smp::snapshot`) does not need it.
* The page-by-page check now takes the checksums during the stop and compares them with the finished snapshot. Before, it always used the copy during the stop, so it had not tested the new way itself; for that only the check for writable pages counted. Now: 52 snapshots of the new way and 53 of the old one, all equal.
* Two mistakes in my test, for whoever uses it: values *seen* after a start may fall back after the next kill, only durable ones may not; and the output of other processes was mixed into that of the probe.

**Not done:** real flushes, power loss, loading on first touch, stopping the answers when the store is full, this round in Docker.

Reproduce: `sm/mk.sh`, build, `$B T template`; `scripts/soak.py $B T 110 6` (#54), `PLANT=1 DATA_LAG_US=60000 scripts/soak.py $B T 40 5` (#55); `COLD=1 $B T wake` after `run` (#57); `HAND=0 [PLANT_RUNNING=1] PK_LAG=100 $B T guest ...` (#58).

## Seventh round: a full store, a large database, damaged pages

4 CPUs, same host, base of the main branch at f605c81. Repeated at 8037d2a, same patches, all passed: kill and continue, 50 forks, waking, 20 machines with damaged pages, two programs with `PK_LAG=100`, 10 kills of the machine with everything. All numbers measured. The disk is virtual; a real one can be slower.

| # | Question | Result | Verdict |
|---|---|---|---|
| 59 | A disk without a free byte | 10,000 checkpoints, 1,000 forks, 995 drops, 7 rewrites of the log, all right. The two logs and the two places of `SUPER` have their size from the start and are used in turn. Before, a rewrite needed a new file; by reading, a failure there left everyone waiting for ever | in |
| 60 | The store's own room is used up | A checkpoint fails before it changed anything, blocks are not leaked, forks and drops work; after one drop it works again. If a write fails (a file system that promised too much), it is repeated and `trouble()` says why; nothing is acknowledged meanwhile; 26 ms after space came back it was stored | in |
| 61 | What the machine does then: `FULL=stop` (default) or `FULL=go` | `stop`: stands still, answers wait, same copy tried again. `go`: a note in the store first, then it goes on. 72 kills each: no row lost that counted as stored; with `go` about 2,400 of 18,600 rows answered *after* the warning were lost, and every start knew it. Controls (keep believing that a failed page is stored; no note; answer too early): all caught | in |
| 62 | **Bug**: log rewritten while contents of a state are on their way, then a crash | the start ends the log at that state, and in a rewritten log acknowledged machines stand behind it. Merged version: lost in 11 of 12 rounds of a targeted test with contents up to 400 ms late; now 0 of 12. The rewrite waits for those contents | fixed |
| 63 | A start looks only at contents written since the last mark | store with a 2 GB state opens in 0.2 to 0.5 s instead of 0.8 to 1.8 | in |
| 64 | Pages read when somebody looks at them, with the mechanism of the density session | 1 GB database (509,532 pages): 421 read for the first answer. But 485 ms of bookkeeping, page by page | see 65 |
| 65 | The same in runs: one entry per 64 cold frames, runs of numbers in the kernel record, sorted lists instead of hash tables | machine there after 21 to 24 ms, **first right answer 41 ms p50**, p99 59 to 88; empty cache 60 to 63 ms, p99 88 to 106. All contents first: 354 ms. The first time after a start of the host about 20 ms more (list of the page numbers) | goal of 50 ms met at p50 |
| 66 | Read neighbours with a page (4 to 32) | 4 ms at best, up to 2.7 times the pages | rejected |
| 67 | The small machine (4,013 pages) | 6.4 ms, empty cache 10.5 (contents first: 7.0 and 15.7). Goal of 5 missed | in |
| 68 | One bit wrong in one page in 20, 300 or 3,000 in the store | 180 machines: 63 right answers, 117 ended with an error that names the page, **0 wrong**. An ended machine could not be stored. A healthy machine in the same process was right 180 times. Control, going on with zeros: 16 of 30 wrong, sums among them | in |
| 69 | Kill tests again with this way of loading | 75 kills of the machine with agents and pgbench, 40 with three clients, 24 around a full store: nothing lost; 9 snapshots compared; 50 forks 0.57 s | alive |
| 70 | **Loss of power at every point** (`bin/power`): four threads checkpoint, fork, go back, drop, add a template and rewrite the log; every write is recorded. For each moment: ended writes are there, each one under way is there, missing or torn, in all combinations | 150 rounds, 21,941 moments, 211,967 disks opened, up to 5 writes under way, 448 rewrites: everything acknowledged was there, for all machines in the store, contents right. Where opening writes itself, power failed at each point of that too (16,600 moments) | alive |
| 71 | Would it notice? | leaving out the flush of any one of the seven kinds of write (contents, records, rewrite, its rest, `SUPER`, template, directory): all seven caught. Four planted bugs caught, the one of #62 in the first round | yes |
| 72 | What are the 20 to 25 ms more with an empty cache (#65)? | about 430 single reads one after the other, 48 us each. Asking for the pages of the last waking at once, before decoding: **43 to 44 ms instead of 67**; with a list from another query 47 to 49. Small machine 6.5 instead of 9.3 | works, the list is not stored yet |
| 73 | `reads` and `fresh` of the base, stored every 5 ms, copies continued with loading on first touch | 0 wrong, also with `PK_LAG=100` | alive |

* **What #70 assumes:** a write with `O_DSYNC` that has ended survives, so the disk must honour flushes; sectors of 512 bytes arrive whole; the files' sizes and places on the disk are settled when the store is created. A cut during creation is not tested. It replays recorded writes; no real power was cut.
* A write that failed is done again in full, with the same bytes. A later flush that succeeds is never taken as proof.
* **What first touch costs:** whoever reads everything waits longer: a sum over the whole 1 GB table takes 2.1 s, 1.2 with all contents first. Reading on in the background after waking is not built.
* **After a crash of the host** the 1 GB machine needs, from the start of the process, 0.2 to 0.5 s for the store, 0.35 s for the template and about 60 ms for itself (*sum calculated*). The first two are paid once for all machines.
* A machine that has not looked at all its pages keeps the state it woke from, and with it that state's blocks.
* `FULL=go` covers a full store. When the disk itself refuses writes, answers wait under both rules.
* The layout of the store on disk changed. Stores made before do not open.

**Not done:** what a real flush costs, a real loss of power, this round in Docker, `FULL` in the combined test, compressed contents with the 1 GB database.

For the base: `sm/density-cold.patch` is the part of the density session's patch that this needs, unchanged; `sm/cold-runs.patch` is my change to it (same interface, with a test); `sm/proto.patch` is the rest.

Reproduce: `full DIR TMP` on a small tmpfs (#59, 60); `scripts/full.py $B T stop|go 40 11` after `run`, with `PLANT_UNDO=1`, `PLANT_NOTE=1` or `PLANT=1` for the controls (#61); `cut DIR` (#62); `$B T big`, then `[COLD=1|EAGER=1] $B T lazy 5 2 "select ..." 40` (#64, 65); `$B T wake` (#67); `$B T hurt 60 300`, control `PK_READON=1` (#68); `power DIR 150 9` on a tmpfs, control `FORGET=records` and so on (#70, 71); `COLD=1 AHEAD=1|other $B T lazy ...` (#72).

## Eighth round: failing writes, creation, cold starts, scans, Docker

All measured with 4 CPUs on a virtual disk, unless marked. The 1 GB database is the one of #65 (509,532 pages).

| # | Question | Result | Verdict |
|---|---|---|---|
| 74 | Loss of power while the store is **created** (`CREATE=1 power`) | listing the writes showed a gap: `create` never flushed the parent directory, so a store that had just been created could be missing as a whole. Now `SUPER` comes last, by rename, and the parent is flushed. 60 rounds with failing writes, 69,033 disks: opens empty and works, or can be created again. `create` no longer writes over a store that is there | fixed |
| 75 | **EIO**: one write in six fails, and whether its bytes arrive is open; power is cut at every point as in #70 | 120 rounds, 234,796 disks, up to 10 writes open: nothing acknowledged was missing, for any machine | alive |
| 76 | Controls for #74 and #75 | taking the next success at the same place for granted (`TRUST=1`, what a second `fsync` tells on Linux): caught, also in `create`. Every kind of flush left out: caught (7 kinds, and 4 in `create`) | caught |
| 77 | A damaged **template** | the control "template not flushed" ended the whole process with SIGSEGV: the file was mapped and its header believed. Now its header, length and order of keys are checked when it is opened, and the store says which one is damaged. Its pages still have no checksum | fixed in part |
| 78 | The **list of pages needed first**, kept in the log (a hint, never waited for), asked for before decoding | cold cache: **40 to 42 ms** p50, against 49 to 67 without. The list of another query does as well. Warm: 36 ms with and without. (The "p99 56 to 81" given here at first was the slowest of 40 runs, not a p99: see #86) | alive |
| 79 | **Reading on**: whoever reaches the 16th page of a group of 64 with the ones before it read has two threads fetch the next eight groups | sum over the 1 GB table: 1.22 s instead of 1.88 warm, 1.91 instead of 3.76 cold. All contents loaded first: 0.69 warm, 1.38 cold, so a scan still costs up to 0.5 s more. Small machine and 50 forks: no difference | alive |
| 80 | `reads`, `fresh`, `evil cow`, `evil unmap` with #79 | 0 wrong, also with `PK_LAG=100` and in copies continued from the store | alive |
| 81 | Kills with #78 and #79 in place | 25 of the combined machine, 20 with three clients, 40 of the store alone, 30 around a full store (15 for each rule): nothing that counted as stored was lost. 60 damaged machines: 13 right answers, 47 ended with an error, 0 wrong | alive |
| 82 | The round **in Docker**: ordinary user, no capability, Docker's own seccomp profile | start, 50 forks (545 ms), sleep (6.5 ms p50), `reads`, `fresh`, `evil cow`, 60 damaged machines, 10 kills, 20 rounds of `power`, 8 of `CREATE=1`: all pass | alive |

* **`flushcost DIR`** is for the operator of a real disk. It uses the store's own code in a new directory there, needs 1.5 GB and about 12 s, removes the directory, and prints what a durable fork, 10 to 10,000 changed pages, 16 machines at once and a cold start cost, and whether the goal of 5 ms is met. Here: fork 0.06 ms, 100 pages 0.6, 1,000 pages 2.8, 10,000 pages 28 (missed). **These are not the figures of a real disk:** a flush costs nothing here (0.05 ms against 0.04 without), and the program says so. It cannot tell a disk that keeps its cache through a loss of power from one that is never told to flush.
* Two mistakes in the tests, both found by looking at a missing verdict: helper threads made `forget` count a frame twice (fixed, test `reading_on`); `hurt` ran for ever when machine 1 had been replaced by `guest`, because the test's client repeated a send that was never accepted. It now ends after 10 s, or at once if the machine is lost.
* **Not done:** a real loss of power and a real disk; EIO of the directory flush after a template's rename; checksums for the pages of templates; `remove_base`; `soak.py` and `kill` with failing writes; a list per machine while several start at once (the prototype records one at a time).
* **To repeat:** `power DIR 150 9` on a tmpfs, with `EIO=6`, `CREATE=1`, controls `TRUST=1`, `FORGET=fill` and so on; `COLD=1 AHEAD=1 $B T lazy 5 2 SQL 40`, `PK_AHEAD=0` switches #79 off; `scripts/docker.sh DIR ...`.

## Ninth round: damaged templates, the slowest wakes, 50 at once

Measured with 4 CPUs on a virtual disk.

| # | Question | Result | Verdict |
|---|---|---|---|
| 83 | One damaged page in a **template** (`badbase`) | before: wrong contents, unnoticed (7 machines in the first rounds). Now each page has a checksum, checked at every read, and is read with `pread`: from a mapping, a page the disk cannot read would end the process. 60 damaged pages, 23 other damages (header, keys, half a file, empty, missing): the store opens each time, all 80 machines are known, those of the other template are right in every page, 0 wrong | fixed |
| 84 | The trap in it | the start looks at the newest contents to see whether they arrived. If it unpacks them against a damaged template, they look missing, the log is cut there, and **machines that were acknowledged are gone** (control `start-decodes`: 40 of 80). Now it compares only the checksum of what was written | avoided |
| 85 | The same with whole machines (`tmpl`), a large and a small question on one damaged template | 150 rounds, 300 machines, one page in 300 to 4,000 damaged: 145 right, 155 ended with an error, 0 wrong; in 25 rounds only one of the two ended; a machine on a whole copy in the same process was always right. Control `PK_READON=1`: 53 wrong of 60 | alive |
| 86 | What are the **slowest 1%** of the cold wakes waiting for (1 GB, 600 runs each)? | not for the disk: about 1 ms of misses or less on average. They use more processor time (52 to 64 ms on average against 32 to 36, the first wake of #87 included). **Why is only partly known:** in the last series a fixed calculation beside them was also nearly twice as slow (10.5 ms instead of 5.9), so there the host was slower; in the two series before, it was as fast as ever (6.0 against 5.7), and the cause is open. p99 45 to 56 ms in four series, p50 35 to 39 | not the disk; rest open |
| 87 | The slowest of all is the **first after a start of the process**: 111 to 126 ms | when a page is mapped, its neighbours are too if they lie in one run; cold pages counted, so each fault looked at up to 4,096 of them for nothing. A cold page now ends the run: **57 ms**; the median went from 37 to 35 | fixed |
| 88 | **Templates on first touch** | loading one read all of its 85,901 pages, 200 ms of it to look for equal pages, which had been done when it was made (`seal_stored`). Now none is read: first answer 107 to 126 ms after the start of the process (about 360 before), **50 forks after a crash 221 to 306 ms** (about 500 before) | alive |
| 89 | **50 different machines wake at once**, 5 with 1 GB, 45 small, nothing shared on the disk, empty cache, new process | below | alive |
| 90 | The flush of the **directory** fails after a template's rename (`NAMES=2`), with `EIO=6` and a loss of power at every point | 120 rounds, 271,886 disks: nothing acknowledged missing. The template is written anew, because a later flush proves nothing. Control `TRUST=1`: caught. While a store is created: 142 failures, each time an error and nothing that opens | alive |

**#89**, three rounds each, all with `AHEAD=1` unless marked. ms from the common start, p50 / slowest:

| | all answered | 45 small | 5 with 1 GB | memory of the process |
|---|---|---|---|---|
| 4 at a time, mixed | 476 to 607 | 248 to 270 / 447 to 570 | 335 to 480 / 476 to 607 | 455 to 716 MiB |
| 4 at a time, large ones first | 451 to 499 | 298 to 345 / 451 to 499 | 115 to 141 / 185 to 265 | 455 to 707 |
| 4 at a time, large ones last | 484 to 551 | 191 to 219 / 345 to 380 | 431 to 488 / 484 to 551 | 455 to 716 |
| 8 at a time, mixed | 438 to 515 | 217 to 269 / 404 to 466 | 340 to 381 / 438 to 515 | 455 to 727 |
| all 50 at a time | 394 to 435 | 258 to 294 / 382 to 425 | 393 to 424 / 394 to 435 | 455 to 734 |
| mixed, without the list | 517 to 556 | 270 to 304 / 507 to 523 | 356 to 385 / 517 to 556 | 455 to 711 |
| mixed, all contents first | 6,773 to 7,533 | 527 to 620 / 4,947 to 5,897 | 5,023 to 5,676 / 6,773 to 7,533 | 791 to 11,726 |

With so few machines the slowest one is given instead of a p99. Most of it is queueing for 4 processors: a small one alone takes about 25 ms here (cold, in company), a large one 100 to 140. Memory is that of our process, without its confined helpers.

* **`flushcost`** ends with plain sentences ("On this disk a confirmed save of a machine with 100 changed pages takes about 11.3 ms ... One machine that waits for each save cannot make more than about 88 a second; 16 machines together made 348", here with a simulated slow disk). If a flush costs nothing although the disk does not say that it has no cache, there is **no verdict** and exit code 3, as on this machine; `--cache-is-safe` overrides that.
* **A hole found by reading:** when a machine is stored, a page is compared with the template's. If that one could not be read it counted as zeros, so a page of zeros could be filed as "same as the template", and the thread kept the error and would have ended the next machine it looked at. Fixed; no test showed it.
* **Repeated with all of this:** 35 kills of the combined machine, 25 with three clients, 16 around a full store, 40 of the store alone: nothing that counted as stored was lost. `reads`, `fresh`, `evil cow`, `evil unmap`: 0 wrong. Start, forks, damaged templates and damaged pages also in Docker as an ordinary user.
* **The base has moved on.** Its new version (no threads per machine, calls answered inside the worker) does not take these patches; `sm/mk.sh` therefore uses the base of ac85e9c. Porting was looked at and not done: the store is meant for the product, not for the base. Everything measured here is on that older base.
* **Not done:** a real disk, a real loss of power; `remove_base`; the engines of the first rounds that map a template's file directly (`nat`, `natpg`, `forks`) do not check its pages.
* **For the product:** the cold run (#87) and the seal without comparing (#88) are small changes in `mm.rs` and `fs`, both in `sm/proto.patch`; they matter as soon as pages are loaded on first touch.
* **To repeat:** `badbase DIR`; `$B T tmpl 60 300`; `EIO=6 NAMES=2 power DIR 120 31`; `DETAIL=1 COLD=1 AHEAD=1 $B T lazy 5 2 SQL 600`; `$B T copies 45 5` (needs 12.5 GB), then `AHEAD=1 WORKERS=4 $B T herd 45 5 mixed|big|last`.

### Proposal: the store in the product

Written against `crates/server` as it is on the main branch. Nothing is built. The engine session has read it against its code and agrees with the shape; its answers are below.

**What is there:** `wal.rs` (one log for all sessions), one checkpoint file per session (`hub.rs`, `write_checkpoint`), one file per template and per fork point (`tmpl.rs`, `fork_point`). In mode `delta` a mark puts the metadata and the changed pages into the log (`session.rs`, `log_image`); a checkpoint writes the machine anew; a fork of a durable session writes a template file and flushes it.

**What would change:** the three become one store. A fork is one record of 21 bytes, a checkpoint is the mark itself, and waking reads pages when they are looked at.

```rust
pub trait Keep: Send + Sync {
    /// The machine as it is now. Returns at once; `lsn` is durable when contents AND record are. Pages are handed over as frames,
    /// because worker threads may not touch files: threads of the store write them.
    fn put(&self, sid: u64, base: BaseId, parent: Option<&Kept>, pages: Vec<(u64, Option<Frame>)>, meta: Vec<u8>) -> Result<(Kept, Lsn), Full>;
    /// New sessions at a stored state. `meta` holds what differs between them (name, limits, seed).
    fn fork(&self, from: &Kept, new: &[(u64, Vec<u8>)]) -> Result<Lsn, Full>;
    fn delete(&self, sid: u64) -> Lsn;
    /// As in `wal::Log`: ask, wait, look, be told.
    fn request(&self, lsn: Lsn);
    fn commit(&self, lsn: Lsn) -> bool;
    fn durable(&self) -> Lsn;
    fn set_hook(&self, f: Box<dyn Fn() + Send>);
    /// All sessions after a start; metadata only. Pages come through the `cold::Source` when they are looked at.
    fn sessions(&self) -> Vec<(u64, Kept)>;
    fn source(&self, k: &Kept) -> Arc<dyn cold::Source>;
    fn hot(&self, sid: u64) -> Option<Arc<Vec<u64>>>;
    fn set_hot(&self, sid: u64, keys: &[u64]);
    /// Why nothing gets durable at the moment. For the operator; ends by itself.
    fn trouble(&self) -> Option<String>;
    /// This session goes on without being stored (`FULL=go`). Durable when it returns.
    fn set_unsaved(&self, sid: u64) -> Result<(), Full>;
}
```

`Kept` is an `Arc`: as long as somebody holds one, its pages stay. `Full` fails before anything has changed.

**Rules that both sides keep:**
1. Nothing leaves a machine before `durable()` has reached the `lsn` of a `put` that contains it. That is what `gate` does today.
2. `put` of one session in order. `parent` is the state the machine came from: usually the last one, after an undo the one it went back to. Every page that `parent` does not name is handed over, also one that the store has seen before. Between `put` and `durable` the machine may run on, its answers wait.
3. After every look at a machine the engine asks `lost()`, and uses nothing that it took out if so. A machine that is lost is not stored.
4. Keys of pages stay the same for as long as the page is the same one; a key is not used again within a chain.
5. A failed write is the store's business: it is done again with the same bytes, and `commit` waits. Today a failed flush ends the log for good (`wal.rs`, `failed`), which is safe but needs a restart.

**Settled with the engine session** (from reading code on both sides, nothing tried):
* **(a) Pages as `(key, Frame)`:** yes, its pager collects them that way already. `None` means "this state no longer names the page"; the pager works that out from its old and new lists. It does **not** mean that the page may be deleted: a key belongs to contents, not to an address, and an undo can name an older page again without handing it over (a real fault on the main branch until 4e5478c). A page goes only when no `Kept` can name it.
* **(b) Waiting:** a limit for each session (64 MB) and one for all together, or 1,000 sessions could hold 64 GB. Nobody waits while holding the lock of a machine or of a session, or status and kill would hang too. So `put` itself never waits: a call `room(sid)` before the locks are taken does, and a session can go over its limit by one mark. An error only after a long time without progress.
* **(c) History as `Kept` handles:** yes. Undo to the most recent points stays without reading the disk, and frames that are held count towards the tenant's memory.
* **`lost()`:** the engine gets one function through which a machine is borrowed; it asks when the machine is given back. That comes before the store.
* **Threads:** those of the store start before any guest thread, or from one without restrictions. Guest threads need no further system calls.
* **(d), (e)** as proposed: mode `replay` keeps the old log; old files are read once at the first start, the store is written beside them, nothing is deleted.

**What it should also gain:** the parallel session measured on the main branch (52fa88a, mode `delta`) that an undo or checkout costs about 6 ms more for each 100 MB that a machine holds beyond its template: 1.5 ms with 1 MB, 7.8 ms with 100 MB. From reading, `log_image` encodes all of it each time. Here a mark is encoded against its `parent` and follows the change; that this removes the cost in the product is expected, not measured.

**Order:** the engine session's security points and the borrowing function; then `Keep` over today's log and files, with no change for anybody; then the store behind it, switched on by an option; `kill`, `power`, `full.py` and `soak.py` against both; then the default. (Plan, nothing measured.)

## Tenth round: in the product's server

The work is in a copy of the product, kept as patches against `mote/crates` in `mote/arch/state/product/patches`, one for each step; `mk.sh` makes the copy. (Since the thirteenth round these are commits on a newer base with other numbers, see there.) The first three are on main since ad9036e; the others apply to main at 6b26ee5 and later. All results in this round are measured with the product's own server and tests, on this machine.

| patch | what it does |
|---|---|
| `0-tests-look-for-a-port-without-listening` | a fault of the test program on main, see below; useful without the rest |
| `1-keep-over-log-and-files` | the trait `Keep` over today's log and files; nothing else changes |
| `2-the-tree-behind-an-option` | `--store tree`, `--store-mib N`; the default stays `--store files` |
| `3-cut-disks-of-the-whole-server` | `tests/cut.rs`, and a function that reads a data directory without going on with it |
| `4-sessions-move-from-files-to-the-store` | the first start with `--store tree` moves what `files` kept |

**Tests:** unit and server tests and those with real images pass with both stores on both engines (`jit`, `native`). Not tested: `reads.c` (does not compile here), the published Python client (not here), and with `jit` a session with writable code (only `native` allows it). Postgres killed five times under load lost none of 1,143 acknowledged commits on the tree.

**Cut disks**, for the store alone (for the whole server see below): 207,861 disks as a loss of power could leave them, 266,941 with failing writes as well, 5,364 cut while a store is created: none wrong (100 rounds each, seed 11, `POWER_ROUNDS`, `POWER_SEED`). Nine controls, each without one necessary flush or with a failure ignored, are all noticed. The server tests passed 20 times out of 20, ten on each store (`jit`).

**Found on the way:**
* A machine that crashed in mode `delta` made recovery lose what had been acknowledged. Fixed on main (cf5df1f).
* In the store: with several sessions in one batch, blocks of replaced states could be used again too early. The power test found it; they now wait for the whole batch.
* In the store: a creation with a failing flush and a loss of power could leave a store without its data. It is now made beside its place and renamed.
* One session that did not fit into a full store held up all others. Now only its own callers get 507; it goes on in memory, and the next mark stores all of it.
* In the tests on main: a port was tested by listening on it. A server that another test started at that moment inherited the listener for an instant, so a test could talk to nobody and its own server found the port in use. 94 of 20,000 in a small program that does just this, 0 since the test connects instead.

**Another layout is refused:** the name of the format has a hash of the store's own layout and the server's `state/N/HASH`. With another name the server does not start, says both names, and changes no byte; tested for the store as for session and template files.

**Checksums of templates:** `t-` files have one for each record, that is for up to 256 pages at once, and all of a file is read and checked at each start. A test flips bits all over a file, and none is ever read. A checksum for each page, as the tree has for its own, comes to templates only when they are read page by page, that is with cold pages.

### Crash tests against the whole server, both stores

`tests/cut.rs` runs the real server in one process with three clients that create, change, fork, undo and delete sessions over HTTP. It sits between the server and the C library and notes every write, flush, rename and answer. From that it makes disks that a loss of power could have left at each moment (what was not flushed is there, missing or torn; names up to some point), lets the server read each, and compares with what the clients had been told.

| store | disks | wrong | files made, renamed, deleted meanwhile |
|---|---|---|---|
| tree | 222,045 | 0 | 0, 0, 0 |
| files, `delta` | 234,017 | 0 | 6,811, 4,566, 2,582 |
| files, `replay` | 242,193 | 0 | 3,010, 2,949, 426 |

Measured, seed 5. Four controls in which the flushes of one kind of file do not count (`store/data`, `store/log`, `wal-` in both modes) are noticed in their first round. Two limits: the machines are the scripted ones of the server tests, and the tree does not rewrite its log in so short a time; the test of the store alone covers that.

The server killed 60 times at random moments while four clients commit to a real Postgres, measured:

| store | engine | acknowledged commits | lost |
|---|---|---|---|
| tree | `jit` | 12,364 | 0 |
| tree | `native` | 9,337 | 0 |
| files (`replay`) | `jit` | 131,294 | 0 |
| files (`delta`) | `native` | 6,770 | 0 |

The counts are not a comparison of speed, but one difference is real: with `jit` today's store keeps only the inputs and runs the machine again after a crash (`replay`), and acknowledges far more in the same time than any way that keeps pages. `native` cannot do that.

### Moving existing sessions

The first start with `--store tree` on a directory whose sessions are in files reads them without changing any file, writes sessions and fork points into a store beside its place, reads that back from the disk and compares every page and all metadata, and only then renames it. If this ends early, the next start does it again. Undo steps kept by `replay` are moved, too.

* **The old files are left alone**, also later: templates that they need are not deleted while `s-*` or sessions in `wal-*` are there. A start with `--store files` finds everything as it was at the move, but nothing that happened since. When they are no longer wanted, the operator deletes `s-*` and `wal-*`; the next start then removes the template files that only they needed.
* A session that cannot be read is reported as not moved, and stays in the files. A log of another engine version is refused as before.
* `--store-mib` that is too small for what is there is refused, with a number that is enough.

Tested with both modes: server killed at 60 moments of the move, of 30 that count between 21 and 25 hit it while it was moving; then all sessions, forks of forks, branches and undo are right, and every old file is the same byte for byte, also after more work, deletions and crashes; back to files, and on without them. With real machines: 50 forked Postgres are all there after a crash and a start with the other store.

### Figures against today's store

Measured with `product/figures.py`, two rounds in turn, both values given; a real Postgres with a table of 200,000 rows (about 27,000 pages beyond its template), 4 processors, a disk whose flush takes 0.11 ms (p50; p99 0.85). `replay` is today's default with `jit`, `delta` with `native`.

| | `native` not stored | `native` files (`delta`) | `native` **tree** | `jit` files (`replay`) | `jit` files (`delta`) | `jit` **tree** |
|---|---|---|---|---|---|---|
| durable commit, one client, p50 ms | 0.09, 0.09 | 7.4, 8.4 | **7.5, 8.8** | 0.6, 0.9 | 6.2, 6.6 | **6.7, 7.9** |
| the same, p99 ms | 0.3, 0.6 | 150, 203 | **13, 16** | 1.0, 1.5 | 11, 11 | **9, 11** |
| the slowest of 500, ms | 0.5, 0.7 | 174, 214 | **34, 25** | 1.1, 1.8 | 175, 228 | **10, 14** |
| 4 clients of one machine, commits/s | 9,523, 10,273 | 112, 93 | **144, 115** | 4,240, 3,117 | 150, 127 | **172, 158** |
| written for each of these, KiB | 0 | 1,718, 1,661 | **615, 627** | 8, 9 | 1,197, 893 | **446, 446** |
| 50 forks commit at once, commits/s | 7,234, 7,217 | 443, 385 | **750, 507** | 3,548, 3,220 | 941, 877 | **1,180, 1,113** |
| durable fork, p50 ms | 126, 134 | 255, 297 | **137, 145** | 245, 273 | 250, 263 | **129, 140** |
| 50 durable forks in one call, ms | 132, 134 | 337, 309 | **136, 184** | 247, 274 | 283, 307 | **146, 172** |
| all 50 answer after a crash, s | – | 7.5, 9.1 | **5.8, 7.0** | 4.7, 5.5 | 4.5, 7.6 | **3.1, 4.0** |

* **Against `delta`, which keeps states as the tree does,** the usual commit takes the same time, the slow ones are gone (no checkpoints), a third to a half as much is written, and a fork costs hardly more than one that is not stored.
* **Against `replay` the tree is 9 to 12 times slower for a commit** (20 to 25 times fewer with four clients). `replay` keeps only inputs. It needs `jit`, and runs the machine again after a crash.
* **Two goals of this work are missed in the product:** a durable fork in 5 ms (137 to 145) and 50 back within 1 s (5.8 to 7.0). The store is not what takes the time.

**Where it goes** (measured with timers in the server, `native`, tree, p50):

| | commit | fork |
|---|---|---|
| write the machine down (`encode`), with everything it holds beyond its template | 5.5 ms, 6.7 with the lists of pages | 10 ms |
| store: write and flush | 1.5 ms | 4.6 ms |
| `seal`: look for equal pages in all files, those of the image too | – | 104 ms |
| all | 9 ms | 153 ms |

Two changes outside the store, neither in my patches:
1. **Fork points without looking for equal pages.** `Fs::freeze` hashes every page of every file at each fork. Tried by leaving that out for fork points (templates are still sealed with it): `seal` 0.8 instead of 100 to 104 ms, a durable fork **48 to 50 instead of 152 ms**, all 50 right after a crash. Equal pages that a session wrote are then no longer merged when it is forked. Only this measurement was made, not the tests. `freeze_stored` in `sm/proto.patch` is the same thing.
2. **Write down only what changed since the last time**, instead of since the template: 27,000 pages are gone through for the 139 that are new. The lab's base does that (`sm/proto.patch`, `checkpoint`); expected here, not measured.

### What the product needs for cold pages

A wake that reads pages when somebody looks at them took 35 to 40 ms for 1 GB on the lab's base (rounds six to nine). The patches there were tried against the product at 6b26ee5: **none applies as a whole**, the memory layer has gone its own way. In this order:

| | file | what | from | fits today |
|---|---|---|---|---|
| 1 | `mem/src/arena.rs`, `lib.rs` | module `cold`: a frame whose contents are elsewhere, read once by whoever looks first; `seems_cold`; forgotten when the frame is freed; `take_lost` after a page that cannot be read | `sm/density-cold.patch` | 2 of 4 parts in `arena.rs`, and `lib.rs` by hand. Its part in `slab.rs` gives memory back to the host; that is another matter, but the two are entangled there |
| 2 | `mem/src/arena.rs` | one entry for up to 64 cold frames | `sm/cold-runs.patch` | on top of 1, as it is only to that |
| 3 | `mem/src/map.rs`, `fs/src/codec.rs`, `fs/src/lib.rs`, `kernel/src/codec.rs` | read page lists in runs (`PageSource::run`, `insert_run`); seal what was stored without reading it (`freeze_stored`, `seal_stored`) | `sm/proto.patch` | `fs` and `codec.rs` yes; `kernel/src/lib.rs` in part |
| 4 | `kernel/src/mm.rs` | a fault neither reads nor passes over cold neighbours: a cold page ends the run (57 instead of 111 to 126 ms for the first wake) | `sm/density-cold.patch`, `sm/proto.patch` | by hand, small |
| 5 | `kernel/src/slots*.rs`, `server/src/session.rs` | whoever ran a machine asks whether it saw a page that could not be read; if so it is given up and not stored. The place is engine's borrowing function | `sm/proto.patch` (`unread`, `lost`) | new |
| 6 | `server/src/sandbox.rs` or a thread | guest threads may not read files (seccomp). Either a thread that reads for them, or `pread` on the one descriptor of the store. I would take the thread: the list stays as short as it is | – | new |
| 7 | `server/src/keep.rs`, `stored.rs` | `source()` for the pages of a state, as proposed above; a start that decodes with cold frames instead of loading. A state stays as long as frames of it are cold | proposal above | new |
| 8 | `server/src/tmpl.rs`, `image.rs` | templates page by page, with a checksum for each: easiest by keeping them in the store, too | – | new |
| 9 | `mem/src/arena.rs` | later, only faster: reading on for scans, and the list of pages needed first | `sm/cold-ahead.patch` | on top of 2 |

1 to 5 change nothing as long as nobody makes a cold frame, so they can go in one by one. With `native`, guests run in processes of their own that map these frames, so a page has to be there before it is mapped; on the lab's base that holds, in the product it is to be checked with 4. This list is from reading and from trying the patches; nothing of it has been built on the product.

**Not there yet:** cold pages, so a wake loads everything; the store cannot grow.

## Eleventh round: what one small commit costs

Asked by the lead: the sweep had measured 4.6 commits/s for MySQL with 65,842 KiB written for each, and 110/s with 1,509 KiB for Postgres. Patches 5 to 9 in `product/patches` apply in order on top of 3 and 4, to main at 36e5dcb and ea6805e. All with the `native` engine in mode `delta`, one client, small inserts, measured with `product/commits.py` and the sweep's clients, unless marked.

### Where the bytes came from

For each commit in the tree, with patch 4 (measured with counters in the server, not kept):

| | pages written | of these the same as before | changed bytes in each other page | metadata |
|---|---|---|---|---|
| Postgres | 147 | 108 | 42 | 94 KiB |
| SQLite | 263 | 208 | 28 | 10 KiB |
| MySQL | 838 | 614 | 139 | 210 KiB |

Only two of Postgres' pages are its write-ahead log; the others are private memory. Three quarters have not changed at all: a page is copied when somebody writes to it, with up to 127 neighbours (`kernel/src/ahead.rs`). Without the neighbours it is 82, 79 and 305 pages, and a third to a half of those are still the same: programs often write what was there before. In files it is the same, plus the checkpoints, which write all pages again.

### The patches

(The numbers are those of this round; the series that counts is in the thirteenth.)

| patch | what it does |
|---|---|
| `5-a-page-as-before-is-not-stored-again` | both stores: a new page with the contents of one that is stored gets its number. Found by hash, then compared byte by byte |
| `6-write-down-what-changed-since-the-last-time` | tree: metadata as the difference to the last time. A whole one every 16th time, or when the differences are larger than it, or something was lost for lack of room |
| `7-small-changes-of-pages-go-into-the-log` | tree: a page of which at most 1 KiB is new is a difference in the log; no block is written. Always against a stored block, never against another difference. A checksum over the result |
| `8-real-tests-remove-their-store` | tests with real images left 2 GB each |
| `9-what-the-host-changes-is-stored-before-it-is-acknowledged` | two faults of main, see below |

Five rounds in turn, the middle one (lowest to highest):

| | commits/s | p50 ms | p99 ms | KiB for each |
|---|---|---|---|---|
| Postgres, tree, before | 162 (159 to 192) | 5.9 | 9.5 | 576 |
| **Postgres, tree, after** | **283 (275 to 313)** | **3.2** | 8.7 | **38** |
| SQLite, tree, before | 241 (228 to 254) | 4.0 | 6.2 | 1,007 |
| **SQLite, tree, after** | **306 (288 to 312)** | **3.2** | 5.5 | **21** |
| MySQL, tree, before | 18 (15 to 20) | 53 | 83 | 2,529 |
| **MySQL, tree, after** | **101 (86 to 113)** | **6.7** | 56 | **317** |
| Postgres, files, before | 155 (144 to 166) | 5.3 | 80 | 1,174 |
| Postgres, files, after | 160 (146 to 180) | 5.1 | 79 | 713 |
| SQLite, files, before | 212 (180 to 220) | 4.2 | 19 | 1,199 |
| SQLite, files, after | 279 (255 to 291) | 3.3 | 17 | 356 |
| MySQL, files, before | 9 (7 to 11) | 60 | 990 | 36,113 |
| MySQL, files, after | 13 (12 to 17) | 60 | 393 | 10,760 |

**The bar is missed.** It was half of Docker's rate on the same disk. Again five rounds in turn:

| | Docker, commits/s | tree, commits/s | share | KiB, Docker | KiB, tree |
|---|---|---|---|---|---|
| Postgres | 2,387 (2,253 to 2,455) | 281 (261 to 288) | **12 %** | 256 | 36 |
| SQLite | 752 (673 to 851) | 280 (265 to 310) | **37 %** | 33 | 21 |
| MySQL | 1,225 (1,157 to 1,247) | 90 (86 to 103) | **7 %** | 16 | 355 |

We now write less than Docker for Postgres and SQLite, and are still slower: it is no longer the bytes.

**This is not the disk of the bar**, which asks for real flushes: here a flush does not reach a device (`nobarrier`, see the top). Both sides wait for flushes in each commit, so where they take 1 ms the shares will be better than these. By how much was not measured.

### Where the rest goes

One commit of Postgres, 3.2 ms p50, timers in the server (measured; patch 7 before its last changes):

| | ms |
|---|---|
| store: compare pages 0.2, write and flush 0.6 | 0.8 |
| write down what changed | 0.3 |
| 60 write faults of the guest, since every mark takes the right to write away | 0.24 |
| mapping 142 pages into the confined process again | 0.65 |
| the rest: guest, client, network, and the whole state every 16th time (4 ms) | about 1.2 |

* **What can still be had with whole states** (calculated, not tried): pages in use stay writable (`hand_back` in `sm/proto.patch`), which takes most of the 0.9 ms of faults and mapping but adds copies; one write instead of two in a row, about 0.2; the whole state written beside, about 0.25. That leaves about 2 ms, **some 500 commits/s, a fifth of Docker's**. Half is out of reach while each commit stores a machine.
* **MySQL's p99** of 56 ms fits the whole state every 16th time: writing it down takes 40 ms and looking for unused pages 9 (p50, measured). Between two of those a commit has 129 new pages.

### Design, no code: a guest's fsync answered with its files alone

> **Corrected in the fourteenth round.** It is built, and simpler than this: no records of single files beside a whole state, but all files as they are at one moment. That needs no second journal of names (point 6 below) and no mix of old memory and new files (point 5). The table of who needs what holds. The rate for Postgres with one client is 1,150/s here, not the 2,000 calculated below.

Today a sync that somebody will see stores the whole machine. The question was whether the pages of the synced files would do, as after a loss of power on Linux, with whole states every few seconds.

**What is stored.** Two things for each machine, in the same log:
* **W**, a whole state as today, every 2 s of work and at each point listed below.
* **F**, records after W: what one sync promised. For each synced file its new pages (as differences, patch 7) and its size, and *all* changes to names, owners and sizes since W, as a difference (patch 6 makes these). All of them, not only those of the file: ext4 stores its journal as a whole, so programs rely on a `rename` that they never synced themselves. A file nobody synced keeps the contents it had in W. A new W makes the F before it void.

**After a crash.** Without an F the machine goes on from W, as today. With one it does *not*: the memory of W with files from later is a state that never was, and a database would write old pages over new ones. So the files become W plus all F, every process is gone, and the main program is started anew, with new random numbers and the time of now. It finds what it would find after a loss of power, `postmaster.pid` included. There is no third way: either processes or newer files.

**When an answer still needs a W** (everything that promises more than files):

| who looks | needs |
|---|---|
| a client of a port, after the guest synced | F |
| the end of `exec`, `/rpc`, `PUT`, undo, checkout, branch, settings | W, as today: it promises variables, the directory, background programs |
| fork, fork point, template | W, as today. The copy starts from whole memory, F of the parent is never part of it |
| the stream or `Read` of a file while a command runs, after a sync | W; F would do for the file, but the session it belongs to would lose its shell |

**What it breaks:**
1. *Rule 3, for whoever relies on more than Linux gives.* A Redis without `appendfsync`, a Python that holds results in memory, a client connection: today the last acknowledged state has them; with F a crash of the host ends them all, though only 2 s of work were missing. This is what Docker gives. It is less than what mote says today, so it must be asked for and said, not switched on: `--durability files`, for `mote run` with a main program that can be started again.
2. *Sessions of agents get nothing from it.* They have no main program, and nearly every answer is one of the W rows. They stay as they are.
3. *Two programs in one machine.* A database that syncs all the time makes every crash of the host a cold start for its neighbours.
4. *Rule 2 holds* as long as F belongs to one machine and a fork needs W. A test has to fork between F and the next W and crash both.
5. *Rule 4:* recovery must refuse an F whose W is missing. F has the number of its W, checked like any record.
6. *The order of names and contents* is a second file system journal in effect, and the place where I expect the mistakes. It needs `tests/cut.rs` with a guest that writes, renames and syncs, compared with a model of what POSIX promises, and controls (F without the names; W and F mixed).

**What it brings** (calculated from measured parts): a commit that is not stored takes 0.09 ms (tenth round), an append of 12 KiB with its flush 0.16 to 0.22 on this disk, writing down the names perhaps 0.1. Together 0.4 to 0.5 ms, **about 2,000 commits/s for Postgres, near Docker's 2,387**, and some KiB for each. The bar can be reached this way, and as far as I can see only this way.

**My advice:** worth building for `mote run DATABASE`, as an option that says what it gives up, after the store is on main. Not for sessions.

### What changes a session without a command of its client

Read in `session.rs` at 36e5dcb. "Kill test": done over the API, seen, server killed at once, still so; in `replay`, `delta` and `tree`.

| what | stored before anybody sees it? | kill test |
|---|---|---|
| **a service's setting `sleep_through_timers`** | **no, in `delta` and `tree`: answered with 200 and lost by a crash.** Fixed by patch 9 | `what_the_host_changes_is_stored`, failed before |
| a command that took too long is ended | yes, with its answer | same test |
| **the machine crashes and goes back a step, the client has gone** | in `delta` and `tree` yes. **In `replay` no: a reader saw the file as it was after the step back, and after a kill the undone change was there again.** Fixed by patch 9 | same test: failed 7 times of 25, with the fix 0 of 60; and `a_crash_of_a_machine_costs_nothing_else_*` |
| no CPU time is left | yes, with its answer | same test |
| undo | yes | same test |
| undo with a full store | 507, and what is acknowledged later has it | `going_back_with_a_full_store_...`: 3 of 4 refused, none wrong. Control: an answer that does not wait is caught in round 0 |
| the last gate was lost for lack of room (`show()`, `settle()`) | right by reading: `show` marks again, `Read` gets 507 if that is lost, too, and `net.rs` ends a connection whose gate was lost instead of sending | the 507 of commands is tested, **the streams and connections are not** |
| too much memory for all sessions: undo steps go, then all processes are killed | with a command open yes, with its answer. Without one only by the late save; a client may see its connection end, and after a crash the process is there again and will be ended again | none |
| a session expires | the deletion is stored | `unused_sessions_expire` |
| `GET /sessions/x` (counts of undo steps, services) | **not waited for**: another client can see an undo in it that a crash takes back. Not changed | none |

### The late save (9ba1fe3)

It adds nothing to a commit: every mark resets it, so a machine that commits never gets there (by reading). For one that never syncs, 75 s with one Python image, measured once each:

| | tree | files |
|---|---|---|
| a shell that appends a line ten times a second | 96 KiB | 740 KiB |
| Python that writes to pages of 64 MiB all the time | 3,816 KiB, two saves | 8,644 KiB, two saves |

So it is cheap in both.

### Found on the way

* **Patch 5 made `delta` in files lose acknowledged state, and `tests/cut.rs` found it** (3 of 10 runs; 0 of 24 with the fix, which is in the patch; 0 of 24 before patch 5). A checkpoint has the pages of its own state and of the last one in the log. One in between could name a page from before the checkpoint; if the last was not yet flushed, a start ended there and found "damaged page log". The log is now flushed that far first. By reading, main can get there too, by an undo at the wrong moment; I have not seen it happen.
* A machine that had freed its memory still got 507 from a full store, since unused pages are given up only with a whole state. The next one after a loss is now whole.
* The control "without flushes of `store/data`" was no longer noticed, because the test's small pages all went into the log. It writes some of each now.

### Tests

* All unit, server, cut and real-image tests with both stores and both engines; format and clippy: nothing new. The kills and cut disks below ran before the last small changes (larger logs, names, one test); the tests ran on the final patches; after the last line of patch 9 (the step back in `replay`) all but those with real images ran again.
* Kills under load, Postgres, `native`: 60 on the tree (9,896 commits), 60 on files (9,062), none lost.
* Cut disks of the whole server: 354,137, none wrong. Of the store alone: 472,643, none wrong, with small differences in use; every control is noticed.
* Which failed first: patch 5 `a_small_commit_writes_little` (1,044 KiB, now 4), patch 9 as above. `differences_to_the_state_before_add_up` (patch 6) passes on the old code too, being about the new format; with a planted fault it fails at the first step.

**Not tested, not done:** MySQL and SQLite killed under load on the tree; several clients at once; ARM; forks of a session with differences, killed under load. The guests of `cut.rs` give no hints which page a new one comes from, so with real hints only the kill tests and the test of the store alone cover patch 7. **The format of the store is another one:** a store made by an earlier build is refused and left alone. Up to 2,048 unused pages (8 MiB), or a sixteenth, stay with each session until its next whole state. Nobody but me has attacked any of this.

## Twelfth round: where the files of an image live in memory

Asked by the lead: an idle Postgres base holds 796 MiB of frames. Two ways out were built as an experiment on the native server and measured: `arch/state/images` (scripts, and `lab.patch`, which is **not for the product**: it weakens the filter of the confined processes).

* **A, cold pages:** pages of the image's files are not in memory. Our kernel reads one from the file when it is first used, with up to 15 neighbours, and keeps it.
* **B, mapped file:** the image is one read-only file on the host. Our kernel and the confined processes map it, and the host's page cache holds it once.

### What the memory is

One server with one idle `postgres:17` has 502 MiB of frames. **446 MiB of them are the files of the image, and Postgres uses about 23 MiB of those** (5,760 pages, read one by one). [arch-postgres-calls.md](arch-postgres-calls.md) calls the 796 MiB of its three bases "the guest's genuine working set"; for the files of the image that is wrong. They are there because the image was unpacked into memory, not because anybody reads them.

### Memory

MiB for each tenant, one server process per tenant, 8 s idle and 300 commits. "Own" is private memory of the processes. One tenant: the middle of 5 rounds in turn; many: one run.

| | today | A | B |
|---|---|---|---|
| `postgres:17`, 1 tenant: frames + own | 502 + 20 | 139 + 29 | 98 + 29 |
| the same, 20 tenants, each | 503 + 20 | 141 + 29 | 101 + 29 |
| **the same, 20 tenants, all together** | **10,464** | **3,402** | **2,608** |
| `python:3.13`, 1 tenant: frames + own | 1,114 + 34 | 87 + 65 | 75 + 65 |
| **the same, 20 tenants, all together** | **22,900** (calculated from 5) | **3,030** | **2,804** |
| in the host's cache beside it, which can be dropped | 0 | 45 and 12 | 43 and 10 |

A saves 67 % for Postgres and 87 % for Python; B 75 % and 88 %. Own memory is 9 to 31 MiB higher in both. I have not looked into why; the way the experiment rebuilds the file table is my guess.

### Price

Middle of 5 rounds in turn, ms:

| | today | A, file in the host's cache | A, not | B, in the cache | B, not |
|---|---|---|---|---|---|
| first read of a file of 35 MiB | 77 | 82 | 120 | 64 | 100 |
| second read | 71 | 65 | 65 | 67 | 67 |
| first start of `openssl` | 82 | 77 | 110 | 83 | 97 |
| a small commit of Postgres afterwards, µs, nothing stored | 144 | 116 | 118 | 118 | 127 |

* Start-up of the server: 3.6 s today, 4.4 to 4.9 for Postgres; 4.8 and 6.7 to 7.1 for Python. The experiment writes or compares the whole image each time, which a product would not; how much is left without it was not measured. The reads themselves were 28 ms in total for Postgres in A (640 reads, 10,240 pages, file in the cache).
* **A slow disk** (calculated, not tried): with 1 ms for each read, those 640 reads are 0.6 s, once for each tenant. In A they happen in our kernel and hold up the whole machine, and the thread that runs it. In B a page the guest touches is waited for by that process alone, but our own reads of the file wait in the same way.

### Damage

A running Python, the file truncated or overwritten under it (experiment, no checks):

| | A | B |
|---|---|---|
| pages already read | stay right | **change at once** |
| truncated | zeroes in place of the contents, unnoticed | **the machine turns in circles and never answers again** |
| overwritten | wrong contents, unnoticed | the running program dies |
| can a check see it? | yes: each page passes through our kernel once, so its checksum can be compared as in the store | not by us, since pages reach the process without us. fs-verity could, where the host's file system has it |

So A must not be built without checksums. With them damage ends the machine that needs the page, as with templates in the ninth round.

### Security of B

* **A shared page can not become writable**, if the confined process gets a descriptor that was opened read-only: the host then refuses `PROT_WRITE` for shared mappings of it, in `mmap` and later in `mprotect`. That is a wall of the host, not of ours. This is from the rules of Linux; I have not attacked it. The filter would have to allow exactly this second descriptor, and our kernel must never count such a page as its own. Whoever can write the file on the host changes all tenants.
* **Sharing between tenants opens a channel.** `reload.c`: one process flushes a page of the file from the CPU's caches, waits, and measures how long its own read takes. It could tell whether another process had read that page in **99.7 to 100 % of 4,000 tries** (48 cycles against 298). With copies of the file it was right in 49 to 50 %, which is chance. So a tenant can see which page of a shared library another one uses, at which moment. That is how keys have been read out of cryptographic libraries. It was measured between two plain processes, not from inside mote; guest code runs natively, so I expect no obstacle.
* So B only with **one file for each tenant** by default, and sharing only where the operator says that all tenants trust each other. Then what is left of its advantage over A is that the host can drop the pages, and 40 MiB for Postgres or 12 for Python, which are then in the host's cache for each tenant.

### Recommendation: A

It gives nearly all of the saving, shares nothing between tenants, leaves the confined process as it is, and can check each page. B is better by 40 MiB for each Postgres, and pays with a channel between tenants or a second copy, with damage we can not see, and with a second descriptor in the filter.

What A needs in the product:

1. Contents with checksums. The store has both: the pages of a template are blocks in it. Blocks of a base in use must stay, as for sessions today.
2. The thread that runs guests may call `pread64`. The filter forbids it now, and the experiment was killed for it. It already may `read`, so this adds little, but it is a change of a wall and somebody else should look at it.
3. **No page may be mapped before it is read**: a hole in the frames reads as zeroes, silently. There are two places that make mappings, `Shadow::put` and `Plan::new`; a test should punch every page and compare each file with the image.
4. Nothing may read all pages by the way. Storing the template did, and made A useless until it was left out; so do `Fs::freeze`, which hashes them, and `lay_out`, which copies them.
5. A failed read ends the machine with a message, and never the server.

**Not tested:** forks and sessions under load with A, several CPUs at once on cold pages, giving pages back that were read once, a really slow disk, ARM and the JIT engine, and what this means for the time of a fork.

## Thirteenth round: one series for the product

Ordered by the lead: everything of the storage work in one series, tested as a whole, on the newest state of the branches it depends on. `arch/state/product/mk.sh DIR` makes a worktree with it: the join of the three commits in `AT` (install 8c9146b, integration 0c29ffc, rare failures 208b1b2; `join.patch` settles the two files that conflict), then `patches/*.patch` with `git am`. One new layout, `kept/3`: a store or a data directory of an earlier build is refused and left alone.

| patch | promise |
|---|---|
| 1 What the host changes is stored before it is acknowledged | settings of services, a time limit, a crashed machine that went back a step, undo: seen or answered only once stored |
| 2 Tests that cut the disk of a whole server | only tests |
| 3 Sessions move from the files to the store | a server started with `--store tree` takes the sessions of the files along; killed at any moment, one of the two is whole |
| 4 A hole in the file of a session is noticed | a disk that confirmed an append and lost it is noticed at the start |
| 5 A page that is as before is not stored again | equal means compared byte by byte, not only by hash |
| 6 Write down what changed since the last time | pieces add up to the whole; a session never exceeds its share because of pieces |
| 7 Small changes of pages go into the log | a share counts what really takes room; one operation puts at most 4 MiB of changes into the log |
| 8 Tests that fit the other store, and say what they saw | only tests |
| 9 What a session shows of itself is stored first | `GET /sessions`, its status and services never show an undo that a crash takes back |

### Found by joining

* **Acknowledged data was lost in `delta` mode** ("damaged page log", 9 of 168 runs under load). A start counted what a machine holds for its disk share and took all pages it saw for stored. Since patch 6 a machine may be compared to another part of its template, and those pages were not. The next state referred to them, and the crash after that lost the session. Neither the shares nor patch 6 had this fault alone. The test fails 5 of 5 times without the fix.
* **A session's file with a hole was cut off without a word** (`replay`, a disk that lies, 4 of 34 runs). The reader took the last commit before the hole. The weakness is older, but files used to be rewritten after about six commits, and the log still had the rest; since patch 5 they live for about 35. Now each append begins with a mark that says what must stand before it. Without looking at the marks the test fails 4 of 4 times. The test of the lying disk ran 18 times since without a loss.
* **A share could have been evaded** by changes that keep their old block. The blocks that become free are counted exactly now when there is no room otherwise.
* A read-only look at a data directory (`mote ls` and the like) cut off damaged ends of files. It changes nothing now.
* **`GET /sessions/x` gave the directory of the template for a session that was working**, as if it were its own. It is null now, and also if it could not be stored (rule 4).

### Hangs of 30 to 70 s were this container

Tests failed at random, with connections that took up to 69 s, also on the base alone. The table in which the host's kernel tracks connections was full (262,143 of 262,144 entries, from my own load tests; 120 s for each closed one), so it dropped packets. With room in it both suites passed side by side, 10 of 10 runs. **An operator can meet this too:** a server with some thousand short connections a second fills the usual table in a minute or two. `mote check` could look at `nf_conntrack_count`; it doesn't.

### Tests

The tree of the finished worktree is 8d488f84 (`git rev-parse HEAD^{tree}`); each commit compiles alone, clippy and formatting have no new findings.

| what | result |
|---|---|
| server tests, both engines, files and tree | all pass; those with real images on the tree after two of the tests were fitted to it |
| tests of the store, kernel and files | all pass |
| disks after a loss of power, store alone, 100 rounds each | 211,451, and 273,568 with writes that failed before: none wrong |
| disks cut under a whole server, 60 rounds each | tree 46,225, `replay` 128,768, `delta` 175,032: none wrong. The four controls without flushes are noticed |
| Postgres killed under load, native, 60 times each | tree 19,025 commits, files 8,865: none lost |

After the kills and cut disks only tests, formatting and the ninth commit's own test changed.

**One failure is not explained.** The test of the full disk on the tree reported once, with the JIT engine, that a deleted session was back after a crash. It did not happen again in about 210 runs, alone, under load, and beside the other engine. By reading, a deletion that was answered with 200 is in the log before the answer. The old test also took any other answer for a deletion, and the host was losing packets at the time, for which the server says 408; that would explain it, but I could not make it happen. The test now tells the cases apart. **Worth an attack.**

**Not tested:** a log that is full while blocks are free (`compact` refuses if the living states need more than half of it), ARM, a disk with real flushes, sessions of MariaDB and SQLite killed under load on this series, and the series after it is joined with anything newer.

## Fourteenth round: many clients, real flushes, and a mode that keeps only files

Three commits and one for tests, 0010 to 0013 in `arch/state/product/patches`. Everything here is **measured** on one container with 4 vCPUs unless marked.

### What was slow

A machine in the tree was written down once for each answer to each client: with 16 clients 16 states in a row, and each stops the guest. After each of them the guest had to fetch every page again before it could write to it (57 faults for a commit of Postgres with one client, 164 with 16).

| patch | what it does | promise |
|---|---|---|
| 10 Answers that wait for the disk go out together | what clients are about to see waits while a state is written; the next state stands for all of it | unchanged |
| 11 A machine that is stored often keeps the pages it writes to | the copy gets its own of the pages written lately, the machine goes on in its own frames. Native engine and tree only | unchanged |
| 12 Tests of the disk that wait for what they need | only tests | |
| 13 `--durability files` | only the files are stored for an answer; after a crash the program starts again | **weaker**, only on request, only `mote run` |

### Rates

Middle of 5 alternating rounds, each cell 4 s; `group/group.py`, clients on the same machine. "before" is the series 1 to 9, "whole" patches 10 and 11, "files" patch 13 with `--durability files`. In brackets the share of Docker, which has the host's network and the same disk. Nothing else ran.

**A flush takes 1 ms longer, on both sides** (this disk does not really flush, so this is the honest comparison), commits/s:

| | clients | Docker | before | whole | files |
|---|---|---|---|---|---|
| Redis, `appendfsync always` | 1 | 667 | 316 (47 %) | 444 (67 %) | 533 (80 %) |
| | **16** | 6,833 | 887 (13 %) | **3,796 (56 %)** | **5,193 (76 %)** |
| | 64 | 26,925 | 2,535 (9 %) | 11,512 (43 %) | 17,794 (66 %) |
| Postgres 17 | 1 | 672 | 242 (36 %) | 317 (47 %) | 461 (68 %) |
| | **16** | 5,620 | 288 (5 %) | 885 (16 %) | **3,257 (58 %)** |
| | 64 | 20,065 | 130 (1 %) | 215 (1 %) | 1,306 (7 %) |
| MariaDB | 1 | 673 | 183 (27 %) | 283 (42 %) | 283 (42 %) |
| | **16** | 5,436 | 293 (5 %) | 1,355 (25 %) | **3,826 (70 %)** |
| | 64 | 18,318 | 279 (2 %) | 2,076 (11 %) | 5,050 (28 %) |
| SQLite, WAL | 1 | 662 | 253 (38 %) | 344 (52 %) | 403 (61 %) |
| | **16** | 561 | 379 (68 %) | **1,550 (276 %)** | **3,100 (553 %)** |
| | 64 | 588 | 383 (65 %) | 2,051 (349 %) | 3,744 (637 %) |

Bold: the goal, a third of Docker's rate at 16 clients, is met. With whole machines Redis and SQLite meet it and **Postgres and MariaDB miss it**; with files alone all four do.

**The same without that millisecond**, 16 clients:

| | Docker | before | whole | files |
|---|---|---|---|---|
| Redis | 43,974 | 949 (2 %) | 8,969 (20 %) | 15,041 (34 %) |
| Postgres | 35,935 | 253 (1 %) | 910 (3 %) | 3,939 (11 %) |
| MariaDB | 43,328 | 284 (1 %) | 1,525 (4 %) | 4,986 (12 %) |
| SQLite | 6,690 | 429 (6 %) | 1,865 (28 %) | 3,925 (59 %) |

How long a commit takes at 16 clients and 1 ms, p50 / p99 in ms:

| | Docker | before | whole | files |
|---|---|---|---|---|
| Redis | 2.6 / 3.6 | 17.5 / 40.1 | 4.1 / 6.0 | 3.0 / 4.1 |
| Postgres | 2.8 / 3.6 | 46.5 / 260 | 15.2 / 62.3 | 4.1 / 9.0 |
| MariaDB | 2.9 / 5.4 | 47.2 / 196 | 9.4 / 27.4 | 3.8 / 9.5 |
| SQLite | 3.2 / 731 | 40.1 / 85.6 | 9.8 / 16.9 | 5.1 / 8.4 |

* **That SQLite beats Docker is no merit of the store.** Probably its writers, which poll for the lock with growing pauses, wait too long in Docker (p99 0.7 s) and meet it sooner here. Inferred from the times, not examined.
* **64 clients of Postgres are bad in every mode** (1 to 7 %, p99 0.3 to 3 s). 64 processes share one CPU of the machine. I did not look into it further.
* Without the cost of a flush the CPU is the limit: 0.25 to 0.3 ms for each commit of Postgres and MariaDB with `files`, against 0.05 in Docker (MariaDB; for Postgres the script does not see Docker's processes, its "0.00" means nothing).
* On the disk a commit of Postgres at 16 clients is 35 KiB with whole machines and 0.7 with files.

### The mode: `--durability files`

`mote run IMAGE --store tree --durability files`. What a program synced and showed survives a crash of mote or the host. The program does not: it starts again and finds its files. Stops, copies and undo are as before.

What is stored is an ordinary machine: that of the template, with all files as they are at one moment. There is no new format, and recovery has no new code; it finds a machine whose program does not run yet, and `mote run` starts it with new random numbers. Files in memory (`/dev/shm`, `/tmp` if it is one) are those of the template, files without a name are gone.

**What somebody could see that Linux would never show:**
1. *More order than after a loss of power.* All files are of one moment, also what was written and not synced. Linux may lose any of that, so a program that forgets an `fsync` looks right here and is not elsewhere. **mote is no test for missing syncs.**
2. *An answer that is forgotten though the program was not started again.* After a stop the program goes on. If it answers without syncing and mote crashes before the next state, it is back at the stop with its memory. Whole machines have this too.
3. *The program ends when mote does.* In Docker it survives a crash of the daemon.

**The default for `mote run DATABASE`: whole machines stay it, and I would have mote name the other.** By the numbers `files` wins everywhere with several clients (1.4 to 3.7 times at 16 clients and 1 ms) and its rate is nowhere lower beyond the noise. One thing is worse: a single client of MariaDB waits 3.5 instead of 2.8 ms (p50; its p99 is better, 4.8 against 13.8). But a changed default would silently take away what the documents promise, and nobody but me has attacked it. After the attack and a soak run I would turn the default around for databases, and only for them.

### Tests

| what | result |
|---|---|
| 16 writers, 15 kills each: Redis, Postgres, MariaDB, SQLite | whole 263,832 acknowledged, files 725,937: none lost |
| 16 clients of a session, 12 kills | tree 6,817 lines, `delta` 5,871: none lost. Control, answers that don't wait: 72 of 48,675 lost |
| old copies stay what they were (`tests/hot.rs`) | whole 1,122 copies, files 2,054: none changed. Controls: 750 of 1,095 and 2,012 of 2,015 changed |
| the files that are left, against a file system in which all was closed | random operations; four planted faults found |
| a crash ends the program, a stop does not; no random number twice | passes; without a new identity a number comes twice |
| all suites on the finished tree 91cb4f73 (`git rev-parse HEAD^{tree}`), which the patches give when applied afresh | server tests 73 of 73 for each engine and store; with real images 32 of 32 native on both stores, 4 chosen ones on the JIT; store, kernel files and memory pass; clippy and formatting have no new findings |

**A hole that was open on the way.** The first version of patch 11 left a page writable if nobody else had its frame. Copies also share the address space around it, so old copies changed. The new test found it. And the files mode took its copy past the place that takes the right to write away: found by reading, then shown by the test (2,082 of 2,086 copies changed). Both belong to the same rule: whoever makes a copy of pages has to take back the right to write to them. **These are the parts to attack first.**

**Two old tests failed at random** and are repaired by patch 12, no data was wrong in either: one damaged files at a moment the clock decided (3 of 6 runs before, 2 of 6 with patch 13), one took "too many requests" for a refusal of the store.

### Limits, and what is not tested

* Up to 16 MiB of pages for each machine are copied ahead (patch 11). They come on top of the machine's own limit.
* When the guest's queue for new connections is full (Python's default is 5), mote closes connections where Linux lets them wait.
* If the program itself mounts a file system in memory, all of the machine is stored, which is slower and promises more; the log says so once.
* Not tested: a real loss of power, a real slow disk (the millisecond is added in `fdatasync`), several CPUs in a machine, ARM, hours of load. The rates are from this container; other hosts will differ.

Reproduce: `product/mk.sh` for the tree, then in `arch/state/group` `SECS=4 python3 group.py SWEEP T 5 docker,OLD=before,NEW=whole,NEW=files=--durability=files redis,postgres,mariadb,sqlite-wal 1,16,64 0,1000`. All 480 cells are in `group/results/many-clients.txt` ("now" is "whole").
