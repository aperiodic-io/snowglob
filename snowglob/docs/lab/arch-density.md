# How many waiting sandboxes fit on a host

Status: second round, 2026-12-24. Code: `mote/arch/density/` (`base.patch` on the common base 5cf5f97, `memory.patch` the memory fix alone, `train.patch` what the base train lacks of the rest, on its 5d15e3f; `split.py`, `wake.py`, `scale.py`, `tick.sh`, `deep.py`, `deep_test.py`, `restart_test.py`).
Numbers are **measured** unless marked otherwise. One host: Intel Xeon 2.30 GHz, 4 vCPUs, 16 GiB, itself a VM, Linux 6.18; the numbers were taken as root, not in Docker.
A *worked sandbox* is that of `mote/bench/agent/density.py`: branched from one with a resident Python that has Django loaded, then a file edited, committed, Python run.

## The answer

**About 8,900 worked sandboxes that wait fit on this 16 GiB host** (*calculated* from 5,000 measured), **where the base holds about 1,300 and gVisor about 200. In a deeper sleep on disk each keeps only 50 KiB.**

| each worked sandbox | memory | processor while all wait | `true` after rest, p50 / p99 |
|---|--:|--:|--:|
| gVisor, 50 of them | 75.9 MiB | 0.0 % of a core | not measured in this form |
| the base, 50 | 14.4 to 14.9 MiB (`density.py`), 11.4 for each further one | 2.5 to 3.0 % | 1.1 to 1.2 / 1.8 to 7.0 ms |
| **resting**, 200 | **1.7 to 1.8 MiB** | 0.1 % | 0.9 / 2.1 ms |
| **resting**, 5,000 | **1.63 MiB** | 0.0 % | **0.94 / 1.68 ms** |
| **asleep on disk**, 5,000 | **0.09 MiB**, 0.05 for each further one, and 0.63 on disk | 2.9 % | **3.1 / 5.8 ms** |

1. **85 % was one table**: 256 software TLBs for each machine that ever ran. Made on demand they are gone. The threads, also suspected, were 2 %.
2. **A machine at rest keeps its record and its own pages, nothing else.** Threads, TLBs and confined processes come from sets that all machines share. It costs 0.1 ms at p50 and about 0.5 ms at p99 against a machine that never rested. The bar of 5 MiB is met three times over.
3. **Deep sleep uses the store of the state session.** Waking reads the record (1.7 to 2.5 ms); a page is read when somebody looks at it. Only looked-at pages are written the next time.
4. **100 waking at once**: all served in 51 ms (p99) at rest, 131 ms from disk, on 4 CPUs beside 4,900 others.
5. **Nothing but memory breaks** up to 5,000: our processes (9), threads (46), descriptors (165) and mappings (240) hardly grow with the number of sandboxes.
6. **A Go build no longer eats the host.** One `go build` with an empty cache made the base grow by 5,586 MiB, and 5,578 stayed after the sandbox was destroyed. Now 349 at the peak (native about 340, measured by the benchmark session) and 27 to 31 after destroying it; eight builds in a row stay level.
7. **A process that wakes every second costs 1.8 to 2.0 MiB, not 5.6**: what it does not touch when it wakes stays in the store.
8. **What sleeps survives the end of our program**, killed at any moment: 0.16 to 0.27 s until the next one answers, 2 s without. A page or record that cannot be read ends one sandbox, with an error; nothing made from it comes out, and the others go on.
9. **Four defects of the base came to light**: memory grew with every return to a checkpoint; freed pages were not used again, and never went back to the host; and **a confined process that passed to another tenant showed it the last guest's control pages**, see below. The first and the last are fixed in the base by its owner, the others here.

**Largest remaining risk: the store's disk.** Everything about sleep was measured with data in the host's file cache or on one fast virtual disk. On a slow or remote disk each first touch waits for a read, one page at a time.
Second: numbers come from one VM and one kind of work. Third: a sandbox that was awake when the program ended comes back as it was when it last slept; nobody is told that it lost what came after, unless the caller compares. If the store refused it since, as it was full, it does not come back at all.

## What leaked between tenants

On the base before 541eb4d a confined process that one machine gave up went to any other machine, of any tenant. Its control pages were not wiped and every guest can read them at a fixed address.
**Measured** on the base at 06670fa: marks that machine A left there were found by machine B in 40 of 40 rounds, 224,000 words. What lies there without any help (*read from `stub.c`*): the host kernel's signal frame of each thread's last stop,
that is all general registers, flags, instruction pointer and the vector registers, through which keys and passwords pass. The base's owner found more: a hostile guest could prepare the handler's stack there and break the next user.
The base's fix is stricter than mine was, and mine is gone: a process never goes to another machine, and its place is wiped (`pk heir`, `pk relapse`). The security review attacked it and found nothing. A resting machine gives its processes up; waking takes new ones that were started ahead.

