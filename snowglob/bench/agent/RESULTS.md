# Results

All on one shared cloud VM: 4 vCPUs (Intel Xeon 2.30 GHz), kernel 6.18, no KVM. Identical runs differ by up to about 10%, single ones by more.

## A. The common base, several CPUs, both sets

`snowglob/arch/base` at `e241bbe` on 4 CPUs, native processes on 4 CPUs and TimeTravelContainer (section E) on 4 CPUs. **Three rounds, all three alternating, medians,
72 of 72 sessions with every output right.** Bars, for both sets: 1.5x on average, 2x in the worst session. Weights of `real` from
[agent-workload.md](../../docs/lab/agent-workload.md); `tools` has no rewinds and equal weights.

| `real` | weighted mean | fix | long | data | app | search |
|---|---|---|---|---|---|---|
| native, seconds | 1 | 21.8 | 119.0 | 0.62 | 6.05 | 71.2 |
| common base | **1.09x** | 1.17x | 1.24x | 1.24x | 1.05x | 0.57x |
| the same without checkpoint, rewind and branch calls | 1.25x | 1.17x | 1.24x | 1.24x | 1.39x | 1.49x |
| TimeTravelContainer | 2.54x | 2.61x | 2.53x | 2.09x | 4.27x | 1.42x |
| the same without checkpoint, rewind and branch calls | 2.90x | 2.61x | 2.53x | 2.09x | 5.61x | 3.59x |

| `tools` | mean | grep | web | go |
|---|---|---|---|---|
| native, seconds | 1 | 1.45 | 21.4 | 20.1 |
| common base | **1.64x** | 2.06x | 1.39x | 1.55x |
| TimeTravelContainer | 3.88x | 8.12x | 2.49x | 2.88x |

* **`real` is inside both bars. `tools` still misses both**: 1.64x instead of 1.5x on average, 2.06x instead of 2x in the worst session (`grep`).
* **Never quote the 1.09x without the 1.25x.** `search` is at 0.57x only because of its checkpoints, rewinds and branches, which native processes do by copying files
  and we almost for free; in its programs alone it is at 1.49x. 1.25x is the price of only running programs.
* **Spread.** Lowest to highest of the three rounds, seconds; the last column is how far apart native's own rounds are, so smaller differences mean nothing:

  | | native | common base | TimeTravelContainer | native against itself |
  |---|---|---|---|---|
  | fix | 19.3 to 24.1 | 24.5 to 26.6 | 55.6 to 60.7 | 1.25x |
  | long | 110.5 to 131.3 | 141.6 to 155.2 | 292.9 to 341.0 | 1.19x |
  | data | 0.61 to 0.81 | 0.61 to 0.81 | 1.29 to 1.32 | 1.33x |
  | app | 5.47 to 7.06 | 5.58 to 6.44 | 23.6 to 26.1 | 1.29x |
  | search | 69.4 to 76.7 | 37.0 to 41.2 | 98.0 to 105.7 | 1.11x |
  | grep | 1.34 to 1.49 | 2.93 to 2.99 | 10.7 to 12.2 | 1.11x |
  | web | 20.4 to 21.6 | 29.3 to 31.7 | 48.3 to 55.3 | 1.06x |
  | go | 19.6 to 20.7 | 30.6 to 35.8 | 54.3 to 61.4 | 1.05x |

  The machine was slower as a whole in some rounds, and alternating takes much of that out: the mean of `real` per round was 1.09x, 0.99x and 1.11x, of `tools` 1.80x, 1.63x and 1.63x.
* `data` lasts 0.6 to 0.8 s: its ratio per round was 0.99x, 0.94x and 1.32x. Take it as "about native".
* The version before, `2b801bd`, in three rounds of its own: `real` 1.20x (without those calls 1.37x), `tools` 1.95x (real, tools).
* Ratios are comparable, seconds are not: the machine's speed changes over the day. Raw: real, tools; table: `tools_score.py DIR`.

### The merged version with the memory fix and gifts, `9f70f4b`

Three rounds with native and with `5df4d26` (before memory and gifts), alternating, 48 of 48 sessions of the two versions right (data), after a restart of the machine:

| `real` | weighted mean | fix | long | data | app | search |
|---|---|---|---|---|---|---|
| `5df4d26` | 1.22x | 1.37x | 1.37x | 1.26x | 1.21x | 0.58x |
| **`9f70f4b`** | **1.19x** | 1.38x | 1.39x | 1.31x | 1.01x | 0.55x |
| the same without checkpoint, rewind and branch calls | **1.36x** | 1.38x | 1.39x | 1.31x | 1.32x | 1.42x |

| `tools` | mean | grep | web | go |
|---|---|---|---|---|
| `5df4d26` | 1.65x | 2.19x | 1.38x | 1.48x |
| **`9f70f4b`** | **1.59x** | 1.81x | 1.54x | 1.45x |

* **`real` is inside both bars. `tools` is inside the bar for its worst session, but its mean misses 1.5x.**
* **1.19x here and 1.09x at the top are the same speed.** To find out, `fix` ran three times on native and on six builds from `e241bbe` to `9f70f4b`, and `long` twice on the
  oldest and the newest, all in turn (data): `fix` 27.5 to 31.1 s for all six (native 24.1), `long` 154 s for the oldest and 153 s for the newest (native 126).
  Nothing got slower. A ratio from three rounds is good to about 10% either way; native's own `fix` took 19 to 28 s today.
* `web` at 1.54x against 1.38x is within that spread as well (33.7 to 37.5 s against 30.1 to 37.9 s).
* Memory: one Go build adds 344 MiB (native 340, before 5,500).

CPU seconds per session, median, helper and programs together:

| | native | `5df4d26` | `9f70f4b` |
|---|---|---|---|
| fix | 17.6 | 26.1 | 26.1 |
| long | 103.6 | 151.6 | 154.1 |
| data | 0.9 | 1.1 | 1.2 |
| app | 6.3 | 8.5 | 7.4 |
| search | 106.6 | 102.6 | 91.8 |
| grep | 2.8 | 6.8 | 5.7 |
| web | 40.4 | 65.9 | 69.0 |
| go | 66.7 | 93.1 | 90.7 |

**`tools` on the newer versions**, three alternating rounds, 27 of 27 sessions right (data):

| | mean | grep | web | go |
|---|---|---|---|---|
| common base `bd710a0` | 1.72x | 2.27x | 1.38x | 1.61x |
| density `bf0975e` | 1.68x | 2.19x | 1.44x | 1.51x |

* Neither is inside the bars. Density is clearly better only for Go; the other differences are within the noise.
* **What `grep` lacks is cheaper calls.** Five searches with GNU grep over Django's 4,598 files make up most of the session's distance. One of them takes 53,000 system calls
  (10,600 `fcntl`, 9,900 `close`, 9,900 `fstat`, 7,300 `openat`, 6,900 `read`, 5,300 `getdents64`) in 50 to 80 ms natively, and 175 to 220 ms more with us: some 4 us per call.

**Gifts, checked independently of their author**: calls on an opened file answered inside the program's process (`docs/lab/arch-native.md`). `1bb740d`, three alternating rounds,
36 of 36 sessions right (data):

| | mean | grep | web | go |
|---|---|---|---|---|
| without (`NK_GIFT=0`) | 1.73x | 2.07x | 1.56x | 1.60x |
| with gifts | **1.54x** | **1.61x** | 1.50x | 1.51x |
| with gifts, idle CPUs look for work (`PK_POLL=50`) | 1.52x | 1.53x | 1.50x | 1.54x |

* **The worst session is inside its bar now, the mean misses 1.5x by a little.** One GNU grep search takes 145 instead of 230 ms (native 55).
* With gifts 17,951 of the 52,655 calls of such a search still stop (counted by the author): 7,263 `openat`, 5,312 `fcntl`, 2,721 `close`, 2,655 `newfstatat`.
* For web and go the rounds with and without overlap: the gain is likely, not certain. `PK_POLL` makes no difference beyond the noise.
* This version has neither density's memory fix nor the later security fix. What all three give together is not measured yet.

**Two adapters, one kernel.** The base's own `agent` and our `bk-adapter`, both at `541eb4d`, three alternating rounds (data), medians in seconds:
grep 2.7 and 2.9, web 28.7 and 27.7, go 28.2 and 29.3. No difference beyond the noise; results through either can be compared.

