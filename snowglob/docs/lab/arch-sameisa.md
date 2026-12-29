# A wall that does not depend on the host kernel's filter: amd64 code without a way in

Status: 2026-12-24. The mechanism was explored in a small harness, then built into a prototype, then into the common base. Code in `mote/arch/sameisa`, raw output in its `results/`.
Every number is **measured** unless it says *preliminary* (few samples) or *calculated*. Times are p50.
Host: 4 vCPUs, itself a VM, Linux 6.18. Ours and native alternate on one CPU. Runs differ by up to 1.5x between hours, ratios much less.

The question, narrowed by the lead: candidate B confines native code with seccomp and Landlock, both enforced by the host kernel. Can checking or
patching the guest's own code put a wall in front of that, and what does it cost?

## The answer

1. **Yes, on unmodified binaries.** The worker process holds no byte sequence that enters the host kernel by a system call, at any offset of any executable page, not even in our own code.
   With seccomp set to allow everything, 0 of 25 attacks reached a host system call. Python 3.13, pytest, git and PostgreSQL 16 (single-user mode) run that way.
2. **Cost against native:** computing 1.00 to 1.05x, `python3 -c` 1.4x, imports 1.3x, pytest 1.2x. Programs that mostly make system calls stay slow: 3.3x for `git status`, 4.5x for small reads. One `git diff` took 19x in this harness; in the real prototype it is 5x, wall or not.
   So the wall itself costs next to nothing while code runs. It costs at system calls, at mapping changes, and once per file.
3. **It is one wall, not a complete one.** Page faults, exceptions, signals of the timer, the vsyscall page and seccomp's own notification still run host kernel code. A bug there is still reachable, as it is under gVisor. What disappears is
   the way to *call* the kernel with chosen numbers and arguments, including call 336, which Linux 6.18 lets past every filter.
4. **Full translation is not worth it as the main engine**: 1.3 to 1.5x on Python computing, 2.6x on Postgres, 3.3x at start, before any memory masks. Rewriting only the dangerous places does the same job at 1.0x.
5. **Several guest threads at once are possible, under three rules** ("Threads"), found by breaking the wall without them. **No thread can refuse to stop**: 33 to 209 us at the median for three hostile ones. Tested as a mechanism, not with the real kernel.
6. **V8 works with its compiler on**, also for the 1 page in 100 that holds a forbidden sequence: it runs as a copy made only of instructions the guest really reached. Needs protection keys in the processor.
7. **The vsyscall page is not needed.** An `int3` gate with ptrace passes the same tests at about the same speed, and is chosen by itself where the page is missing (Debian).
8. **It runs in the common base now**, behind `NK_WALLED=1`, with several threads. It passes the base's acceptance test. It adds about 6 % to everyday agent sessions and 70 to 80 % to a TypeScript or Go build (*preliminary*, one round).
9. **The danger is wrong results, not escapes.** No attack got through since the first day. But my rewriter was wrong without a word several times, and only new kinds of tests showed it ("In the common base").

## How it works

* **What counts as a way in:** `0F 05` (`syscall`), `0F 34` (`sysenter`), `CD 80` (`int 0x80`). I ran 8.5 million random instructions, 2.1 million of them in 32-bit mode: 14,453 host calls, none without one of the three.
* **Patching** happens per file, when an image or template is built. Of these sequences only some are real system calls; about 9 per MiB are accidents inside other instructions or constants, and code may jump into the middle of an instruction.
  Whole instructions move to a trampoline, constants to a page that is not executable, system calls become calls into our stub. What has no rewrite becomes a trap.
* **The check does not trust the patcher.** Before any page becomes executable, a loop of about ten lines looks for the three sequences in it and across both borders. It knows nothing about instructions. **If it finds one, the page does not become executable.**
* **Code made while running** (JIT, `mprotect`): never writable and executable at once. The right to execute is given at the first execution, after the check; the first write takes it away.
* **Asking our kernel without a `syscall` instruction:** the stub calls the old vsyscall page at a fixed address in the host kernel's half. The host turns that into a seccomp notification to the broker. 2.1 to 3.1 us.
* **Changing the worker's mappings:** the broker stops the worker, writes the two bytes into the stub, lets the stub run a list the guest cannot write, takes the bytes out again. The guest does not run in between. 10 to 16 us for up to 4 changes.
* **Memory needs no masks**: the broker is another process, and the worker holds no secret.

## What a wrong translation could do, and what contains it

| Mistake | Effect | Contained by |
|---|---|---|
| Patcher rewrites an instruction wrongly | the guest program computes a wrong answer or crashes. **It happened once**: Postgres refused correct SQL ("column specified more than once") | nothing to contain: no more than the guest could do itself. It is a correctness risk, not a security one |
| Patcher misses a sequence | the page is not made executable, the program stops | the independent check |
| The check misses a page or a border | a host system call from guest code. **I had four such holes**, below, and two more with threads | seccomp (mmap, munmap, mprotect, clone, sendmsg, two kinds of madvise), then Landlock |
| Our kernel or the broker has a bug | the tenant's broker is taken over | the broker's own filter and Landlock, one broker per tenant |
| The host kernel has a bug in faults, exceptions or signals | the host | **nothing of ours**. Only a VM below would |

