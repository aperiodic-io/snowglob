# ptrace on the common base: the smallest set for gdb, strace and leak checks

Design note of worker **images**. **Step 1, leak checks, and step 2, strace, are built** (`mote/arch/images/ptrace.patch`, for the base's last state c572e0a; see their sections and *On the last base*); step 3 is design. What programs ask for is **measured** (traces of Debian 13's strace 6.13, gdb 16 and gcc 14's AddressSanitizer on Linux); sizes and risks are *argued* from the code of `mote/arch/base` at c27f094.

## Answer

**About 500 lines in our kernel (*estimate*), nothing in the confined processes, in three steps that are useful one by one: leak checks, then strace, then gdb.** The one hard-looking part already works: a guest thread with the trap flag set
stops after every instruction with the same counts as on Linux, also across system calls (`mote/arch/images/test/step.c`; 39 us a step, 31 on Linux, both while the machine was busy). **We never use the host's ptrace**: a debugger and its program are both guests, and all it asks for
(registers, memory, stops) is already in our kernel's tables. The filter of the confined processes stays as it is.

Largest risk: `ptrace` is one more way to change another process, so **the check of who may trace whom is the security boundary inside a machine**, and a stopped thread is a new state that fork, exec, exit and snapshots must know.

## What the programs ask for

| | requests | besides |
|---|---|---|
| **Leak check** (every AddressSanitizer program at exit) | `ATTACH`, `GETREGS`/`GETREGSET`, `DETACH` for each thread (*from memory of its source, not traced*) | the tracer is a `clone` with the program's own memory (`CLONE_VM`, `CLONE_UNTRACED`), waits with `__WALL`; `prctl(PR_SET_PTRACER)` may fail |
| **strace -f** | `SEIZE`, `INTERRUPT`, `LISTEN`, `SETOPTIONS`, `SYSCALL`, `GET_SYSCALL_INFO`, `GETSIGINFO`, `GETEVENTMSG` | `process_vm_readv` for strings; 1 `SYSCALL`, 1 `wait4` and 1 `GET_SYSCALL_INFO` per stop, two stops per call of the program |
| **gdb** (break, step, print, continue to a crash) | `TRACEME`, `SETOPTIONS` (fork, vfork, clone, exec, sysgood, exitkill), `CONT`, `SINGLESTEP`, `GETREGS`, `SETREGS`, `GETREGSET` (`NT_X86_XSTATE`), `PEEKUSER`, `POKEUSER`, `GETSIGINFO`, `GETEVENTMSG`, `KILL` | reads and **writes `/proc/PID/task/TID/mem`**; reads `maps`, `auxv`, `task/TID/stat`, `comm`; `personality(ADDR_NO_RANDOMIZE)` |

For a watchpoint gdb writes the debug registers with `POKEUSER`. We refuse; it then steps in software (one short session stepped 645 times). Debug registers would have to be set by the host's ptrace.

## How

**State.** A task gets `tracer` (a thread number), `options`, `stop` (none, or which: signal, syscall in, syscall out, event, group) and `message`. A stopped task is not runnable; its registers are already in the kernel, because every stop of a guest thread
puts them there. On several CPUs the thread is taken off its CPU as for a signal: that path exists.

**Stops**, each at a place that exists: before a signal is delivered (`deliver_signals`: tell the tracer, wait, then deliver what it says); before and after `syscall`, which is repeated when a blocked call runs again, so a flag must say that the entry was told;
at the end of `fork`, `clone`, `exec` and `exit`. `wait4` finds stopped tasks of a tracer that is not their parent, with `__WALL`, and says 0x80 for system calls.

**Memory**: `process_vm_readv/writev`, `PEEK`/`POKE` and `/proc/PID/mem` are one function that reads or writes the memory of another process. Breakpoints write to read-only code: the page becomes a private copy, as after a fork, and the confined processes that show the old page forget it.
In the variant with a checked and rewritten code (`arch-sameisa.md`) such a page must pass the check again before it is shown; a write that puts `syscall` there is an ordinary case for it.

**Registers**: `GETREGS` and `NT_X86_XSTATE` are our `Regs` in another order. `SETREGS` must apply the rules of `sigreturn`: only the free bits of the flags, no kernel address as `fs` or `gs`, a valid XSAVE area.

| step | contents | lines (*estimate*) | then works |
|---|---|--:|---|
| 1 | right to trace, ATTACH, stop and wait for all threads, GETREGS, GETREGSET, DETACH | 200 | leak check: C and C++ tests with AddressSanitizer need no option any more |
| 2 | SEIZE, INTERRUPT, LISTEN, syscall stops, events of fork, clone, exec, exit, `process_vm_readv` | 180 | strace, also `-f` and `-p` |
| 3 | TRACEME, CONT with signals, SINGLESTEP, SETREGS, writes to memory, `/proc/PID/mem` | 150 | gdb, delve, rr no (needs counters) |

**Until then** the refusal of strace and gdb is honest (EPERM), and each of the three programs says so or stops.

## Step 1 as built

One new file, `ptrace.rs` (some 240 lines), and about 70 lines in ten others. `ATTACH`, `CONT`, `DETACH`, `KILL`, `GETREGS`, `GETFPREGS`, `GETREGSET`; all other requests are refused as before, so strace and gdb still do not run.
**AddressSanitizer and LeakSanitizer find a leak as on Linux**, also in a program with eight waiting threads. A program that nobody traces pays one comparison where a thread is chosen and one where a signal is taken.

**The right to trace is one function, `may_trace`**, asked once, at `ATTACH`: not a thread of one's own process, not one that has a tracer, and only a process that the caller's *real* ids may look into. After that every request
asks only whether the caller is the tracer. A set-user-ID program started under a tracer without `CAP_SYS_PTRACE` does not get its rights; that was decided when it attached, as on Linux.

`./trace.sh` runs `test/trace.c`: 16 checks that hold on Linux and on the base with 1 and 4 CPUs, a run that attaches as fast as it can to threads that compute, call, fork and end, and 60 snapshots during that, each with `PK_LAG` 0 and 100.
Made for train 22 (f0463a5), whose own `test.sh` passes with it: 137 pass, 2 have too few samples, as without the patch; `forks` was not run. 14 controls, all noticed. The review session attacked the patch on train 7 and found nothing (its `results/gate/ptrace1-attack.md`).
`./controls.sh` takes out one protection at a time, builds, and looks whether the test notices:

| Attack or mishap | Holds | Without the protection |
|---|---|---|
| Another guest user, or root's process; one with another saved id; one that is not dumpable | EPERM, never stopped | noticed: right to trace removed; saved ids not compared |
| Its own process, a second tracer, requests without `ATTACH`, requests by another thread of the tracer | EPERM or ESRCH | noticed: 3 controls |
| A set-user-ID root program started under a tracer | runs without root's rights | noticed |
| The tracer is killed, or only its thread ends | the threads go on, free for the next tracer | noticed |
| SIGKILL for a thread that stands still | dies | noticed |
| SIGCONT, or a process that was stopped before | stays with its tracer, then stopped or running as it should be | noticed: 2 controls |
| A snapshot while threads stand still (`test/snaphold.c`, from the review session: one thread stands in every snapshot) | original and copies run to their end, none wrong | noticed: registers not saved |
| **The machine becomes bytes and is read back**, 40 times while it runs, 16 to 21 of them with a thread that stands | the same bytes again, the threads still stand, the copies run to their end; old numbers and cut or longer bytes are refused | noticed: the stop forgotten; the number not compared |
| The bytes go to a file, the process dies by SIGKILL, a new one reads them | the thread stands, the machine runs to its end | - |

What it found:
* **A real mistake of mine, seen in four of the first six busy runs on 4 CPUs**: the futex a stopped thread waited for was woken, and the thread's registers changed under the eyes of the tracer. Now the result waits until it goes on; the test has a direct check and a control.
* **Linux 6.18 forgets the signal a thread stands still for when the tracer dies.** Its manual page says it is delivered. We do as Linux does.
* Two controls were not noticed at first: the *tests* were too weak, and are now stronger.

**With answers given in advance** (train 14 and later): none are given while anybody traces. No test can tell the difference, for strace neither: a thread whose calls are told stands still after each, and what was put there for it is taken back then. The rule stays as a second safeguard. (Since 26 December 2026 there are no answers in advance on files, and the rule is gone with them.)

*Not tested*: the server's own way of storing machines (`mote/crates`); the test calls the same `encode` and `decode`.

Not as on Linux: a traced thread that ends is gone at once, so `wait` says ECHILD instead of its exit status (step 2 mends that); a thread continued while its whole process is stopped stays stopped until SIGCONT.

## Step 2 as built

Built and first measured as a patch of its own on step 1, on train 22 (f0463a5). `ptrace.rs` grows by some 480 lines, about 90 more in eight other files. New: `TRACEME`, `SEIZE`, `INTERRUPT`, `LISTEN`, `SYSCALL`, `SETOPTIONS`, `GETEVENTMSG`, `GETSIGINFO`, `GET_SYSCALL_INFO`, `PEEKDATA`,
the events of fork, vfork, clone, exec and exit, `EXITKILL`, and `process_vm_readv`. **strace runs as on Linux**, also `-f`, `-ff`, `-c`, `-p`, `-y`, `-T`, for shells, a compiler, git, `xargs -P 8` and ffmpeg with its threads.
For seven small commands its output, 326 lines without addresses, numbers of processes and times, is Linux's except for the content of `/proc/filesystems`. **Still refused is everything that writes**: `POKE`, `SETREGS`, `SINGLESTEP`, `process_vm_writev` (step 3).
So `strace -e inject=` has no effect; strace says "Operation not permitted" and the program runs on unchanged.

**How.** A call is told before it begins and after it ended, at the one place where all calls pass. The thread then stands as in step 1, and a mark in it says that the entry was told, so a call that blocks or is begun again is told once.
A signal that comes between the two does not take the call away. A thread that ends leaves its status for its tracer (`Gone`), and these count as processes, or a guest could make as many as it likes.

**Cost.** Without a tracer none that we can measure: step 2 against step 1, 12 alternating rounds each on 1 and 4 CPUs, 3.2 and 3.1 us for an empty call with both, 134 us for fork and wait on 1 CPU, 172 against 168 us on 4 (single rounds go from 161 to 189).
**strace itself is about as fast as on Linux** (5 alternating rounds, medians): `strace -f find /usr` with 31,400 lines 1.36 s on 1 CPU and 1.44 s on 4, Linux 1.62 s; a shell that starts ten programs 32 and 36 ms, Linux 31 ms.
The estimate below, 15 to 25 us a call beyond native, was too high: on Linux a stop costs two changes between processes as well.

`./strace.sh` runs `test/calls.c`: 20 checks that hold on Linux too, three of what only we promise, all on 1 and 4 CPUs; a run that traces every call of threads that fork, make threads and are killed, and counts that every beginning has its end (some 380,000 stops in 6 s, none odd);
snapshots during that with `PK_LAG` 0 and 100; and 40 copies by way of bytes, 12 of them with a thread that stands. `./trace.sh` still passes, and the base's own `test.sh` as without the patch (137 pass, 2 have too few samples, `forks` not run).

| Attack or mishap | Holds | Without the protection |
|---|---|---|
| `TRACEME` by a set-user-ID root program whose parent is an ordinary user | EPERM | noticed |
| A followed child of an ordinary user's tracer starts a set-user-ID program | runs without root's rights | noticed |
| `process_vm_readv` from another user's process, root's, or one that is not dumpable; bad and kernel addresses | EPERM; EFAULT | noticed |
| Threads that end and are never asked for, 4,093 at once, and nine tracers killed with 2,000 and more each | count as processes; go with their tracer | noticed: 2 controls |
| The tracer dies: at every stop of a call, and at 60 random moments while 3,000 writes run | every write happened once; with `EXITKILL` the program dies | noticed: 2 controls |
| A signal while a told call has not begun; `DETACH` with a signal there | the call happens, once | noticed |
| SIGKILL, SIGCONT and requests while a thread only listens | dies; is told; ESRCH | noticed: 2 controls |
| A program killed by its own seccomp filter while it is traced | dies of SIGSYS, the call is not begun | - |
| Requests that would write | EPERM | noticed |
| The machine becomes bytes while a call is told | the same after | noticed |

What it found: my `INTERRUPT` made two stops where Linux makes one, if another stop came first; the check that holds on Linux showed it. Three checks were wrong about Linux itself and were corrected there first.

*Not tested*: LTP's `ptrace*`; strace on programs that run for minutes; `strace -p` on a busy server. The stop for a filter's `SECCOMP_RET_TRACE` is refused (`strace --seccomp-bpf` needs it).


## On the last base (c572e0a, with namespaces)

Steps 1 and 2 are one patch there, `ptrace.patch`, format number 9. What had to change:

* **Every number is translated**: the one a tracer names, what `wait` returns, what events name, a stop's `siginfo` (as the *stopped* process sees itself), the sender of a signal that the tracer puts in, and `TracerPid`. A tracer cannot name what its namespace does not show (ESRCH).
* **Rights are judged in the user namespace of the traced process**, for `ATTACH`, `SEIZE`, `TRACEME` and `process_vm_readv`. A root of its own user namespace can touch neither its user's processes outside, nor its parent, nor the root of a sister namespace.
* Integration's test `nsnum` has 73 lines more for this, recorded on Linux (`nsnum.patch`): equal on 1 and 4 CPUs, one and two namespaces deep.
* `clone` with `CLONE_FILES` and without `CLONE_THREAD` is refused there, and **that broke AddressSanitizer's leak check again**: its tracer is made that way. Now that one combination (`CLONE_VM`, `CLONE_UNTRACED`) is let through; it gets a copy of the descriptors instead of the same ones.
* This base itself begins a call before it looks at signals (`tried`, `smp.rs`). So the two rules of step 2 that keep a signal from a call that was told (`fresh`) are only a second safeguard here: taken out, no test notices. The two controls for them are gone from `controls.sh`; on train 22 they were noticed.
* After the last `DETACH` answers in advance are given again (found by the review).

**A real mistake of step 2, found by the busy run on this base and present on train 22 too:** SIGKILL let all standing threads of a process go, but only one of them looked at the signal, so **the others could still carry out a call that had only been told**.
On Linux a killed thread never begins it. The busy run saw it once in some 300,000 stops, and on train 22 never; the direct check for it (nine threads before a `write`, then SIGKILL) failed at once on both and holds now. After the fix 5.1 million stops, none odd.

The base's own `test.sh` with the patch: 185 pass, 2 have too few samples as before, `forks` and `spaces` (no bubblewrap in that container) were not run, **and two lines failed once each**:
* a control that must find wrong data hung instead; repeated 4 times with and 4 without the patch, it found it each time;
* `pytest` printed nothing in the first run after its container was started; then 43 of 43 runs were good with the patch and 43 of 43 without. *Cause not known.*

`controls.sh` takes out 33 protections one by one (8 of them translations or rights across namespaces); all are noticed. This was put together from two runs: in the first, two controls hung without being counted, and one, a stop's `siginfo`, was really not noticed, so the test got two lines more for it.
`trace.sh` failed once in five runs because its own time limit of 100 s was too short for a part that takes 98 to 108 s; it is 200 s now.

**Cost for programs that nobody traces**, measured, 12 alternating rounds with and without the patch, medians: an empty call 5.65 and 5.70 us on 1 CPU, 5.75 and 5.65 on 4; `fork` and `wait` 319 and 304 us on 1, 399 and 412 on 4. The quartiles overlap everywhere, so no difference is shown, and one of up to about 5 % would not be seen.
This was on another machine than train 22's numbers (4 CPUs, Intel Xeon 2.60 GHz, model 106, without KVM; before: 2.30 GHz, model 167) and all is almost twice as slow, so the two sets must not be compared. The table of 87 programs was **not** measured again on this base; only asan, lsan, strace (run) and gdb (does not) were.

## In the product's kernel (`mote/crates`)

ptrace is there since this branch's commit on top of integration's 9fde091, with the feature `native` alone. For riscv64 `ptrace` is refused as before (EPERM) and `process_vm_readv` does not exist; the state is kept for both engines, so that a machine's bytes have one form.
The merge had seven conflicts, all small. The shortcut for writes named `offer`, of which the review warned, is not in this state; **whoever brings it must let it ask `m.tracing` too.**

* The checks are part of `tests/native/test.sh` (part `trace`, and `nsnum` in `spaces`): `guest/trace.c` 16, `guest/calls.c` 20 and 3, a busy run, snapshots. All as expected on 1 and 4 CPUs.
* In a process that is number 1, two checks failed at first, on Linux just the same: orphans of earlier checks came to the tracer. `calls` now starts a child for its work.
* The whole `test.sh "" quick`: 161 pass and none fails on 1f9856a. On 9fde091, which has newer tests: 2 fail and `forks` was not run. Both fail **without ptrace as well**: `execrace` on 1 CPU hangs each time (8 of 8, both ways), `stopkill` on 4 CPUs finds a thread that went on after its stop was reported in 5 of 85 runs with ptrace and 3 of 85 without.
* RISC-V: the kernel's own tests pass (`cargo test -p mote-kernel`), those of whole images were skipped, for lack of the images. `check.sh fast`: unit tests pass; format and clippy fail, in files that this change does not touch.

* `PRODUCT=1 arch/images/controls.sh` takes the protections out of `mote/crates`: all 34 are noticed. In the first run one had nothing to take out, since its pattern no longer fitted the source; it was corrected and run alone.
* `nsnum` was wrong itself: its processes print without waiting for each other, so on a busy machine lines swap, on Linux too (53 of 3,639 runs). `test.sh` now repeats a run that differs in nothing but order.

## What it risks

| Risk | What to do |
|---|---|
| **A guest user looks into another's process** | the one rule `may_access` with real ids for ATTACH and SEIZE; it is there for `/proc`. Check again at every request that the caller is the tracer: the ids of the traced process change at set-user-ID programs. Such a program started under a tracer without rights must not get the new rights (Linux does the same) |
| A guest reaches the host | nothing new: the host's filter, the stub and the address wall do not change. New is only a write path into guest pages, and it must take the way of our kernel's other writes, never a frame that another machine or a snapshot shares |
| **Wrong contents after a poke**: another CPU goes on with the old page | the same rule as `mprotect`: old pages out everywhere before the frame is used. The test for it exists (`evil unmap`), and needs a third way: poke while others execute |
| A stopped thread for ever: tracer dies, exec with other threads, a snapshot in between | on the tracer's exit every task is let go or killed (`EXITKILL`); the fields go into the snapshot, so that a fork of a machine holds debugger and program as they were. Done for step 1; for steps 2 and 3: `LTP ptrace*`, gdb across `pk snap` |
| Slow | a system call under strace costs two stops and about six calls of strace itself: *calculated* 15 to 25 us at 2.6 us a call beyond native. Without a tracer one comparison per call |
| Holding the lock | no request may handle more than a page or so at a time; `process_vm_readv` of many megabytes goes in steps, as large copies do |

**Order:** step 1, then strace, because agents use it and lose a detour when it is refused, then gdb. Step 1 is the smallest, writes to nobody's memory, and CI jobs in C and C++ meet it without asking for a debugger.
