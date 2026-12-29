# How cheap page faults, fresh memory, fork and exec can be

Status: finished on 2026-12-24. Code: `mote/arch/faults/`: `faults.patch` for the common base at train 26 (1021c45); tests, `ab.sh`; `older/` for the first state.
Numbers are **measured** unless marked otherwise. One host: Intel Xeon 2.10 GHz, 4 vCPUs, 16 GiB, itself a VM, Linux 6.18, no KVM; run as root, not in Docker, unless it says so.
*Base* is train 22 (f0463a5), where the programs were measured; the patch was then moved to train 26, tested in full there, and Go and tsc timed again. Native, base and ours run in turn. Tables marked *older* were made on 52620a0 with density's memory patch and the start patch of the agent session.

## The answer

**Stops for page faults can nearly all go: a Go build has 24,000 instead of 190,000 (*older*), tsc 2,900 instead of 47,000. The set `tools` falls from 1.76x to 1.43x of native on 4 CPUs, under the bar of 1.5x.**

| 4 CPUs, against native | base | ours | rounds |
|---|--:|--:|--:|
| set `tools`, weighted mean | 1.76x | **1.43x** | 3 |
| its session web (npm, tsc, Jest) | 1.76x | **1.22x** | 3 |
| its session Go | 1.74x | **1.31x** | 3 |
| its session grep | 1.79x | 1.83x | 3, no difference |
| tsc alone | 1.71x | **1.05x** | 5 |
| Go build alone | 1.56x | **1.19x** | 5 |
| Jest alone | 1.57x | **1.29x** | 5 |
| pip install alone | 1.51x | **1.35x** | 5 |
| pytest, 4 workers | 1.51x | **1.25x** | 3 |
| make -j4 | 1.13x | 1.02x | 3, no more than the spread |
| 300 starts of `/bin/true` | 0.94x | 1.00x | 3, no difference |

An earlier set of three rounds on train 15 gave 1.78x -> 1.46x, with single rounds of ours between 1.39x and 1.56x. So the bar is met here, but not by much. What is left is mostly system calls: grep alone is still at 1.83x.

**One idea carries nearly all of it: memory that nobody has touched is mapped 2 MB at a time as holes of the file that holds all frames.** The guest touches it, the host's kernel fills the page with zeroes, and our kernel is not asked.
The pages are ordinary frames of ours from the first moment, so clone, snapshot, limits and the state store go on as before. That is what sets it apart from "private memory of the host, copied out at a snapshot".

1. **95 % of the stops for faults were on memory that nobody had touched.** Go build: 143,000 first writes and 34,000 first reads of 186,000. Copy on write, files and protection hardly count.
2. **A fault that stops costs 12 to 19 us, natively 2.1.** Of 13.2 us on one CPU: signal, stop and return 4.6, our kernel 3.4, the mapping command in the confined process 5.0, the lock 0.13. Under load on 4 CPUs the command grows to 26 to 37 us and the lock to 3 to 9. No part could be made cheap enough, so the stops had to go.
3. **Fork and exec: nothing left here, given the start patch** (in the base since train 21). 300 starts of `/bin/true` take as long as natively. Without it, on trains 15 and 17, they took 1.4 to 1.7 times as long, with 16 more stops for faults per process.
4. **What is left is not faults.** The session `grep` (*older*: 2.5x) has 587 stops for faults and 250,000 for system calls. In a Go build our kernel and the host's work on our side are 7 CPU seconds, largely for 400,000 system calls (*argued* from the counters).

**What it costs.** The stop at a snapshot of 60 busy threads: 192 -> 235 us at the median (p99 1.1 to 1.8 -> 1.8 to 1.9 ms), because more mapped pages have to become read-only. Going back in place: 0.3 to 0.4 -> 1.4 to 1.9 ms. A hostile loop of forks beside threads that use the pool: a third fewer forks (*older*).
A program sees more memory as resident than it touched, at worst 2 MB for each page. Memory really held is the same (*older*): 2.0 MiB per waiting sandbox, 1.8 GiB in a Go build.

