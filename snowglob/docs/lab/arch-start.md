# Ordinary cold starts on the common base

Follow-up of [arch-agent.md](arch-agent.md) by worker **agent**. The code is `mote/arch/agent/start/start.patch`, against the common base with gifts (`1b87042`); `./mk.sh` there builds it.
Every number is **preliminary**: one container, 4 shared vCPUs, Xeon 2.3 GHz, no KVM. Times are medians from `vfork` to the end of `wait` (`test/starts.c`), the same files run natively in a `chroot`,
taking turns. *Calculated* is marked.

## Answer

**The patch helps small programs a lot and large ones a little. `sh` meets its bar; Python meets it on 2 CPUs and sits on the line on one; `fix` does not meet its bar, and faster starts cannot change that.**

| Median, 13 rounds | native, 1 CPU | before | after | native, 2 CPUs | before | after |
|---|---|---|---|---|---|---|
| `sh -c true` (bar 1.5) | 0.60 ms | 2.33 | **1.28** | 0.81 ms | 1.61 | **1.06** |
| `python3 -c 'print(1)'` (bar 1.5) | 7.95 ms | 1.61 | **1.56** | 10.6 ms | 1.44 | **1.29** |
| Python importing json, logging, subprocess, argparse | 30.2 ms | 1.65 | 1.48 | 39.4 ms | 1.42 | 1.35 |
| `git status` | 1.02 ms | 2.60 | 2.14 | 1.49 ms | 2.31 | 1.77 |
| `node -e 0` | 19.6 ms | 1.63 | 1.58 | 24.1 ms | 1.45 | 1.44 |
| `gcc -O2 -c`, 3 programs | 18.1 ms | 2.13 | 1.84 | 16.6 ms | 1.73 | 1.67 |
| `real --quick`, `fix` (bar 1.1), 3 rounds | | | | 23.6 s (4 CPUs) | 1.17 | **1.17** |

"Before" is this build with parts 1 and 2 switched off; the faster mapping of files (part 3) has no switch and is in both columns. The order was shuffled in every round and nothing else ran.
**How sure is that?** The host flips between two speeds: the same import took about 42 or about 58 ms, with and without the patch. So the best of 13 rounds is worth a look as well (`results/starts.txt`). There the gain
stays for `sh` (1.85 → 1.35 and 1.52 → 1.12) and `git status` (2.58 → 2.10 and 2.12 → 1.74). For Python it is small (1.59 → 1.50 and 1.45 → 1.32), for gcc 1.84 → 1.66 and 1.67 → 1.54. For the import and node it is **within the noise**.

**What is left.** First the price of a stop: `git status` stops 217 times and gcc 1,305 times a start, at about 6 µs in the middle of a real program. That is 1.3 and 7.8 ms (*calculated*); the excess over native on
2 CPUs is 1.15 and 11 ms (*measured*). The native session is testing a cheaper stop with patched call sites. Second, first writes to new memory: faults are half of the time in our kernel for Python, node and gcc, even after the patch.
Part of that is copying and clearing pages, which native does too; how much is not separated here.

## Where a cold start goes

Processor time of one start on one CPU, in µs, before the patch and before the gifts (`a535f96`):

| | native: user, system, faults | worker: user, system, faults | our kernel's process: user, system |
|---|---|---|---|
| `sh -c true` | 661, 62, 72 | 355, 450, 68 | 275, 170 |
| `python3 -c 'print(1)'` | 9049, 2300, 693 | 7967, 2900, 706 | 2133, 833 |
| `git status` | 1015, 182, 169 | 760, 1120, 158 | 780, 540 |
| `node -e 0` | 14832, 5273, 1240 | 17625, 7750, 1617 | 7250, 2625 |

Time between two pieces of guest code, by reason, with gifts and the patch (`sh`, Python and `git` still without part 3; `gcc` is three programs). The way to our kernel and back is not in it:

| Share of that time | `sh` | Python print | `git status` | `node` | gcc |
|---|---|---|---|---|---|
| total, ms a start | 0.42 | 2.5 | 1.3 | 7.6 | 12.2 |
| `execve`, with the old process taken down and the first mappings | 35 % | 16 % | 32 % | 20 % | 20 % |
| faults | 32 % | 54 % | 29 % | 51 % | 54 % |
| `mmap`, `munmap`, `mprotect` | 16 % | 7 % | 13 % | 15 % | 4 % or more |
| path calls | 3 % | 12 % | 18 % | 4 % | 13 % |
| exit | 3 % | 2 % | 2 % | 1 % | 2 % |

* **`exec` itself is dear natively as well here.** A static program that does nothing takes 0.85 to 1 ms. glibc asks the processor 69 times what it can do (`cpuid`), and in this VM each one leaves for the hypervisor: 7.4 µs,
  so about 0.5 ms (*calculated*). We pay the same. Trapping the instruction ourselves is slower (9.3 µs), and switching the trap on for the worker alone makes each change between processes 18 instead of 1.7 µs.
  On hardware without a hypervisor the native side gets faster, and our ratios for small programs get **worse**.
* **Relocation costs through its page faults.** Native has 693 minor faults for `python3 -c 'print(1)'`, each of them inside the kernel. Before the patch 138 of ours were stops between two processes, at 15 to 19 µs each with the pages mapped around them.
* **Stops by call** (`git status`, about 200 a start): `newfstatat` 53, `openat` 39, `mmap` 22, `access` 18, `munmap` 6. The kernel needs 1.2 to 2.6 µs for most of them; the way there and back is the larger part.
* **Exit and clean-up**: emptying the used worker takes 51 µs after `sh`, 111 µs after `git`, 267 µs after Python. Native does the same work before `wait` returns.

## Verdicts

Rows 1, 2 and 4 are from the search, with a fixed order of the variants (5 to 15 rounds): they show the direction, the table at the top the size.

| # | Idea | Result | Verdict |
|---|---|---|---|
| 1 | Remember which **page numbers** a program touched in its first two runs; map those at `exec` and at the first fault after a new mapping | one CPU, before the gifts: `sh` 1444 → 884 µs, Python 14.7 → 11.3 ms, `git status` 2731 → 2402, node 35.0 → 30.4 ms | **keep** |
| 2 | `mprotect` from rw to r in place, instead of unmap and fault again; every library start does it | one CPU: `sh` 1064 → 797 µs, Python 15.1 → 12.2 ms, `git status` 2343 → 2649 (noise is of that size) | **keep**; taken out on 26 December, the gain is gone ([shortcuts.md](shortcuts.md)) |
| 3 | File pages mapped as runs, not page by page | `exec` of node: 2.7 → 0.65 ms in our kernel for 26,000 pages | **keep** |
| 4 | Empty the used worker on another CPU after the answer | `sh` 986 → 1003 µs (15 rounds), Python 12.8 → 14.7 ms, `git status` 2450 → 2482 | **dead**; probably because two workers in turn are colder than one |
| 5 | Let the host fill long mappings in advance (up to 1024 pages, today 16) | looked like 37 → 28 ms for gcc while the order was fixed; alone and shuffled `sh` 831 → 1056 µs, gcc 28.0 → 30.5 ms on 2 CPUs, 36.9 → 32.0 on one | **dead**: no clear gain |
| 6 | Prepared empty worker | exists in the base already: 299 of 300 starts reuse one, a new one is 0.3 ms once | nothing to gain |
| 7 | Trap `cpuid` and answer it ourselves | 9.3 instead of 7.4 µs, process changes 11 times dearer | **dead** |
| 8 | Answer `stat`, `access`, `readlink` and failed `openat` inside the worker | see below: at most 13 to 15 % of `git status` | **dead** by the limit set before (15 %) |

**Number 8 in detail.** Counted natively, one run each:

| | path calls | asked before by the same process | failed | not an `openat` that succeeds | names or modes changed |
|---|---|---|---|---|---|
| `git status` | 116 | 41 | 62 | 85 (73 %) | 2 |
| `gcc -O2 -c` | 705 | 407 | 607 | 648 (92 %) | 5, and 10 writes |
| Python import | 324 | 147 | 59 | 260 (80 %) | 0 |
| `node -e 0` | 24 | 4 | 8 | 9 (38 %) | not counted |

