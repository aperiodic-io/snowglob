# Native guests on several CPUs

Status: finished on 2026-12-24. Throwaway code; raw output of the first round in `mote/arch/parallel/results/`. The code moved to `mote/arch/base`, joined with the other native work: see **The common base**, which also **corrects point 2**.
Numbers are **measured** unless marked *calculated* or *argued*. Host: 4 vCPUs, itself a VM, Linux 6.18. Ours and native alternate; the same test varies by up to 1.3x.

## The answer

**Yes. A guest can use 4 CPUs at once, and real programs scale almost as they do natively. The simplest design is enough: one lock around our kernel, guest code outside it.**

1. **Scaling from 1 to 4 CPUs**, ours / native: `make -j` 3.5x / 3.7x, `pytest -n` 1.8x / 2.0x, `pgbench` 3.2x / 3.2x. Distance to native on 4 CPUs: make 1.47x, pytest 1.22x, pgbench 4.7x (read) and 5.7x (write). **Since then: make 1.16x, pgbench 2.1x and 3.2x, realistic queries 1.2x, the agent benchmark 1.04x.**
   Postgres is as far behind on one CPU (4.6x): that is the price of a call, not of sharing.
2. **Memory is safe without stopping anybody.** A freed frame is not used again until every process with a running thread has carried out the unmap. No leak in 26 million hostile writes; with that rule switched off, 24,540 foreign words. **The rule as first written was not enough**: it covered frames that became free, not frames that kept one owner.
3. **Futexes stay in our kernel.** They are 1.0 %, 0 % and 0.4 % of the calls of pytest, make and pgbench. There is nothing to win.
4. **Stopping 60 threads on 4 CPUs takes 51 us** (p99 0.3 ms), as only 4 of them can be running. Stop, copy, go on: 107 us. The way back: 1.2 ms.
5. **Cost: 17 files, +758 −260 lines** on top of the patch of `arch/native`. The lock leaves most system calls as they are. The limit is near for Postgres: *calculated*, the lock is full at about 6 CPUs, for make at 13, for pytest at 22.

## The design

* **A guest thread is a set of registers in our kernel.** Each confined process has one host thread per CPU, a *lane*. Broker thread *i* drives lane *i* of whichever process it runs. An extra lane costs about 40 us and 25 KiB of host memory.
* **Broker and lane share a CPU because of a flag** (`SECCOMP_USER_NOTIF_FD_SYNC_WAKE_UP`, Linux 6.6), which wakes the other side on the caller's CPU. A stop costs 1.7 us and the pair may move freely. Older hosts need pinning.
* **The lock** spins for some us, then sleeps. Registers are copied and mappings changed after it is released.
* **Mapping commands are queued per process** in the order in which our kernel decided them. Whoever needs them done does everybody's. The host's `munmap` and `mprotect` return only when no thread can use the old mapping any more. Processes that do not run may lag; they catch up before they run.
* **A snapshot** interrupts the lanes, waits until each CPU has put its registers back, copies the machine and goes on. Write protection follows when a process next runs.

## Measured

| 4 CPUs | native | ours | | 1 CPU |
|---|--:|--:|--:|--:|
| make -j4 | 1,145 ms | 1,687 | 1.47x | 1.38x |
| pytest -n4 | 1,081 ms | 1,320 | 1.22x | 1.12x |
| pgbench read, 4 clients | 78,123 /s | 16,670 | 4.7x | 4.6x |
| pgbench write | 25,269 /s | 4,475 | 5.7x | 4.1x |
| pipe ping-pong, 4 pairs | 1,814 k/s | 152 | 11.9x | 8.1x |
| futex ping-pong, 4 pairs | 1,553 k/s | 230 | 6.8x | 9.5x |
| one contended mutex | 2,882 k/s | 2,381 | 1.2x | 1.0x |
| map, touch, unmap 16 pages, shared address space | 32 k/s | 20 | 1.6x | 3.0x |

| Unmapping while other threads run | alone | 3 busy threads | native, 3 busy |
|---|--:|--:|--:|
| `munmap` by the helper | 4.1 us | 35 | 13.6 |
| write protection | 3.1 us | 22.7 (1 thread) | |

## How much can run in parallel

Share of our busy time under the lock on 1 CPU (from the counters in `programs.txt`): pytest 3 %, make 6 %, pgbench 15 %. The rest, 97, 94 and 85 %, is guest code and mapping changes, which run side by side.
One CPU's call can overlap the others' guest code, so the limit is one over that share (*calculated*: 30, 17 and 7 CPUs). It comes earlier in practice, because a section takes longer when its data moves between CPUs: the 22, 13 and 6 above.

## What a hostile thread can do

* **Write into a page that is being unmapped**: yes, until the unmap is done, and only its own old data. Tests in the real kernel, 3 threads writing, another process looking for foreign data: `munmap`, `madvise` and `mprotect`, each 0 errors; 2,414 forks during writes, each child saw one moment.
* **Change memory between our check and our use**: our kernel copies first and checks the copy. A probe over 690,000 calls of the three programs found no address read twice. That covers the calls they make, not all. The tool is small: `K::get` notes address, length and caller, each call starts a new list, and an overlap is reported once per pair of places. It is not in the patch; the product should have it as a test build, run over a fuzzer's calls. It does not see reads that go around `get`. Futex words and robust lists are now read and changed atomically.
  Three places in `io.rs` still view guest memory as a Rust slice. The product must copy through raw pointers there (*argued*).
* **Overwrite the control pages of its other lanes**: only that guest dies.
* **Block the stop signal in its lane**: then nothing but the end of the process helps. We kill it after 0.3 s without an answer; until then a snapshot waits. A busy host must not reach that limit; use the CPU time of the lane in the product (*argued*).

## For a wall that forbids system call instructions (`arch-sameisa.md`)

Its session measured the following; it is not repeated here, and nothing of it is built in this prototype.

* **A page must never change between writable and executable in one host call while lanes run**, in either direction. Always through read-only, first in every other mapping of the frame. One step back from executable to writable let guest threads make 13,952 host calls; two steps, 0 in 54,000 rounds.
* The way out of a lane by `rt_sigreturn` is a system call instruction, so that wall cannot use our signal. The kernel side stays the same (*argued*): interrupt each lane, wait until each CPU has given its registers back. Only the interrupt differs; with ptrace it took 86 us for 3 threads, setting up a helper thread included.
* It needs one register page per lane, which ours has, and our kernel must copy it once and use only the copy.

## What lost

| Idea | Result |
|---|---|
| One broker thread for all CPUs | 186 k stops/s on 4 CPUs, against 2,154 k |
| Broker on another CPU than its lane | 19 to 31 us per stop, against 1.7 |
| Pinning lanes and brokers | no gain on call storms; pytest 1.45x instead of 1.22x, pgbench 9,026 instead of 16,361 /s |
| Lock without spinning | pipe 54 k instead of 131 k/s, pgbench 7,873 instead of 16,361 /s |
| Idle CPUs poll for 50 us | no gain |
| Mapping changes and register copies inside the lock (first version) | pgbench 10,833 instead of 15,408 /s |
| Finer locks | not built, bounded: four machines that share nothing reach 1.6x (pipe), 1.1x (futex) and 1.4x (empty calls) of one machine with one lock. Waiting for the lock takes 9 % of the CPU time in pgbench, 3 % in make, 1 % in pytest |
| Stopping all threads for each unmap | *argued*: 35 us more each time, for nothing |
| Futexes in the host kernel | *argued*: a waiting guest thread would hold a lane, so each needs a host thread, a stop takes 166 us instead of 35 with 60 threads, and the guest gets one more host call |

## The common base

`mote/arch/base`: this work, the pool for small mappings, the list of changed pages and the clock page as one patch, built with one command.

**A hole in my first version, found while joining, and closed.** Parent and child share a page after `fork`. A thread of the child writes, so the child gets a copy and drops its reference. The parent is then the only owner and writes in place, while other threads of the child still have the old page mapped for some us.
They read what the parent wrote *after* the fork. The two may be different users. Now a dropped reference, not only a freed frame, counts until every running worker has carried out the unmap.

| `evil cow`, 3 s, runs added | children | saw the parent's later write |
|---|--:|--:|
| first version | 952 | **52** |
| first version, unmaps delayed at random by 100 or 400 us | 1,463 | **709** |
| now | 955 | 0 |
| now, same delays | 1,432 | 0 |

Earlier versions of this test passed on the broken kernel too: our kernel had copied the page ahead of the write, so there was no race. Only the control showed that.

**The pool with several threads.** The worker answers small `mmap` and `munmap` itself, from books in the guest's own memory; now several lanes do so at once, and our kernel may take the pool away in the middle.

* No lock, as `fork` would copy it locked. Pages are claimed with one compare-and-swap.
* To take it away, our kernel claims all pages that are left in one step, so each page belongs to a thread or to us. The books stay mapped, marked closed, for lanes that still know the address.
  **Corrected on 26 December 2026:** the mark stood in the guest's own memory. `madvise` over a range that also covered the books wiped it, the books looked like a new pool, and a thread that had not stopped since got memory that was unmapped (a crash) or still in use, its own for instance (silently wrong). Now the mark lies where only our kernel writes, and a thread looks at it before and after it takes pages (`stub/pool.h`; test `guest/own/poolstale.c`, which failed in every run on 2 and 4 CPUs).
* If the pool vanishes under a lane, the fault ends its attempt and our kernel answers the call. That lane must return through the frame of the call: returning through the frame of the fault killed the guest within 0.1 s.
* Tests: three threads map, fill, check and unmap while others split the pool (352,765 blocks) or fork (338,485 blocks, 1,178 forks): 0 bad. Control, taking it away without claiming first: dead after 5 ms.

**The rest on the joined version**, all on 4 CPUs: `unmap`, `dontneed`, `protect`, `fork` 0 foreign words (`unmap` and `dontneed` without the rule: 36,608 and 38,491); a lane that blocks the stop signal is killed after 0.37 s. Snapshots of 60 threads, of the pool at work and of the pool with forks: every copy stayed as it was and ran to its end. The changed pages between two copies (246 to 758) are found in 27 to 77 us, and the old copy with them equals the new one.
Stopping 60 threads takes 58 to 73 us here, 51 before, with or without the pool, and p99 is 0.5 to 1.4 ms with single runs up to 3.5 ms, 0.3 before. I do not know why.
Time is now the host's cycle counter and nothing else, so the clock page and our kernel agree: 800,000 readings by both ways on 4 threads, none went back. `nproc`, `/proc/cpuinfo`, `/proc/stat`, `/sys` and the affinity mask show the same number of CPUs.

| slower than native | 1 CPU | first version | 4 CPUs | first version |
|---|--:|--:|--:|--:|
| make | 1.09x | 1.38x | 1.16x | 1.47x |
| pytest | 1.08x | 1.12x | 1.22x | 1.22x |
| pgbench read | 2.88x | 4.64x | 2.11x | 4.69x |
| pgbench write | 2.74x | 4.06x | 3.19x | 5.65x |
| queries as a web application sends them | 1.04x, 1.18x | | 1.20x | |

**Replacing a full pool has a test of its own**, `evil replace`: one thread keeps blocks until pools are given up, two others take and return blocks meanwhile, the main thread forks, all in new processes, as our kernel waits longer for each further pool. About 300 pools are taken away in 3 s, 0 bad; also with delayed commands and with snapshots in between. Control, the pool taken away without claiming its pages first: 12, 21 and 15 bad processes of about 53.

**Taken over from the native session:** after a dropped snapshot, a write gives the write right back to all pages of the 2 MB around that are ours alone, not to one page. It asks who owns a page, and a reference that still waits for an unmap counts as an owner, so the hole above stays closed. Their measurement: faults with dropped snapshots fall from 15,000 to 6,200, no gain in time shown on the base.

`./test.sh` runs all this in 8 minutes and judges it, with `make`, `pytest`, Postgres and the capability test of the product kernel: 54 tests and 5 controls, all as expected on the kernel with capabilities.

**In real Docker** (default profile, uid 65534, no capabilities, no new privileges) `unmap`, `cow`, `poolfork`, `replace`, `vfork`, `hostdrop`, `leak`, the snapshot test, `make -j4`, `pytest -n 4` (80 passed) and Postgres pass, repeated on 4c64c21. Postgres is as fast there as with root outside: 41,331 against 39,878 reads per second, 8,494 against 8,233 with writes (one run each).

