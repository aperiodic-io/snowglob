# A: gVisor, LiteBox, Asterinas, Kata, unikernels/library OSes, runc

Marks: [V] read in the opened source, [I] inference. "Our fault" = the check `fp + len <= SIZE` on a word the guest's process writes, which wrapped in the release build.

---

GitHub links to commits and advisories: the commits were read in clones by `git show` (same hash), advisories through osv.dev or cveawg.mitre.org. The github.com web pages themselves were not reachable from here (403), so the links are built from the hash or taken from the record, not opened.

# 1. gVisor

Code read at commit `88a10c9fe5aa` (23 Dec 2026), https://github.com/google/gvisor (now also github.com/gvisor/gvisor). `path:line` below is at this commit. Commit links have the form https://github.com/google/gvisor/commit/HASH.
Read from a local clone of the repository: all code, commit messages, blog sources in `website/blog/`. Fetched over HTTPS: the Xint article, Corgea's summary, CVE JSON records.

## 1.1 Threat model

* [V] Application is hostile; the Sentry is assumed to fall too. SECURITY.md calls gVisor a "two-layer sandbox": Sentry, then seccomp, pivot_root, namespaces. "A gVisor Sentry exploit is a notable bug, but by itself insufficient to escape". https://github.com/google/gvisor/blob/master/SECURITY.md
* [V] SECURITY.md has a table: 7 attacker levels (`Remote`, `SandboxUser`, `SandboxRoot`, `SandboxImage`, `SandboxSpec`, `RuntimeFlags`, `HostRoot`) by 10 impact classes (`Escape`, `HostLeak`, `Exfil`, `Lateral`, `HostDoS`, `PeerDoS`; in one sandbox: `InternalEsc`, `InternalRead`, `SelfDoS`, `Integrity`), each cell says CVE or not, plus worked examples. Crash of one's own sandbox: no CVE. Crash of a neighbour, or of a sandbox by remote packets: CVE.
* [V] Systrap's shared memory: "This is OK because as a rule we do not trust this data; if any funny business is going on the sentry simply kills the subprocess." `pkg/sentry/platform/systrap/sysmsg/sysmsg.go:226` ff.
* [V] Out of scope: hardware side channels (left to host and platform), resource exhaustion (left to cgroups). `g3doc/architecture_guide/security.md`.

## 1.2 Practices

### Shared memory between stub and Sentry (closest to us)
1. [V] **One door to shared memory.** `sharedContext` wraps the raw `*sysmsg.ThreadContext`; the comment demands a getter/setter for every access, because there is "no (trusted) synchronization" and because values may need validation. `systrap/shared_context.go:35-58`. It is a convention, not enforced: `switchToApp` still touches `ctx.shared.Regs` directly. [I] In Rust this can be a type with no `&T`, only `read_once() -> Untrusted<T>`.
2. [V] **Copy once, then work on the copy.** Registers, siginfo are copied into Sentry memory before being interpreted (`regs.PtraceRegs = ctx.shared.Regs`, `systrap/subprocess.go`, `switchToApp`). The thread id is an atomic load into a local and then a map lookup, never an index (`shared_context.go`, `interruptStub`).
3. [V] **Unknown value = kill the subprocess, not the Sentry.** `corruptedSharedMemoryErr` (`systrap/systrap.go:450`) returns EPERM and ends that address space. Unknown context state and full queue go there. Clock values that run backwards are clamped to 0 with a log "likely memory tampering detected" (`getAckedTimeDiff`, `getStateChangedTimeDiff`).
4. [V] **Request page read-only for the guest, answer page writable.** `syscallSentryMessage` is mapped PROT_READ in the stub, `syscallStubMessage` read-write; because the answer is forgeable, the channel may only be used when a call "never fails" or "has to return only one know value" (`systrap/syscall_thread.go:85-97`). [I] That is a written rule on what a forgeable answer may be used for. The 2026 escape (below) happened where the rule was not kept in the ptrace path (clone's PID, seccomp's fd).
5. [V] **Counters start just below the wrap.** The queue's indices start at `^uint32(0) - maxContextQueueEntries*4`: "Allow tests to trigger overflows of start and end" (`systrap/context_queue.go:123`). Every run crosses the 32-bit wrap within a few hundred operations. Cost: none. Works in production too, not only in tests.
6. [V] **Layout checks between C, assembler and Go.** `structs.HostLayout` on shared structs, `LINT.IfChange/ThenChange` pairs, tests `TestContextQueueLayout`, `TestSpinningQueueLayout`, `tools/checkconst` (analyzer that compares `+checkoffset/+checksize/+checkalign` constants with the real type), and since Nov 2026 offsets generated from the linked stub ELF (commits 617f38be6, bb2435550).
7. [V] **Seals.** Stub mappings are `mseal()`ed so that they can't be changed or mapped over (90f75e236, May 2025); the table with the trampolines for patched system calls is sealed against munmap/mprotect/mremap/madvise by the application inside the Sentry's own mm code (c89b5d137, Oct 2026); it is copied eagerly at fork because a fault in the middle of the trampoline corrupted state (8907f2cea).
8. [V] **Patching of system calls** (a call becomes a jump, like our in-process answers) can be switched off by flag (f585db6bb), is off under ptrace (62cb91e84).