So most calls could be answered, and ordinary work rarely changes the answers. But the gain is too small. In a loop such a call costs 3.5 µs and an answer in the worker 0.9 µs. In the middle of a real `git status`, where caches are cold,
it costs **6.0 µs** (measured by repeating every path call four times; native 0.3 µs). All 85 calls together would save 0.35 to 0.4 ms of 2.7 to 3.2 ms (*calculated*), before filling and checking the table.
For gcc it is about 8 %, for the import 2 to 3 % (*calculated*). For that, a table that can go stale is a bad trade. **Making the stop itself cheaper helps every call and cannot go stale**; that is where the rest of `git` is.

## How the guess works, and what it can do wrong

* Per machine and per program file: up to 1024 page numbers written, and 1024 first read or executed. No contents. The first two runs are watched, and later one in 32. After the second only pages that both runs wrote count.
* A guessed page goes through the same translation as a fault at that place at that moment: the mappings, rights and file contents of the run that asks. A wrong guess costs time and memory, not a wrong answer.
* **Memory**: programs run the same way show the same `VmRSS` with and without (`grep`, Python, node). A small Python after two large ones shows 3744 instead of 3312 kB; it was not slower. The limit is 4 MB a process and half of the room left.
* **Not the same bit for bit**: `VmRSS` and the memory charged can now depend on earlier runs. A replay from a saved machine starts without the table.
* **Between users of one machine** the table is shared, so timing and `VmRSS` can show which pages somebody else's run of the same program touched. Clones of one template inherit it; unrelated machines never share it.
  How well it can be read has not been tested; the review session has the question.

## Tests

* `start/test/change.sh`: programs and libraries that are overwritten in place, replaced by `rename`, and removed and made again, 89 lines of output, on 1 and 4 CPUs, three times each: the same as native.
  With it `rights.c`: read-only means read-only at once, after `fork`, in halves, and while another thread writes.
* Both can fail: a build that forgets the `mprotect` gives 10 lines of difference, one that maps empty pages for guessed ones 207.
* `test.sh quick` of the base: all as expected, with the measuring code still in.
* `test.sh` in full on the clean build (`results/test-full.txt`): everything passes but four rows, and none of the four is caused by the patch. `replace` under snapshots with lag 100 (2 rows) reports 4 processes where it wants 5 in 3 s, with 0 bad blocks;
  the base without the patch does the same in 5 of 5 runs here. `caps` (2 rows) did not find its expected output in the build folder; run by hand it matches on 1 and 4 CPUs.
* **Not run**: Postgres and pytest of `test.sh`, whose containers do not exist here, and the patch together with "tables on demand" (`a535f96`).

## `real --quick`

Three rounds, taking turns: native, this build with 1 and 2 switched off, this build. Seconds in tools, all outputs right. (Number 3 has no switch and is in both.)

| | native | off | on |
|---|---|---|---|
| `fix` | 23.6, 23.9, 21.6 | 29.9, 26.9, 25.3 | 29.0, 26.3, 25.3 |
| `app` | 7.9, 7.1, 6.7 | 7.6, 6.5, 6.5 | 6.8, 6.8, 6.8 |
| `search` | 17.5, 15.7, 14.3 | 10.3, 8.6, 7.9 | 9.3, 8.4, 8.1 |

`fix` by round: 1.27, 1.13, 1.17 without, **1.23, 1.10, 1.17** with. The bar of 1.1 is **not met**, and faster starts will not get there: `fix` has 64 starts of the kind counted in [arch-images.md](arch-images.md), so even 5 ms saved on each would be 0.3 s of 26 (*calculated*).
Its time goes into long Python runs.

## Largest remaining risk

1. **`fix`** needs something else than starts: why the same Python code runs slower inside a worker once it is up. Not looked at here.
2. **`git status`** and everything else that makes many short calls: only a cheaper stop helps.
3. All numbers come from one shared VM with two speeds. Differences below about 10 % are not shown by them.