## Where a pgbench transaction goes

One client, one CPU, select by key, after warm-up. Cost per transaction from the difference of two long runs.

| us per transaction | |
|---|--:|
| native | 35 |
| ours, first joined version | 121 |
| **ours now** | **74 to 79** |

**The largest item was a mistake, not a price.** Postgres takes and returns 28 KiB per query. The pool should have answered that, but was full: the server keeps 40 small blocks (127 pages) for its caches. So each query paid two stops, two faults and four mapping changes, about 45 us.
Now a pool that stays full is given up: its blocks become ordinary memory and the program gets a new one, each time after twice as many failed requests, as each pool leaves one closed page behind. The same change took make from 1.26x to 1.09x. The code in `arch/native` has the same limit (*argued* from the code).

**The rest is the conversation.** 10 stops: the client sends, finds nothing, waits, receives; the server waits, receives, asks for two file sizes, sends, finds nothing.

| us, one CPU (`guest/tx.c`) | native | ours |
|---|--:|--:|
| any call that does little | 0.1 | 3.8 |
| `mmap` and `munmap` answered in the worker, both together | 1.2 | 2.1 |
| the whole conversation without a database | 7.1 | 45.2 |
| only the two sends and two waits | 3.8 | 17.4 |
| these four, the other calls answered in the worker | | 28.3 |

The conversation costs 38 us more than natively; the whole transaction 39 to 44. Our kernel's own work is 8 of them. The rest is stopping and going on.

**Best possible:**

| | us per transaction | against native |
|---|--:|--:|
| now, *measured* | 74 to 79 | 2.1 to 2.3x |
| answer the other calls in the worker: received data, "nothing there" and file sizes on a page our kernel fills (*calculated* from the stand-in above) | 57 to 62 | 1.7x |
| and hand over what is sent together with the next wait (*calculated*, 2.7 us less per send) | 52 to 57 | 1.5x |
| socket buffers in shared memory | | saves part of the 8 us of our kernel's work; the waits still stop |

Fewer stops win over shared buffers. Holding back a send until the next wait has a price: on several CPUs the other side starts later.
**I would not build it now.** In the mix below it is worth 5 to 6 % (*calculated*: 1.7 round trips per transaction):

| per second, 1 CPU, two rounds | native | ours | |
|---|--:|--:|--:|
| one row by key | 29,294 / 29,698 | 10,944 / 8,008 | 2.7x / 3.7x |
| 200 rows, sorted, 20 returned | 7,421 / 5,530 | 5,091 / 3,229 | 1.5x / 1.7x |
| join over 3,000 rows | 874 / 918 | 587 / 660 | 1.5x / 1.4x |
| transaction with update and insert, 5 statements | 7,442 / 8,194 | 2,450 / 2,787 | 3.0x / 2.9x |
| report over 50,000 rows | 75 / 73 | 64 / 66 | 1.2x / 1.1x |
| **mix: 40, 30, 10, 18, 2 %** | 1,984 / 1,742 | 1,686 / 1,680 | **1.18x / 1.04x** |
| the mix with 4 clients on 4 CPUs, one round | 6,175 | 5,156 | **1.20x** |

I chose the mix; it is not taken from a real application. Reports take about half of its time. Without them, it would look like the rows above.

## The agent benchmark and Chromium on 4 CPUs

**`real --quick`, 3 rounds, all outputs right: 1.04x native.** Without checkpoint, rewind and branches, which cost native 0.4 to 0.8 s each and us under 2 ms:

| s, tools only | native | ours | |
|---|--:|--:|--:|
| fix | 19.5 | 23.3 | 1.19x |
| app | 3.8 | 5.3 | 1.4x |
| search, without the branches | 2.5 | 3.4 | 1.4x |
| work in 4 branches at once | 2.10 | 2.87 | 1.37x |

The four branches took the prototype 10.4 s on one CPU.

**Chromium runs unchanged** and sees 4 CPUs. Two rounds:

| ms | native, 4 CPUs | ours | native, 1 CPU | ours |
|---|--:|--:|--:|--:|
| open tab, with screenshot | 36, 46 | 65, 72 | 79, 80 | 91, 95 |
| new tab, with screenshot | 56, 66 | 111, 130 | 109, 123 | 194, 192 |
| computing in a page | 40, 42 | 42, 45 | 41, 45 | 48, 51 |
| changing a page | 224, 253 | 282, 290 | 253, 262 | 297, 312 |
| making objects | 56, 71 | 90, 96 | 58, 64 | 99, 99 |
| a fork's first answer | | 43, 50 | | 58, 61 |

An open tab is 1.2x native on one CPU and 1.6 to 1.8x on four: Chromium gains less from more CPUs here. I do not know why. My guess, that waking a sleeping CPU costs too much, was wrong: letting idle CPUs look for work for 30 to 300 us more changed nothing.
These forks do not have the prepared mappings of `arch/chromium`, so they are not the best we can do.

## Snapshots under load

60 threads keep invariants over several pages, under locks and in pipes. Copies made while they ran did not change afterwards, and each ran to its end without an error, on 1 and 4 CPUs; so did the original after going back.
Control: copies made without stopping never finish. The test found two real bugs: a CPU counted as stopped twice, and all confined processes dying with the thread that started the first one.

## Ordinary container

Real Docker, default profile, uid 65534, no capabilities: make 1.76 s with program start, the same rates as above for pipe, futex, mutex and mapping, hostile unmap and snapshot tests passed. pytest and pgbench ran as root only.

## For `crates/kernel`

* **New: `smp.rs`, 540 lines**: lock, one loop per CPU, wake-ups, stop and go on. **Changed**: current thread and registers move from the machine to the CPU, translation slots can be in use by several CPUs, freed frames wait. Little else changes, as every call still runs alone.
* **The risk** is forgetting to tell a running CPU about a change. There is one place for it, `flush`, and the tests with controls above are the ones to keep.
* **Next**: take pipes and sockets out of the lock if guests get more than 4 CPUs.
* **Not tried**: more than 4 CPUs, hosts before 6.6.

## Repeat

In `mote/arch/base`: `mk.sh`, then `guest/setup.sh` (three containers); `bench.sh "1 2 4" make pytest pgbench`, `split.sh pipe1 futex1`, `pk snap ROOT CPUS THREADS`, `pk run ROOT CPUS -- evil unmap`, `pk cr ROOT CPUS` (root from `arch/chromium/native/root.sh`), `pk run ROOT 1 -- tx -1`. For `real`: `real.py run native ../../arch/base/build/target/release/agent --quick --rounds 3` in `mote/bench/agent`. `PK_TORN` and `PK_NOLIMBO` switch the controls on; `prof.sh` shows where our kernel spends its time.

## Chromium on more CPUs: not the lock

Opening a tab gains less from 4 CPUs with us than natively (1 to 4 CPUs: 93–105 to 67–74 ms; native 68–77 to 38.5 ms). **The lock is about 3% of a tab on 4 CPUs.** Found by delaying every stop by a known time, once with the lock held and once without, medians of 5 alternating rounds, 6,500 stops per tab:

| delay per stop | outside the lock | under the lock | waiting for the lock, all CPUs together |
|---|---|---|---|
| none | 73.8 ms | 73.8 ms | 11 ms |
| 3 µs | 78.6 | 80.4 | 10 / 29 |
| 6 µs | 83.2 | 93.5 | 9 / 56 |

* 46 ms more waiting cost 10 ms per tab, so the 11 ms of today cost about 2.5 (calculated, assumes a straight line). Dividing the lock is not worth its risk here.
* One µs less per stop is worth 1.6 ms per tab. On 4 CPUs the same tab makes 2.3 times the calls (4,700 against 2,000): its threads sleep and wake each other more. So the price per stop counts most, and gets worse with CPUs.
* From a ring for a sleeping CPU to its guest thread 45 µs, 570 times per tab.
* What did not help, 4 CPUs: idle CPUs that look for 300 µs before they sleep (69.8 against 69.0 ms, 5 rounds); leaving a woken thread to the CPU that woke it for one stop (72–74 against 68–76 ms, 3 rounds; a quarter fewer wakes; code removed).
* About half of the 35 ms that we lose against native is not explained by our own times (calculated).

## Go

`go build cmd/gofmt` with an empty cache, then `go test strings sort bufio`: 390,000 calls and 295,000 faults on 4 CPUs. The 7.4 million calls seen before came from the older kernel for one CPU, not from Go.

| | native | ours |
|---|---|---|
| 1 CPU (one run) | 25.4 s | 31.2 s, 1.23x |
| 4 CPUs, new pages up to 32 ahead of a write | 8.3 s | 13.7 s, 1.65x |
| 4 CPUs, up to 128 ahead (now the default) | 8.3 s | 13.0 s, 1.56x |

Medians of 5 alternating rounds on 4 CPUs. A quarter fewer faults for 1% more pages; still at most twice the pages written so far. 512 ahead won 1% more at best and waits longer for the lock, as all pages are cleared under it. `make`, `pytest` and Chromium do not change beyond the noise. A memory command takes 15 µs on 4 CPUs against 9 on one. The host's speed moved by 20% between rounds, so only alternating rounds count.

## Idle CPUs look for work before they sleep

**Decision: up to 50 µs, but only if it paid lately and only while the host has a CPU to spare.** Always looking makes a lone machine fast and many machines slow. So each CPU of a guest counts whether its last sleeps were short, and all machines of the host process together count how many of their CPUs are awake; with more awake than the host has CPUs, nobody looks.

Medians of 3 alternating rounds, machines with 4 CPUs each on a host with 4 (`poll.sh`, `pk many`):

| | never | always | if it pays (default) |
|---|---|---|---|
| 1 machine, two pairs of processes wake each other over pipes, rounds/s | 50,200 | 90,900 | 90,700 |
| 10 such machines | 94,600 | 50,600 | 89,700 |
| 50 such machines | 72,800 | 40,300 | 69,100 |
| 50 almost idle machines, each 4 threads with some work every 10 ms: CPUs used by our kernel process | 0.78 | 2.00 | 0.75 |
| the same: delay of a wake | 110 µs | 280 µs | 102 µs |

Programs, medians of 4 alternating rounds, never against the default: Postgres with one client 5,900 to 12,600 reads per second and 1,950 to 2,900 with writes; with 4 clients 39,800 to 38,000 and 8,000 to 7,600, **a loss of 5%**; `make` 1,214 to 1,156 ms, `pytest` 1,449 to 1,427 ms, Chromium's tab 72 to 69 ms, within the noise. Fifty machines that only compute: no difference beyond the noise (22,000 to 31,000 in all three).

Not covered: several broker processes on one host do not know of each other, so each may look while the other needs the CPU.

## Reviews of other sessions' patches

* **Gifts** (native session, calls on a file just opened answered in the worker): one defect, wrong results. A child of `vfork` or `posix_spawn` shares the worker but not the descriptors, so its `close` closed the parent's file: 250,000 wrong results in 3 s in `guest/vfork.c`, none with the process compared too. The rest holds by reading: a forged word can say no more than `lseek`, `fcntl` and `close`; an answer is never given twice.
* **Prepared processes** (agent session): were found by the address of their plan, which a later plan can get again. Now by a number; `pk plans` fails on the old way.
* **Checkpoint** (state session): letting go of frames early is right, by reading, as long as all lanes are parked; that needs an assertion.

## A leak of memory

The benchmark session saw memory that never came back, up to 11 GB after eight builds in one host process. One cause is found and closed: `Smp::with` left its host thread in the state in which released pages are only listed, and the next `with` threw that list away. So **every snapshot that such a thread dropped kept its pages for ever**. `pk leak`, 4 machines one after another with 4 snapshots and 80 MB written each: 83, 104, 124, 145 thousand live pages before, 63 thousand each time now.

The state session found the same leak on its own, and saw that it had hidden a second defect: the callback of `drive_for` may change the machine too, and only the list that was never emptied kept its pages from being used again too early. Now unmaps are issued after the callback as after `with`. `pk hostdrop`: the host replaces 64 file pages that a guest is reading, 1,000 times a second; 0 foreign words of 900 million, and 0.8 to 1.8 million in three runs of the control.

Whether this explains all of their 11 GB is open. In our own runs a Go build with an empty cache never takes more than 740 MB, 340 of them the image, and three in a row take no more than one. Freed pages still stay with the host process (touched, reusable, not given back to the host).

## A guest must not hold the lock