**Largest remaining risk: our kernel has pages that the guest never touched, and whatever asks "is there a page?" gets a new answer.** I found three such places:
the memory limit (forks refused: 4 of 16 children with sparse memory, the base 100 of 100), the size of the stack (`mremap` as musl asks it), and `mincore` (found by reading the code: 11 of 1,024 pages told right; now 1,016, the base 980). All three are repaired and have a test. A fourth may exist. The resident size in `/proc` and `getrusage` stays too large, and a runtime that steers by it was not tried.
**Do not use the state that was merged with pull request 51**: it refuses forks near the memory limit. **And whoever moves the patch by hand must keep the `seems_cold` check in `Mm::idle`**: a page that lies in the store has no memory either, and would be thrown away as untouched. A unit test guards it (`stored_pages_are_not_untouched`; without the check it fails).
Near the limit untouched pages are taken back, 128 MiB of address space at a time under the lock. 200 processes with 512 MiB of sparse memory each then take 3.7 s instead of 2.6; the lock was held for 27 ms at most (base 30).
Second: all numbers come from one VM. Third: the gain leans on the host's shared-memory faults, which cost 2 to 4 us a page here against 0.4 to 1.2 for private memory.

## Ideas (*older*)

Gain on whole programs, 4 CPUs. "Go" is `go build` of a program with an empty cache, tsc a check and compile of a small project.

| # | Idea | Gain | Price | Verdict |
|---|---|---|---|---|
| 1 | Untouched memory mapped 2 MB at a time as holes | with 2 to 4: Go -15 %, tsc -38 %, Jest -20 %, pip -14 %, pytest -7 % (against native in the same rounds), make 0. Alone, with the old pool: tsc -11 %, Go about -19 % (single runs) | see above | **in** |
| 2 | A pool of 1,024 pages for small `mmap` instead of 128 | tsc 1.60x -> 1.31x alone: musl asks for 10,000 blocks of 9 pages, which overflowed the pool | 4 MB of address space per process, slower hostile fork loop | **in** |
| 3 | First read of memory that will be written gives a page to write at once | Go: 34,000 stops fewer (part of 1) | a page of memory if it is only read | **in** |
| 4 | The host maps up to 128 pages with the command (`MAP_POPULATE`) | alone Go 1.48x -> 1.40x, tsc 1.60x -> 1.57x | none seen | **in**, for real frames only |
| 5 | A rule that adapts: look ahead by twice the run so far | was there already. With holes it took them for a run and zeroed 128 pages at every fault: 463 us per fault in sparse memory, now 40 to 55 (base 31) | | **corrected** |
| 6 | Zeroed frames ready in advance | Go -6 % (2 rounds) if 256 MiB are kept, +3 % if 32 are; tsc, Jest, pip 0 (3 rounds) | 200 MiB more held | **out** (`lost/ready.patch`) |
| 7 | Private memory of the host, copied out at a snapshot | over idea 1 at most 7 % for Go and 5 % for tsc (*calculated*: 1.65 million and 0.13 million host faults, 1.8 to 2.9 us dearer than private ones) | the clone in microseconds | **out**. The earlier bound of 12 % was too low for what removing the stops brings (Go 15 %, tsc 38 %), but it is not needed for that |
| 8 | Pages of 64 KiB for shared memory | Go -7 %, tsc -6 % (2 rounds); host faults 1.66 -> 0.62 million; no more memory held | root on the host has to allow it: `echo always > /sys/kernel/mm/transparent_hugepage/hugepages-64kB/shmem_enabled` | **an option for the operator**; holes are laid out for it |
| 9 | Pages of 2 MB for large heaps | 0 (2 rounds, before the holes were laid out for idea 8). The page that faulted is a frame of its own inside each 2 MB, so none can fit (*argued*) | the same, and memory | **out** |
| 10 | Page cache of the image mapped in advance | nothing left: 130 of 1,500 stops in pip are on files, 1 to 2 per process in make, after the start patch | | **out** |
| 11 | Cheaper fork followed by exec | nothing left, see 3 above | | **out** |

Idea 8 explains a part of the gap that is no fault of ours: this host gives private memory in pages of 16 KiB (`hugepages-16kB/enabled: always`), and shared memory in pages of 4 KiB.

## Stops for faults by kind (*older*)

One run each on 4 CPUs. "Before" is our kernel with holes switched off (`PK_HOLES=0`), but with the larger pool; the plain base has 47,000 for tsc and 9,400 for Jest.