`tools` on the older versions, three alternating rounds a little earlier (data):

| | mean | grep | web | go |
|---|---|---|---|---|
| native on one CPU | 1.54x | 0.83x | 1.47x | 2.99x |
| prototype `927bd28`, one CPU | 3.50x | 3.27x | 2.36x | 5.57x |
| gVisor (systrap), 4 CPUs | 3.29x | 7.00x | 2.40x | 2.12x |

## B. Many sandboxes, most of them waiting

One session with Django loaded in a live Python is branched to N. **Each sandbox then edits a file, commits and runs Python once**, and waits. Four are active.

| backend | sandboxes | branch + that work, ms each | MiB per sandbox | small command p50 / p99 ms | test module p50 ms |
|---|---|---|---|---|---|
| native prototype, `927bd28` | 10 / 50 / 200 | 165 to 182 | 2.4 / 4.6 / 1.9 | 3.4 to 3.6 / 43 to 79 | 2453 to 2593 |
| common base `2b801bd`, 4 CPUs | 10 / 50 / 200 | 186 to 190 | 12.8 / 14.6 / 11.5 | 3.8 to 4.6 / 10 to 42 | **758 to 846** |
| gVisor | 10 / 50 / 120 | 878 to 950 | 71 / 75 / 75 | 28 to 33 / 48 to 55 | 1807 to 2113 |

gVisor was stopped at 120 sandboxes, where it passed the 9 GB we allowed it. The prototype's 200 used 0.4 GB. Its figure is a lower bound: it sets aside 80 MB before the
first sandbox, which is not counted; with it, 200 sandboxes come to 2.3 MiB each. The four active sandboxes share one CPU in the prototype and have four in gVisor,
hence the slower test modules. The base with 4 CPUs is more than twice as fast as gVisor there, and needs 3 to 6 times the memory of the
one-CPU version; probably because every sandbox has threads and translation tables of its own, which is not measured. It was measured later, on a slower host. Copies that never ran anything: about 1 to 4 MiB in the prototype, 43 to 45 in gVisor.
Data, one CPU, base.

## C. A browser

Measured by the Chromium work with its own driver, not by `real.py`, and not part of the score: a 13 MB local page is loaded twice, filled in and clicked; checkpoint; another
word and click; back to the checkpoint **without reloading**; four branches, each with its own word and picture. Every text and picture was checked. Prototype `927bd28`
plus the patches of that branch. Medians of 3 rounds in ms:

| | prototype, 1 CPU | native, 1 CPU | native, 4 CPUs | gVisor, 1 CPU | gVisor, 4 CPUs |
|---|---|---|---|---|---|
| second visit of the page | 1,286 | 1,025 | 602 | 1,689 | 1,629 |
| go back and read | **57** | 1,337 | 789 | 1,965 | 1,635 |
| four branches with pictures | 1,334 | 4,409 | 1,268 | 10,274 | 4,079 |
| whole session | 5,000 | 8,497 | 3,732 | 17,382 | 10,355 |

Natively and in gVisor, going back means a new page and all steps again; gVisor's own checkpoint was not used here. Chromium's own sandbox was off everywhere. Ranges are
wide (prototype, whole session: 4,485 to 6,136). Files and text: `snowglob/docs/lab/chromium.md`, section 3.

## D. The full set `real` on one CPU, and gVisor

Time the agent waits for tools, against native processes; weights from [agent-workload.md](../../docs/lab/agent-workload.md). Every output was equal to the native
one in every run. Bars: at most 1.5x on average and 2x in the worst session.

| backend | weighted mean | fix | long | data | app | search | rounds |
|---|---|---|---|---|---|---|---|
| native, seconds | 1 | 16.7 | 86.4 | 0.43 | 3.9 | 49.0 | 2 |
| native-execution prototype, `927bd28` | **1.50x** | 1.25x | 1.49x | **2.52x** | 1.53x | 1.36x | 2 |
| the same before its fix for small `mmap`, `0b55bfe` | 1.72x | 1.40x | 2.86x | 2.20x | 1.44x | 1.27x | 2 |
| gVisor (systrap) | **2.42x** | 2.35x | 2.40x | 2.26x | 3.51x | 1.73x | 1 |