The four holes, all found by attacks, reading or a fuzzer, all fixed: code made writable and executable again skipped the check; a border was skipped if the neighbour was not mapped yet; the same if it was unreadable; a loop without end on an instruction across two pages.
Before the fixes 2 of 25 attacks got through. Since then 485,000 random mapping steps in one run and more than 328,000 in another, with every executable page read back after each step, found nothing.
That four existed says how the check must be built: one place that grants the right to execute, nothing else.

## Agent commands and Postgres

| One CPU, against native | native | ours | ratio |
|---|--:|--:|--:|
| `python3 -S -c 'print(1)'`, n=30 | 8.2 ms | 11.9 | 1.44x (another run 1.41x) |
| import json, re, asyncio, unittest, argparse, n=10 | 66.6 ms | 84.5 | 1.27x |
| CPU loop, n=10 | 284 ms | 283 | 1.00x |
| json, re, sha256, sort, n=10 | 182 ms | 191 | 1.05x |
| pytest, 25 tests, n=30 | 234 ms | 278 | 1.19x |
| `git status`, 300 files, n=30 | 3.4 ms | 11.2 | **3.3x** |
| `git log --stat`, n=30 | 6.6 ms | 36.5 | **5.5x** |
| `git diff`, 300 files, n=30 | 3.2 ms | 61.6 | **19x** |
| 20,000 small reads, n=10 | 14.4 ms | 65.1 | **4.5x** |
| Postgres computing | 17.2 ms | 18.4 | 1.07x (minimum 1.00x) |
| Postgres with LLVM JIT, two queries, n=15 | 149 / 46.2 ms | 154 / 47.5 | 1.03x |
| Postgres: migration in a fresh fork | 12.0 ms | 19.5 | 1.6x |

* Output was the same as native, apart from pytest's time and a note about the terminal type.
* **Why `git diff` is so slow:** 7,180 system calls and 1,836 separate mapping changes. At 3 and 16 us that is about 50 of the 58 ms lost (*calculated*). My small kernel changes mappings one call at a time.
  Most of these could be answered lazily or in batches; I did not try. Candidate B, without this wall, has 3.4x for `git status` on its own repository.
* Under Docker's filter as uid 65534 (*preliminary*, n=3 to 9): 1.64x, 1.25x, 1.05x, 1.04x for the first four rows, 4.6x for small reads.
* The isolation prototype, same small kernel but with `syscall` in its stub, on this host (*preliminary*): 1.14x, 1.20x, 0.91x and 5.9x for small reads. **So the wall adds about 0.3x to the shortest command and nothing visible to computing.**
* A file's first use costs the patching: libc 16 ms, Postgres 62, Python 185, node 297. It belongs in the image build. The check alone runs at about 1 GB/s.

| Forks, n=100 | Python | Postgres |
|---|--:|--:|
| fork returns | 0.086 ms | 0.21 ms |
| fork to first answer | 0.35 ms (p99 0.53) | **0.90 ms** (p99 1.17) |
| first answer, forked ahead | 0.25 ms | 0.68 ms |
| second answer (native) | 0.033 ms (0.010) | 0.033 ms (0.007) |
| 50 forks, each with its work, one CPU | 1.57 s | 1.21 s |

"First answer" is a single-user Postgres reading from standard input, not a network connection, and without other server processes.

## What patching saves per system call

One system call answered by a broker on the same CPU, on this host:

| | us | needs `syscall` in the worker |
|---|--:|---|
| `SIGSYS`, then futex (what unpatched code does) | 2.73 | yes |
| patched call, futex | **1.56** | yes |
| `SIGSYS` through the notification only | 2.12 | yes |
| patched call, vsyscall page (this design) | 2.13 to 3.07 | **no** |
| patched call, broker spinning on a second CPU | 0.14 | **no**, but costs a CPU |

**Patching alone saves 1.2 us per call here** (1.7 in the isolation report: 3.7 against 2.0). **The wall gives most or all of it back.** Whoever wants speed only should patch and keep the futex. Whoever wants the wall pays the old price.

## Experiments