| | faults natively | before | of these first write | first read | copy on write (memory, file) | file | with holes | faults the host handles then |
|---|--:|--:|--:|--:|--:|--:|--:|--:|
| Go build | 0.60 million (from the brief) | 186,077 | 142,929 | 33,808 | 3,280 | 2,746 | 24,036 | 1,652,409 |
| tsc | 196,147 | 17,464 | 15,743 | 286 | 105 | 144 | 2,843 | 124,000 to 128,000 |
| Jest | 58,159 | 4,018 | 3,241 | 23 | 128 | 107 | 1,352 | 41,000 |
| pip install | 19,209 | 3,359 | 2,951 | 4 | 157 | 177 | 1,826 | 17,500 |
| make -j4 | 223,034 | 11,091 | 10,626 | 225 | 156 | 72 | 5,526 | not measured singly |
| pytest | 77,172 | 15,285 | 13,715 | 28 | 554 | 693 | 7,693 | not measured singly |

Faults for protection alone (a page that is ours, but read-only since a snapshot or fork): 5 to 450. First touch after a fork shows up as copy on write; the start patch had already removed most of it.

## Programs

Milliseconds, median (smallest to largest) of 5 rounds, everything in turn, on train 22.

| 4 CPUs | native | base | ours |
|---|--:|--:|--:|
| Go build | 12,767 (12,379 to 13,000) | 19,963 (19,129 to 20,368) | 15,182 (14,532 to 16,476) |
| tsc | 4,171 (3,973 to 4,682) | 7,119 (6,744 to 7,390) | 4,383 (4,200 to 4,596) |
| Jest | 1,425 (1,304 to 1,621) | 2,244 (2,096 to 2,340) | 1,841 (1,713 to 1,899) |
| pip install | 604 (531 to 694) | 913 (839 to 976) | 816 (768 to 892) |

These, the set `tools` and the next lines were made just before the last change (free memory goes back to the host sooner, see below). After it, 3 rounds: Go build 1.45x -> 1.14x, tsc 1.66x -> 1.04x. On train 26, 3 rounds: Go build 1.49x -> 1.27x, tsc 1.75x -> 1.12x. The set `tools` was not run again on train 26.

make, pytest and forks compare each with its own native run: make base 1.13, 1.17, 0.97, ours 0.98, 1.05, 1.02; pytest base 1.51, 1.34, 1.52, ours 1.31, 1.25, 1.16; forks base 0.85, 0.94, 0.98, ours 0.90, 1.12, 1.00.

On one CPU, a single round each (*preliminary*, *older*): tsc 1.75x -> 1.34x, Jest 1.02x -> 1.00x, pip 1.35x -> 1.31x.

The set `tools` with the adapter `bk-adapter`, 3 rounds, all outputs right:

| seconds | grep | web | Go |
|---|--:|--:|--:|
| native, beside the base / beside ours | 1.51 / 1.56 | 20.98 / 22.38 | 19.61 / 21.10 |
| base | 2.69 (2.64 to 2.84) | 36.96 (36.66 to 37.80) | 34.07 (34.05 to 35.12) |
| ours | 2.85 (2.67 to 2.94) | 27.21 (23.94 to 27.51) | 27.75 (24.05 to 28.32) |

## The other side (*older*; newer numbers are in the answer)

| | base | ours |
|---|--:|--:|
| Stop at a snapshot, 60 busy threads, 200 in a row, 4 rounds: stop all | 99 to 109 us | 124 to 141 us |
| copy the machine | 23 to 26 | 36 to 43 |
| together, median | 174 to 183 | 215 to 237 |
| together, p99 | 0.8 to 1.7 ms | 1.7 to 3.0 ms |
| back in place | 0.6 to 0.8 ms | 2.9 to 3.8 ms, once 0.01 |
| pages in a written copy | 78,606 | 78,475 to 78,508 |
| memory per waiting sandbox (`density.py --worked`, 50, two rounds each) | 2.0 MiB | 2.0 MiB |
| branch, ms each | 209, 229 | 211, 223 |
| hostile `poolfork`, forks in 3 s | 920 | 580 to 640 |
| hostile `fork` | 1,615 to 1,624 | 1,588 to 1,621 |
| 200 processes with 512 MiB of sparse memory each | 2.3 s | 3.9 s |

A copy that is written out leaves out all pages of private memory that hold zeroes, so holes never reach the store (without that: 108,003 pages instead of 78,576).

## How it works