Two processes that wait in `open` of the same FIFO woke each other for ever inside one section of our kernel. The whole machine stood still, and the host could not even stop it. Found by the conformance session; any guest could do it.

* The cause is fixed as they proposed: only a new end of the FIFO wakes the others.
* **Against the next defect of this kind:** one section looks at no more than 8 threads, then gives up the lock; threads of the host get it before the guest's CPUs. The limit alone was enough on 1 CPU.
* `pk herd` with the old FIFO, 4 CPUs: the host waits 6 ms at most, a stop takes 0.05 ms, 100 other programs take 0.2 s (0.08 without the circle). With a limit of 32 those take 4.9 s, with 256 more than 20 s; without a limit the host is locked out.
* Cost, 3 alternating rounds on 4 CPUs: Postgres 42,000 against 41,600 reads per second, 8,700 against 8,550 with writes, `make` 1,074 against 1,075 ms. At most 2%, within the noise.

**One call that works long under the lock** (`guest/hog.c`, longest time the lock was held, ms, 4 CPUs; measured):

| call | before | now |
|---|---|---|
| `read`, 512 MB | 80 (only 128 MB done) | 3 |
| `getrandom`, 256 MB | 80 (32 MB done) | 5 |
| `copy_file_range`, 512 MB | 51 (128 MB done) | 3 to 5 |
| `write`, 512 MB | 47 (128 MB done) | 3 |
| `sendfile`, 512 MB | 29 (128 MB done) | 3 |
| `/proc/self/maps` with 60,000 areas | 17 | 14 |
| `fork` with 1 GB, or with 65,536 pages 1 MB apart | 10, 12 | the same |
| `mremap` of 1 GB | 10 | the same |
| `munmap`, `mprotect`, `MADV_DONTNEED` of 1 GB; `exit`, `execve`, `getdents` of 200,000 names, `close` of a deleted 1 GB file, 510 threads ending | under 3 | the same |

* Copies to and from files give up the lock after each megabyte, and a section ends after 2 ms if it can. They now also move up to 2 GB in one call as on Linux, not 128 MB. Signals do not cut them short; SIGKILL does.
* `steps` checks what a program could notice: whole results under 1,000 signals, four readers of one descriptor read nothing twice, another thread replaces the descriptor meanwhile, limits and unmapped ends. It passes natively. It found one mistake of mine: a thread whose slice had ended went back to the front of the queue and got a new one, so on 1 CPU nobody else ran.
* Left: `fork`, `mremap` and `maps` grow with the memory of the guest itself, about 10 ms per GB (calculated from one size). They stop only the guest's own CPUs and the host threads that want this machine.

**What another machine loses** (`pk harm`: ordinary small steps in 3 s, 99th percentile and worst step in us; the neighbour repeats the call on 4 CPUs, 1 round):

| neighbour | in our machines | the same natively in a container |
|---|---|---|
| none | 5,216 / 812 / 1,683 | 7,865 / 762 / 25,743 |
| four threads that only compute | 3,929 / 4,500 / 10,790 | 1,472 / 4,179 / 8,216 |
| `munmap` 1 GB | 3,811 / 1,315 / 3,259 | 1,786 / 6,241 / 9,577 |
| `fork` 1 GB | 3,761 / 1,369 / 20,498 | 7,256 / 826 / 27,957 |
| `write` 512 MB | 3,926 / 1,401 / 19,209 | 3,737 / 10,800 / 121,554 |
| `read` 512 MB | 4,048 / 1,319 / 4,459 | 3,964 / 10,593 / 39,017 |

No call costs a neighbour more than plain computing does. The lock belongs to one machine; machines share only the processors and the list of free pages. One round, so read it as an order of magnitude.

## Used processes are not handed on

A confined process that had lost its address space went to a list from which **any machine** took it. But the stack of our handler lies in pages that the guest can write. What the last guest left there, the next one ran with. Found by the engine session.

* **Proof (`pk heir`):** a guest overwrites the control pages of its processes and ends. Then all 60 of 60 ordinary processes of the next machine died, in every round, on 1 and 4 CPUs. This shows damage. That a careful attacker could steer the stranger's process, and so read its memory, is argued, not tried.
* **Fix:** a used process goes only to the same machine and to somebody with exactly the same user and group ids, groups, capabilities and `no_new_privs`. If the rights of its guest ever changed, it is killed. 0 broken; `PK_DIRTY=1` is the old way and the control.
* Processes now really end, so their places must come back: 2,048 were the most in the life of our kernel. `evil users` runs 3,000 guest processes with different rights, 0.31 ms for each new confined process.
* Processes are killed through a pidfd, because a number may name another process by then (argued, not seen).
* `make -j4`: 1,136 to 1,151 ms against 1,114 to 1,142 before, 3 alternating rounds.
* Within the same machine and the same rights, a guest can still spoil processes for itself.

**Going back to a snapshot had the same hole.** The processes went on in the confined processes that had run *after* the snapshot, so a guest that turned hostile in between left its marks. `pk relapse` shows it. By default they now start anew. `PK_KEEP=1` is the old way, for trusted guests and as the control (3 of 5 guests broken on 4 CPUs, 0 now; on 1 CPU the attack does not work).

The price, `pk back`, 100 times on 4 CPUs, median of the time from the order to go back until the program answers again, ms, 2 rounds:

| memory of the program | in the same process | new process, mapped at once (now) | new process, page by page (dropped) |
|---|---|---|---|
| 1 MB | 0.59, 0.62 | 1.39, 1.39 | 1.31, 1.62 |
| 30 MB | 0.42, 0.57 | 2.05, 2.26 | 3.12, 3.51 |
| 300 MB, every 16th page read | 1.72, 1.74 | 11.3, 11.7 | 22.0, 22.1 |

**The price won back: the successor is prepared in advance.** After a snapshot (`Machine::expect_return`), and again after each return, a thread builds a confined process that has never run guest code and maps the whole snapshot in it. Going back takes that process. 100 returns, 2 rounds, 4 CPUs and 30 ms between returns, median until the first answer, ms:

| memory | unsafe, same process | new process, prepared | 1 CPU: unsafe / prepared |
|---|---|---|---|
| 1 MB | 0.82, 0.86 | 0.81, 0.85 | |
| 30 MB | 0.73, 0.73 | 0.63, 0.73 | 0.73 / 0.58 |
| 300 MB | 2.22, 2.32 | 0.75, 0.81 | 1.92 / 0.60 |

* It is even faster with much memory, because nothing has to be compared any more. The bar was 0.7 ms for 30 MB (met in one of two rounds) and 2.5 ms for 300 MB (met). The 99th percentile is worse: 1.8 to 2.8 ms against 1.1 to 1.7 with 30 MB.
* Returns that follow each other after 2 ms find nothing prepared yet and fall back to the table before: 1.5 and 9 ms.
* Cost: the plan takes 1 ms for 30 MB and 8 ms for 300 MB, outside the stop; page tables of about 0.3 and 0.8 MB, and one process for each process of the snapshot, 32 at most. Only the newest snapshot has them. They go first when places are few, and none is prepared when half of the places are taken.
* `relapse` runs with and without preparation, 0 broken.

**Starting copies did not get slower.** `pk copies`, a program with 30 MB, 4 CPUs, 3 alternating rounds of 10, ms until all have answered: 8 copies 13.0 to 13.8 against 13.8 to 14.4 with the old reuse, 50 copies 67 to 76 against 70 to 72.

**A place that comes back is wiped.** Otherwise the next process reads what the last one left: about 94,000 words of another guest in 60 processes (`PK_NOWIPE=1`, control). Found by the density session; there it was registers, here the marks of `evil mess`.

## More processes than the host gives

Our kernel had 2,048 places for confined processes and ended when they were full, and with it **every machine**. One machine can use 256, so 8 guests were enough (calculated; shown with 40 places and one guest). If the host refused a process, their common parent ended, with the same result (from the engine session; here read from the code).

* **A confined process is only a cache.** Our kernel can take one away from any address space that is not running and build it again. So a machine that needs one when there are few gives up two of its own, those not used for longest.
* "Few" is: none left, or three quarters taken and this machine has its share (all places divided by the machines). If the host refuses one, the number at that moment is the limit for a second.
* Only if a machine has none to give up does one process of its guest end, as if killed. Nobody else notices.
* `pk greedy`: 200 guest processes at once end well on 40 places and on 12, and the machine beside them does its ordinary work all the time, 0 broken. The same in Docker with at most 300 and 150 threads for everything.
* Not solved: machines at rest keep their processes, so a newcomer among very many of them can find none. The density session's rest gives them back.

**`docker.sh`** runs 17 of these tests as an ordinary user in a real container: uid 65534, no capabilities, no new privileges, Docker's default seccomp profile. All well.

## What our kernel read after a fork could be old

When the pool of small mappings is opened again after a fork, its pages get new frames. Our kernel kept its own translations of the old ones. So `write()` from such a page sent what had been there before the guest's last change: 760 of 800 pages in `fresh stale`. Any program that forks and then writes from small blocks could meet it. My mistake, found and fixed by the faults session; the pages are forgotten now, and the test is part of `test.sh`.

**Why no test had noticed.** Our tests let the guest compare its own memory; none asked what our *kernel* sees there. `reads` does, as a random test against a model: 24 areas (private, file, shared; 1 to 130 pages) are written, moved, given back, unmapped, protected, forked, and changed by other threads, processes, files and by calls that fill memory. Each check reads the word through a random call: `write`, `writev`, `pwrite`, `send`, `sendto`, `sendmsg`, `futex`, a path, an argument of `execve`, `setsockopt`, `ioctl`.

* Linux passes it (5 seeds, 1.5 million steps); its first version did not, because my model was wrong in three places.
* Ours: 0 wrong on 1 and 4 CPUs, 80,000 to 165,000 steps in 5 s, and 0 wrong with 60 snapshots and returns while it runs (`pk again`), prepared and not, and in copies that run to their end.
* With the old fault switched on (`PK_OLDREAD=1`) it fails in 6 of 6 runs, with 1 to 4 wrong reads in 5 s. So it finds such a fault, but a rarer one could pass a short run.
* Not covered: `vmsplice` and `process_vm_readv`, which we do not have, and calls that read larger structures, such as `epoll_ctl` or `sigaction`.

**Go on 4 CPUs: the lock is not worth work now.** Building `cmd/gofmt` with an empty cache, Go 1.22, 3 alternating rounds: 3.7 to 4.0 s natively, 5.6 to 6.0 s with us. Of about 22 CPU seconds our kernel holds the lock for 1.4, and about 1.0 of that is page faults: handing out and clearing pages. All lanes together wait 1.2 s for it, 5%. The faults session is removing just these faults, so the waiting will shrink with them (argued). Measure again after that.

**Returns within 20 ms** were left as they are: a second prepared process would only move the limit by one return.

**The first command after a return.** The benchmark session measured from outside that with Python the first right answer after a return comes 5 ms later than before the security fix, although the return itself is as fast again. `pk first ROOT CPUS MB` repeats the case with a Python that holds 100 MB (without Django), 12 returns per run, 4 CPUs.

* It is not the new process of the interpreter: old (`PK_KEEP=1`) and new processes give the same time, 9.5 to 11.5 against 9.6 to 10.3 ms.
* Part of it was the *command*: it is a shell and two `cat`, each in a process of its own. A return gives up the used processes of the machine, so new ones were started, 1.1 to 2.2 ms. Now up to 4 unused ones for all machines together are kept in reserve; the background thread makes them when nothing has happened for 20 ms, and never beyond half of the places. In 4 alternating pairs of runs of the final build (`PK_FRESH=0` switches it off) the median of the first answer went from 7.4 to 8.2 ms down to 6.4 to 6.9.
* **Lost idea**: copying in advance all that the abandoned step wrote. The program wrote 543 pages, the limit is 512, and above it nothing is copied. With 2,048 pages 100 faults of 250 go away, but copying takes 2.0 ms: 6.5 to 8.6 ms against 6.6 to 7.5 without. The first 128 or 512 pages: no difference either. Not taken in.
* Left: about 1.5 ms more than for a plain question, with about 100 more faults. The 5 ms of the benchmark were not reached here, so this is only part of the answer until they measure again.

The security session read the rule for used processes again and ran its tests on 541eb4d: no foreign words, nothing broken; with the wipe switched off 92,000 to 96,000 words of an earlier guest are readable. They found no other way than the control pages. For the vector registers that is argued from the code, not tested by a probe.