| # | Hypothesis | Measured | Verdict |
|---|---|---|---|
| 01 | Without a `syscall` instruction there is no fast way to our kernel | vsyscall page 2.1 to 3.1 us; `int3` + ptrace 3.2 to 4.4; `ud2` + ptrace 12.7 to 15 | **Refuted**, the idea lives |
| 02 | Accidental sequences are too many to handle | about 9 per MiB: python 197, node 347, libc 16 besides 565 real calls | Refuted |
| 03 | Every binary of popular images can be cleaned | 25 images, 14,194 files, 2.6 GiB of code: all clean. 34,363 places moved by a jump, 2,849 by a call, 623 through a trap, 21 without a rewrite (they trap), 1,234 pages of tables no longer executable. That they all *run* was not tested | Confirmed for the check, open for running |
| 04 | A rewrite computes the same as the original | 555 distinct rewrites from 3,947 places: 530 agree in 200 random states each, 0 differ, 25 not run | Confirmed |
| 05 | Real programs run | Python and Postgres, after one wrong answer: a jump target inside the bytes I overwrote. Now jump tables are read too | Confirmed after a fix |
| 06 | Seccomp stops every call number | 335 and 336 pass a filter that kills everything | **Refuted**. Missing instructions close that hole |
| 07 | Changing mappings from outside is too slow | 1 change 10 to 12 us, 4: 16, 16: 30 to 35, 64: 80 to 109. By itself a process needs 0.7 to 0.9 | Partly: fine for Python, bad for git |
| 08 | Agent commands stay below 1.5x | table above | Yes for Python and pytest, no for git |
| 09 | Forked Postgres answers in 1 ms | 0.90 to 0.96 ms | Confirmed in single-user mode |
| 10 | A hostile guest gets nowhere, even without seccomp | 2 of 25 got through, then 0; fuzzer found one more hole, then none | Confirmed after fixes |
| 11 | V8 can live without memory that is writable and executable (*preliminary*, n=3) | start 1.14x, hot loop 1.02x, JSON 1.23x, 1,500 functions 1.38x. **12 of 1,335 checked pages held a sequence** | Mostly. Those pages are refused today, so such a program would die |
| 11b | Postgres' JIT works | 1.03x, 45 pages checked, none refused | Confirmed |
| 12 | Three sequences are the complete list | 8.5 million random instructions, see above | Confirmed on this CPU; other vendors not tested |
| 13 | Translating everything on first execution costs under 20 % (*preliminary*, n=3 to 9) | start 3.3x, imports 2.0x, loop 1.34x, json 1.48x, small reads 6.5x. Postgres computing 2.6x | **Refuted** |
| 14 | Masked memory as in LFI is cheap on unmodified code (*preliminary*) | stores: 1.62x on the loop, 1.54x on json. Loads and stores: 2.36x and 1.85x. Postgres 3.1x | **Refuted.** LFI's few percent need a recompiled program. Not needed here either |
| 15 | Several threads can be stopped quickly | asleep 1 / 4 / 16: 3.7 / 11 / 53 us. **Computing on one shared CPU: about 4 ms.** 3 threads on CPUs of their own, with one mapping change: 91 to 122 us | Only with at most one running thread per CPU |
| 16 | Protection keys would help | 9.5 ns per change, on Docker's list, but missing on the isolation worker's host | Option only: our kernel inside the worker |
| 17 | pytest and git run | table above | pytest yes, git correct but slow |
| 18 | There is another gate: an interrupt number, a segment, an instruction | all 256 interrupts, 16 special instructions and all 65,536 selectors, by far jump, far call, far return and iret, from 64-bit and (jump) 32-bit mode: host calls only by the three sequences; only the two ordinary code segments can be reached | Refuted on this CPU |
| 19 | It is enough to stop the thread that makes the host call | **19.8 million host calls by the other guest threads.** All stopped: 0 in 80,000 rounds, also with a thread born and ended in each | **Refuted** |
| 19b | A helper held at the entrance of the kernel can change mappings while all others run | 6.7 to 9 us per change, 0 guest host calls in 84,000 rounds. One helper is good for one call; arming takes a stop of 86 to 120 us | Confirmed, with one helper |
| 20 | "Take write away, look, allow running" is safe while others write | **13,952 host calls**: the hole was the way back. In two steps: 0 in 54,000 rounds | Refuted, then confirmed with one more rule |
| 21 | A stop in the middle of the vsyscall leaves something to run again | 254,000 stops: the caller gets -512, the kernel repeats nothing. My stub asks again | Refuted |
| 22 | A hostile lane can refuse to stop, or stop very late | p50 33 to 209 us, never near 300 ms, in 101,000 rounds of eight kinds | Refuted |
| 23 | The wall can go into the real prototype without breaking the benchmark | all outputs right | Confirmed |
| 24 | Pages of V8 that hold a sequence can run without a translator for everything | Node runs its compiler, results right | Confirmed |
| 25 | Without the vsyscall page the wall works, but slower | the same tests pass, about the same speed | Confirmed; the page is not needed |

## Attempts to break it

| Way round the wall | Result | |
|---|---|---|
| 32-bit mode by far jump, far call, far return, iret | reaches only the ordinary 32-bit segment; there too only the three sequences enter the kernel, and the check covers them | tested |
| Any other interrupt, `vmcall`, `vmfunc`, `enclu`, `senduipi`, `sysret` ... | a fault. `vmcall` may be seen by the hypervisor below, if there is one | tested on one Intel CPU inside a VM; AMD and newer Intel CPUs not |
| Prefixes in front of the sequence | the bytes stay the same: 8.5 million random instructions with prefixes | tested |
| Page borders | both neighbours are looked at, whatever their protection | tested, with fuzzer |
| Forged `rt_sigreturn` frame | needs a system call; the worker makes none, and signals go to ptrace, never to a handler | argued |
| A segment of one's own (`modify_ldt`, `set_thread_area`) | needs a system call | argued; all selectors tried |
| Another thread uses the bytes while they are there | works if only one thread is stopped | **tested: broken**, closed by rule 1 |
| A thread just being created | stands still from its first instant, by ptrace | tested, 104,000 births |
| Another thread writes between look and use | works in two of the orders tried | **tested: broken**, closed by rule 2 |
| A second address of the same page, in this process | 6,467 host calls | **tested: broken**, closed by rule 3 |
| The same through a second process | same mechanism. My small kernel gives no shared memory, so it cannot happen here; a full kernel must follow rule 3 | argued |
| Executable after a fork | the child has private copies of checked pages; its real mappings were read back | tested for forks of a frozen machine |
| Executable by mapping a file | only from the sealed, patched copy | tested, with fuzzer |
| A signal or stop inside the vsyscall | nothing is run again | tested |

