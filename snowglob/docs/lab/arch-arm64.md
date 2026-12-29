# Does the native engine carry over to arm64?

Status: finished on 2026-12-24, in emulation only. Code: `mote/arch/arm64` (`crates.patch` on `mote/crates` of 1991263, tests, `real.sh`), raw output in its `results/`.
Machine: a whole arm64 Linux 6.12 in qemu 8.2 (`qemu-system-aarch64`) on an amd64 VM. **No real arm64 processor has run any of this.** Counts and
correctness are **measured** there unless marked *argued*; times mean nothing and are not used.

## The answer

**It carries over. The design is not tied to amd64; about 470 new lines are.** A static program, dynamic busybox, Python with children and threads, and git run under
our kernel in a confined process, with fork, snapshot and going back. 34 checks of what a guest sees of the processor agree with the same program run natively, on 1 and 4 CPUs
and on four processor models (max, Neoverse N1 and V1; A72 as far as the test program itself runs there).

1. **Size.** 808 lines added, 222 removed: 470 only for arm64, 212 of amd64 code that moved to files of its own, 126 in shared code. The amd64 build from the same source
   behaves as before: of the 50 checks of the part `evil` 46 pass, 3 fail in the unmodified base too, 1 was a false alarm of the test (below); snapshots and capabilities all pass.
2. **Rights.** It works as user 1000 without capabilities under a container's seccomp profile (521 rules, *simulated*: our own launcher, not Docker).
3. **4 KiB pages only.** On hosts with 16 or 64 KiB pages the engine refuses with a clear message. That rules out Asahi Linux on Apple hardware itself, but not
   Linux VMs on Apple laptops with a 4 KiB kernel. Cloud images are mostly 4 KiB, but RHEL-like 64 KiB kernels exist.
4. **The second wall is much simpler than on amd64**: one kind of word, one pass over a page, one word replaced by one word. It is built into a copy of the engine with 46 lines and runs
   Python and git. Two holes are left open on purpose, see below.
5. **Largest remaining risk: only real hardware shows weak memory order and a stale instruction cache.** The argument on paper and a checker say it is right.
   `mote/arch/arm64/real.sh` asks a real machine, in an *estimated* 20 to 30 minutes, without installing anything.

**Recommendation:** split the two files now (list under "For the base"), so that both processors stay in one code base, and run `real.sh` on one Graviton and one Apple VM
before more is built on it.

## What in the engine is tied to amd64

| what | arm64 | lines |
|---|---|--:|
| registers, signal frame, floating point | 31 registers, sp, pc, pstate; vectors and SVE in records behind each other in the frame, copied up to 512 bits of SVE; a pstate that asks for more than a program may have is refused | 220 in `cpu/src/arm64.rs` |
| stub in the worker: entry, calls, return | `svc` is 4 bytes (2 on amd64), other call numbers | 60 in `cpu/stub/arm64.h` |
| thread pointer | `tpidr_el0` is not in the signal frame: the handler saves and restores it. No fs and gs, so no `arch_prctl` | in the above |
| **restart codes** | see below: the one real surprise | in the above |
| guest's signal frames, auxiliary vector, call numbers, `stat`, `epoll_event`, four `O_` flags | as Linux has them on arm64; our kernel already used the numbers that arm64 uses | 159 in `kernel/src/arm64.rs`, 12 in shared code |
| vDSO | clock from `cntvct_el0`; the return from a signal handler lies there too | 31 |
| address space | guest below 2^38, stub at 0x50_0000_0000, so that hosts with 39-bit addresses work | constants |
| page size | about 186 lines in the four crates mention 4096 or a shift by 12 (*counted by pattern*). Larger pages mean another constant and larger snapshots; not built | 0 |
| instruction cache | nothing on amd64; here each page is made clean before it becomes code | 40, included above |
| pointer authentication | keys belong to a process, but our machines move between processes: signing is switched off | 1 call, included above |
| branch protection (BTI) | not offered to guests. A page mapped without the BTI flag takes any jump, so programs built with it run | 0 |

**Restart codes.** If seccomp stops a call and the first argument looks like the host's internal codes (-512, -513, -514, -516), the host "restarts" the call: it changes
x0 and moves the program counter before our handler sees them. On amd64 the result and the first argument are two registers; on arm64 both are x0. So `kill(-512, ...)`, a process group,
reached our kernel as another call. The filter now passes on which code it was in `si_errno`, and the handler repairs both. The check fails without the repair.

**Pointer authentication.** Test: a program 200 calls deep with signed return addresses is stored to a file and goes on in another process. With signing off: right. With the keys left on
(the control): killed by an illegal instruction. The price: guests lose this protection. Keeping it would need the host to give us the keys (`PTRACE_GETREGSET`), or one key set for all.

**Instruction cache.** Emulation cannot show a missing cleaning. Instead `icheck.py` notes a hash of each frame when it is made clean and compares at each mapping as code:
0 differences in more than 60,000 mapped pages, and found at once when frames are cleaned only the first time, which is what the host does by itself. Such a check has no idea of time, so the order of
`dc`, `dsb`, `ic`, `dsb` is *argued* from the Arm manual. The return from a signal makes the other processor fetch again.

## Weak memory order

Each word that two threads share, and why it is right (*argued*, unless a checker is named):

| shared | why it holds on arm64 |
|---|---|
| command page and register page between kernel and worker | each handover is a system call on both sides (seccomp notification) and passes a lock of the host |
| "helper ready", "lanes sent" while a worker starts | plain volatile. Holds because the first use after it is a system call. **Should be release and acquire, 2 lines; not done** |
| pages of a snapshot: count of users, "only mine" | release when given up, acquire when the last one finds out; loom |
| turn to run, watchdog asleep or awake | both sides write, then read the other's word: sequentially consistent; loom |
| pool of memory that the guest fills | claim by exchange, given back with release; loom |
| lock of the kernel | loom |
| mappings taken away | the host's `munmap` ends only when no processor uses the old translation |
| clock for the guest | version, values, version again, with acquire loads |