## Where the 11.5 MiB went

Seen from outside, per sandbox between 10 and 50 of them (three runs within 0.2 MiB):

| | base | CPUs on demand | + threads and workers shared, given back at rest |
|---|--:|--:|--:|
| software TLBs (256 slots of 37 KiB per machine) | 9.4 MiB | 0.4 | 0 |
| rest of our heap: records of files, tasks, mappings | 0.6 | 0.7 | 0.74 |
| the guest's own pages | 0.9 | 0.9 | 0.9 |
| thread stacks (5 threads each) | 0.15 | 0.12 | 0 |
| memory of the host's kernel | 0.16 | 0.14 | 0.005 |
| **all, cgroup** | **11.4** | **2.2** | **1.5 to 1.7** |

The suspicion was right about the slots, which are 85 %, and wrong about the threads: a waiting thread costs about 45 KiB with its stack, kernel stack and tables.

## Experiments

| # | Hypothesis | Measured | Verdict |
|---|---|---|---|
| 1 | 256 software TLBs per machine are the bulk | 9.4 of 11.4 MiB; made on demand: 2.2 MiB left | right, 85 % |
| 2 | Threads and lanes are the bulk | 5 threads cost 0.25 to 0.3 MiB with stacks and tables | wrong, but at 5,000 machines they are 25,000 threads |
| 3 | Threads can come from one set for all machines | `true` after rest 0.72 / 1.45 ms (p50 / p99) with 5,000 machines; no thread, no process, no processor time per waiting machine | in |
| 4 | Then a machine that computes starves the others | `true` beside 16 machines that compute on 4 CPUs each: p99 51 ms, beside 64: 665 ms. With turns by tenant and a second queue for those that used 5 ms: 8.9 and 11.7 ms (alone 1.7) | needed, in |
| 5 | Workers can be shared by all machines | a worker used by another tenant shows what the last guest had in its registers: the hostile test finds the word 44,800 times. Now none goes to another machine: 0 | the base did this too, measured; fixed there |
| 6 | Memory per sandbox stays the same with many | no: 2.9 MiB each from 200 to 500. A run of 64 pages was only taken from new memory, and freed memory was never given back. Now runs come from holes, and whole free blocks go back to the host: 1.69 | defect in the base, fixed |
| 7 | The allocator's arenas waste memory | `MALLOC_ARENA_MAX=1`: no difference at rest. With deep sleep the holes matter: `malloc_trim` once a second, 28 ms each at 5,000 | only for deep sleep |
| 8 | A sleeper can go to the state store | 253 pages and a record of 61 KiB; encoded in 2.1 ms, written in 4.2; 0.63 MiB on disk with lz4 | in |
| 9 | Waking must read everything | no. Pages stay on disk until somebody looks: `true` and Python read none of the machine's own pages, `git status` 222 | in |
| 10 | Give everything back 50 ms after the last thread has gone | a process that wakes every second then costs 2.7 ms of processor time each time: 500 of them 135 % of a core. A machine that wakes again soon now keeps its confined process up to 5 s: 8 % | in |
| 11 | A machine that went back to an old checkpoint costs nothing | the base loses 3 pages of memory at each return (2,500 returns: 7,500) | defect in the base, fixed |
| 12 | What a ticking process wrote at its start and never touches can go to the store | such a sandbox sleeps once a minute although it is to wake soon, and wakes 30 ms before its timer: 5.6 MiB before, 1.99 (100 of them) and 1.79 (500) after | in |
| 13 | Giving memory back when a machine goes to rest is enough | no: 340 MiB stayed after a Go build, as the sandbox was destroyed before it rested. Now the allocator itself calls when more than 64 MiB are free: 27 to 31 | in |
| 14 | A template of 1.1 GB must be read when the program starts again | no: its pages are read when somebody looks, like those of a sleeper: 0.16 s | in |

## Cost of waking