## Threads

Rules for more than one running guest thread:

1. **While the two bytes are in the stub, every thread of that address space stands still**, new ones included.
2. **Never exchange "write" and "execute" in one host call.** Take write away; wait until the call returns; look; allow running. Back the same way: read-only first, then writable. I explain the hole like this (*argued, not traced*):
   in one step, one CPU can already write while another still runs through its old translation.
3. **Every other writable mapping of the page goes first**, at any address, in any worker. The same before a page that was executable is used for something else.

What follows for the design: one running host thread per CPU, not per guest thread (the parallel worker's proposal). Changes are made when all stand still, or by **helpers armed in advance**: a helper thread enters the kernel through the bytes and is held at the entrance;
the bytes go away; later the broker puts any call into its registers and lets it go, while everybody runs. I tested one helper at a time; several per stop should work but is not tested.
Each running thread needs a register page of its own, and the broker must copy it once before it looks at it.

**Together with the parallel session's lanes.** Its freeze (35 us) uses a signal, whose handler returns by `rt_sigreturn`, a system call instruction, so this wall cannot use it. `PTRACE_INTERRUPT` takes its place; the rest of its design stays (*argued*).
It has one advantage: a guest can block a signal, but not this. Three lanes, one per CPU, that try to be slow, 4 s each, in `results/s22-stubborn.txt`:

| What the lanes do | all stopped, p50 | p99 | longest | kill instead |
|---|---|---|---|---|
| empty loop | 38 us | 65 us | 2.4 ms | 0.5 ms |
| `int3` or `ud2` in a loop | 33 to 42 us | 64 to 79 us | 2.8 ms | 0.3 ms |
| vsyscall in a loop | 56 us | 98 us | 4.3 ms | 0.4 ms |
| first touch of fresh memory | 60 us | 112 us | 2.5 ms | 0.3 ms |
| one instruction that copies 512 MiB | 75 us | 129 us | 2.9 ms | 67 ms, giving back 1.5 GiB |
| locked access across cache lines | 209 us | 486 us | 3.0 ms | 0.5 ms |

None of 101,000 rounds came near the limit of 300 ms after which the worker would be killed. The longest times include other tenants of this host.
A mapping change needs no freeze at all if a helper was armed before (7 to 9 us).

## Hosts without the vsyscall page

From the kernel packages of the distributions, 2026-12-24. A boot option can change it.

| Host | Vsyscall page | Landlock built in |
|---|---|---|
| Amazon Linux 2023, kernel 6.1 | yes | ~~no~~ yes, see below |
| Amazon Linux 2023, kernels 6.12 and 6.18 | yes | yes |
| Ubuntu: 7.0 generic (for 24.04), AWS 7.3, GKE 7.0 | yes | yes |
| Google's container OS, 6.6 and 6.12 | yes | **no** |
| Google's container OS, 6.18 | yes | yes |
| Debian, 6.12 and 7.3 | **no** | yes |
| Bottlerocket, Azure, Amazon Linux 2 | not checked | not checked |

* Without the page, `int3` with a ptrace stop takes its place. **Tested** with the real prototype: the same 42 guest programs, audits, git, Python and Node pass. 4.1 us per call against 3.7 in the same minute.
  I could not switch the page off on this host, so the prototype was told to behave as if it were. Told nothing, a worker on such a host would die at its first question; so the prototype looks for the page at start.
  The trap gate is also simpler: no seccomp notification, no interrupted call to repeat.
* **Landlock is missing on two common hosts.** There seccomp is the only wall of candidate B, which makes this one worth more.
  Corrected 2026-12-25 ([host-kernels.md](host-kernels.md)): the image of Amazon Linux 2023 with kernel 6.1.193 has Landlock, seen in its configuration and by running. That leaves Google's container OS, which nobody has run.

## Code made at run time

| | Cost | Holds |
|---|---|---|
| Postgres with LLVM | 1.03x | all 45 pages passed |
| V8 as it is, in Node: writable and executable memory, given alternately (*preliminary*, n=3) | start 1.14x, hot loop 1.02x, JSON 1.23x, 1,500 functions 1.38x | 12 of 1,335 pages refused, so such a program would end |
| `--jitless` | 1.05x, 2.08x, 1.13x, 0.73x | always; no WebAssembly |

* One large range that V8 makes writable and executable once is no obstacle: our kernel says yes to the guest and gives the host each page as either one or the other. The price is a fault per change of role, not per write.
* My Node measurement changed roles in one step, which rule 2 forbids. The two-step way needs about 4,900 host calls in the worst case above. With helpers at 7 us, 16 armed per stop, that is roughly 60 ms on 640 (*calculated*).
* V8 has a flag for protection keys, but no flag that keeps code pages from being writable and executable without them.
* Refused pages: solved in the real prototype, see below. The table above is my small harness, which refuses them.
* Chromium itself: not tested.

## In the real prototype

`mote/arch/sameisa/real/`: a patch on the native prototype (commit 0b55bfe) and two files, 1,100 lines. `NK_WALLED=1` switches it on, `NK_GATE=trap` picks the gate without vsyscall, `NK_AUDIT=n` reads back every executable page of the worker after each n-th mapping change. `mk.sh DIR` builds it.

`real --quick`, tools' time against native, median of 4 rounds, all variants in turn, every output of all 48 sessions right:

| | weighted mean | rounds | fix | app | search | CPU s |
|---|---|---|---|---|---|---|
| native prototype | 1.25x | 1.23 to 1.28 | 1.26x | 1.18x | 1.34x | 48.3 |
| with the wall, vsyscall gate | 1.35x | 1.26 to 1.44 | 1.31x | 1.32x | 1.53x | 52.6 |
| with the wall, `int3` gate | 1.34x | 1.28 to 1.42 | 1.31x | 1.41x | 1.36x | 51.0 |

The full sessions `long` (229 s) and `data` ran once and three times with the wall, all outputs right. `app` holds a real Postgres 17 server with rewinds.

**The wall costs about 8% on this work**; the two gates cannot be told apart. All three include the changes to unmapping below, which help the prototype without the wall, too. It scored 1.38x in the lead's own run.

| Median of 7 (native: 7) | native | without the wall | with it |
|---|---|---|---|
| `git status` | 124 ms | 477 ms, 3.8x | 443 ms, 3.6x |
| `git diff` of three commits | 77 ms | 373 ms, 4.8x | 412 ms, 5.3x |
| `git log --stat` | 645 ms | 2,260 ms, 3.5x | 2,073 ms, 3.2x |

So the 19x for `git diff` of my small harness (another repository) is gone. What remains is the cost of the kernel calls themselves, wall or not.
Node with 1,500 functions to compile: 3.1 s with the wall, 2.3 s without, 1.3 s on the host itself (*preliminary*, n=3, host n=1).

What changed against my small harness:

* **What runs is always a private copy.** Checked code lives in a file of its own that only the broker can write and that no worker ever maps writable. So a second address, a shared mapping, another process or our own kernel (`read()` into a code page) can change the original but never what runs.
  Rules 2 and 3 above are then no longer needed for safety. They remain for correctness: while a copy exists, the original is read-only in that address space, so a write faults and the copy is dropped; copies of shared pages are compared again after another process has run.
* **Mapping changes go through the gate**, without stopping the worker: its only thread waits in the host anyway. The broker writes the bytes, answers "run the list", gets the next question, takes the bytes out. In one mixed run of 424,000 batches each took 7.5 us, against 5.6 us without the wall (*preliminary*, one run each).
* **Unmaps wait for the next change.** 40% of all batches were a single `munmap`. The frames are held until the unmap is done, so nobody else gets them. If the guest maps the same place again, the pages it wrote there before are mapped in the same step.
  This differs from Linux in one way: after `munmap` the guest may for a moment still see its own old bytes instead of a fault.
* **Pages with a forbidden sequence** (V8): the copy holds only instructions reached by a real jump. An instruction with the bytes runs elsewhere; every other byte is `int3`, so a jump to code not seen yet stops exactly there and is decoded from there.
  The copy can be executed but not read, by a protection key; whoever reads the page gets the original. An instruction across the border from the page before is found by never letting both pages run until that border is known.
* **An indirect call was my most expensive bug**: one `call [rip+x]` in Python's main loop had become a trap at about 6 us a time. `nop; call` to a jump has the same length and the same return address. Traps in LLVM fell from 308 to 77.

Tests: `real/guest/evil.c`, 42 programs inside the guest. 20 try to reach the host or attack our stub, 22 are correct programs that are hard for this design (code changed through a second address, by `read()`, by a child; jump tables; instructions across borders).
All pass with both gates, and about 41,000 audits found no sequence executable. **Without the wall, the native prototype did not answer within 60 s when a guest jumped to `0xffffffffff600007`** (attempt 16).

What is missing there: patching happens at first execution, not at image build; copies in the code file are never reused, so a program that compiles all day fills it (limit 8 GiB); without protection keys awkward pages are still refused;
trampolines lie at a fixed distance from their code, and our kernel does not yet keep that range free of guest memory; a guest signal handler may see an address in a trampoline.

## In the common base

`mote/arch/sameisa/base/`: an overlay on `mote/arch/base` at commit bbf5d11 (lanes, helpers, gifts, wiped processes). `mk.sh DIR` builds it, `NK_WALLED=1` switches it on. It replaces the section above wherever the two differ.
The base's own acceptance test (`test.sh "" quick`) ends with ALL AS EXPECTED with the wall and without, 88 passes each (measured on the final build). An earlier run had two failures each way: one control that my patch had blinded, one test that assumes a quiet host, one late timer that did not come back in 6 repeats.

**Costs**, time against native Linux, 4 processors. One round, on the build just before the last fix, so *preliminary*; all outputs right.

| Session | Base without the wall | With the wall |
|---|---|---|
| `real --quick`, mean | 1.05x | **1.11x** |
| fix / app / search | 1.17 / 1.09 / 0.63 | 1.26 / 1.13 / 0.64 |
| `tools`, mean | 1.50x | **2.10x** |
| grep / web (npm, tsc, jest) / Go build | 1.56 / 1.39 / 1.56 | 1.37 / **2.54** / **2.65** |
| pytest, two single runs | 0.76 / 0.99 s | 1.11 / 0.98 s |
| Postgres, thousand reads per second, two single runs | 45.8 / 32.2 | 35.2 / 39.2 |
| Memory of the whole session, web / go | 1.50 / 1.59 GB | 1.64 / 1.89 GB |

The single runs of pytest and Postgres scatter so much that they say nothing about the wall. Everyday agent sessions pay about 6 % for the wall, programs with many threads that change their memory all the time pay 70 to 80 %. On the final build one more round with the wall was right everywhere, but took 25 to 36 % longer in all sessions, also in those that hardly use the wall. No native run stood beside it, so I cannot tell a slower host from a cost of the last fix: **measure again before quoting the table.**
Each change of a mapping stops every thread of the program; I take that for the main cost, but have not split it up (*argued*).

### The rule for changing code

The rewriter had been wrong without a word: it changed bytes that a program read (OpenSSL's self-test, found by the session "samecalc"). Since then:

1. **In a file, only bytes proven to be instructions are changed.** Proof starts at places that are code for certain (entry points, symbols of functions, unwind tables, targets of proven calls and jumps) and follows the control flow.
2. **Every other page with a forbidden sequence takes the slow way**: it runs as a copy that holds only instructions the program really reached, everything else is `int3`. That copy can be run but not read; whoever reads the page gets the original.
3. **Program code cannot be read where it was changed.** A program that reads itself sees its original bytes.
4. **A finished copy is proven before it runs**: each known instruction is there unchanged, or leads to its own replacement, or stops. What fails this ends the program with a message on stderr. It never goes on silently.

Checked over 3,525 files (1,578 MiB) of images: 27,333 changed jumps, 1,923 thunks, 94 places that stop (measured).

### Programs inside the sandbox, output compared with Linux

Quad precision, computed goto, a program that reads its own code, C++ exceptions, OpenSSL with its self-tests, numpy with OpenBLAS on 4 threads, Node 20, JDK 21 (default, `-Xcomp`, `-Xint`, parallel collector), Alpine's musl programs, Postgres 17 with LLVM compiling every query: **all lines the same**. `kit/kit.sh inside` repeats it.
Times in the kit include loading the image, about 1.2 s. Worst cases: Node 0.9 s natively, 9.6 s here; the JVM's four modes 0.8 s and 17 s (one run, *preliminary*).

### Threads: rule 2 shown, not argued

`kit/stale.c`: two threads write code, two run it, on six pages, in five ways (plain write, `mprotect`, a second address, a page moved in, a child). Whoever has seen the announcement of a new version must run it or a later one. Pauses of 0 to 2,000 us lie between all steps of giving a page the right to run.

* With the wait: 25 runs of 5 s with pauses of 0 to 40 us and the four settings of the kit, none got an old version.
* **Control without the wait: 60 to 105 calls ran old code within 4 s.** So the wait is needed, and the test can see it.

### Faults that new tests found in my own code

All fixed. **Four of the ten were silent**; the others ended the program.

| Fault | Effect | Found by |
|---|---|---|
| Overlapping instructions in a slow page: making one safe damaged another | wrong result | `kit/jit.c`; samecalc's generator had not found it |
| Two entries for one page in the list of what runs | a page kept running old code after a write | `kit/stale.c` |
| The second view of a page outlived its process | **the next process in that place could read whatever the memory held by then** | `kit/view.c` |
| Division by zero or a bad address inside a replacement | the handler saw the wrong registers or address | `kit/fault.c` |
| `libc.so.6` names a loader, so it was taken for a program | all of libc took the slow way: 9.2 ms instead of 1.7 for `dd` | the base's test ran into its time limit |
| A load that begins on a page known to be hidden and ends on the next | the program died | `kit/jit.c` |
| Two threads reach a replacement that is not mapped yet; the second was told it did not exist | git, sort, Node and Go crashed now and then | real sessions; `inside.sh`, item `again` |
| Signals to a thread that hardly got to run piled up: each frame takes 12 KB here, the stack held three | the program was killed, about 2 in 12 runs on an overloaded host | the host's log ("overflowed sigaltstack"); `kit.sh pile` |
| The base's watchdog ends a process whose thread ignores 300 signals. It also counted the time in which the thread waited for our own kernel | an innocent program was killed | long pauses put in on purpose; `kit.sh watch` |
| A thread was still in the replacement for an older version of a page; its read through the second view was looked up in the newest version, which did not know it | the program crashed (SIGSEGV), 4 processors only | `kit/jit.c`, two seeds of the last full run |

**Open:** a Go build was killed twice in the agent's sessions ("a lane is gone") before the last two fixes. The watchdog fault gives exactly this picture, but I could not make the original case happen again, so that it was the cause is *likely, not shown*.

### Rewrites I trust least

In this order, for whoever checks next:

1. Instructions of slow pages that are moved one by one and read through the second view of a page. Most code, newest, and the source of four of the faults above.
2. Entry into the middle of an instruction that is already known, when the bytes then run on into a neighbour that was replaced. Not solved, only unlikely.
3. Instructions across the border of two pages, when the neighbour changes later.
4. Replacements that use the stack below the red zone, among them `push [mem]` and `pop [mem]`.
5. Forms with `lock` or a segment prefix.
6. The assumption behind the proof: that symbols and unwind tables tell the truth. A file that lies there on purpose harms only itself.

### Limits

* **Without protection keys** slow pages cannot run. Such a program ends with a message; Node needs `--jitless`, and a program that reads its own code sees the changed bytes. Ordinary programs run, as long as none of their pages needs the slow way.
* **Without a vsyscall page** the base version does not start. The `int3` gate exists only in the older prototype.
* Libraries mapped more than 1 GiB below the top of the address space take the slow way: right, but slow.
* The guest cannot map anything in the ranges where replacements lie; `mmap` with a fixed address there gives ENOMEM.

### A gate with a secret token instead? (SBox, arXiv 2612.39046)

Judged from the paper, nothing run. SBox lets its own code in the guest's process make real system calls; a secret in the register GSBASE, checked by a BPF filter, tells them from the guest's. It reports 309 ns for `getpid`, against 184 without a sandbox.

**It cannot stand in for this wall.** It needs the same scan of every byte offset, for `rdgsbase` and `wrgsbase` instead of `syscall`, with the same trouble in V8's pages: its measurements use Node without the compiler. Behind the scan lies a 22-bit secret and a filter in the host kernel; here lies nothing the guest could call.
Its monitor also lives in the guest's process, where our kernel deliberately is not. Its low cost comes from exactly that.
Worth taking, with credit: the token as a cheap extra check where the base's own code makes calls *without* this wall. A jump into the middle of that code would then fail even if the filter's address check passes.

## What the host kernel still exposes, against gVisor

gVisor's list is read from its source (systrap, version of 2026-12-24); nothing of it was run.

| Part of the host kernel | This worker | gVisor's systrap worker |
|---|---|---|
| Page faults, other exceptions, timer, scheduler, saving registers | yes | yes |
| System call entrance, with a number the guest chooses | **no** | yes, then the filter refuses |
| Call 336, which passes filters on Linux 6.18 | **no** | reachable (*argued*) |
| Calls the filter lets through | none by the guest. Six kinds by the broker, with the broker's arguments | 13 kinds, most only from addresses in gVisor's own code; `munmap` from any address |
| Building signal frames, `rt_sigreturn` | older prototype: **no**, signals end in ptrace. Common base: frames **yes**, for faults and stops; `rt_sigreturn` **no**, the way back is `iretq` | yes, for each system call and fault that is not patched |
| Futexes | **no** | yes |
| Vsyscall emulation | one function; the other two end the process | host's page, not looked at |
| Seccomp notification | yes, for each guest call | yes, for its own helper threads |
| ptrace stops | older prototype: yes, for mapping changes and faults. Common base: **none** | yes, at start and for its own calls |

If the filter failed completely, a guest here would get the three answers of the vsyscall page, about time and CPU number. In gVisor it would get the host's system calls.

Lost on the way: breakpoints as the only gate, masks, whole translation, the futex for the wall. The translator would also need its own cache cleaned: the audit found entry bytes in it.

## State when this session closed (2026-12-24)

**Works in the common base (bbf5d11 plus the overlay in `mote/arch/sameisa/base`), behind `NK_WALLED=1`:** the wall with several threads per machine, forks, wiped and reused processes, slow pages for code that cannot be patched, programs that compile while they run, a kit of attacks and tests (`kit/kit.sh`).
Measured on the final build: acceptance passes with the wall on and off; one round of all agent and tool sessions gave the right output everywhere, and no worker was lost. The kit: all parts pass (`results/s27-kit.txt`), among them samecalc's check (2.5 million runs, no difference), 40 fuzzer seeds, 30 seeds of the small compiler, and Node, the JVM, numpy, musl and Postgres with its JIT against Linux.

**Open:**

* **A Go build killed twice** in the agent's sessions. Two faults that kill innocent programs were fixed afterwards, and one of them (the watchdog) gives exactly this picture. But 30 Go builds between the first of the two fixes and the second, 18 of them in signal storms or under load, did not show the case either, so their being right says little. To settle it: some hundred Go sessions, with the message the watchdog prints in the instrumented build.
* **The two generators that the coordinating session asked for were not written**: one aimed at overlapping instructions, one for code written while another processor runs it. `kit/jit.c` and `kit/stale.c` cover part of both.
* **Cost over 5 alternating rounds** (pytest, Postgres, Go, npm, 1,000 short programs, memory per process) was not measured, nor how the extra cost of Node splits into rewriting, slow pages and dearer jumps.
* **No independent attack yet.** Nobody but the author has tried to break it.
* The base has moved on since bbf5d11; only the security fix 7ff46c4 was carried over.
* With the wall on, the base's control "used processes for anybody" shows the leak in 5 of 8 runs only, so it can fail by chance. The test it belongs to passes.
* `hostdrop ... hostread` of the base assumes that the host writes within 2 ms. On a busy host the base without any change of mine reports "old contents" too (4 of 8 runs). It is the test.

### What the wall promises, what that rests on, and what breaks it on purpose

| Promise | Assumes | Control that must fail |
|---|---|---|
| No byte sequence that enters the host kernel lies in executable memory, at any offset | every way to make a page executable goes through `walled::check`; the processor decodes only these three sequences as an entry (`0F 05`, `0F 34`, `CD 80`) | `NK_HOLE=1` skips the check; the audit `NK_AUDIT=n` then finds them |
| A write to code is seen by every thread that knows of it | no lane runs guest code while a page changes | `NK_NOWAIT=1`: 33 to 105 old calls in 4 s |
| Changing code never changes results | symbols, unwind tables and entry points of a file tell the truth; everything unproven runs the slow way | none; only comparison with Linux (`samecalc`, `jit`, `fault`, `inside`) |
| A program reads its own bytes, not ours | protection keys in the processor | none; `inside selfread` compares |
| One guest never sees another's memory through a second view | views are unmapped whenever an address space is emptied | none in the kit; `view` failed on the build before the fix |
| A waiting or starved thread is not punished | signals are counted by the lane, deadlines only run in guest code | `NK_PILE=1` for the first: 8 of 12 programs lived in one run, all 12 in the kit's last one, so this control does not always see the fault. None for the second; `watch` failed before the fix |
| Whatever the guest writes into its control pages harms only itself | our kernel checks each address it reads there | the test from 7ff46c4 fails with the old line, wall on or off |

### What the native engine could use, with or without the wall

1. **The deadline rule**: only time in guest code counts against a guest. It matters as soon as a lane can wait for our kernel.
2. **Counting handled signals instead of sending blindly**, wherever the handler cannot block signals. A frame takes 12 KB on this processor.
3. **The prover** (`src/patch.rs`): which bytes of a file are certainly instructions. Any patching of system calls needs it, the wall or not.
4. **Learned pages shared between processes**, for anything found out about a file's code at run time.
5. **The tests `stale`, `fault`, `jit` and `view`**: they need no wall and look at things that a native engine can get wrong as well.
6. Not worth taking without the wall: the slow pages and the vsyscall gate.

## Not tried, and why

* **Candidate D for the present RISC-V engine** (guest memory through the host's page tables): my question was narrowed to the wall. Candidate B does the same thing for native code.
* **userfaultfd**: forbidden by Docker's filter, and B found it no faster.
* **LFI or NaCl in their original form**: they need recompiled programs. **None of them works on unmodified binaries**; my rewriting does because it protects the way into the kernel, not memory.
* **Chromium, a run inside an actual container, several guest threads running at once**: the real prototype runs one thread at a time.
* **Processor bugs and side channels**: this wall does nothing about them.

## Against the targets

*These rows are from the older, single-threaded prototype and were not measured again for the common base; its costs stand under "In the common base". N3 to N5, N7 and N9 are properties of the base, which its own report covers.*

| | Result |
|---|---|
| N1 | met for `python3 -c` (1.41 to 1.44x; 1.64x under Docker's filter, *preliminary*, is not) and pytest (1.19x). Not for git: 3.3 to 19x |
| N2 | met: 1.00 to 1.05x |
| N3 | fork: Python 0.35 ms, Postgres 0.90 ms to the first answer, each alone in its machine. Rewind and durability not tested |
| N4 | 0.90 ms, single-user mode. **A new network connection was not tested**; B shows that stock Postgres needs 2.7 ms even natively |
| N5 | not measured apart. Patched code is shared by all forks, so it should be as in the isolation report (*expected*) |
| N6 | **better than B: a first wall that needs no filter of the host.** Faults, exceptions and notifications still reach the host kernel |
| N7 | uid 65534 under Docker's filter works in my harness; not tested with the real prototype. Works without the vsyscall page |
| N8 | the check passes for all files of 25 images; run were Python, git and Postgres |
| N9 | not touched. Nothing here prevents B's way |

## What I would build

The common base with this wall as an **option for hostile tenants**. It exists; what follows is what I would keep and in which order I would harden it.

1. **One gate: a call to the vsyscall page, answered through seccomp's user notification.** No system call instruction is left in executable memory, so the guest has nothing to jump to. Hosts without that page need the `int3` gate, which only the older prototype has.
2. **Only checked private copies run.** Rewriting may be clever; the check that no forbidden sequence is left is a few lines, comes last, and is the only part that the *escape* side has to trust.
3. **Change only proven instructions; everything else runs the slow way or stops loudly.**
4. **A page changes only while no thread runs guest code**, and what our kernel does to a waiting thread never counts against that thread.
5. What one process learned about a page serves all others.
6. seccomp and Landlock stay behind it unchanged.

**Largest risk: wrong results, not escapes.** The wall held against every attack so far. The rewriter was silently wrong four times in the base alone, and each time only a new *kind* of test showed it. I therefore expect more such faults.
Before production: the same programs with and without the wall, output against output, over thousands of images, and an attack by somebody who did not write it.
**Second:** more machinery around threads. The faults that ended innocent programs all came from waiting, signals and time limits, and showed only under load.
**Third:** programs with many threads that change their memory often: 2.5x native for a TypeScript or Go build.
**And plainly:** this removes system calls as a way to attack the host, not the host kernel itself. If page faults, exceptions and signal frames are not acceptable either, only a VM helps.

## Running it

**The common base with the wall:** `cd mote/arch/sameisa/kit && ./kit.sh build && ./kit.sh all`. `kit/README.md` lists the parts. The older experiments:

`cargo build --release` in `mote/arch/sameisa`, then `target/x86_64-unknown-linux-gnu/release/sameisa NAME` with one of `gate census images patch try cold e2e pgjit cmds wx sift fuzz hostile same small breaks`.
`--docker` drops to uid 65534 under Docker's filter. `--dbt 1 --masks 0|1|2` selects the translator. Postgres needs `--what pg --pgdata DIR` with a cleanly stopped cluster; `cmds` needs `--dir` with a git repository `repo` and a pytest project `proj`.
`breaks` takes `gates`, `vsys`, `race`, `flip` or `stubborn`. The real prototype: see `real/mk.sh`.