**loom**: 10 models, the functions taken unchanged from the engine's source; the pool and the watchdog are models written by hand. 14 weakenings were planted and all found. One (`unique-relaxed`) was found only
after I made the model read once more: loom does not try every order, so "passes" is strong evidence and no proof.

**Emulation is not a stand-in**, in either direction. An amd64 host never shows most reorderings. And qemu 8.2 shows one that the architecture forbids: `stlr` then `ldar`, both threads read 0,
in 8 to 15 of 400,000 rounds; the same C code natively on amd64 0, with a full fence in qemu 0. Fixes for this are
[on qemu's list](https://ratatoskr.run/qemu-arm/2026/08/17443302/t). The watchdog relies on this order, so a lost wake-up in this qemu would not be our error. None was seen.
The compiler is a risk too: [LLVM 253694](https://github.com/llvm/llvm-project/issues/253694) reports, by its title, loads moved above a load-acquire on arm64. I could not open it and did not check our build for it.

## The second wall

Only `svc` with any number asks the host: `(word & 0xffe0001f) == 0xd4000001`, at an address divisible by 4.

* **Which words**: 1,280 exception words, 524,272 of 524,288 system words (one register) and 100,000 random words were run. 7 were calls, all of that form. `hvc`, `smc` and the debug words are undefined for programs, `brk` is a signal.
* **How often**: Debian 13, 738 MiB of executable segments: 1,886 in code, all of them real calls. 208 more are data in executable segments, on pages without code. Chromium: 15 in 237 MiB; its amd64 build
  has 1,867 byte patterns in 258 MiB (how many of those are real calls I did not count).
* **Rewriting**: `svc` becomes `brk` in place. No lengths to decode, nothing hidden in another instruction or across a page, no trampolines.
* **Rule**: a page with such a word is not executable until it is really executed; then the words are replaced. Writable and executable at once never happens.
* **Checked**: Python with children, git, fork, 34 checks and a program that writes code as a JIT does: no call reached us from an original `svc`, except through the two holes.

**The two holes**, each shown by a test: our own kernel writes into a page that already ran (`read()` into it), and a second, writable mapping of the same frame. Both come from executing the frame the guest owns.
Proposal, not built: execute a checked copy that nobody can write to. This also removes the known error that a page with code *and* such data reads back changed.

## Ideas that lost

* Pointer authentication left on: a stored machine dies in the next process (above). Saving the keys was not tried.
* Making the instruction cache clean by the host's own means (mapping again): it does so only at a page's first use.
* `mprotect` with BTI for guests: old programs have no landing marks and would die (*argued*).
* loom through `include!` of the source: not possible inside `impl`; a build script takes the functions out.

## Defects in the base, found on the way

Each with a patch or test, handed to the owner of the base. All three are on amd64 too.

1. **The watchdog can sleep through a wake-up.** With a planted pause of 5 ms, 14 of 100 rounds waited up to 1,020 ms; with the patch none, longest 21 ms. Without the pause 0 of 900. `base/watchdog.patch`
2. **The guest's clock can go back**: about 150 times in 130 million reads, by up to 1.1 ms; natively and with the patch never. `base/clock.patch`
3. **A test cries wolf**: `heir` reports "words of another guest" that are its own registers, 11 times in 5,634 runs; with the test corrected 0 in 5,634, and it still finds the planted leak. `base/marks.sh`

## What was not shown

* Anything about speed, real weak order, real caches. qemu does not refuse exclusive access to odd addresses either.
* "Snapshots and returns" while many calls are checked (`again`): on 1 CPU not finished in emulation; on 4 finished without a wrong word, but with fewer than the 2,000 steps the test asks for. On amd64 both pass.
* `greedy` (a guest that wants more processes than there are) fails as in the unmodified base.
* Until late my own rule for controls was wrong and counted "0 wrong" as found. I judged all controls again by their content: one, "old translations", had shown nothing; its new test finds 720 stale pages each time and none
  without the fault.
* One VM ended by itself during the last runs. Its console was lost, so I do not know why; the run was repeated.
* The 16 KiB and 64 KiB kernels were only asked for facts and for the refusal.

## The script for a real machine

`real.sh pack FILE` makes an archive of 40 MB with static programs; `real.sh run` on the machine, as an ordinary user, writes one text file and lists the findings. All parts were tried in emulation (`suite` with 5 of its 16 parts there, `bench` until the time limit).

| part | asks |
|---|---|
| facts | page size, address bits, cache type, SVE, pointer authentication, restart codes |
| order | how weak the processor is, and that our orderings hold; code changed through another mapping |
| costs | message to a worker and back on one and two CPUs, `svc` against `brk`, cleaning and scanning a page, mapping with other CPUs busy |
| guest, suite | the 34 checks, clock, instruction words; the base's checks with controls; `ROUNDS=3` for more, as weak order shows itself seldom |
| wall, icheck | the second wall; cleaning |
| bench | calls, memory, fork, Python: native, ours and ours with the wall, in turns |

Wanted: Neoverse N1, V1 or V2, an Ampere, and a VM on an Apple laptop. Decide on: a message and back above about 5 us, or any FAIL.

## For the base

Small, and useful without arm64: `cpu/src/amd64.rs` and `stub/amd64.h` for all that touches registers and call numbers; call numbers of mapping commands as constants from there; the four `O_` flags, the number of registers and the hardware capabilities
as values of the processor; the vDSO's build script per processor. All in `crates.patch`; without the arm64 files about 340 lines, of which 212 only move.