* A write to private memory that has no page yet maps the rest of its 2 MB as one run of new frames whose words in the arena have no memory (`Slab::alloc_hole`; density's bits say which). One command, no page filled.
* **Fork and snapshot** share these frames like others. On the first write afterwards, pages that still have no memory are not copied but replaced by new holes. The file itself says which they are (`lseek`, `SEEK_DATA`): a swapped page counts as data there, but not for `mincore`, so `mincore` alone would lose data.
* **Frames given back** return to the host in the base's own way since train 15; mine was dropped. But holes always take new memory, so the 500 ms that the base waits were too long: after 120 programs of 200 MB we held up to 617 MiB more than was in use. Now it waits less once 128 MiB are free: 68,000 pages (265 MiB) more than in use after 20, 60 or 120 programs, the base 52,000.
* **Near the memory limit** (`K::shed`): untouched pages are unmapped, the confined process confirms, and only then they are looked at and dropped. Who left most of them untouched gets smaller blocks from then on. It goes through 32,768 pages at a time and continues there the next time a CPU thread has the lock. (All at once held the lock for 34 to 134 ms.)
* **The stack** gets no more than 16 pages at a time, since its lowest page tells its size.

## A fault in the base

**After a fork our kernel could read old data.** Reopening the pool gives its pages new frames, but our kernel's own translations of the old ones stayed. A child that writes to such a page and passes it to `write` sends what stood there before the fork: 760 of 800 reads in the test `fresh stale`, in the plain base as well.
One line repairs it. The base has had it since its commit ae06422.

## Tests

* **The base's own set, `./test.sh`, commands on time and delayed (`PK_LAG` 0 and 100), on the final state (train 26): all 196 as expected; the 28 controls among them fail as they must.** The conformance session's tests are part of it since that train. The part `forks` (many forks of Postgres) was **skipped**: its program is not in the repository yet. With make, pytest (80 passed), Postgres and the list of capabilities.
* **As user 65534 without capabilities** and **in Docker with its built-in seccomp profile**, no network, no capabilities, no new privileges: hostile `unmap`, `poolfork`, `replace`, `cow`, and `fresh`, `stale`, `limit`, `stack`, `there` with both delays: all right. `fresh race` and its control there too: 0 lost, control 1,360 and 1,958. (On train 22, with the same code of ours.)
* `cargo test` for `mote-mem`, `mote-fs` and `mote-kernel`: all pass; `holes_are_new` and `stored_pages_are_not_untouched` are new.

New in `test.sh`, each with 0 and with 100 us of delay before mapping commands:
* `fresh 6`: three threads and their forks look at memory after maps, unmaps, `madvise`, `mprotect` and reads into it, while others fill memory with a word and give it back. **Controls**: old frames taken for holes (`PK_HOLEDIRTY=1`), written pages taken for untouched (`PK_HOLELOSE=1`): both found.
* `fresh race 5` with memory taken back all the time: 1.1 million pages written each time, 0 lost. **Control** `PK_SHEDTORN=1`, which believes the first look: 600 to 18,000 lost, in 12 of 12 runs. (The first form of this test hardly ever took anything back, and its control passed 3 times in 9; that is why the switch now keeps the blocks large.)
* `limit 512 100`, sparse memory in 100 processes. It failed before `shed`.
* `fresh stale`, above.
* `there`: what `mincore` says, before and after a fork. The base's own test `stack` found the fault with the stack.

**Not tested:** a host that swaps (the reasoning about `SEEK_DATA` is *argued*), other processors, Java. The start of a large process beside others near the limit was tried only with `limit`.

**Deviations.** Docker Hub refused downloads, which I did not work around: gcc, Python and Postgres come from Alpine's package server (`roots.sh`), so Postgres is Alpine's package and not the official image.

## For the owner of the base

`faults.patch` applies to base train 26 (1021c45) as laid out by `mk.sh`; `./mk.sh` makes and builds `work/`, `PLAIN=1 DIR=work-new ./mk.sh` the same without the patch. Order of taking in: `slab.rs` and `arena.rs`; then `mm.rs`, `memsys.rs`, `native.rs`, with `shed` and its tests at the same time, never without; the counters by kind (`KINDS`) can be left out.
Switches: `PK_HOLES` (pages per block, 512; 0 is off), `PK_POP` (128); for tests `PK_SHED`, `PK_HOLEDIRTY`, `PK_HOLELOSE`, `PK_SHEDTORN`.
`./ab.sh 3 gobuild tsc -- native base -` repeats the comparison of programs (it needs `work-new/`).
The test "the same with snapshots and returns" had a time limit of 35 s that some seeds break without my patch too (up to 69 s on the plain base 17). Train 26 made it shorter, so the patch leaves it alone.