### Filters
9. [V] **The stub has a real argument-level filter, tightened after the escape.** `systrap/stubfilter/stubfilter.go` (a4b995776, 4 Dec 2026): every call is bound to a RIP range (init code or signal code), clone has exactly two permitted argument sets with all other arguments 0, futex only WAKE/WAIT on addresses above the stub, mmap split into guest range (`SumAtMost(addr,len) <= max user address`) and stub range (never executable), rt_sigreturn from exactly one address, `seccomp()` only with the two known program addresses. Default action TRAP.
   Published cost (gVisor's own figures in the commit): x86 map/unmap +1.5 %, `runsc do /bin/true` +80 us; arm64 page fault +3.4 %, map/unmap up to +5.0 %, start +120 us.
10. [V] Follow-ups in the same weeks: stubs drop all capabilities (e254007c7, about 4 us once), stubs non-dumpable (208b225ea), `arch_prctl` gone from the filter where the CPU has FSGSBASE (fbe12179c), unused arguments of injected calls are set to 0 so that the filter can demand 0 (3e9bbb3cc), **filter hits are loud** instead of being taken for something else (3ea206653).
11. [V] **Sentry's own filter**: `runsc/boot/filter/config/config_main.go`; about 80 distinct calls appear in that file over all modes (my count), most with argument rules; four levels of host file access (none ... read-write) chosen per container, and opening with write from a directory fd is never allowed (`config_test.go:331-381`, a table of calls with the lowest level at which each may pass, `never` for forbidden). The 2019 article gave 53 calls without network plus 15 with (`website/blog/2019-11-18-security-basics.md`).
12. [V] **Differential fuzzing of the filter compiler.** `runsc/boot/filter/filter_fuzz_test.go` + `test/secfuzz`: the optimised and the unoptimised BPF program must give the same verdict; the static corpus must reach **full instruction coverage** of the optimised program or the test fails. So the fuzzer can't silently miss a branch.
13. [V] **A test of the final posture from outside.** `pkg/test/sandboxposture/sandboxposture.go`, tests in `test/root/sandboxposture_test.go`, `runsc/cmd/bootposture_test.go` (July 2026, 1f84961fe): starts a real sandbox, reads /proc of the running Sentry: capabilities, no_new_privs, seccomp mode of **every thread**, namespaces, root, uid maps, list of open fds, limits, device cgroup, core tags, children; compares with an exact expectation per configuration. Reason in the commit: "assert that future startup optimizations do not regress gVisor's security".

### Memory and code rules
14. [V] No cgo; `unsafe` only in files ending `_unsafe.go`; nothing in the core may import outside packages freely (`g3doc/architecture_guide/security.md`, "Principles"). `nogo.yaml:198-220` keeps the list of about 20 files in which `unsafeptr` findings are accepted. AGENTS.md/CONTRIBUTING.md repeat it for contributors.
15. [V] **Overflow-aware address type.** `hostarch.Addr.AddLength(len) (end, ok)`, `ToRange`, `RoundUp() (Addr, bool)`: the sum can't be had without the `ok` (`pkg/hostarch/addr.go:34,100`). [I] The Go linter for unused results doesn't force the test of `ok`, `_` is possible, but it is visible in review.
16. [V] `pkg/safecopy`: copies from memory that may fault or be truncated run in assembler ranges with a SIGSEGV/SIGBUS handler, returned as typed errors (`SegvError`, `BusError`). `pkg/safemem.Block` marks memory needing safecopy, so the raw pointer can't be taken without an unsafe file.
17. [V] `tools/nogo`: about 30 vet analyzers + staticcheck run at build for every package, with own ones: `checklocks` (fields annotated `+checklocks:mu`, `+checkatomic`; tool can be used alone by `go vet`), `checkescape` (no heap/stack split in signal and KVM paths, verified on the compiled object), `checkconst`, `checkaligned`, `checklinkname`, `checkimports`.
18. [V] FPU state from the guest is sanitised before it is loaded: MXCSR reserved bits, XSTATE_BV/XCOMP_BV (`pkg/sentry/arch/fpu/fpu_amd64.go:292-341`).

### Process
19. [V] Fuzzing with syzkaller, public dashboard https://syzkaller.appspot.com/gvisor, instructions `images/syzkaller/README.md`; race-detector builds of the Sentry in CI (`Makefile:253`, `.buildkite/pipeline.yaml:146`).
20. [V] `REVIEW.md` (2026) is written for reviewers incl. AI agents: risk tiers; High = filters, platform, directfs, unsafe, state wire format: 5 parallel passes, one of them unanchored; security checklist "Check untrusted lengths, offsets, and `PageRoundUp` before arithmetic or allocation", "no new `panic(...)` reachable by untrusted syscalls"; **Gate 4: revert the production hunk and see the new test fail**, otherwise blocking.
21. [V] Policy of 21 Dec 2026: embargo only for what gets a CVE, fixed in a private fork; everything else fixed in public; a distributor list with entry conditions (804a32151, `SECURITY.md`, `g3doc/security_distributors.md`).
22. [V] A public track record of 112 external vulnerabilities, each with "exploitable under gVisor?" (5 yes), `website/_data/cve-track-record.yml`. Does not list the December 2026 chain.

## 1.3 What went wrong

**F1. The four-bug escape, published 8 Dec 2026 (no CVE).** Source: Xint, https://xint.io/blog/4-vulnerabilities-that-enabled-a-gvisor-escape. Found 24 Oct, reported 3 Nov, fixed 10-30 Nov 2026, found with an AI-assisted tool. Affected by their statement: release-20261019.0 to 20261109.0, default configuration, attacker controls only the image. The result was root on the host. [V all]
  * *Bug 1, mapping outlives the frame.* If making a signal thread failed after its stack had been mapped writable into the stub, the error path returned the frames and the stack number to the pool, but the mapping stayed in the stub. The frames were later handed out as the request page of the injected host calls, which the guest could now write. Class: use after free of shared memory over an error path. Fix a8d96b1fe (#18072): if the mapping *may* exist (even if mmap reported an error, since the report may be lost), the frames and the number are never reused, and still count against the limit; same if munmap in the stub fails. No measurable cost (gVisor).
  * *Bug 2, answer from the hostile process believed.* The Sentry injects `clone()` into a stub and took RAX as the PID. The attacker had installed his own seccomp filter in the stub, with RET_TRAP on clone; the call did not run, RAX still held 56, the number of the call, and the Sentry took process 56 for its new stub. Class: trusting a return value from a process that the guest controls; and "the call was refused" looked like "success". Fix cb902bf40 (#18073): PID comes from the kernel (`PTRACE_O_TRACEFORK` event), no event = error. +5 system calls, +15.2 us per new stub process (gVisor, n2-standard-16).
  * *Bug 3, two owners of one descriptor.* The same trick with `seccomp()`: RAX = 317, taken as the number of the listener descriptor, by two objects. Both closed it; the second close hit an unrelated DirectFS descriptor that had got number 317. Class: double close / number reuse. Fix 0838783b9 (#17910, probe: SECCOMP_IOCTL_NOTIF_SEND must give ENOENT) and f701c9290 (#18074: global table of owned listener fds, check and close under one lock).
  * *Bug 4, open first, check later.* DirectFS opened the file O_RDWR, then looked with fstat whether it was a block device and closed it. In between, the attacker mapped it from another process (the stub shares the descriptor table: `CLONE_FILES`), and a mapping survives the close. Fix deb6b3ea1 (#15597): reopen the pinned O_PATH descriptor through /proc/self/fd. Xint says that this fix can be bypassed and that the new report was still open on 8 Dec.
  * Later hardening, not needed for the fix but each breaks the chain: strict argument filter for the stub (a4b995776), capabilities dropped (e254007c7), non-dumpable (208b225ea), device cgroup (#16485, per Xint).
  * [I] Two layers fell because they shared something: stub and Sentry share the descriptor table, and the Sentry's own filter let it open devices.

**F2. TOCTOU on ThreadID in shared memory**, 2a2230087, 12 Apr 2026, https://github.com/google/gvisor/commit/2a22300877d552c8e2e228e6ad919e5eda34cb11. `NotifyInterrupt` read the word twice: once to compare it with "invalid", again for the lookup. Effect: guest kills its own address space or makes the Sentry panic. Fix: one load into a local. Found by an outside contributor's reading (hardening series). [V] Follow-up: 80bb74169 (1 Sep 2026), an ordering window in setting the same word became deadly after another change (#14531) punished the state by death. [V] The class of "two sound parts make a hole".

**F3. Exactly our fault: lisafs PRead, 85d922c54, 15 Oct 2026**, https://github.com/google/gvisor/commit/85d922c5481c72dbea52fdd4ee581e6e306cdb08. `respMetaSize + req.Count` in uint32; Count >= 0xFFFFFFF8 wrapped, passed the check against maxMessageSize, and the slice expression panicked. Go's bounds check turned a would-be out-of-bounds access into a crash. Fix: sum in uint64. [V]
   Siblings [V]: nvproxy b8ac9e343 (14 Jul 2026): `numEntries*4 > MAX` wrapped in uint64; fixed by **dividing the constant instead of multiplying the input**. VFIO 825f5eea5 (11 Sep 2026): `size + count` in uint32 *and* the header fetched twice from user memory; fixed by `argsz - header < count` in uint64, and by copying only the data part and putting the validated header in from the local copy. An earlier fix of the same ioctl (d2d6f9c41, June) had repaired only the double fetch. mremap 730f514c4 (24 Aug 2026): offset + new size when growing in place. So the class came back at least four times in 2026 in a code base with an overflow-aware address type: the type covered addresses, not lengths in messages.

**F4. CVE-2026-96812**, 25 Sep 2026, https://cveawg.mitre.org/api/cve/CVE-2026-96812, fix 573a9e73cf84. A character device node in the image was opened by the gofer on the host; with /dev/cuse the guest could register a host device and reach root. Class: image data (a device number) becomes an action on the host. Fix: device nodes go to the Sentry's own drivers by default. Finder per CVE record: Anthropic (using Claude). [V]

**F5. CVE-2026-95702**, 9 Oct 2026, https://cveawg.mitre.org/api/cve/CVE-2026-95702, fixes 90bc4fc36fe4, 25c75149bc0e, e4efb89c787e. Reference count of a partly unmounted mount dropped the mount point instead of the parent; overlay freed its MemoryFile twice; the freed frames were in use elsewhere: code execution in the Sentry, still inside its seccomp and namespaces. Class: double free of *guest frames* in a memory-safe language. One of the three fixes is a panic when a count that is already <= 0 is increased. Finder: Mikhail Sosonkin, OpenAI. [V]

**F6. CVE-2018-19333**, https://justi.cz/security/2018/11/14/gvisor-lpe.html. `shmctl(IPC_RMID)` twice dropped the reference twice; frames of a segment still mapped went to other processes. "Mapped-after-free". Same class as F5 and bug 1, eight years earlier. [V]

**F7. CVE-2018-16359**, https://cveawg.mitre.org/api/cve/CVE-2018-16359. The Sentry's seccomp list permitted `renameat`: files on the host could be renamed. Class: filter too wide. Reported by Project Zero (issue 1632, link in the record; I did not open it). [V]

**F8. CVE-2024-10026 / CVE-2024-10603**, 30 Jan 2025. Weak hash, short secrets and predictable numbers in netstack (IP ids, ports) let a remote party identify the machine or predict ports. In April 2026 305818798 replaced `math/rand` in 5 more places: stack ASLR, layout of the stub, trampoline table, netlink ports, abstract sockets. Lesson: after a fix, search for the class everywhere. [V]

**F9. Wrong registers after an interrupt**, 7ce444ae0, 8 Nov 2026. Two paths handed a context back without loading its FPU state but recorded "this thread has the state". Next time the thread ran the context with **another context's FPU registers**. Class: a cached fact ("who ran last") not cleared on every path. Seen as malloc corruption after a checkpoint. [V] [I] It is also a leak between processes of one sandbox.

**F10. Off by one in the trampoline's page check**, a9d0d8900, 3 Dec 2026: `(addr+size)/PAGE` instead of `(addr+size-1)`, and only one skip instead of a loop. Now a function with a unit test over the whole table. [V]

**Further, in short** [V, cveawg records]: CVE-2023-7258 (15 May 2024): mount-point reference count bug, panic, fix 6a112c60a257. CVE-2025-2713 (28 Mar 2025): wrong file permissions, program ran with root-like rights until its first fork, fix 586c38d70081. 1759348ab (22 Oct 2026): the client now checks that the number of inodes in a Walk answer fits the names asked for, otherwise EIO; answers are input too.

## 1.4 Questions for a design like ours

* F1.1: On every error path after a shared frame *may* have been mapped into the guest's process: is the frame withheld from reuse until the unmap is confirmed by something the guest can't forge (or the process is dead and reaped)? Does the quota still count it?
* F1.2: Which values do we take from registers or memory of the guest's process as the *result* of a call we made it do (mmap address, fd number, pid)? For each: can the guest prevent the call and choose the value? Can the guest install its own seccomp filter in the process? What does our code see if a RET_TRAP/RET_ERRNO/RET_KILL hits an injected call?
* F1.3: Does every descriptor number have exactly one owner in the type system (`OwnedFd`), and is a number that came from outside checked for its *kind* and for "already owned" before it becomes one?
* F1.4: Does the guest's process share the descriptor table (CLONE_FILES) with anything that opens host files? Is there any "open, then check, then close"? Can O_PATH + fstat + reopen by /proc/self/fd replace it?
* F2: Does any word in a control page get loaded more than once per decision? What does a value that changes between two loads do?
* F3: Which sums or products contain a number from the guest, a message, an image or a saved file, and in which width? Is there one that isn't `checked_`?
* F4: Which data in an image (device numbers, symlinks, xattrs, setuid) ever reach a host call?
* F5/F6: Can a frame of the memfd have two owners, or none, after umount, shm removal, exec, fork, cancel? Is a decrement below 0 / an increment from 0 fatal (for one tenant) in release builds?
* F9: For each fact cached in a gift ("same thread as before", "nothing changed"): is it cleared on *every* path that hands back the context, incl. signal, interrupt, checkpoint?
* F2 follow-up: If we kill on a "can't happen" state, can a legal race produce that state for a moment?

## 1.5 What would have caught our wrap-around

* Language: Go slices panic, so gVisor's twin (F3) was a crash, not an escape. For us: `overflow-checks = true` in the release profile gives the same. Cost to be measured here.
* `AddLength -> (end, ok)`: yes if the word had been in such a type. Cost about one compare.
* Rule "divide the constant, subtract from the bound" (`len <= SIZE && fp <= SIZE - len`): yes, free.
* Counters starting just below the wrap (practice 5): catches wraps in *our* counters, not in a hostile word. The analogue: a fuzzer dictionary with 0, SIZE-1, SIZE, MAX-len .. MAX. Free. A uniform 64-bit random word hits a window of a few hundred bytes with probability about 2^-55, so 5 million rounds are nothing. [I]
* secfuzz's demand of full coverage: only if the "accepted" side of each compare is split by operand; branch coverage alone would have been satisfied.
* Reviewer's checklist (integer overflow on untrusted lengths): yes, if done. F2 and F3 seem to have been found by reading, by contributors from outside [I].
* The strict filter and the posture test: no, they limit the damage.

## 1.6 Licence
Apache-2.0. Reusable alone: `tools/checklocks` (Go only), `test/secfuzz` idea, `sandboxposture.go` as a list of what to look at, the `stubfilter.go` rules as a template for our worker filter.

---
# 2. Asterinas (framekernel, OSTD)

Code read at `2a18de486f6d` (23 Dec 2026), https://github.com/asterinas/asterinas. The soundness chapter is `book/src/ostd/soundness/` (published at https://asterinas.github.io/book/). Verification: https://github.com/asterinas/vostd at `bc8c9561f2bd`. Paper: https://arxiv.org/abs/2506.03876 (USENIX ATC 2025).

## 2.1 Threat model
[V] "No sequence of calls to OSTD's safe public API — combined with any behavior from user-space programs and peripheral devices — from a client in safe Rust can trigger undefined behaviors (UBs)." (`what-soundness-means.md`). Not trusted: the safe kernel above, injected scheduler and allocators, user programs, devices. Trusted: rustc/core/alloc, OSTD, firmware, CPU. [I] So logic errors (a wrong permission decision) are not covered by the promise.

## 2.2 Practices
1. [V] `unsafe` only in OSTD; every crate under `kernel/` has `#![deny(unsafe_code)]`; what needs unsafe has to become a safe API below. Share of the trusted base 14.0 % of the code, against 43.8 % Tock, 62.4 % Theseus, 66.1 % RedLeaf (paper's own figures).
2. [V] **Typed and untyped frames.** A frame either holds Rust objects or is "untyped"; only untyped frames can be mapped into user space (`CursorMut::map` takes a `UFrame`), and their content is never reached by a Rust reference, only by `VmReader`/`VmWriter` with volatile copies of plain data. The compiler rejects the mix. `safe-memory-management.md`, `safe-user-kernel-interactions.md`. [I] That is exactly the rule our memfd frames and control pages need: a type for "shared with the guest" from which no `&T` or `&[u8]` can be made.
3. [V] **Injected policy may lie.** The frame allocator is outside the trusted base; `Frame::from_unused(paddr)` checks by compare-exchange on per-frame metadata that the frame is really unused. Same for scheduler (`switched_to_cpu` flag) and slab. Cost of this check: 6.7 % on "allocate frame" alone, all others below 3 % (paper, Table 8). [I] For us: a word of state per frame of the memfd that refuses double allocation, whatever the allocator above says.
4. [V] A frame count has the states UNUSED, 0 = busy, 1..MAX; increase past MAX aborts; frames unmapped from a user are not freed until every CPU has acknowledged the TLB flush. [I] Our parallel: not until the guest's process has confirmed the unmap, see gVisor F1.
5. [V] **KernMiri**: Miri + 1,200 lines simulating physical memory and page tables; runs OSTD's unit tests; 134 tests in the `mm` module cover all unsafe code and over 90 % of the lines; about 25 times slower than native. It found, among others, a data race between `from_unused` and `drop` on frame metadata, and a const/mut pointer mistake (paper section 6.3). The word "miri" occurs in none of the main repository's workflow, Makefile, toml or md files, so I can't confirm that it still runs.
6. [V] **Verus**: page tables and frame handles; status Feb 2025: 11 of 14 targets, about 6K lines of specification and 2K of proof for 2K lines of code; found a race that could free a page-table node early. https://asterinas.github.io/2025/02/13/towards-practical-formal-verification-for-a-general-purpose-os-in-rust.html . The vostd README says that verification surfaced "undefined behavior, deadlocks, arithmetic overflows, and reachable panics"; the list is its issue #645 (not reachable for me). The proofs run in CI but on a copy of older versions (its README: most components v0.16.0, some v0.19.0): **the proof is not of the running code**. [V]
7. [V] Rules with short names (`validate-at-boundaries`, `justify-unsafe-use`, `module-boundary-safety`: "An `unsafe` block's soundness spans all code touching the same private state; minimize that module.") that a reviewer or an assistant can cite. `book/src/to-contribute/coding-guidelines/for-security/`.
8. [V] Compile-time size assertions with the reason next to them (`const_assert!(size_of::<TrapFrame>().is_multiple_of(16))`, f4e29d67).

## 2.3 What went wrong
* **A1. `va < node_start + node_size` wrapped in the page-table cursor**, 9ed6b760, 8 Apr 2026: near the end of the address space the sum overflowed. Fix `va - node_start < node_size`. https://github.com/asterinas/asterinas/commit/9ed6b760b73aadf07e446c6c2e06c4d039e44e9f [V]
* **A2. `end = va + size; assert!(end <= barrier)` in `Cursor::map`** (f19211b8) **and `va + len` in `find_next_impl`** (88975690), 20 Jul 2026. **Our fault to the letter, in the trusted base of a project whose subject is soundness**, a check that a wrap makes pass. Fix: `size <= barrier.end - va`; in `find_next_impl` with the assertion `va <= end` before it and a should-panic test whose length makes the sum exactly 0. The first fix (April) didn't lead to a search for siblings until July. [V] That the verification found them isn't in the commits; the README's "arithmetic overflows" suggests it. [I]
* **A3. The class came back nine more times** in the log since mid 2024, now in the kernel above: 0a8ad697, 9589b332, e1840946, 6fcad6ce, 9753d796, 1a5bf7b0, bb3f21b4, 26ac77c3, 6e260e90 (memory calls twice, page align, fault-around, futex address, sigaltstack, futex wake, fcntl, mremap offset). The release profile has **no** `overflow-checks = true` (`Cargo.toml`, `[profile.release]`). [V] The bounds helpers `VmIo::read/write` do use `checked_add` (`ostd/src/mm/io/util.rs:79-139`), but the constructors check only by `debug_assert!` (`ostd/src/mm/io/mod.rs:398,668`; those are `unsafe fn` with a contract).
* **A4. Unsound safe API**: 266eb2e8 (21 Oct 2026): a `repr(u32)` enum for values that come from outside, zero-initialised although 0 is no variant. Fix: a transparent struct around u32 with constants. 086a80c0: safe TLS methods of `Task` removed as unsound. [V]
* **A5. Outside audit by CertiK**, report dated 2025-01-28 in https://github.com/asterinas/slides : 38 findings, 2 critical (page-table locks released in the wrong order by the default `drop`; `transmute` between slices of different element size, which keeps the element count), both fixed. [V] Class of the second: a length whose unit changed.

## 2.4 Questions for us
* Is there any `&`, `&mut`, slice or enum over memory that the guest can write? (A Rust enum over a shared word is undefined behaviour as soon as the guest writes a value without a variant.)
* When we fixed one `a + b <= C`, did we search for all others in the same week, by a tool rather than by eye?
* Does each frame carry its own state which refuses a second owner even if the allocator is wrong?
* Which checks are `debug_assert!` and so gone in release?
* If we prove something: does the build ship the proven text, or a copy of it?

## 2.5 Our fault
Verus: yes, it raises every unproven addition; "overflow" is the first thing it reports on imported code (blog). Cost: about 4 lines of spec/proof per line of code. [V for the ratio, I for the conclusion] Miri: only if a test passes a value near the limit; debug build would then panic anyway. Typed/untyped frames: no, but the volatile single read removes the sibling fault.

## 2.6 Licence
MPL-2.0 (`LICENSE-MPL`): file-level copyleft; copying `ostd` files keeps those files under MPL. vostd: see its repository.

---

# 3. Microsoft LiteBox

Code read at `ddd6de05c1ad` (22 Dec 2026), https://github.com/microsoft/litebox. MIT. README: "actively evolving", no stable release.

1. Threat model: [V] no written one in the repository; README: "drastically cuts down the interface to the host, thereby reducing attack surface". SECURITY.md is Microsoft's standard text.
2. Practices:
   * [V] A small `Platform` trait in the south, Linux/OP-TEE shims in the north; the same kernel runs in user mode, in a VM, on SEV-SNP.
   * [V] Filter for the host process with seccompiler: 30 to 34 calls, but nearly all without argument rules: `mmap`, `mprotect`, `clone3`, `open` read-only are free (`litebox_platform_linux_userland/src/lib.rs:321-406`). Installed on all threads (TSYNC). Trap in debug builds, silent EINVAL in release. [I] Far wider than gVisor's, whose rules are exact in arguments and instruction address.
   * [V] `UserPtr<T>`: an address-only type, !Send, access only by copying methods which return Option (`litebox/src/user_pointers.rs`). Clean pattern for guest addresses.
   * [V] Rewriting of `syscall` instructions into jumps; its own doc says it "is not 100% foolproof, and should not be considered a security boundary", JIT code isn't covered (`litebox_syscall_rewriter/src/lib.rs`). [I] We should say the same of in-process answers: a shortcut, never the wall.
   * [V] **Ratchet tests**: `dev_tests/src/ratchet.rs` counts `transmute`, globals and similar per crate and fails when a number changes, so it can only go down on purpose. Cheap, an ordinary test (it counts lines by text).
   * [V] clippy pedantic for the workspace; rule that each `unsafe` has a safety comment.
3. What went wrong: nothing found in the repository; I did not search advisories outside it.
4. Question: which counts do we want to ratchet? (`unsafe`, raw reads of shared words, `as` casts, unchecked `+` in modules that read guest data.)
5. Our fault: a ratchet on unchecked arithmetic in the modules for shared pages, or clippy's `arithmetic_side_effects` there, would have flagged it. [I]

---
# 4. Kata Containers

Code read at `6a7401625c8f` (24 Dec 2026), https://github.com/kata-containers/kata-containers. Apache-2.0.

## 4.1 Threat model
[V] `docs/threat-model/threat-model.md`: "Kata seeks to prevent an untrusted container workload or user of that container workload to gain control of, obtain information from, or tamper with the host infrastructure." The document goes through each device and names its backend process. [I] That table (channel, who parses it, with whose rights) is worth copying: ours has rows for control pages, frames, gifts, files, network, API. SECURITY.md: only the newest monthly release gets fixes; acknowledgement within 14 days, triage within 30. [V]

## 4.2 Practices
1. [V] Checks of guest memory take **the whole range**, not the start: `get_slice(addr, len)` in place of `get_host_address(addr)` (since K1). Rule: the function that turns a guest number into a host pointer has a length parameter; the one without doesn't exist.
2. [V] A policy (OPA/Rego) inside the guest filters every call of the agent's API; a missing answer counts as "no". But the policy is compiled in only by `AGENT_POLICY=yes` and the default file allows everything (`docs/how-to/how-to-use-the-kata-agent-policy.md`).
3. [V] A crate of its own for paths, `src/libs/safe-path`, written with reference to the symlink races of runc (CVE-2021-30465).
4. No published cost figures found for these.

## 4.3 What went wrong
* **K1. CVE-2026-93417**, 17 Dec 2026, https://cveawg.mitre.org/api/cve/CVE-2026-93417 . Dragonball's virtio-blk translated the guest address of a buffer but never checked address + length against guest memory; io_uring then read and wrote the root process of the host. Guest root to host root, **in Rust**, since 3.0.0. Fix a957054d (7 Jul 2026): `get_slice`. **The same fault in vsock and balloon was fixed only on 9 Oct** (3be4b403), and on 16 Oct (40269fe6) a third one: each descriptor of a request was checked from the same start sector instead of the sum, with unchecked arithmetic. The third fix brought a table test with exact ends and values near u64::MAX. The first fix comes from outside the project (Datadog address in the commit). [V] https://github.com/kata-containers/kata-containers/commit/a957054dd387bdf880abe7be90934db2a1fce60f
* **K2. CVE-2026-47243**, 27 May 2026, GHSA-2gv2-cffp-j227 (read through https://api.osv.dev/v1/vulns/GHSA-2gv2-cffp-j227). The Rust runtime started `virtiofsd` as root with `--sandbox none --seccomp none`; a guest that speaks raw FUSE could create a symlink with an **absolute path as its name**, hence in the host's `/etc/cron.d`. The well-behaved guest kernel would never have sent it. Fix 555b7738 (12 May 2026) dropped the two arguments, "align virtiofsd args on runtime-go". Two classes: the server relied on its client's checks; and the second implementation of the same thing lacked the first one's protection. [V]
* **K3. CVE-2026-44210**, 26 May 2026, GHSA-rr59-xxvx-96qr. A pod annotation allowed by default was appended to the command line of virtiofsd without validation; `-o source=/` overrode the shared directory: the whole host. The name was on a list of allowed names, the value was never looked at. [V]
* **K4. CVE-2026-41326**, 4 May 2026, GHSA-q49m-57vm-c8cc. The policy checked the `path` of CopyFile, but not that mode + `data` could make it a symlink whose target is elsewhere; the next copy followed it. Class: a check looks at one field, the meaning depends on another. [V]
* **K5. CVE-2026-24834**, 19 Feb 2026, GHSA-wwj6-vghv-5p64. A "read-only" image was mapped MAP_PRIVATE into the guest and the guest wasn't told: containers could change the guest's root in memory. And **CVE-2020-2025** (https://cveawg.mitre.org/api/cve/CVE-2020-2025): guest changes were persisted into the image shared by *all later* machines. [V]
* **K6. CVE-2020-2024 and CVE-2020-2026** (cveawg records): host runtime resolved paths through a directory the guest could write to: unmount or mount anywhere on the host by a symlink. [V] Reported, like 2020-2023 and -2025, by Yuval Avrahami, Palo Alto Networks.

## 4.4 Questions for us
* K1: Is there any function from a guest address to a host pointer or frame that doesn't take the length? Does a request made of several pieces check the sum?
* K2: Do file requests hold when the guest's kernel side is hostile (absolute name, "..", "/", NUL, empty)? Do both engines and both kernel copies start their processes with the same confinement, and does a test compare them?
* K3: Which values from the API end in a command line, a path or a mount option?
* K4: For each check: does it look at all fields which change the meaning of the call?
* K5: Can a guest change a page of the prepared image, and who else maps that page? Test: write through every mapping, then start the next machine from the same template.

## 4.5 Our fault
`get_slice`-like API: yes, if it is the only way. Cost: one comparison more per translation. [I] K1 shows that Rust alone doesn't help when the pointer leaves the language (io_uring, mmap, an address handed to another process).

---

# 5. Unikernels and library OSes

## 5.1 Nabla and Solo5 (spt)
Nabla: https://nabla-containers.github.io/ . Solo5 read at `e8e5578` (23 Dec 2026), https://github.com/Solo5/solo5, ISC licence.
Threat model: [V] "Nabla containers only use 7 system calls; all others are blocked via a Linux seccomp policy"; they measure isolation by the number of kernel functions reached. Solo5's architecture document gives the goal "minimalist and correct"; no separate document of threats found.

1. [V] Filter with default **KILL** and each rule bound to **one descriptor number** (`tenders/spt/spt_core.c:151,324-354`).
2. [V] **The filter itself checks the bounds**: `pread64` only if fd == disk, length == block size, and offset <= capacity - block size (`tenders/spt/spt_module_block.c:154-168`). A subtraction of two numbers of the trusted side, so nothing can wrap, and the host kernel enforces it. [I] Model for our worker filter: where a limit is known at start (size of the memfd, address of the window), put it into the filter; then a fault in our kernel is no longer an escape.
3. [V] `HVT_CHECKED_GPA_P(gpa, size)`: the only way to a host pointer; checks `gpa >= size_of_memory`, then overflow-checked addition; on failure the machine ends, no error code is returned (`tenders/hvt/hvt.h:65-83`).
4. [V] Tests that must die: `test_wnox`, `test_xnow`, `test_xnor`, `test_rnox`, `test_zeropage`, `test_buggyelf`, `test_seccomp`; a small guest per forbidden thing. Cheap.
5. [V] hvt got a seccomp filter on Linux only on 27 May 2026 (56a9c17).

Went wrong:
* **S1. The checking macro itself was wrong**, 0927691, 6 Dec 2016: a home-made `add_overflow` had `>=` for `<=` in the branch for b < 1; noticed because a zero length was refused. [V] Lesson: take the standard function (`checked_add`), don't write the check.
* **S2. A pattern that holds only there.** `hvt_module_blk.c:50-83` keeps a pointer into guest memory and reads `wr->len` again for each step (limit, sum, address check, `pwrite`). [V] Harmless as long as the only guest CPU is stopped ("SMP is not supported" is a stated non-goal). [I] In our design other guest threads run on: the same code would be a hole. Borrowed code brings along its assumptions.

Question: which of our checks is sound only because "the guest is stopped", and does something prove that all its threads are?

## 5.2 Gramine (library OS whose host is hostile: our situation mirrored)
Read at `f706c0a36ffa` (1 Dec 2026), https://github.com/gramineproject/gramine. LGPL-3.0-or-later: read, don't copy.
1. [V] Every word from outside is read by `COPY_UNTRUSTED_VALUE` (one read into a local) or `sgx_copy_to_enclave(dst, max, src, n)`, which checks n <= max, source wholly outside, target wholly inside (`pal/src/host/linux-sgx/enclave_framework.c:200`).
2. [V] The range check starts with `if (addr > UINTPTR_MAX - size) return false;` (`enclave_framework.c:43,52`): **the wrap is refused before the sum is formed**.
3. [V] **The answer of a call is checked like an input**: `ocall_read` maps every errno which read can't give to -EPERM and refuses a count greater than asked (`enclave_ocalls.c:491-502`). The clock must not run backwards, otherwise the process ends (`enclave_ocalls.c:1796-1801`).
4. [V] Documentation says plainly what isn't a wall (`Documentation/manifest-syntax.rst:415`: a mode "which doesn't protect the host from the enclave").

Went wrong:
* **G1. CVE-2024-25371 / "SIGY"**, fix a390e33e (30 Nov 2023), paper https://arxiv.org/abs/2404.13998 . The host said "illegal instruction" by signal without one having happened; the handler believed it and ran the program's handler. 7 runtimes were vulnerable. Fix: compare the reported event with what the hardware itself recorded (EXITINFO). Found by the team and independently by ETH Zurich. [V: commit, paper, and https://cveawg.mitre.org/api/cve/CVE-2024-25371]

Questions: Do we take *what happened* (which signal, which call number, which address) from a word that the guest's process can write, or from the host kernel (notification, `siginfo` read by ourselves, ptrace)? Can the guest fake the SIGSYS entry by calling or signalling it itself, and is that then only a call it could have made anyway? Do we check the results of calls executed in its process (count <= asked, errno possible, address inside the window)?

## 5.3 X-Containers
https://www.csl.cornell.edu/~delimitrou/papers/2019.asplos.xcontainer.pdf (ASPLOS 2019). [V] Processes in one container "are mutually trusting, and additionally trust the X-LibOS"; the authors name the consequence themselves: "unsuitable for running some containers that still require process and kernel isolation". Calls are patched into function calls at run time by `lock cmpxchg`. [I] For us: if answers inside the process mean that a guest's processes can read or forge each other's kernel state, it must be written down as a property (uid separation inside the machine), not discovered.

## 5.4 Unikraft
https://unikraft.org/docs/concepts/security [V]: isolation is the hypervisor's; small image, plus a table with the state of each protection (stack protector, UBSan: in; PIE, KASAN: "under review" on that page). [I] An honest public table of what is there and what isn't is a cheap practice. NCC Group (February 2019), https://www.nccgroup.com/research-blog/assessing-unikernel-security/ [V]: Rumprun and IncludeOS had ASLR, W^X, stack canaries and heap checks "either completely absent or seriously flawed". Class: a new kernel forgets the ordinary protections. Question: in our workers and kernel, are ASLR, W^X, guard pages, RELRO present *as measured in the running process*?

**Our fault (5.1 to 5.4):** Solo5's and Gramine's check would have held; cost, one comparison.

---

# 6. runc: races over descriptors and paths

Repository read at `e1a1ad5b` (19 Dec 2026), Apache-2.0. Root cause of the whole family: **a privileged process acts inside a place that the guest controls, by name, while guest processes run.**

* **R1. CVE-2019-5736**, 11 Feb 2019, https://www.openwall.com/lists/oss-security/2019/02/11/2 . The container reached the host's runc binary through `/proc/self/exe` of the process that had entered it and overwrote it. AppArmor's and Fedora's default SELinux policy didn't stop it, user namespaces did. Fix: runc runs from a sealed copy of itself; today package `libcontainer/exeseal`. Found by Adam Iwaniuk and Borys Popławski. [V]
* **R2. CVE-2024-21626**, 31 Jan 2024, https://cveawg.mitre.org/api/cve/CVE-2024-21626 . A handle to `/sys/fs/cgroup` was open in the child during `chdir`; WORKDIR `/proc/self/fd/N` kept it alive although it was O_CLOEXEC. Fixes: after `chdir` check by `getcwd` that one is inside (8e1cd2f5), and close all unneeded descriptors before exec. The announcement says that closing all is "the only way to defend against it entirely" (https://www.openwall.com/lists/oss-security/2024/01/31/6). On main the same leak was hidden only because the number happened to be overwritten. [V]
* **R3. CVE-2025-31133**, 6 Nov 2025: to mask a file runc mounted the *container's* `/dev/null` over it; the container had replaced it by a symlink to `/proc/sys/kernel/core_pattern`. And if `/dev/null` was missing, ENOENT was ignored and **nothing was masked**. Fix: open, check device number on the descriptor, mount by descriptor; ENOENT accepted only for the target (8476df83, 1a30a8f3). [V]
* **R4. CVE-2025-52565**: the same with `/dev/pts/N` onto `/dev/console`. [V]
* **R5. CVE-2025-52881**: writes to `/proc/self/attr/...` were led to other procfs files, so security labels weren't set, or `sysrq-trigger` was written. The fix of 2019 for the same thing had only checked "is it a procfs file". Fix: the target is opened **once** and all steps use that handle (d40b3439), instead of resolving the name again and again. crun and youki had similar flaws. [V for R3 to R5: https://www.openwall.com/lists/oss-security/2025/11/05/3]

Practices taken from it: [V] own wrapper package `internal/pathrs` around openat2-style lookup; a linter that forbids `os.Create` outside tests, with the reason beside it (`.golangci.yml`, forbidigo). [V] openat2 with a scoped root may return EAGAIN under load and must be retried with a limit (the announcement; 32 tries were too few for some).

Questions for us:
* R1: What can the guest's code reach through `/proc/self/*` of its worker (exe, fd, mem, cwd, root)? Is the worker's binary writable by the uid it runs as?
* R2: List `/proc/PID/fd` and `cwd` of a worker at the moment its first guest instruction runs: is every entry on a written list? Is it closed by `close_range`, not only marked O_CLOEXEC?
* R3: Which errors do we ignore when setting up a protection? Does a failure of Landlock, seccomp or a mask stop the start?
* R5: After writing a protection, do we read its effect back (for example `Seccomp:` and `NoNewPrivs:` in `/proc/PID/status`)?
* All: Is there a host path that is resolved twice, or resolved in a tree the guest can change?

**Our fault:** not touched by these; they are the other half, objects instead of numbers.

---

# 7. Most valuable for a design like mote's, in order

1. **Refuse the wrap before the sum, by type.** `len <= SIZE - fp` with `fp <= SIZE` first, or `checked_add`; a type for words of the guest without `+` and `as`; `overflow-checks = true` in the release build as a net below (it turns an escape into a crash). In 2026 alone the same fault stood in gVisor (F3), Asterinas' trusted base (A1, A2) and, as a missing length, in Kata's Dragonball (K1). Cost: a comparison; the build flag has to be measured by us.
2. **After each fix, search for the class on the same day, by tool.** Kata needed three months from blk to vsock and balloon, Asterinas three and a half from `jump` to `map`, runc six years for the procfs writes. Add a linter or ratchet count so that it can't return.
3. **One read into a local; no reference, slice or enum over memory the guest can write.** Two frame types, as in Asterinas; copying functions only, as in Gramine. (F2, A4, S2)
4. **Don't believe the guest's process about what happened or what a call returned.** Event, thread, descriptor and address come from the host kernel; results are checked for possible values. (gVisor F1, Gramine G1)
5. **A frame goes back only after the unmap is proven, and carries its own state** that refuses a second owner or a count below zero, in release too. If it can't be proven: withhold the frame and count it. (F1, F5, F6, Asterinas practices 3 and 4)
6. **Put fixed limits into the worker's filter**: descriptor number, length, offset <= capacity - length, instruction address, W^X; everything else kills or traps loudly. (Solo5 spt, gVisor) Then a wrong check in our kernel isn't an escape.
7. **Test the posture from outside, on every worker and thread as it really runs**: descriptors, cwd, filter, no_new_privs, Landlock, rights, maps; both engines compared; any failure to set up a protection stops the start. (K2, R2, R3)
8. **Open host objects once and work on the descriptor**: openat2 below a fixed root, O_PATH then check then reopen, `close_range` before guest code; never a device node from an image. (F4, K6, R1 to R5)
9. **Tests at the edges rather than more rounds**: values 0, 1, SIZE, SIZE-1, 2^32-1, 2^64-1, 2^64-len as a dictionary in the fuzzer and as a table; counters that start just below the wrap; pieces whose sum exceeds the limit; each regression test shown to fail without the fix. Our 5 million random rounds had practically no chance of meeting a window of a few bytes in 2^64.
10. **Heavier tools for the small core only**: Miri on the code of the shared pages (Asterinas: about 25 times slower, all unsafe code of its memory module covered by 134 tests), Verus or Kani for the bounds functions (Verus reports unproven additions at once). It has to be the text that is built, not a copy.