Means of the rounds; `real.py score` prints the lower of two, so its table differs slightly. The prototype uses one CPU. Against native held to one CPU
(18.1, 87.1, 0.37, 4.0, 82.9 s) it scores 1.40x and gVisor, which had all four, 2.26x. snowglob with its JIT was not run on the full set, see section 1.

* **On the bar for the mean, over it for the worst session.** 1.50x is within the noise of the bar. `data` misses 2x, but it is 0.43 s of native work in cells of
  2 to 85 ms, and has 15% of the weight. Cells that build many Python objects lose 40 to 70 ms each; the numpy cells do not.
  The prototype's author found the cause: after a dropped checkpoint, write access to pages came back one page per stop. Fixed in `a425c5f`, not measured here.
* **`data` got slower with the fix** (2.20x to 2.52x), as did `app` and `search` by about 7%. With two rounds that may be noise;
  the author compared `data` with the fix off and on in three alternating pairs and saw no difference.
* **One kind of grep decided the old score.** busybox `grep -rn 'def render' django` makes 1.1 million `mmap` calls natively, `def get_queryset` almost none
  (counts). GNU grep and ripgrep were not tried.
* 16 branches at once take turns on one CPU: 51.7 s against 9.5 s natively (`fde3e91`).
* Nothing here speaks for the prototype's isolation or durability.

## E. Copying a sandbox with live processes, and TimeTravelContainer

From the request for a copy until it has given its first right answer (`fork_bench.py`; every copy then changes something, and neither the original nor another copy
saw it). Three separate runs, the backends alternating, 3 timed rounds in each; median of the medians, ms (data, `fork_table.py`):

| the fork itself | common base `bd710a0` | density `bf0975e` | TimeTravelContainer, its daemon's own clock | gVisor, checkpoint and restore |
|---|---|---|---|---|
| 1 copy (Python / app) | 0.7 / 0.7 | 0.4 / 0.5 | **26 / 47** | 224 / 174 |
| 8 copies in one call | 0.8 / 0.9 | 0.5 / 0.5 | **67 / 109** | 549 / 484 |
| of it the original stands still, 8 copies | all of it | all of it | 33 / 58 | all of it |

Seen from its client, `ttc fork`, these are 33 / 56 and 95 / 139 ms.

| from the request to the right answer | common base | density | TimeTravelContainer, with its clients | gVisor |
|---|---|---|---|---|
| live Python with Django and 100 MiB of data, 1 copy | **14** | 18 | 85 | 237 |
| 8 copies, until all have answered | 51 | **42** | 245 | 629 |
| Postgres and a web server, 1 copy | 33 | **28** | 189 | 210 |
| 8 copies, until all have answered | 91 | **84** | 439 | 567 |
| MiB per copy after its answer, of 8 (Python / app) | 2.9 / 8.5 | not measured | 3.5 / 5.4 | 146 / 84 |
| ... after its change | 3.2 / 21 | not measured | 3.7 / 30 | 146 / 94 |

**Repeated with the security fix.** `bd710a0` still let a used confined process go on to another machine; since `541eb4d` that is forbidden. Two alternating runs
(data), ms:

| | `541eb4d`, secure | `bd710a0` | TimeTravelContainer |
|---|---|---|---|
| the fork itself, 1 copy (Python / app) | **0.8 / 0.6** | 0.7 / 0.8 | 24 / 52, own clock |
| ... 8 copies | **0.8 / 0.9** | 0.9 / 0.9 | 60 / 110, own clock |
| until the right answer, 1 copy | **13 / 27** | 15 / 29 | 76 / 162 |
| ... 8 copies, all answered | **47 / 85** | 46 / 98 | 233 / 408 |