## One kernel

There are two copies of our kernel: that of the common base (commit ae06422 with a patch) and `mote/crates`. A fix that is carried over by hand can be forgotten. `arch/one` builds the checks of the base directly on the product's crates, without a patch.

**Measured**, on the engine session's branch (22a2ac2), one run of `test.sh`: 73 of 80 checks pass, 7 fail. Of the 6 controls among them 5 are found through their planted fault. The sixth, old translations after a fork, says nothing yet: the product has this fault by itself, with or without the switch.

| fails | cause | shown by |
|---|---|---|
| `fresh stale` and `reads` on 1 and 4 CPUs, `reads` with returns on 4 CPUs (5 checks) | after a fork, a pool of small mappings gets new pages, but our kernel keeps its old translations: `write`, `futex` and others see old contents of the same guest process | with one more line in a copy (`invalidate_page` in `try_pool`) all of these are right, also `reads` with returns on 1 CPU |
| `greedy` with 40 and with 12 places (2 checks) | no place for a confined process: `Shadow::stub` panics | 3 of 3 runs with 40 places: the greedy machine is lost, with its files; its neighbour goes on, 60 of 60 children right |

* The places were made few by a test switch. The product has 8,192 of them, 256 per machine; With the real limits it is the number of open files that runs out first, and then a neighbour can be hit: see "Out of open files".
* On the main line before that branch (b6adbdc) also `steps` failed (a signal cut a 32 MB `getrandom` short, "Bad address"), and the host waited 73 to 82 ms for a machine that copies much; on the branch 2.5 to 4.5 ms. The branch has to reach the main line for this.
* The base has 84 checks, here there are 80: three controls and the test of prepared processes have no counterpart, because the host cannot touch a machine that runs, and a machine that goes back always gets new processes.
* These 80 are for the cargo feature `native`. The other setting has no confined processes; see "Without the feature `native`".

Speed, base against product, 3 runs each in turn, 4 CPUs, ms: `make -j4` 1,082 to 1,253 against 1,151 to 1,201; pytest 1,290 to 1,435 against 1,308 to 1,408: no difference that can be told from the noise. First answer of a Python program with 100 MB after a return: 7.8 to 9.9 against 10.1 to 11.3. The product prepares no process for a return.

### Out of open files

Kill test: `pk crowd ROOT CPUS MACHINES`, machines whose guests want 200 processes each, and an ordinary one beside them. `PK_NEW=1`: the ordinary one is a new machine each time, so it needs new processes. No test switch is involved; a confined process with 4 CPUs costs our host process 6 open files.

**Measured** on the product (22a2ac2), 4 CPUs:

| limit for open files | machines | confined processes at most | greedy machines lost | neighbour |
|---|---|---|---|---|
| 20,000 (this VM) | 13 | 2,031 | 0 | went on |
| 20,000 | 20 | 3,332 | **20 of 20**, with their files | went on, it had processes of its own |
| 4,096 | 5 | 681 | **5 of 5**, in all 8 runs | one with processes of its own went on (1 run); a new one was **lost in 2 of 7** |

* The damage does not last: with the greedy ones gone, 5 of 5 new machines run (4 of 4 trials).
* With 16 machines and 20,000 files the test did not end within 90 s; there was still work going on, so I take it for slow, not stuck.
* Two places panic: `pidfd_open`, and `recvmsg` without room for a descriptor, which was taken for a refusal.
* **The common base had the same fault, and worse**: its rule for scarce processes only knew places and refused starts. The first panic left a lock poisoned, and all machines went down, 3 of 3 runs. So "More processes than the host gives" above promised too much.

**With lock-abort it is worse.** On the train a panic under the kernel's lock ends the whole host process. **Measured** there (5d15e3f), with the old panic switched on again: every machine of the process was gone, 2 of 2 runs.

The fix is in the train as b0a1f1b (the base changes only there). On 5d15e3f with it: 4 of 4 runs without any harm, 4 of 4 with layer 2 alone without a lost machine (one ended program), and `test.sh quick` 83 passed, 1 failed. That one (`reads` with 60 returns on 1 CPU) found nothing wrong but gave no last line. Alone it takes 20 to 36 s with and without the patch, and the script stops it after 40 s; that this was the reason is a conclusion, not measured.

The numbers below are from the base before the train (223de2e). It has two layers, each tested alone with 4,096 files:

1. The number of places follows from the limit for open files: three quarters of it, divided by lanes + 3. Then the rule for scarce places does the rest. At most 331 to 340 processes; in 8 of 8 runs no machine was lost and no program of the neighbour ended.
2. If files run out all the same, that counts as a refusal. One file is held in reserve, so that the unusable process can still be ended. `PK_FILES=0` switches layer 1 off: 681 processes, no machine lost in 8 of 8 runs, but in 2 of 8 a program of the new neighbour was ended, because there was no process for it. So this layer is only a safety net.

The price: with 4 CPUs and 20,000 files there are at most 2,142 confined processes, for the 8,192 places of the product the limit would have to be about 76,500. An ended process keeps one file until its place is used again.

### Without the feature `native`

`rv` runs riscv64 programs on the product's other setting: one CPU, with the compiler and with the interpreter. `fresh stale`, `reads`, `fresh`, `steps`, the last three also with 10 returns to a snapshot: 14 of 14 right, for example 1.5 million steps of `reads` with 12,140 forks and 0 wrong. The fault after a fork is not there. Two planted faults, old translations kept and a page left writable after a fork, are found with both engines. Not covered: several machines at once on one compiler cache.

### The differences, sorted

Found by comparing all functions of both (663 equal; about 120 differ, nearly all only in names and features). **Read, not run**, except for the first two lines.

* **Missing in the product**: the line in `try_pool`; an answer other than a panic when no process can be had (`tight`, `Stub::none`); `DIE(21)` in `cpu/stub/calls.h`, where the helper ends without a message and the host waits up to 30 s; for speed, processes prepared for a return and kept in reserve. `arch_prctl(ARCH_GET_GS)` is missing in both; the postgres session found it.
* **Missing in the base**: `set_wall` renews the clock page of running programs; timeouts that do not overflow; the check for damaged snapshots in `net.rs`; crash handling; a watchdog that sleeps; giving back the processes of resting machines; 8,192 places.
* **Deliberate**: RISC-V and the compiler, registers inside `cpu`, `Smp` against `Cpus::run`, the switches for planted faults (now in `arch/one/plants.py`, applied to a copy).

A mistake of my own on the way: the first layer did not pass on the time a machine rests, so a program that sleeps never woke. That looked like a fault of the product and was not one: `Machine::advance_to` is the host's duty.

### The switch

1. The engine session puts the missing fixes into `mote/crates`. `arch/one/test.sh` shows when that is done.
2. When memory and gifts are on the main line, `arch/one` runs against it. New patches are from then on ordinary commits to `mote/crates`.
3. Prepared processes for a return go in as a commit of their own, with their test and their three controls.
4. Then `arch/base` loses `kernel.patch`, `src` and its own `pk`. The guests in `guest/` and the reports stay. Sessions that build on `Smp` (Postgres, faults, sameisa) have to move to `Cpus::run` before that.

### Are prepared processes worth bringing into the product?

Kill test before the work, on 4 CPUs, 100 MB held by the program. **Measured**, medians, ms:

| after a return to a snapshot | base, prepared | base, nothing prepared | product |
|---|---|---|---|
| a running program answers again (`pk back`, 100 returns; 2 runs, product 1) | 0.7 and 1.4 | 4.7 and 4.8 | 8.0 |
| a new command asks a Python for its answer (`pk first`, 4 rounds in turn) | 6.3 to 7.6 | 10.3 to 11.7 | 9.5 to 10.4 |

* Yes: about 7 ms for the running program, about 3 ms with a new command.
* The slowest returns gain less: 99th percentile of the running program 5.3 and 5.7 prepared, 5.7 and 6.2 without, product 10.5.
* The reserve of unused processes alone gains nothing that can be told from the noise (10.3 to 11.7 with it, 10.6 to 11.6 without). It helps only together with preparation: 6.3 to 7.6 against 7.7 to 11.1.
* Order: preparing takes processes, so the product first needs the limit from "Out of open files". The same functions are being changed for that now.

## glibc's assertion in `evil mess`: the hostile guest does it to itself

The review saw glibc's `pthread_create.c:851: assertion failed: stopped_start` in the mess part of `pk heir`, in about 1 % of runs on 4 CPUs. Does our kernel once give a wrong answer, or does the guest wreck itself?

`arch/one/guest/mess.c` does what `evil mess` does: children start 8 threads, 4 of which write without end while the others are still being started. It exists in two forms that differ only in where they write. **Measured** on the base (4 CPUs):

| form | where | children | ended irregularly | the assertion |
|---|---|---|---|---|
| memory of their own | natively | 23,945 | 0 | 0 |
| memory of their own | mote | 29,966 | **0** | 0 |
| the control pages of their confined process | mote | 46,043 | all, by signals 9, 4, 11 and one other exit | **8** |

* At the rate of the hostile form about 5 assertions would have been expected in the 29,966 tame children; none at all has a chance of about 0.5 %.
* The cause, **argued**: the control pages hold the registers of a lane that has stopped. A thread that writes there changes the registers of its sibling in `pthread_create`, and glibc finds a value it did not put there. Such a guest harms only its own process; that others do not notice is what `pk heir` checks.
* Closed: no fault of clone, exit or signals was seen. Not covered: 1 CPU, where the review did not see it either.

## A confined process that lost its parent while starting

Found and closed by the engine session (1313aa9): if the parent dies before the new process asks to be ended with it, no signal comes, and it uses a whole CPU for ever. The base had the same code. `arch/one/train/orphans.patch` brings the line to the train, with a test, `pk orphans`. **Measured**: without the line 2 processes stayed in each of 3 runs of 100 rounds; with it 0 in 6 runs.

## The product again, and faults from real programs

`arch/one` on the engine session's branch at 4e5478c. **Measured**: 101 checks, 96 pass, 5 fail. The old contents after a fork are gone (eb4df55), so all 10 controls now fail for the reason they were made for. My mistake: two runs overlapped for a part of the time, so some checks ran twice; both times gave the same verdict.

| fails | state |
|---|---|
| `greedy` with 40 and with 12 places, `crowd` with 4,096 open files | open, see "Out of open files" |
| **a guest takes unlimited memory of the host** (`bloat`) | closed in main since, with the same change |
| the 12 calls for extended attributes answer ENOSYS (`xattr`) | new, in the same patch |

The last two were found by the realrepos session on real projects and reduced to single commands.

**Memory.** `Slab::alloc_run` searches 4,096 words (1 GiB) from where it was last. After it had to take new memory it stands at the end, so the next search wraps to the front; if that is full of files, it finds nothing and takes new memory again, whatever is free behind. The guest's own account stays low, so its limit does not help. **Measured**, 1.3 GB of files, then programs of 200 MB one after the other, most memory in use on the host:

| | 10 programs | 30 programs |
|---|---|---|
| product, 4e5478c | 3.4 GB | **6.8 GB** |
| product with the patch of realrepos | 2.2 GB | 2.2 GB |
| train, b0a1f1b (density's search in groups) | 2.1 GB | 2.3 GB |

The server's `trim` did not run in these measurements; whether it hides the fault there was not tried.

**Small writes.** 500,000 times one byte with `dd`, 2 runs, s: to a file or `/dev/null` 3.7 to 3.9 on both kernels; to the client 4.7 on the product and 8.3 to 8.4 on the train. The product collects output for up to 0.2 ms, the train makes an event of every write. The switch to one kernel brings that along. The rest is the price of a stop, about 4 us per call.

**A trap for tests**: `evil` of the train reads the pages with answers in advance. A state without them ends its children there, and the dead child's own search value is then found by its sibling: "59 words of another guest" that are none. Without that access: 0 words, 0 of 9 broken, 3 of 3 runs on both the product and the old base. `arch/one/guest/setup.sh` installs the guests that fit.

## Prepared processes in the product

A return to a snapshot throws away the confined processes of the abandoned attempt, as a guest may have left anything in them. The next attempt then starts empty, and each page it touches is a stop. Now a process with all mappings of the snapshot waits already.

* `Machine::expect_return` marks a snapshot. A thread of its own (`kernel/src/ready.rs`) finds out on a copy of the machine what each address space maps, starts a process and maps all of it. The first machine that starts from the snapshot takes it; if the snapshot still exists then, the next one is prepared.
* What changed between the snapshot and the first look is found as for the children of a fork: list of stale pages, list of replaced file pages.
* The process hangs on the snapshot itself. If the snapshot goes, it goes too. The base has a global table with numbers for that; this is simpler and has nothing to clean up.
* **They give way first.** They count as processes, are made only while less than half of all places are used, at most 128 or an eighth of the places, and end after 60 s without a return. If places are short, all of them go before any machine has to give back one of its own. My first version did not do that: a greedy machine made do with its own and left three prepared ones alone. `pk scarce` found it.
* **The server** prepares a branch when it is made, and the snapshots of the next 8 commands after an undo or a checkout. Only the newest snapshot of a session has any. Who never goes back pays nothing.

**Measured**, ms, median and in brackets the slow end:

| | before | prepared |
|---|---|---|
| `pk back`, 100 MB, 1 CPU, until a running program answers (100 returns; 99 of 100) | 8.5 (11.3) | **0.6** (1.4) |
| the same, 4 CPUs | 8.4 (16.1) | **0.6** (1.4) |
| server, 4 CPUs, 100 MB, first answer of a service after a checkout (20; 9 of 10) | 3.3 (4.6) | **1.4** (1.7) |
| the same after an undo | 3.8 (4.3) | **1.4** (1.6) |
| server, 1 CPU, 100 MB, after a checkout | 3.6 (4.3) | **1.5** (1.8) |
| an answer as usual, for comparison | 0.8 | 0.7 |

With less than about 10 ms between two returns the next process is not always ready: 99 of 100 are then below 4 to 7 ms, and with 3 ms between them the median is 3 ms.

**The larger part is now elsewhere**: the undo and the checkout themselves take 1.5 ms with 1 MB held and 7.8 ms with 100 MB, before and after this change. The server encodes for its log everything that differs from the template, each time. Handed to the state session.

Tests: `pk ready` (60 returns to one snapshot, the host changes a file in two of three; six machines from it at once; snapshots that go while a process is being prepared; 64,000 pages none beside another), `pk scarce`, `returns.py` against the server, `crowd.py` with 1,024 and 4,096 files (0 wrong). Controls: what changed is not looked for: 40 of 60 returns show the old file; a prepared process maps wrong pages: the guest dies.

### Again, on the account of mappings, and planned beside the server

The section above describes the version of `arch/base`. The product counts mappings now and has plans of its own, so this was built again. What differs:

* **Planned on the thread that prepares.** My first version planned in the request: a checkout took 3.5 ms instead of 2.2 with 1 MB and 18 instead of 12 to 14 with 100 MB. `Machine::expect_return` now only makes a copy and leaves an empty place in the snapshot (`Mm::later`), which the thread fills in. If it is not done in time, the return is as slow as before.
* **A plan lasts exactly as long as `Mm::plan`**: until the address space first runs. What changed before that is found as for the children of a fork. If a process still sleeps when the next snapshot is made, both share a plan. So whoever takes the prepared process orders the next one, as long as a snapshot waits. Before that the undo found none.
* **Limits**: at most 128 and an eighth of the places, only while half of all places are free, 60 s, on the account for mappings that belong to no machine. If places are short, they go first. *Measured*: 18 processes after a branch, 14 after 65 s.
* **The server ended itself in my first version.** Its request threads may start no thread, and the filter ends the process for trying. Both threads start with the watchdog now, before anything is confined. The kernel's own tests have no filter and did not show it; `tests/native/returns.py` did, against the real server.

**Measured** with `tests/native/returns.py`, 5 rounds in turns with the state before (b492a90 with the futex and clock changes), 20 returns each; ms, median of the rounds, range of the rounds in brackets:

| 4 CPUs | 1 MB held, before | prepared | 100 MB held, before | prepared |
|---|--:|--:|--:|--:|
| first answer after a checkout | 4.50 (4.22 to 4.81) | **2.83** (2.63 to 2.87) | 4.35 (4.05 to 4.69) | **2.79** (2.15 to 2.90) |
| first answer after an undo | 4.66 (4.42 to 5.07) | **2.69** (2.25 to 3.08) | 4.91 (4.00 to 5.21) | **2.71** (2.23 to 3.01) |
| a command after an undo | 3.40 | 2.95 | 10.68 | 9.58 |
| the checkout itself | 2.10 | 2.13 | 10.17 | 11.22 (8.96 to 12.32) |
| the undo itself | 1.98 | 2.16 | 10.55 | 11.78 (9.36 to 13.47) |
| the second answer after a checkout | 1.18 | 1.33 | 1.17 | 1.26 |

With 1 CPU the first answers are 4.64 to 5.16 before and 2.65 to 2.84 now, checkout and undo are equal within the noise (100 MB: 12.10 and 10.65; 10.96 and 10.83).

* **What it costs**: 0.1 ms for the second answer, in three of the four cases, as the next process is made just then; 5 to 7 ms of CPU time on another CPU for each return with 100 MB; one process per address space for each branch, for 60 s.
* Less is gained than in the base (1.4 ms there). Not looked into. Different states of the machine, so the two are not to be compared directly.
* **The checkout itself with much memory (10 to 14 ms) is still the larger part.** It is the server's log; see the proposal below.

**What takes a prepared process back, and what its user could see of others.** By reading, all places in the kernel that change an address space that does not run:

| What happens between plan and first run | Found by |
|---|---|
| our kernel writes into its memory: a word for a futex or a thread's end, the answer of a call (`mm_write`, `mm_update`) | `Mm::stale` |
| a copy gets keys of its own (`overwrite`), the wall clock is set (`set_wall`) | `Mm::stale` |
| a page of a file it maps is written, cut off or replaced; files are frozen into the base | `Fs::moved_since`; if that reaches too far back, all pages of files are looked up again |
| a template is laid out anew, so that all frames move | the plan is dropped (`lay_out`) |
| the process ends or starts another program | the address space goes, and the plan with it; a new one has none |
| the snapshot or its last user goes, 60 s pass, places are short | the waiting process is emptied and goes to the unused ones |
| **anything else** | counts as a danger. A process that sleeps with mappings of its own needs the same notices, so whatever is missing here is a fault for it too, and `behind`, `returns` and `relapse` should find it |

| Of the old state | Why nobody else sees it |
|---|---|
| registers, signal masks, filters, descriptors of a guest | there are none: no guest code ever ran in it. Once it has run it is a used process like any other, and goes only to the same machine with the same rights (`native::Used`) |
| memory | read-only frames of the snapshot. If a frame is freed and somebody else gets it, the waiting process still maps it, but nobody runs there: what differs is unmapped before the first instruction, in the same queue |
| when it goes back to the unused ones | everything is unmapped, also first in the queue |

This is my own argument about my own mechanism. It does not replace the attack.

Tests: `pk returns` (new, `guest/back.c`): a tree of snapshots, returns in any order, machines beside, a sleeper whose file pages and shared page another process changes. 7 runs with 6 orders, 1 and 4 CPUs: 3,805 returns, 0 wrong; with 6, 12 and 40 places and with 8 MB for mappings 1,723 more, 0 wrong. Control `PK_UNCHANGED=1` (what changed since the plan was made is not looked for): old pages after 4 returns. **Not attacked by anybody else yet**, and not run: a machine with more than 32 address spaces (only 32 are prepared), many sessions with branches at once.

**The host ends a process that waits.** A waiting process stands there for up to 60 s, and a host short of memory may end it. The next return takes it all the same, and must notice. `PK_END=1 pk returns` ends all that wait before every other return. **Measured**, joined with main at 2890a88, 5 runs, 1 and 4 CPUs: 1,245 returns took a dead process, 0 were wrong. The control `PK_UNSEEN=1` leaves out the question whether it was dead before its first instruction, and finds programs that stand still within 13 returns.

What stays: a process that is *just being* ended still answers while the host takes it down. A machine that returns in that moment loses the program in it, as if the host had ended it while it ran. Without waiting for the end the test shows that in about 1 of 100 such returns. We can't tell the two apart afterwards. It is the same for the unused processes in store, and older than this change (from reading).

### Where a checkout with much memory spends its time: a proposal for the state session

*Measured* with a probe in the server, 100 MB held: of 11 to 17 ms for a checkout, 0.1 ms are the change of machines and freeing the old one. **All the rest is `log_image`**, which writes the list of all pages into the log. Not one new page is written (0 of 26,827), the record has 83 KB. The machine and its branch are walked, so 53,656 pages: 4 to 5 ms for the walk, where `encode_page_map` looks each page up about five times, and 4 to 6 ms in a `HashMap` with a hash that is made for strings from strangers, filled anew each time.

Two patches, **both write exactly the same bytes**, with tests that compare them with the old way (3,000 random rounds of logs and files, 1,000 of page maps):

| 4 CPUs, 5 rounds in turns, ms | before | `pager.patch` | and `walk.patch` |
|---|--:|--:|--:|
| checkout, 100 MB | 13.67 (13.08 to 14.44) | 8.99 (8.49 to 9.35) | **5.05** (4.96 to 5.30) |
| undo, 100 MB | 14.23 (13.54 to 14.90) | 9.16 (9.06 to 9.39) | **5.29** (5.13 to 5.53) |
| a command after an undo, 100 MB | 11.96 (11.77 to 12.81) | 9.08 (8.72 to 9.22) | **5.40** (5.26 to 5.63) |
| checkout, 1 MB | 2.41 | 2.19 | 1.96 |
| undo, 1 MB | 2.42 | 2.19 | 2.02 |

* `arch/parallel/pager.patch` (server/src/image.rs): one map that stays, with a mark for the last pass, and a hash for numbers with a random factor. New pages go into a map of their own until the walk is over. If it ends in a panic, which the server survives, they would otherwise count as stored and never be written. The test has that case, and finds the fault if it is planted.
* `arch/parallel/walk.patch` (fs/src/codec.rs): each page is looked up once. **The name of the stored layout is a hash over the text of this function**, so the server refuses older stores after it although the bytes are the same. It should go in together with the next change of the layout.
* What is left, about 3 ms more than with 1 MB, still grows with memory. To get rid of that, a record would have to say "as in record N, but". That changes the format; not proposed here.
* With both, the server's suites pass on the native engine, crashes and recovery included (30, 2, 38), and 27 of the 28 tests with real images; one was left out by a filter of mine, and `mapped` was not run. Nobody else has looked at the patches.
* Both apply to this branch with `git apply` from the root of the repository. Not taken here: the files belong to the state session.

## What no limit counted

**Correction: the limit described here does not hold.** It stops the simple cases below, not an attacker who knows it. The faults session measured at d786efa, 256 MB machine, up to 250 processes, one run each unless noted:

| Way | Taken from the host | Why the limit does not see it |
|---|---|---|
| look at 28,000 pieces of 2 MB, then exit, while others live | 2.1 GB in 6.5 s (5 of 5 runs) | the weight is set to 0 at once, but the unmapping waits until the process is used again |
| the same, then children that touch nothing | 2.2 GB in 3 s, still growing | what a child takes over is not weighed; room is made only on a fault |
| a mapped file with every other page unmapped | 1.1 GB in 48 s | cuts by `munmap` are not counted |
| snapshots with prepared processes | 1.0 GB, and 1.5 GB of plans for 100 snapshots | outside every machine's limit; plans have none |

It is built anew on the joined kernel: [The limit on mappings](#the-limit-on-mappings). "At most 282 MB" below is true for the programs named there only.

`pk hoard` lets a guest make ever more of one kind of thing, in a machine with 256 MB and up to 300 processes, and adds up what the host pays: our heap, frames, page tables of the confined processes, and the host's own kernel. **Measured**, 4 CPUs, one run each:

| kind | host pays | with the fix | the limits knew of |
|---|---|---|---|
| one page looked at in every 2 MB, never written | **2,510 MB after 2.5 s**, 815 MB/s | 187 MB, no growth | 9 MB |
| single pages looked at, a host mapping each | **986 MB after 15 s**, 902 of them in the host's kernel | 219 MB | 25 MB |
| the same page of a file in 30,000 places | not measured | 308 MB | 31 MB |
| a page of a file rewritten for ever | 2 to 8 MB/s without end | 0 | 1 MB |
| every second page with other rights (65,530 mappings per process) | 698 MB | **open** | 31 MB |
| 17 others (locks, links, names, pipes, sockets, queues, watches, threads, ids, arguments, ...) | at most 395 MB, all end | | |

* What a confined process maps is only a cache, so the cure is to count it per machine and to start again above about 200 MB. Each address space may keep a small part (64 units of 6 KB) in any case. *Calculated* worst case with 1,024 processes: about 600 MB.
* With the count set to 0, so that all larger address spaces start again all the time, `reads`, `fresh`, `steps`, `pool` and `cow` stay right.
* Controls: with the count switched off, 80 to 150 processes take 1,000, 2,099 and 2,247 MB instead of 197, 218 and 282.
* My first form of this check passed by luck: the guest had only just started its 300 processes when the time was up. With fewer processes all of them are there after 3 to 10 s, and the test can see that nothing grows any more.
* The list of replaced file pages has an end in main since b21c3c4 (found by the review session at the same time); that version is used, not mine.
* Open, in all engines: the records of the guest's own mappings. *Calculated* 2.4 GB with 1,024 processes. Handed to the engine session.
* The base (the train) should have the first as well: it counts per process only. That is from reading; not tried there.

**Pipes: 600 MB, now 187.** Found by the faults session (603 to 606 MB there); I had put them into the last row and looked no further, as they had an end. A pipe may be made 1 MB large, and up to 511 of them were, whatever memory the machine has; the limits knew of 31 MB. Linux gives all pipes of an ordinary user together 64 MB (`pipe-user-pages-soft`, 16,384 pages; this host is set to 49,152) and then answers EPERM. We do the same now, for root in the machine too. *Measured*, `pk hoard` with 256 MB and 300 processes, one run each: 600 MB before, 187 now, about 95 of them the processes themselves. Python with 600 pipes: 192 become large natively here, 511 did in the machine, 64 do now. This bounds only how far pipes may be enlarged. What lies in them, and in sockets and message queues, is counted by the images session (548ceac on its branch), which found the same on its own: that is the owner of the count, and both fit together (`git merge-tree`; not built together yet).

**What the tests cover.** *Measured* on the merged state: the list of `arch/one`, 129 of 129 in one run, on main at 4484cb6; the tests of all crates with the default engine; the server's tests with the native engine. The server's 15 tests with real images skip themselves without `MOTE_REAL_DATA` and still say "ok", and so do the kernel's 4 with `MOTE_IMAGES` (corrected later: 28 and 4 are "ignored" now unless asked for, and fail without images). The 15 were run with images; the 4 were not.

**The gate for speed and the quick checks**, 25 December. `perf-gate.sh --against 9fde091`, interpreter and JIT engine with riscv64 images: 34 comparisons, none worse or better beyond the noise. It does not measure the native engine. `check.sh fast`: unit tests and links pass; `fmt` and `clippy` fail as on 9fde091, with the same 96 findings. One warning and one unformatted file were mine and are repaired. clippy sees the default features there, so not the native code.

**One failure not explained.** `fifty_postgres_forks` failed once in 26 runs with prepared processes (`shared_secrets`: a copy of Postgres did not come to rest in time to draw new keys), and not in 25 runs of main without them. It did not come back alone, in the whole suite, or beside 12 programs that use all CPUs. The path has nothing prepared in it, as nothing is undone. Main without my change uses up to 20 of the 50 slices allowed there, at the first fork after Postgres started. In the run that failed Postgres had taken 4.7 s to start instead of 1.8. That the allowance was used up is therefore likely, but only *argued*. The server says so in its answer when it happens; it does not hide it.

Fifty forks take as long as before: 199 ms with the change, 206 without (8 runs each by turns, 168 to 282).

## A guest that keeps its CPU: the watchdog slept through its wake

Found by the arm64 session with a model. The watchdog looks for running lanes, then falls asleep. If a lane starts between the two, its wake finds nobody. A guest that never stops by itself then runs on for up to 1 s, or without end if nothing has to be swept. The host cannot stop the machine meanwhile.

**Measured** with `pk grip`: the guest sleeps for 90 to 190 ms and then never calls the kernel again; how long does the host wait for the machine?

| | median, ms | longest | rounds that lost a wake |
|---|---|---|---|
| as it was, 1 CPU, 4 runs side by side | 1.3 | **911** | **12 of 1,000** |
| with the fix (the waker changes the word as well) | 1.3 | 8.4 | 0 of 1,000 |
| window widened to 300 ms, as it was, 4 CPUs | 1,195 | 1,195 | 3 of 3, then stopped |
| the same with the fix (up to 300 ms belong to the widening) | 191 | 200 | 0 of 60 |

So it is not rare. My first count said 0 of 720 and was worthless: the guest took its random pause from the clock, and all machines from one image start at the same time, so each slept equally long. For the same reason the control missed in some runs. The pause now comes from the cycle counter.

`relapse` is a bad test for it: 64 rounds with a window of 60 ms saw nothing, because a lost second passes there without a trace.

**How it came up here, and two wrong explanations.** `relapse` ended once in about 130 runs at its limit of 40 s, without a word from its own alarm. That fits a machine that cannot be stopped, but it is *argued*: the state of that run was not caught. Looking for it, a second check (`again`) ran out of time twice, and I took both for one fault:

* "The rate of our clock is measured wrongly at the start": refuted. 1 of 1,500 starts was off by 0.4 %, none by more; it would have had to be about 20.
* "The guest reads a wrong time": refuted. 0 of 1,274 new machines, 0 of 5,130 new programs (`guest/when.c`, now in the list).
* It was the test. `reads` forks children that fork children. With some seeds one step is a tree of 77,558, 109,072 or 546,960 steps, natively exactly the same ones, and seven machines do it one after the other. The check now has a fixed seed.

## A clock that went back

Found by the arm64 session. Our vDSO read the cycle counter first and then the time that belongs to it. If the guest was stopped in between, our kernel wrote a new time at the next start, and old counter and new time gave an answer before the last one. Linux promises that CLOCK_MONOTONIC never does that.

**Measured** with `guest/mono.c`, which only reads the clock, in one thread and between two:

| | reads | times back | furthest | between threads |
|---|---|---|---|---|
| before, 1 CPU | 71 million | 81 | 14.7 us | 0 |
| before, 4 CPUs | 71 million | 85 | 16.2 us | 30 |
| with the fix, 1 and 4 CPUs, 3 runs each | 904 million | 0 | | 0 |
| natively | 90 million | 0 | | 0 |

The page is now read until nothing in it changed while the counter was read. The arm64 session's patch covers the time only; here the counter's start and its rate are read in the same loop. Otherwise a machine that is stopped just after the loop and goes on in another process or on another host would subtract that one's counter from its own. This second part was *argued* at first; now it is measured, see below.

The control is in the test itself (`mono SECONDS old`): it reads the page in the old order and found 94 to 127 steps back in each of 6 runs.

**On the merged kernel** the fix was lost at first, together with my other changes. The first fault is gone there without it, as the page keeps its values while a machine runs. The second is not: a copy of a machine gets another zero. `pk rest ROOT clock` lets a program read the clock while its machine goes on in a copy of a copy, 600 times, 2 ms later each. With the old order the clock went back 283 and 295 times, by up to 4.2 ms: by the whole pause, so with a snapshot from yesterday by a day. With the fix 0 times in 40 million reads, 2 runs each.

The same change by itself on 9fde091 is 18d1b2d. There the test failed 3 of 3 times before (130, 6 and 9 times back in 481, 284 and 283 copies, at most 31 ms, on a busy host) and passed 3 of 3 after. The fault is older than the join (`arch/base/vdso/vdso.c`). Not tested: a copy on another host.

`marks()` in `evil.c` could count its own registers, which the host saves into the searched pages, as words of another guest (arm64 session: 11 false findings in 5,634 runs, 0 with the correction). `guest/setup.sh` corrects it here; the control for places that are not wiped still finds 96,000 words.

**Later: the scale as well.** The review session noted that the loop compared the counter's start and the time, but not the scale. It is measured once in a kernel process, so it cannot change under a running thread today (*argued*). It is compared now too, as it costs nothing; the review has a control that stages the case. `pk rest clock` and `still` pass.

## Sleepers that woke late

Machines at rest give back their threads after 2 ms and their processes after 50 ms. Both were fetched again only when a timer was due, so whoever slept paid for it. This concerns the train's base; machines in `mote/crates` do not rest yet. The change is a patch against c572e0a, `arch/one/train/sleepers.patch`, with `sleepers.sh` as test and measurement.

* **The thread comes 0.7 ms early** if the machine still has a process, 1.4 ms if not, and sleeps through the rest itself. Its own slack of 50 us is switched off.
* **It gets a process ready for whoever wakes next**, with all its mappings, as if we had just switched away from it. Planned from the present state, so nothing has to be kept while the machine rests. At most 64 MB are looked at, mapped files included.

**Measured**, lateness in ms, median of 5 rounds, alternating, 4 CPUs (1 CPU is the same within 0.03):

| sleep | before | now | before, all given back each time | now, the same | natively |
|---|---|---|---|---|---|
| 10 ms | 0.352 | **0.115** | 0.370 | 0.129 | 0.149 |
| 100 ms | 0.517 | **0.147** | 1.543 | 0.243 | 0.174 |
| 1 s | 1.632 | **0.211** | 1.607 | 0.252 | 0.196 |

The goal was at most 0.3 ms more than natively. Single sleeps can be later: in these rounds up to 1.1 ms now, 2.3 before and 1.2 natively; in one more run 3.0 now and 23.7 before. The price, with 100 machines that each run a Python waking every second, 5 rounds: 5.45 MB per machine before and 5.44 now, 0.23 CPUs in both. That is a fresh Python each, not to be compared with the 2.0 MiB of the density session.

**Tests.** `guest/naps.c`: four processes change private, shared and file memory and sleep; the machine gives everything back at each chance. 0 wrong in 1,002 processes made ready in the last run; made ready from an old state (the control) all four die. The base's `test.sh quick`: 179 of 179.

**Mistakes on the way**
* My limit first counted private pages only. A guest with 512 MB of a file mapped woke 15.1 ms late, because our kernel looked at all of it. Now 0.42.
* Getting a process ready takes 0.5 ms, and the thread computed the rest of its sleep from the time before that: it overslept by as much.
* With 1 ms instead of 1.4 a sleep of 1 s was still 0.6 ms late.

**A fault that was none of the kernel.** In a list run with machines that rest at every chance, `pk secrets` hung. It does so without my patch too, 15 of 97 runs against 14 of 103. The test copied the machine without stopping it first; a program that ran at that moment is missing in the copy. With `freeze` 0 of 545. The other check that failed there, `ticks`, must fail, since PK_HOLD=0 is its own control.

**Not solved by this:** a sleeper that wakes beside computing processes still goes to the end of the queue and is up to 22 ms late ([arch-realrepos.md](arch-realrepos.md) has the cause and a trial patch). These measurements ran on a machine with nothing else to do.

**On the merged kernel** (`crates/kernel/src/smp.rs`, on top of 9fde091 and the fair queue; `tests/native/sleepers.sh`), 4 CPUs, median of 4 to 5 rounds, alternating, nothing else ran:

| sleep | before | now | before, all given back each time | now, the same | natively |
|---|---|---|---|---|---|
| 10 ms | 0.330 | **0.105** | 0.283 | 0.097 | 0.144 |
| 100 ms | 0.432 | **0.161** | 1.358 | 0.247 | 0.167 |
| 1 s | 1.484 | **0.247** | 1.551 | 0.233 | 0.205 |

Single sleeps were up to 3.0 ms late now (1 CPU, 100 ms), 5.5 before and 1.3 natively. 100 machines whose Python wakes every second, 3 rounds: 221 to 235 us late instead of 503 to 705, 0.24 to 0.35 CPUs busy instead of 0.24 to 0.39; memory per machine 2.2 to 5.4 MB and 4.8 to 5.8, too uneven to compare. The process made ready counts in the account of [the limit on mappings](#the-limit-on-mappings) like any other. All suites of the server passed with the native engine, and of the quick hostile list all but one test, which had run too little beside a compiler: `reads` now says so and no longer calls it wrong. It does the same without this change if the host is busy.

**Not tested:** the 9 timer tests of LTP that failed because of this, timerfd and POSIX timers (they get the thread early, but no process), together with the patch of the faults session, and an attack by somebody else.

## What the merge into one kernel had lost

bdbb1b1 lost two of my repairs without a word. `tests/native/lost.py b45e3cd HEAD` lists, for each commit of this branch before that merge, the lines that are gone and those taken out that are back. A line that was only rewritten is listed as well, so each was read.

| Commit | Missing | State |
|---|---|---|
| f7c7075 | the watchdog's wake | came back with 9fde091, with its test |
| d786efa | the clock that goes back | came back with 04b7171 and 18d1b2d |
| 7d5f107 | processes made ready before a return, 136 lines | left out on purpose: their plans were counted nowhere (1.5 GB for 100 snapshots). To be built anew on the account |
| f3cbd25 | the first limit on mappings | replaced on purpose, as it did not hold |
| b619f12, 2f53055 | `pk hoard`, the test of what no limit counts | **was missing**, back now. The merged kernel passes all 21 kinds: at most 442 MB for a machine of 256 (its bar is twice the limit). Without the account 2,190 MB after 2.5 s |
| c8c1de4 | sleepers wake on time | was a patch for the old base only; in the kernel now, with its test |

What else is listed was rewritten, in 98b2d8b or by later commits to the server and the network. The walls among it have their test and control in `test.sh`: running out of open files, too many processes, used processes for the same machine only, wiped places. Nothing that was taken out came back except parts of 7d5f107. *Limits of this check:* it compares lines, so it doesn't see one that is there but no longer reached, and it covers this branch only.

## The limit on mappings

What a confined process maps is a cache, but the host pays for it: page tables, a record per mapping, our own lists. `crates/cpu/src/weigh.rs` counts that for each machine. At the limit the processes used longest ago lose their mappings; a guest never sees an error for it.

* **The limit** is a quarter of the machine's memory, at least 32 MB. All machines of a tenant together get a sixteenth of the host's memory (at least 256 MB), and each in any case its share of that, so at most twice that much in total. Plans of snapshots have an account of their own.
* **Corrected on 25 December: the total did not hold at 04b7171.** Found by the faults session: 100 copies of a machine, each below its own limit, took 7,005 MB where 1,005 are allowed. A machine had to wait for the emptying thread only at a quarter above its *own* limit, so each could leave 80 MB to the one thread, and the total depended on how fast that is. On my host the thread kept up without help (at most 1,056 MB sampled), so the test makes it slow on purpose (`PK_TARDY=1000`: a second before each process). 40 copies, 128 MB allowed for all, *measured*: 690 to 709 MB before, 142 to 162 MB after. Now a machine also waits when all together have a quarter too much and it has a quarter more than its share, so the total ends at 1.25 times what is allowed, plus 1 MB for each machine if there are more machines than MB, plus what each CPU maps in one step. That a machine waits means it empties its processes itself; nobody else does. The test (`laps` in `crates/server/tests/mapped.rs`) also puts copies to sleep; that case held before as well and is no control.
* **Counted** are prices per 2 MB piece, per group of 512 pieces, per mapping and per waiting command, for busy processes, idle ones, those being emptied and plans. What is being given back counts until the host has it back. A machine more than a quarter above its limit waits for that; one below goes on.

**Measured**, machine of 64 MB, 4 CPUs, 8 s, one run each: page tables, the host's slab and our heap.

| Way | control, no limit | with it |
|---|---|---|
| look at 28,000 pieces, then exit | 1,577 MB after 1.6 s | 64 MB |
| the same, the children at rest | 1,671 MB | 63 MB |
| the children take over and touch nothing | 1,713 MB | 44 MB |
| every other page unmapped | not run | 63 MB |
| single pages, one process | not run | 36 MB |
| 12 machines of one process each | 1,717 MB | 187 MB |
| 60 snapshots | 1,043 MB | 72 MB |

`tests/mapped.rs` compares the count with the page tables and mappings the host reports. The review session saw the count below that once: what was mapped and taken away again while an earlier batch still ran counted only with its end. Repaired, with a unit test that failed before (128 bytes counted of 5,000). A test in `native.rs` takes 6,000 random steps with 4 address spaces, also with processes that die in between: the host has exactly the pages of our list, never more mappings than counted, and at the end every account is 0. 163 seeds passed. With one mapping not counted, or with the place's weight kept, it fails.

**How long others wait.** Lateness of a 10 ms timer in ms at p99, one run of 8 s each:

| Beside it, in the same machine | before | fair queue only | and emptied by a thread of its own | natively |
|---|---|---|---|---|
| look at pieces | 22.9 | 3.3 | **0.7** | 0.24 |
| single pages | 44 | 31.8 | **1.7** | 0.36 |
| children at rest | 11 | 3.8 | **1.8** | 7.8 |
| every other page unmapped | 45 | 20.7 | **2.0** | 7.9 |

In another machine of the tenant p99 is 0.5 to 2.3 ms, at most 8.0. The batches are not smaller than before; nobody waits for them any more, as a heavy process is replaced and emptied aside. A batch in a process that goes on (a fork that protects everything, a plan of 27,000 mappings) is as long as it was.

**Cost**, 7 rounds, alternating, 1 GB, 4 CPUs, medians, before the change to a thread of its own and before the fair queue: make 3,878 to 3,865 ms, pytest 1,763 to 1,765, 50 copies 103.6 to 103.3, Postgres with 4 clients 35,811 to 35,986 reads/s and 7,473 to 7,444 writes/s.

**What lost:** a limit of an eighth. Postgres with 200 connections in 1 GB needs 200 MB of mappings and fell from 10,135 to 5,742 reads/s. With a quarter it is on par (2 rounds). At 512 MB and 100 connections it loses 6% (1 round).

**Attacked by a second reviewer** at 3093a2b: it holds against its four ways past the old limit and against new ones. What it found beside that, and what became of it:

* *An honest program was killed* that took every other page out of a mapping by `munmap` alone: the number of mappings was only looked at when a page was missing, and the host ends a process that needs more than 65,530. Now it is looked at before each run (its patch, moved to where the process may still be exchanged), and a process starts again above 45,000 mappings instead of 15,000. `tests/mapped.rs`, case `cuts`: killed before, now refused after 65,520 cuts where Linux refuses after 65,518. It takes 7.6 s, Linux 0.26: **open**, probably our sorted list of mappings.
* *The watchdog could act on a lane that had just stopped.* A compare-and-exchange (its patch) leaves a moment between the exchange and the kill, so the lane now waits while the watchdog acts. The test with the old order: 1.07 million acts too late and 70 ends left behind in 300,000 turns; now none.
* *40 machines took 849 MB where the account knew 416.* That compared the peak of the host with the account at the end. At the same moment, 40 machines, 2 runs: the host 1,048 and 1,000 MB, the account 864 and 835. The rest is heap that our allocator keeps.
* *Postgres with 200 connections and 256 MB of shared buffers lost 28% of its reads* in a machine of 1.5 GB, with an eighth of the memory. With a quarter: 7,037 reads/s against 7,271 without a limit, 2,282 writes against 2,315 (medians of 3, alternating). Natively it is 53,028 and 15,036 in one run; that gap is not the limit's and is **open**.

**Found on the way:** the first extent of an arena from which nothing was ever taken began at frame 0, and frames 0 and 1 mean "inherit" and "hole" in a page map. The product can't get there: only `lay_out` asks for extents, to move pages that exist already (from reading its callers). My own test did.

## Who runs next

Threads ran in turn, 2 ms each. Whoever woke went to the end, so with 20 computing processes on 4 CPUs a timer was 9 ms late. Now (`crates/kernel/src/queue.rs`, native engine only) each thread has a clock that goes on while it computes. Who wakes passes those that compute and are more than 1 ms ahead of it, but never another one that woke. Who slept is at most two slices behind the others; who is new starts one slice ahead.

**Measured**, `tests/fair.rs`, 8 computing processes (20 for the timer) on 4 CPUs for 3 s, one run each; CPU time in ms:

| Beside them | natively | ours | in turn, as it was | control: whoever wakes is first |
|---|---|---|---|---|
| a 5 ms timer, lateness at p99 | 2.2 ms | **1.1 ms** | 9.1 ms | 1.0 ms |
| two that sleep 0.1 ms before each slice ends: theirs, of a share of 1,200 | 1,309 | 1,198 | 1,157 | **2,285** |
| four pairs that wake each other: least of the computing, share 750 | 959 | 750 | 1,462 | **10** |
| one that starts others without end: least of the computing, share 1,333 | 879 | 924 | 1,051 | 913 |
| exec from a second thread, again and again: its own, share 1,333 | 826 | 961 | not run | not run |

* **Threads that only wake each other** (`pk herd`, PK_HERD=1) starved everybody else in my first version, 4 of 4 runs without an end: time stands still while our kernel answers, so they never paid. A turn now costs at least 10 us on a thread's clock. The hostile suite found it, not my own test.
* **A stopped process that continues** was queued once more each time (`own/stopkill`, 1 CPU: no end in 30 s). In turn such doubles got lost by themselves. Now a thread is in the queue once.
* **What lost, 1:** clocks in an ordinary hash table. The lookups are made with the kernel's lock held: 2.40 us per section instead of 2.14. With a trivial hash 2.01 and 2.02.
* **What lost, 2:** a strict order by clock. Reading Postgres lost 6.9% with 4 clients and 8.2% with 32 (7 rounds). All of it was a lock inside pgbench: its four threads use the most CPU, so they stood next to each other in the queue, ran at the same time and fought over it, 1.15 futex calls per read instead of 0.09. Larger distances for overtaking and more credit (5 combinations) did not help. So whoever wakes now goes in turn among those that woke, and passes only threads that compute and are further ahead.
* A running thread is not stopped early for one that woke; it finishes its slice. That is the 1 ms at p50 (natively 0.07).
* `nice` is still ignored.
* **Found by the last row:** the unfinished slice of a thread that ended was charged to nobody, so short programs used no CPU time for `time`, `getrusage` and `times`: 8,022 ms of 12,000 were known, now 11,808 (natively 11,652).
* Exec from a second thread gives that one a new number. With a new clock it had 1,504 ms of a share of 1,333; the clock moves along now.

**Cost**, the same program with the old order (PK_FIFO=1) and the new one, 7 rounds, alternating, 4 CPUs, medians. Nothing else ran.

| | old order | new | |
|---|---|---|---|
| make -j4, 3 times, ms | 3,995 | 3,768 | -5.7% |
| pytest, 4 workers, ms | 1,773 | 1,764 | -0.5% |
| 1,000 short programs, ms | 1,166 | 1,186 | +1.7% |
| 50 copies, ms | 1,577 | 1,556 | -1.3% |
| writes of one byte (`pk output`), us | 4.6 | 4.7 | +2.2% |
| Postgres, 4 clients, reads and writes per s | 34,130 / 7,156 | 35,000 / 6,899 | +2.5% / -3.6% |
| 32 clients | 30,105 / 5,913 | 29,825 / 5,717 | -0.9% / -3.3% |
| 200 clients, 1.5 GB | 7,317 / 2,644 | 7,201 / 2,530 | -1.6% / -4.3% |

Single rounds differ by 10 to 30%, so none of these is certain.

**Correction:** I first took the writes, lower in all three cases, for a real loss of 3 to 4%. They were not. Measured again, alternating, nothing else ran: with the reads before them, 9 rounds (a tenth is left out, a download ran beside it), 7,714 and 7,683 writes per s with 4 clients (-0.4%), 6,094 and 6,093 with 32 (0.0%), reads -1.0% and 0.0%. Writes alone, 8 rounds: +0.2% with 4 clients, -0.6% with 32, -2.1% with 200, where single rounds went from 2,281 to 3,163. The work per transaction is the same too: 52.5 sections under the lock, 107 us of it, 0.85 and 0.88 calls of futex. The script is `tests/native/orders.sh`.

**Honest programs with many processes.** npm in a Node container (`tests/native/npm.sh`; 642 packages with their scripts, offline) and Chromium 1243 with its own sandbox on (`pk cr`), 4 CPUs, 5 rounds, alternating, medians in ms. No program failed.

| | natively | 4 GB | 1 GB | 1 GB, no limit on mappings | 1 GB, old order |
|---|---|---|---|---|---|
| npm ci | 3,250 | 5,040 | 5,270 | 5,220 | |
| tsc | 4,700 | 8,350 | 8,860 | 9,310 | |
| jest, 4 workers | 1,480 | 2,870 | 2,940 | 2,840 | |
| webpack | 1,030 | 1,780 | 1,840 | 1,710 | |
| 40 node programs at once | 510 | 1,050 | 1,000 | 940 | |
| Chromium, first screenshot | not run | | 242 | 244 | 253 |
| open a tab | | | 63.7 | 65.3 | 63.4 |
| new tab | | | 119.6 | 120.3 | 117.3 |
| fork, screenshot | | | 56.0 | 56.6 | 54.7 |

webpack and the 40 programs looked 6 to 8% slower with the limit, so both were run 48 times each: 910 and 910 ms for the 40 programs, 1,690 and 1,645 for webpack (means 1,688 and 1,664, single runs from 1,420 to 2,020). So the limit costs these programs nothing that can be seen. **Open:** all of npm takes 1.6 to 2.1 times as long as natively, with or without the limit. The whole run made 738,000 calls of futex; not looked into yet.

**Not tested:** the timer tests of LTP, the other engine beyond building it (it keeps its order), a mix of many cheaters and timers.

## Node on Alpine: one lock in the allocator

`npm ci`, `tsc` and Jest took 1.6 to 2.1 times as long as natively. The first thing seen was 738,000 futex calls in one run of `tests/native/npm.sh`. Where they come from, *measured* with `tsc` on 24 small files, 4 CPUs, 5 rounds in turn (`tests/native/tsc.sh`; "with faults' patch" is `arch/faults/faults.patch` on its own base, "that base" the same without it):

| `tsc`, ms (median, range) | node:22-alpine (musl) | of native | node:22-slim (glibc) | of native |
|---|--:|--:|--:|--:|
| Linux | 4,590 (4,350 to 4,660) | 1.00 | 3,490 (3,380 to 3,610) | 1.00 |
| this branch | 8,210 (7,780 to 8,890) | **1.83** | 4,540 (3,840 to 4,690) | 1.26 |
| that base | 8,480 (7,820 to 9,290) | 1.82 | 4,340 (3,900 to 4,760) | 1.24 |
| with faults' patch | 5,130 (4,900 to 5,660) | **1.14** | 4,190 (3,840 to 5,120) | 1.20 |

* It is musl's allocator: one lock for all threads, and `mmap` and `munmap` for each larger block. One `tsc` makes 260,000 futex calls and 21,000 pairs of `mmap` and `munmap` there; with glibc 10,000 and 1,200. Under strace the native run makes 134,000 futex calls, but strace changes who meets whom at the lock, so that this kernel causes more of them than Linux is *not shown*.
* What is expensive is the memory, not the lock: 2.4 s of 13.4 s CPU time go into mapping commands. A pair that touches 4 pages takes 30 us instead of 6, alone; 62 to 70 us instead of 19 to 23 beside three threads that compute. A futex call takes 4 to 5 us instead of 0.1 to 0.2.
* **faults' patch takes care of it** (untouched memory as holes, a larger pool for small mappings). It should go in first.
* **Advice until then, and after it:** prefer the Debian image of Node to the Alpine one. It is a quarter faster on Linux too, and almost twice as fast here.

**Tried and not taken: futex calls answered in the process.** 74% of the calls wake nobody and 5% wait for a word that has changed already. Both can be answered without our kernel, in 1.0 to 1.6 us instead of 5: whoever wants to wait first sets a bit in all lanes of the machine and then looks at the word, and whoever wakes has written the word before it looks at the bit, as in Linux. The patch is `arch/parallel/futex-answers.patch` (`PK_FUTEX=0`: off; `PK_FUTEX=deaf`, the control: the bit is not set, and `futex race` stands still in 8 of 8 runs, 7 on this branch and one on faults' base). It passes `futex same`, `race` and `filter`. Pairs in turn on top of faults' patch, median of the ratios, *measured*:

| | time | CPU time |
|---|--:|--:|
| musl, 10 pairs | 0.98 (0.89 to 1.04) | 0.95 (0.90 to 1.01) |
| glibc, 8 pairs | 0.95 (0.92 to 1.00) | 0.97 (0.93 to 1.03) |
| the same program twice, 8 pairs each | 0.99 and 1.01 (0.92 to 1.07) | 0.99 and 1.00 (0.92 to 1.06) |

Without faults' patch musl went from 1.84 to 1.73 of native (7 rounds), glibc from 1.25 to 1.34, which is noise. That is 2 to 5%, for a new shortcut whose failure hangs programs. It also has a price that I had not expected: threads take turns when a call reaches our kernel, and in a program that makes its other calls while it holds a lock, the calls answered in the process were the only ones without it. On one CPU whoever waited for that lock never got it. With every 16th call sent to our kernel after all it gets it in 5% of the time slices instead of 50%.
If futex calls matter later, the native session's direct path (`arch/native/direct`, 2.1 us less for each call) could take them without a new rule about who waits. *Calculated* that brings about the same; a wait that blocks would need its registers fetched.

**What stays**: `guest/futex.c` compares 91 answers with Linux. 30 were wrong: with a bad time limit or flag Linux says so before it looks at the word or the address, and a private wake where nothing is mapped finds nobody instead of failing. Corrected.

## A machine whose time stood still

Found by the conformance session. `Smp::finish` handed the machine out with the time at which one of its CPUs had last looked at it. If everything in it slept, nobody had, and all the time since was lost. Who copies such a machine again and again, more often than its timers are due, stops its time for good; only callers that had used `with` before did not notice.

`pk rest ROOT still` runs `sleep 0.3` while the machine goes on in a copy of a copy every 2 ms. **Measured** on 9fde091, 3 runs each: before it had not ended after 3 s and 1,420 copies; now it ends after 306 ms. `finish` moves the clock itself. `Cpus::run`, which the server uses, is not concerned: it says that nothing can run, and its caller waits and calls `advance_to` (from reading, not tested here).

## The host stops us and lets us go on

`docker pause`, anything else that uses the freezer, Ctrl-Z and `fg`: every program that was busy at that moment ended with 137, in every machine. *Measured* on 2087fa8 and on 2890a88: 9 of 9 with the freezer.

**Why.** A confined process stops through a system call that the host turns into a question to our kernel (a seccomp notification), and it waits for the answer. A signal or the freezer interrupts the wait, and the host then **makes the call again: a new question with a new number**. Two things followed:

1. We answered the old question, which was gone (`ENOENT`), and took the process for dead.
2. Rarer: the answer was accepted (the ioctl gave 0) and the call was made again all the same. We took that for a *new* system call, or for the helper's next batch being done. A write could be done twice; a batch of `munmap` could count as done before it was, and that touches the wall between guests.

**The repair** (`cpu/src/enter.rs`, `cpu/stub`). If the question is gone while the process lives, we take the next one. Every stop carries a number, counted in the process' control page and passed as the third argument. A number that was answered already is a repetition and gets its answer once more, without anything being done. The number comes from the guest's side, so it is a hint and not a fact: a guest that counts wrongly keeps only itself waiting. `stuck.c` does so for ever; its neighbours go on and `kill -9` ends it.

**The test.** `pk pause ROOT CPUS TIMES` stops and goes on in seven ways: both sides, both for 1.5 s, only our kernel, only the confined processes, a debugger's attach and detach, the freezers of cgroups version 1 and 2. Meanwhile four guests run: short programs, `wake` (poll and sockets), a sleeper, and `once`, which only makes calls that show when they are done twice or left out: appending writes, single bytes through a file, a pipe and an eventfd, `lseek` by one, memory that is mapped and taken away.

| *Measured* | before | after |
|---|--:|--:|
| four guests, 1 and 4 CPUs, 12 programs | 10 harmed | 0 |
| all ways, 4 CPUs | | 0 |
| stops without a pause, runs harmed | | 0 of 274 |
| unit test: 283,888 calls in a storm of stops, repeated after our answer | the first one fails | 716, none taken for a new one |

Controls: `PK_ONCE=1` is the old behaviour (10 harmed; with the freezer of version 2 alone 3). `PK_ONCE=2` takes the next question but doesn't look at the number: 2 of 9 runs in a dense storm ended without a word, 0 of 12 with the repair. No run of `once` printed a wrong count under it, so the second fault is shown at the door (the unit test), not yet in a file.

**Cost**, 9 rounds in turn, same machine, before and after:

| | before | after | ratio, 95% interval |
|---|--:|--:|--:|
| poll and socket, there and back, us | 23.0 | 23.7 | 1.022 (1.003 to 1.040) |
| 200,000 writes of one byte, ms | 1,193 | 1,214 | 1.019 (1.006 to 1.032) |
| 1,000 short programs, ms | 1,003 | 999 | 0.994 (0.977 to 1.012) |
| 8 copies of 100 MB, ms | 24.5 | 23.9 | 0.993 (0.954 to 1.033) |

So 2% where a program does nothing but call. That is the price of never doing a call twice.

**Left as it is: only the confined processes stopped, for longer than about 300 ms, while our kernel runs on.** The watchdog takes them for guests that refuse to stop and ends them (250 ms: 6 of 6 right; 1 s: 0 of 6; 3 s: 1 of 6). It is visible (137), nothing is done twice, and I know nothing that stops our children but not us, except somebody's `kill -STOP` on one of them. Asking the host whether a process is stopped would spare them, but it would add an exception to the rule that ends unwilling guests.

**Not tested:** a laptop's sleep (*argued* only: it freezes all processes the same way), a move of the whole virtual machine, CRIU, the real `docker pause` command (its freezer is what was used). Not attacked yet by anybody else.

## Damaged stored machines

*25 December 2026.* A stored machine is foreign input: a disk, a backup or a person can have changed it. The rule: **`decode` refuses what no running kernel
can have made.** One function, `sane` in `kernel/src/codec.rs`, looks at the whole machine after it was read, and single values are refused where they are
read (`codec!(... if check)`). Code that runs looks things up with checks all the same.

What it looks at: what an open file stands for exists and has at least as many holders counted as there are; sockets, epolls, events and timers have one
file; files of `/proc` are in our tables; process numbers are between 1 and 32,767, and process 1 of a namespace is none that may still be given out; a parent
exists, and is in the same namespace or above; mappings don't run past the end of their file, pages lie below the top of the addresses; the pool for small mappings lies in memory of its own
and only where no filter wants to be asked; counters and times are far from their end. From a second reviewer (fcbdf3be): bounds of semaphores, locks, id maps
and priorities, and a filter's program is checked again.

**Failed first:** a unit test with 28 machines, each with one thing wrong; the old checks accepted all of them. A machine that is intact is accepted.

| Test, native engine | Result |
|---|---|
| `a_machine_that_ran_is_never_refused`: a machine with one of everything, saved and read again after each step | 741 times, none refused |
| `no_number_in_a_snapshot_is_trusted`: each number replaced by one that hurts, then run, stored and ended, with overflow checks and as shipped | 128,000 records, 61,059 accepted and harmless, none hung |
| `pk damage` (a second reviewer's), 10,000 records, 2,997 taken | none ended or hung our kernel |
| control, `PK_CREDULOUS=1`: without `sane` | finds its 4 aimed records |
| the server's suite and real images (32 tests) | all pass: machines that programs made are taken |

A limit that is too low is found by the test's machine only if it reaches that limit: *argued*, not measured, for counters near 2^60 and queues near 2^40.

**A count that is too low was the last find:** `refs` 2 made 1 was accepted; after one `close` the number of the file could be given to another, and the
record of that machine was refused when it was stored again. The conformance session's record of the same kind (`reload_reject.bin`) is refused at the door now.
Its other one (`pipes_hang.bin`) is accepted and hangs only the RISC-V interpreter: a guest that faults at every instruction counts none, so its slice never
ends. The native engine counts time.

**Corrections.** (1) fb99729 says that a call number near 2^64 ends the kernel. That holds with overflow checks only. As shipped the sum wrapped and the call was made
under another number than the guest's own filter saw; the text of c96e8ef is right. (2) I had told the lead that no guest can make a circle of parents.
Wrong: a fork that failed in a new namespace could (5d1c0e0), and it hung the tenant's kernel.

**Known difference:** processes that are stopped alone for more than about 300 ms while our kernel runs on are ended (above).

## The engines for RISC-V are gone (25 December 2026)

Done on this branch on top of f9de542c. What went, what lost its test, what stored sessions do, and the speed before and after: [removal.md](removal.md), section 5.
`scripts/perf-gate.py` compares whole programs on two commits from now on; `perf-gate.sh` as it is named in sections above was the old one and measured only the RISC-V engines.