| | p50 ms | p99 ms |
|---|--:|--:|
| `true`, awake / rested (two runs) | 0.79, 0.81 / 0.89, 0.89 | 1.5, 2.4 / 2.0, 2.9 |
| the same on the base | 0.95, 1.11 / 1.08, 1.23 | 1.5, 2.9 / 1.8, 7.0 |
| `python3`, awake / rested | 17.3, 17.8 / 17.9, 18.0 | 26.8, 26.6 / 29.5, 26.2 |
| the same on the base | 19.5, 19.0 / 19.3, 19.1 | 30.2, 29.2 / 30.8, 31.5 |
| from disk: `true` (host's file cache emptied first) | 2.5, with lz4 3.2 | 3.5, 4.7 |
| from disk: `git status`, reads 222 pages; never slept | 124 to 143; 119 | 143 to 177; 144 |
| 49 at once, ours / base | 5.8, 6.1 / 10.6, 9.6 | 19.8, 15.4 / 20.8, 19.0 |

196 commands each, 49 sandboxes, ours and base in turn. Ordinary work is not slower: a small command 3.1 to 4.2 ms (base 3.4 to 4.1), a Django test module 619 to 723 ms (base 655 to 756, gVisor 2,074 to 2,101).

A whole agent session (`real.py`, `fix`), alone on the machine, six rounds in changing order: 22.8 s of processor time on the base (541eb4d), 23.1 with this patch, 23.0 with the patch but nothing given back to the host. The difference, +1.5 %, is within the noise (pairs from -1.4 to +1.4 s).

What a resting machine pays: a thread from the pool, a prepared worker (8 are kept ready; starting one takes 0.33 ms), its TLBs, and the page tables of whatever it touches.
A sleeper pays 1.6 to 2.5 ms more, nearly all for decoding its record: 3,300 file records, because the first `git commit` in a sandbox freshens the times of 3,000 objects.

## Scale

100 tenants, one run each:

| | sandboxes | all, MiB | MiB each | `true` p50 / p99 ms | 100 at once p50 / p99 ms |
|---|--:|--:|--:|--:|--:|
| resting (3,000: an earlier build) | 200 | 1,018 | 1.72 | 0.90 / 2.06 | 17 / 61 |
| | 1,000 | 2,323 | 1.65 | 0.86 / 2.30 | 21 / 55 |
| | 3,000 | 5,569 | 1.63 | 0.74 / 1.73 | 16 / 40 |
| | 5,000 | 8,821 | 1.63 | 0.94 / 1.68 | 22 / 51 |
| on disk after 3 s, lz4 (earlier build; the newest: 200 0.43 MiB, 3.1 / 4.5 ms; 1,000 0.20 MiB, 3.4 / 5.9 ms) | 200 | 775 | 0.49 | 3.06 / 4.91 | 23 / 58 |
| | 1,000 | 921 | 0.24 | 2.58 / 4.93 | 47 / 93 |
| | 3,000 | 1,026 | 0.12 | 2.69 / 5.06 | 22 / 90 |
| | 5,000 | 1,127 | 0.09 | 3.11 / 5.79 | 54 / 131 |
| with a Python that wakes every second, without a store | 100 | 1,239 | 5.66 | 0.95 / 1.61 | 13 / 48 |
| | 500 | 3,462 | 5.58 | 1.02 / 1.69 | 8 / 43 |
| | 1,000 | 6,235 | 5.56 | 0.93 / 1.56 | 22 / 62 |
| the same, untouched pages in the store | 100 | 882 | 1.99 | 0.90 / not known | 8 / 23 |
| | 500 | 1,577 | 1.79 | 0.96 / 3.85 | 11 / 53 |

The template and the first sandbox take 0.7 GiB of "all". Memory is what the cgroup counts, without the cache of files on disk, which the host can take back: that includes what it caches of the store.

**What breaks first is memory, for sandboxes that wait.** With 5,000 sandboxes that rest there are 9 processes, 46 threads, 165 descriptors and 240 mappings; with 200: 9, 46, 69 and 137. The base has 5 threads per machine, so it would meet the
limit of 32,768 process ids at about 6,500 machines (*calculated*), but its memory ends at about 1,300 on this host.
Sandboxes that wake every second keep one process, 5 threads and 6 descriptors each, and need 11 % of a core for 500: the limit of 20,000 descriptors here would come at about 3,300 of them (*calculated*), before memory.

## Tests

* **The base's own set** (hostile, snapshots, capabilities; memory commands on time and delayed), as it is and with everything scarce (no linger, rest at once, 2 threads, no spare memory): all as expected, the three controls fail as they must. Repeated in full on the final build. The table of scale was measured again after the base's stricter rule for used processes: memory as before, `true` up to 0.2 ms slower at p50. The part `programs` was not run: it needs containers with images from outside.
* **Punching holes, attacked:** `evil` with `PK_TRIM=1`, where every free page goes back to the host within 50 us, while the guest writes to pages that it gives up: 0 foreign words. **Control `PK_NOLIMBO=1`: 23,741.** `pk grow`: memory is back 0.9 s after each round, the machine still alive. **Control `PK_NOTRIM=1` fails.**
* **`restart_test.py`**: the program is killed with SIGKILL while 8 to 21 sandboxes work, fall asleep, are copied and destroyed; 5 kills in each of 7 runs. Each that had slept is as it was then or later, a counter in memory equals one in a file, checkpoints work, destroyed ones stay away, a timer goes off without a request. Then every fifth page in half of the template's file is damaged: those that read them end with an error (8 of 16, 9 of 18), the others go on. **Control `BK_KEEP=0`: nothing survives.**
* **Unreadable pages and records** (`BK_BADPAGE`, `BK_BADRECORD`), under the random test below: 123 sandboxes ended in 6 runs, no answer was wrong, the program stayed. **Control `PK_READON=1`, the guest goes on with zeros: wrong answers.**
* `pk unread`: a guest writes out 64 pages of its memory, of which one cannot be read. **This found a defect of mine, which the state session had suspected from reading:** the machine ended, but 4,096 zero bytes came out in 16 of 16 such runs. Now none, in 12 repetitions of 34 runs. **Control `PK_READON=1`: 65,552 wrong bytes.**
* `pk rest ROOT snap`, asked for by the base's owner: three processes work in bursts, two threads put the machine to rest at every chance, and 400 copies are taken and 10 returns made meanwhile, 80 to 800 rests falling into a copy. All copies stay as they were and come to the right end. **Control `PK_TORN=1`, copies without stopping: 11 or 12 of 33 processes do.** Resting a machine that still runs was tried as a second control and did no harm in 5,025 rests, so nothing hangs on that check.
* `pk rest`: timers wake a machine that has nothing left; a counting process goes on through rests and in a clone; nothing leaks between machines, **control `PK_NOWIPE=1`: 224,000 words**; `busy`.
* `pk lives`: 2,500 machines made, run, set back and dropped: same frames and descriptors as before. **The base: 889 -> 8,389 frames.** Also with processes that are still there, and with a return to before the first start.
* `cargo test -p mote-mem`: giving memory back while four threads allocate; runs from holes (**fails without: 255,999 pages touched for 4,000 in use**); cold pages are read once, whoever looks first, and never show old memory.
* `deep_test.py`: sessions with a process that changes 8 MB of its memory, random requests, checkpoints, returns, branches; asleep after 40 ms at every chance. Four runs of 413 to 483 steps with 600 sleeps each, every answer as in a model outside. **Controls: one wrong page in 50, one lost page in 50: both caught.** A store that is full (24 to 96 MiB): machines stay in memory, no answer wrong; after a refusal nobody tries again for a second, which took the wasted preparation from 2.8 s of processor time to 0.26 in 18 s. With a second process that wakes every 0.3 s and checks its memory (`TICK=1 BK_NAP=1`): 646 sleeps, no error.
* **As user 65534 without capabilities** and **in Docker with its built-in seccomp profile**, no network, no capabilities, no new privileges: the adapter with its store under `deep_test.py` (270 sleeps, no wrong answer; with unreadable pages 23 sandboxes ended, no wrong answer), `pk unread`, `grow`, `rest snap` and `rest gone`; an earlier build also `unmap`, `pool`, `replace`. `restart_test.py` as that user, not in Docker.


* The security review (`mote/arch/review/results/gate/density.md`) attacked an earlier state: no leak between machines, no regression. Its two open points are done: the adapter builds, and `deep_test.py` with its controls has run.

## For the owner of the base

`mote/arch/density/base.patch` applies to the base at 5cf5f97 (`mk.sh` makes the copy, applies it and builds). The integration train has the parts up to resting machines already, as well as memory given back whoever frees it. **`train.patch`** holds the rest: pages read when somebody looks (`cold`, with one entry per 64 frames, which is the state session's improvement), an unreadable page that ends one machine, machines that wake often keep their processes, `rests`, `branch_point`, `next_timer`, and their tests. On the train's 5d15e3f with it, the parts `evil`, `machines`, `control`, `caps` and `snap` of its `test.sh` end as expected; `programs` and `forks` were not run.
The interface to a machine is unchanged (`Smp::new`, `start`, `with`, `freeze`, `thaw`, `drive`, `finish`), except: `start` returns no threads; `Cpus::of(tenant)` says who takes turns; `Smp::rests()`, `rest()` and `lost()`; `Machine::branch_point()` and `next_timer()`; `mote_mem::trim`, `on_excess` and `cold`.
Deep sleep, restart and short sleeps are in the adapter (`bk-adapter/src/{deep,origin,main}.rs`) and need only `cold` from the base.
Switches: `PK_LINGER`, `PK_REST`, `PK_HOLD` (us), `PK_CREW` (threads), `PK_SPARE` (MiB); in the adapter `BK_SLEEP` (ms), `BK_STORE`, `BK_STORE_MIB`, `BK_KEEP=1` (outlive the program), `BK_NAP` (s), `BK_READY`.