Forking lost nothing by the fix. It makes going back slower (measured by the base's owner), which this test does not contain.

* Memory of the common base is guest pages in use, without page tables and threads (data). From outside one sees almost nothing, because the base
  uses pages again that it had already taken; the first version of this table was wrong for that reason. Memory of the others is what their control groups are charged.
* **In memory per copy we and TimeTravelContainer are about equal; a fork takes us under 1 ms and TimeTravelContainer 26 to 109 ms.** The 5 to 6 times until
  the answer include two starts of its client, which are our adapter's doing.
* **Is the comparison fair?** [TimeTravelContainer](https://github.com/NVlabs/TimeTravelContainer) is a gVisor with live forks, commit `6fc3035`, built as its Makefile does
  (`-c opt`), not tuned. By its guide we use it as intended: systrap (no KVM here), system call patching active, one `fork` for all copies. CPU profile `host` changed nothing.
  In our favour: our adapter calls the prototype inside one program, theirs starts a `ttc` client per step, and a second one for the first command in a copy. The daemon's own
  clock leaves out the clients; with it a fork is still some 40 to 120 times slower than ours. Its own audit names the cause: it writes out and reads back the state of the whole kernel.
  In its favour: it is a finished gVisor with a security boundary that others have examined, and ours is a prototype. It says itself that it is not reviewed for hostile tenants.

### Going back to a checkpoint

`back_bench.py`, the same two cases; between checkpoint and return the memory, the files and the rows change, afterwards all is as before. Three runs, alternating,
6 returns each, median of the medians, ms (data):

| Python / app | `541eb4d`, secure | `bd710a0` | TimeTravelContainer |
|---|---|---|---|
| making the checkpoint | 0.8 / 0.8 | 0.8 / 0.8 | 29 / 44 |
| the return itself | **2.7 / 4.7** | 1.9 / 4.8 | 63 / 87 |
| until the right answer | **18 / 28** | 12 / 25 | 108 / 195 |
| a plain question at any time | 4.8 / 6.7 | 4.3 / 7.0 | 14 / 13 |

* **The security fix costs up to 6 ms until the answer after a return** (18 instead of 12 ms with Python).
* `ae06422` prepares the process in advance. Three more alternating runs, `ae06422` against `bd710a0`: the return itself 1.2 / 3.8 against 1.7 / 4.7 ms, until the answer
  16.6 / 26.7 against 11.8 / 25.8 ms. The call is fast again, the first answer with Python is not. Part of the reason, found by
  the base's owner: after a return the machine has no used processes left, so the shell and tools of the next command need new ones (1 to 2 ms). The rest is open.
* TimeTravelContainer has no call for "go back": our adapter forks from the paused copy, removes the old branch and resumes, with four starts of its client. Its own part is near the fork times above.

## F. One Go build takes 4.9 GB in the common base and does not give it back

| growth during one `go build` with an empty cache | MiB |
|---|---|
| native / gVisor | 340 / 360 |
| common base, 4 CPUs (`2b801bd`, `e241bbe`) | **4,870** |
| common base, 1 CPU | 3,680 |

Live guest pages grow by about 330 MiB; the rest was touched and left behind, also after the sandbox is destroyed. After about eight builds one host process held 11.3 GB
and was killed. Loops over large files, large Python allocations, file mappings and 1,000 processes stay flat. Reproducer: `python3 memgrow.py .cache/bk-adapter -n 1 --what go`.
The density figures of section B do not contain such work.

**Two fixes tried** (same test, start -> after one build -> after a second):

| | MiB |
|---|---|
| common base `bd710a0`, with a fix for pages of dropped snapshots | 1,395 -> 6,948, not returned after the end either: no change |
| `bf0975e`: fills holes before it takes new memory, gives free pages back | 1,396 -> **1,746** -> 1,746: cured |

## G. System calls of Go, tsc and Jest (data, `calls_table.py`)

Thousands of calls, native against the common base `2b801bd`:

| | native, 4 CPUs | native, 1 CPU | base, 4 CPUs | base, 1 CPU |
|---|---|---|---|---|
| Go build, empty cache | 459 | 460 | 430 | 393 |
| ... seconds / CPU seconds | 12.0 / 36 | 41.4 / 41 | 21.9 / 57 | 38.7 / 39 |
| tsc | 181 | 92 | not measured | 256 |
| ... of it `futex` | 115 | 53 | | 182 |
| Jest | 48 | 46 | not measured | 72 |
| ... of it `futex` | 10 | 8 | | 28 |

* **Go makes no more calls than natively.** `GOMAXPROCS=1` and `asyncpreemptoff` change the native counts little. Under 1 s of the 57 is spent answering calls.
  The times in this table are not from alternating runs; for Go's times see section H, which corrects what this table suggests for one CPU.
* tsc and Jest do make more, and the native session looked into both (`docs/lab/arch-native.md`). `futex`: wakes that find nobody, probably because a woken thread gets its
  turn later than on Linux; why EAGAIN is missing here is not fully explained. Removing a third of them gave no measurable time. `mremap`: musl walks the stack page by page until a call fails, and ours had 8 MB mapped at once, so
  4,100 calls fail with ENOMEM instead of 64 natively (an earlier text here said none natively, which was wrong). Fixed in `1bb740d`, not measured here.
* The backends ran one after the other, not in alternation, so the times are only a rough guide. The four-CPU count ended early because of section F.

## H. Where Go loses time (data, `cpus.py`, `stacks.py`)

One Go build with an empty cache on 1, 2 and 4 CPUs; two rounds, alternating, medians:

| CPUs | native, s (CPU s) | base `bd710a0` | density `bf0975e` |
|---|---|---|---|
| 1 | 32.6 (32.5) | 43.4 (43.3), **1.33x** | 47.0 (46.9), 1.44x |
| 2 | 18.9 (34.7) | 25.4 (44.4), 1.34x | 23.5 (40.7), 1.24x |
| 4 | 12.4 (36.8) | 19.2 (52.3), **1.55x** | 17.2 (47.2), 1.39x |

**Most of the distance is there on one CPU already**; four CPUs add about a sixth. (Section G once said that one CPU is as fast as native. That was a run without alternation, and wrong.)

Where the CPU seconds go on 4 CPUs (one profile of the whole machine each, 999 samples a second):

| | native | base | density |
|---|---|---|---|
| the programs' own code | 32.0 | 33.5 | 33.9 |
| host kernel, for the programs | 6.6 | 7.5 | 7.3 |
| ... page faults the host answers | 4.3 | 1.1 | 1.1 |
| ... changing mappings | 0.2 | **3.2** | **3.0** |
| ... stops, and signals from faults | 0.6 | 2.2 | 2.2 |
| ... interrupts, among them unmaps from other CPUs | 0.3 | 0.7 | 0.7 |
| our helper's own code | - | **6.2** | **6.3** |
| ... of it waiting for the kernel lock | - | 1.5 | about 1.4 |
| host kernel, for the helper | - | **5.5** | 2.6 |
| ... first touch of new memory | - | **2.9** | 0.2 |
| ... stops and futex | - | 1.6 | 1.5 |
| idle | 16.0 | 27.8 | 24.6 |

* **The programs' own code runs at nearly native speed (+5%).** The loss is our helper and the changing of mappings around it, some 14 CPU seconds.
* **The lock is not the main cause**: 1.5 of the 14 s. Unmaps from other CPUs cost less than 1 s.
* **The arena that keeps growing (section F) costs time too**: 2.9 s for touching new memory. The density version spends 0.2 s and is about 10% faster on 4 CPUs.
* The programs also use the CPUs less: 2.7 busy CPUs of 4 against 3.0 natively. Why has not been looked at.
* In density the lock's share is inferred: the function that contains it (`smp::member`) takes that long. A sixth of the time on one CPU between the two rounds of density is noise.

## I. What a session costs the host (`load.py`)

4, 8 or 16 sessions of `real` run all the time on 4 CPUs and never wait for a model; when one ends, the next starts. Two alternating rounds per row, 200 s per run
(300 s for TimeTravelContainer and gVisor), all outputs checked. Native and prototype (`c572e0a`): load2, CPU time of the whole machine, so that nothing is
missed. The others: load, measured the same day beside native and `9f70f4b`, which gave 302 / 325 / 310 and 240 / 246 / 246 sessions per hour.

| at once | | sessions per hour | CPU s per session | light call p50 / p99, ms | peak memory, GiB |
|---|---|---|---|---|---|
| 4 | native | 313 | 43 | 2.7 / 2,700 | 8.5 |
| | **prototype** | **255** | **51** | 5.4 / 5,000 | **2.5** |
| | TimeTravelContainer | 86 | 142 | 56 / 19,800 | 3.8 |
| | gVisor | 93 | 146 | 46 / 18,400 | 2.1 |
| 8 | native | 326 | 44 | 13 / 5,000 | 11, both runs stopped |
| | **prototype** | **253** | **56** | 12 / 9,600 | **2.8** |
| | TimeTravelContainer | 81 | 168 | 113 / 40,500 | 3.5 |
| | gVisor | 81 | 173 | 108 / 43,000 | 2.3 |
| 16 | native | 304 | 47 | 32 / 11,900 | 11, one run of two stopped |
| | **prototype** | **241** | **59** | 24 / 21,700 | **4.4** |
| | TimeTravelContainer | 66 | 210 | 257 / 87,900 | 5.0 |
| | gVisor | 69 | 201 | 229 / 101,100 | 1.9 |

* **The prototype finishes 78 to 81% as many sessions per hour as plain processes, which isolate nothing, and about three times as many as TimeTravelContainer and gVisor.**
  A session costs it 1.2 to 1.3 times native's CPU time.
* **It roughly keeps its throughput from 4 to 16 at once.** gVisor and TimeTravelContainer lose about a quarter.
* **Memory is where native loses**: it copies files and databases for every branch. From 8 at once it reached our limit of 11 GiB; in the first measurement, where a part of
  its memory escaped our count, the host killed 33 of its commands. gVisor needs least.
* **An error of ours, corrected:** native's copies for branches ran outside the group we measured. Its CPU time (41 / 41 / 46 s) and peak memory (6.1 / 9.3 / 10.5) in
  load are too low, and so are its CPU seconds for `search` in all earlier tables. Times were never affected. The other backends agree with the whole machine.
* How sure is this? The two rounds of a row differ by at most 10%. Most sessions do not end within a run, so the time of an average session is put together from its calls;
  for calls that nobody reached it is estimated from the slowdown of similar ones. That share is 0% for native and prototype at 4 at once, about 20% for the other two,
  about 50% at 16 at once and 70% for the slow two there. **Rely on the rows with 4 and 8; take 16 as a trend.**
* "Light calls" include searches through all of Django; that is why p99 is in seconds. CPU time of TimeTravelContainer at 4 and 8 comes from the second round only.

**Where the prototype's extra CPU time goes**, seconds per session, 4 at once (8 at once in brackets), from a profile of the whole machine:

| | native | prototype | difference |
|---|---|---|---|
| the programs' own code | 32.9 (32.4) | 35.4 (39.4) | +2.5 (+7.0) |
| the helper's own code | – | 3.9 (4.5) | +3.9 (+4.5) |
| handing a system call to the helper and back, both sides | – | 3.4 (3.7) | +3.4 (+3.7) |
| page faults and traps, reported by signal | – | 2.7 (2.5) | +2.7 (+2.5) |
| the helper's own system calls, faults and waits | – | 1.7 (1.9) | +1.7 (+1.9) |
| changes of mappings | 1.1 (1.1) | 1.8 (2.2) | +0.7 (+1.1) |
| the host's kernel for everything else: files, copying, starting, interrupts, plain faults | 8.5 (10.3) | 1.4 (1.6) | −7.1 (−8.7) |
| **sum** | **42.6 (43.8)** | **50.3 (55.9)** | **+7.7 (+12.1)** |

* About 6 s at 4 at once are pure crossing (hand-over and signals). Without any of them a session would cost about 44 s, as much as native.
* The programs' own code takes longer although it is the same code. We have not found out why; colder caches and address translation after every stop are likely.

## 1. The quick set, with snowglob and bubblewrap

Time the agent waits for tools, against native processes; weights from [agent-workload.md](../../docs/lab/agent-workload.md). Three of its five sessions.
Every output was equal to the native one on every backend.

| backend | weighted mean | worst | fix | app | search | light calls p50 / p99 ms | checkpoint / rewind ms | 4 branches ms | CPU s |
|---|---|---|---|---|---|---|---|---|---|
| native | 1 | 1 | 1 (16.7 s) | 1 (4.2 s) | 1 (10.1 s) | 2.2 / 2050 | 370 / 524 | 748 | 33 |
| native-execution prototype | **1.38x** | 1.39x | 1.39x | 1.37x | 1.38x | 3.8 / 3927 | 0.21 / 0.34 | 0.31 | 41 |
| gVisor (systrap) | **2.48x** | 3.26x | 2.57x | 3.26x | 1.43x | 19.7 / 9918 | 30 / 68 | 123 | 124 |
| bubblewrap * | 1.03x | 1.06x | 1.02x | 1.04x | 1.06x | 2.6 / 2123 | 383 / 552 | 809 | 36 |
| snowglob with its JIT * | **5.97x** | 7.15x | 7.15x | 5.29x | 3.49x | 6.6 / 10514 | 1.2 / 0.9 | 121 | 226 |
| snowglob, no durable log * | 6.18x | 7.27x | 7.27x | 6.27x | 3.18x | 6.5 / 8498 | 1.1 / 0.8 | 507 | 230 |

First three: median of 3 rounds, commit `d0c93ea` (data). Rows with * are an earlier single round against its own native run (data).
Native and bubblewrap rewind files and rows by hand; the others also bring back processes and their memory.

* **snowglob with its JIT loses, and clearly.** Its rewind is some 70 times faster than gVisor's, and that hardly matters, because tests and Python fill the time.
* **The native prototype** (snowglob's kernel over amd64 code, `fde3e91`) meets the bar of 1.5x here. The run says nothing about
  its isolation, it writes nothing durable, and it is pinned to one CPU. Without pinning, single runs of the sessions took 2.4 to 3.6 times as long. It runs one guest process at a time, so its four
  branches took turns: 10.4 s, against 2.5 s natively.

## 2. Why the JIT is slow on this (raw output)

| CPU s, compiler included | native | first run, compile limit 5% (default) | first run, no limit | warm |
|---|---|---|---|---|
| Django, larger test run | 9.5 to 10 (wall) | 83.8 | 56.5 | – |
| one test module | 0.35 (wall) | 6.5 | 4.4 | 2.4 to 3.2 |
| `ast.parse` over Django | 1.3 | 20.2 | 14.0 to 18.9 | 11.8 to 15.3 |

The limit on background compilation costs a third of a long run, but even warm code needs 7 to 12 times the native time.
Single runs on a noisy machine, some made two at a time.

## 3. Break-even against gVisor

A checkpoint and a rewind cost gVisor about 86 ms and snowglob about 2 ms (section 1, single round). snowglob then loses about 5.7 ms per ms of native work in tests, and 7.8 in Python
snippets. **The lead is used up after 11 to 15 ms of native Python work**, which is less than starting Python with Django takes.

## 4. The small session, one sandbox (data)

22 commands and three branches on `postgres:17-alpine`, 3 rounds, everything correct. Older snowglob (`c9d16ab`).

| backend | commands p50 / p95 / p99 ms | rewind ms | make 3 branches ms | CPU s per session | MiB idle | MiB written |
|---|---|---|---|---|---|---|
| native | 11.7 / 424 / 668 | 24 | 82 | 3.9 | 9 | 0 |
| bubblewrap | 12.0 / 374 / 658 | 22 | 80 | 3.6 | 9 | 0 |
| runc | 15.8 / 585 / 762 | 23 | 83 | 4.2 | 13 | 0 |
| gVisor, cold start | 90.8 / 1894 / 1971 | 127 | 459 | 16.9 | 30 | 0 |
| gVisor, from checkpoint | 74.9 / 1608 / 1748 | 96 | 158 | 13.8 | 30 | 0 |
| snowglob | 44.0 / 2356 / 4952 | 1.5 | 514 | 21.9 | 6 | 526 |
| snowglob, no durable log | 55.4 / 2830 / 5557 | 0.9 | 6 | 21.6 | below 1 | 0 |
| snowglob, interpreter only | 102 / 7785 / 20593 | 1.3 | 543 | 58.8 | below 1 | 540 |

snowglob wins on small commands against gVisor (grep 4 vs 24 ms, git commit 20 vs 56), on rewinds and on idle memory. It loses on every command that computes.
Create to first answer, ms: gVisor from a checkpoint 77, native and bubblewrap 128 (Postgres has to start), runc 145, gVisor cold 305.

## Not measured

* The `fleet` session with a model's pauses, and many sandboxes at once on snowglob with its JIT.
* The JIT on `long` and `data` in this set (an earlier single `data` run took 7.0 s, 13x native).
* Bytes per fork with the present server. The older one wrote about 140 MiB per durable fork.
* How steps grow (`cross`) on snowglob. Section 3 is computed from session medians instead.
* Anything with KVM (no `/dev/kvm` here), and TimeTravelContainer.
