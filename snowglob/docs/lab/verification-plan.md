# Proving mote correct: a plan

Date: 2026-12-24. Read at commit 0c6c944 with a merge in progress, so line numbers drift: search for the names. Nothing was built, run or proven for this plan.
**Order of work, for two sessions, with today's state: [verification-work.md](verification-work.md).** Where they differ, that page is newer.
**The language question, whether to leave Rust: settled on 26 December 2026, [language-handoff.md](language-handoff.md).** Where the two differ on tools, that page is newer.
Paths are relative to `mote/`. Marks: **[src]** read in a primary source, **[sum]** only a summary or search extract of the source was read, **[own]** my judgement or calculation.

## The answer

1. Do not try to prove all of mote. About 2,000 to 3,000 lines decide whether machines stay apart and whether data survives. Move those lines into small cores without system calls, and prove the cores. Test the rest (the seven crates counted have 35,900 lines).
2. Tools: **Verus** for the cores, **Kani** for bit tricks, layouts and "no panic on any input", **TLA+ or Quint models** for races, crashes and progress, **an SMT solver (Z3, checked by Bitwuzla or cvc5)** for the seccomp filters and the rewriter. **Lean or Rocq: not now.**
3. The most valuable proof: *every way to look at a guest page (our kernel's table, the confined process, the page map) sees the same page, and a page that somebody can write has one owner*. It contains both isolation in memory and copy on write.
4. The cheapest gains need no proof: one type per risky thing (a place, a guest pointer, a slot, a frame), a ban on `unsafe` elsewhere, and a test build in which every host call can fail. They address five of the eight real faults (the rewriter one only together with a new copy scheme). Do them now, while the code moves.
5. **Pilot:** page state plus places, first as a model, then as proven Rust. Planted versions of two real faults (old data read after a fork; used process handed on, wipe too short) must break it. Hard limit: 12 hours of agent work. Its measured cost decides about the rest.
6. Estimate for everything: 17 to 31 agent sessions, **65 to 180 hours of agent work**; up to stage 4 with reviews, 47 to 126. Wide on purpose; replaced by the pilot's figures.
7. Speed: proof annotations vanish when compiled, and the 5-line fast path of `K::page` stays. Per change the target is under 3 minutes; unchanged proofs come from a cache.
8. Cannot be proven here: the host kernel, the processor, side channels, and that a rewritten program always computes the same. The last one is better solved by design than by proof.
9. Most likely waste: proving the two RISC-V verifiers in `crates/verify`, liveness of the real scheduler code, and the C stub.
10. Before stage 3 somebody must decide **which store ships**. There are three today: `crates/server/src/wal.rs`, `crates/store`, `arch/state`.

---

## 1. What is worth proving

Ranked by value, which is damage times how badly tests find it.

| | In plain words | Why at this rank |
|---|---|---|
| P1 | A page read anywhere is the page the program should see; a fork is a copy of one moment | Silent wrong data. Four real faults or near misses. Tests missed one until the kernel's own view was compared |
| P2 | A machine never sees or changes another machine's data | The promise to customers. Follows mostly from P1, plus clean places |
| P3 | Guest code cannot make the host kernel do anything but the two agreed calls | Small and provable in hours |
| P4 | What was acknowledged is there after any crash | A real fault here too. The new exhaustive power test already covers much |
| P5 | No guest input and no refusal by the host makes our kernel panic, overflow or loop | Two real faults. Cheap, automatic tools |
| P6 | The kernel lock is always given back soon; locks are taken in one order; a runnable thread runs | One real fault. Models are good at it, code proofs are not |
| P7 | The check for executable pages lets no entry into the host kernel through | Second wall. The check is 10 lines, the rules around it are the hard part |
| P8 | The rewriter does not change what programs compute | One real fault, silent. Not provable for arbitrary programs |
| P9 | The RISC-V code verifiers are sound | Only matters while the software engine is shipped for hostile code |

### The same, precisely

Let `map(a,p)` be the frame behind page `p` of address space `a` in the page map, `tlb(a,p)` what our kernel has cached (`Cpu::tlb`), `shadow(a,p)` what `Shadow` believes is mapped,
`host(w,p)` what confined process `w` really has mapped, `q(w)` its queue of commands not yet carried out, `refs(f)` the count of a frame, including references waiting in `limbo`.

**P1, page state.** After each step under the lock:
* I1. `refs(f)` = references from page maps, plus files, plus limbo, plus holds. Free frames have none.
* I2. `tlb(a,p) = f` implies `map(a,p) = f`; if the entry allows writing, `f` has one owner. *(The fault after `fork` broke this one.)*
* I3. `host(w,p)`, after carrying out `q(w)`, equals `shadow(a,p)`, and `shadow` agrees with `map` except for pages listed in `stale` or in the file log.
* I4. For **every moment**, also with commands waiting: if some process that is running, or may run without catching up, can write `f`, nobody else can reach `f` except processes that shared it before the write right was given. *(The hole `evil cow` found broke this one.)*
* I5. A frame leaves limbo only when all running processes have carried out the commands issued before.
* Result: `read(a, addr)` through any of the ways gives the bytes of an abstract memory `M[a]`, in which `fork` is plain copying: `M[child] = M[parent]` at one moment. For one thread the match is exact. For several, a result is allowed if some order of the overlapping accesses explains it.

**P2, isolation.** For machines `m ≠ n`: a step of `n` leaves everything `m` can observe the same, except time, and "no resources" answers. Every byte `m` reads was written by `m`, by an ancestor before the fork, by the image, by an explicit channel, or is zero.
A place (control and command pages of a confined process) is handed to a new process only if every byte is zero, or to the same machine with the same rights.

**P3, filters.** For all values of the 64-byte `seccomp_data`: the lane's filter answers `ALLOW` only if the architecture is x86-64 and (number, instruction pointer) is (`NR_STOP`, `stop+7`) or (15, `restorer+7`). Likewise for the helper, broker and front filters.
To state openly: `rt_sigreturn` with a forged frame is *allowed*. The guest can then choose its registers, signal mask and signal stack. That is harmless only because of other rules (kill after 0.3 s, registers copied and checked).

**P4, durability.** For each moment and each subset of unfinished writes, whole or torn by sector: opening the resulting disk succeeds and gives a state that contains everything for which `commit` had returned, and nothing that was never asked for.

**P5.** For every byte string from the guest and every answer the host can give to a system call, each function of the list in 4.7 returns. No panic, no arithmetic overflow, no index out of range, allocation below a stated bound.

**P6.** Locks have ranks and are taken in rising order. A section looks at no more than `ROUNDS` = 8 threads. A retry inside a section makes a counter fall. If the host runs our threads fairly, a runnable guest thread runs.

**P7.** At every moment, for every pair of neighbouring bytes that a worker can execute: not `0F 05`, `0F 34`, `CD 80`. This covers page borders, a second address of the page, and several threads.

### What cannot be proven, and what is trusted

| Trusted | What it would mean if wrong | How we lower the risk |
|---|---|---|
| Host kernel: `mmap`, `munmap` return only after all CPUs forgot the old mapping, seccomp, Landlock, `MADV_REMOVE` | any wall may fall | small list of host promises, each with a test that runs at every release and on each supported kernel |
| Processor, microcode; side channels such as Spectre | leaks between tenants | separate processes; outside any proof here |
| `rustc`, LLVM, clang, linker | right source, wrong program | end-to-end tests stay; compare release build with the build that was proven |
| The proof tools and their solvers | a proof of something false | second solver, planted faults, few trusted lines |
| Our own specifications | we prove the wrong thing | section 6 |
| That the three byte pairs are all entries, plus the vsyscall page | second wall fails | 8.5 million random instructions were run (`arch-sameisa.md`), on one Intel processor in a VM; repeat on AMD |

Linux compatibility as a whole has no exact specification; comparing with real Linux remains the method. Freedom from memory leaks and speed also stay with tests.

---

## 2. Tools

### Compared

Versions looked up on 2026-12-24.

| Tool | Version, date | Good for | Limits | Here |
|---|---|---|---|---|
| **Verus** | 0.2026.12.20, 2026-12-21 [src]; needs Rust 1.100.1 [src] | full correctness of Rust with pointers, ghost permissions and state machines; fast | "under active development", things may be missing or break [sum]; std `Mutex` and async unsupported, raw pointers, iterators, `dyn`, unwinding only partly [sum]. Its atomics are sequentially consistent [src] | **cores for P1, P2, P4, parts of P7** |
| **Kani** | 0.69.0, 2026-12-22 [src] | all inputs up to a size; bit tricks; panics; almost no annotation. Loop contracts lift the bound | no concurrency (threads are treated as sequential), no assembly, no aliasing or data race checks [sum]; loops over big data explode | **P5, layouts, `Bits::find`, decoders** |
| Creusot | 0.16.0, 2026-12-02 [src] | safe Rust, data structures; pleasant specifications | calls itself "still very experimental" and less suited to systems that talk to the outside [src] | second choice to Verus |
| Prusti | contracts crate 0.3.7, 2026-11-23 [src] | overflow and panic checks | calls itself a prototype [sum] | no |
| Aeneas with Lean | rolling | functional code, best trust base (Lean kernel). Microsoft uses it for cryptography in SymCrypt [sum] | no unsafe code and no concurrency yet [sum] | later, perhaps for one pure decoder |
| Miri | with Rust nightly | undefined behaviour on the paths that a test runs; data races | cannot run seccomp or other processes; weak-memory emulation is experimental [sum] | **`mem`, guest copies, `Slots`** with a fake host |
| Loom / Shuttle | 0.7.3, 2026-11-08 / 0.9.12, 2026-12-11 [src] | real Rust code under many thread orders; Loom all of them for small cases, Shuttle random ones for big cases [sum] | code must use their atomics; Shuttle proves nothing | **`Smp::lock`, `Bell`, `Stub::catch_up`** |
| TLA+ (TLC) | 1.8.0 as a rolling pre-release [sum] | designs with races and crashes; also progress | checks a model of small size, not the code | **P1 races, P4, P6** |
| Quint / Apalache | 0.35.1, 2026-12-23 [src] / 0.63.0, 2026-11-09 [sum] | same logic, easier syntax; symbolic, can check inductive invariants; Apalache handles temporal properties through a transformation [src] | Apalache changes often and had an unsound corner fixed recently (0.59.0) [sum] | **write models in Quint; TLC for progress** |
| P, Alloy | not checked | P: message protocols. Alloy: relations, small scopes | no gain over the pair above | only P if replication ships |
| CBMC | 6.11.0, 21 Aug (year not shown) [src, date sum] | C with bounded loops | hand-written assembly must be modelled | stub's `pool_call` and `handler`, small |
| Z3, Bitwuzla, cvc5 | 5.5.0 (12-05), 0.11.1 (12-02), 1.5.0 (12-09), all 2026 [src] | filters, instruction equivalence | needs a model of the machine | **P3, P8** |
| sail-x86 with Isla | paper 2611.40606, EuroSys '27 [src] | 4,043 of 4,218 instruction forms of Intel's manual [sum], compared with real processors; equivalence of code sequences | new; one processor only, no memory order, floating point outside the model [src] | **P8, for each rewrite pattern** |
| Rocq with Iris, Perennial | not checked | the strongest logic for crashes and threads | expert work, slow, wrong language (Goose translates Go) | no |
| Dafny | not checked | sequential systems with quick feedback | not our code: a translation would need trust | no |

### What others paid

* **Atmosphere** (microkernel, Verus, SOSP '25): 6,000 lines of code, 20,100 of proof, 3.3 to 1; about 1.5 person-years on verification; checks in under 20 s on a laptop. It proves noninterference between containers. It runs under **one big lock**, as we do.
  Its authors credit "flat" permissions: one map at the top rather than ownership nested in structures. About 3,000 lines of trusted Rust remain [src].
* **CortenMM** (memory management on several CPUs, Verus, SOSP '25): 5.2 to 1, 8 person-months, under 20 s. Trusted: locks, RCU and page allocator [src]. I saw no claim that the flush of other CPUs' translations is proven. That is our I4, so our core is partly new ground.
* **Asterinas `vostd`** (Verus): ongoing; lists real undefined behaviour, deadlocks, overflows and panics found. The verified copy lags the product: most of it follows v0.16.0, some v0.19.0 [src]. **Lesson: never keep a second, verified copy. The shipped file must be the proven file.**
* **PoWER / CapybaraKV** (storage, Verus, OSDI '25): crash safety stated as a precondition of each write, no special logic needed; each of the two systems checks in under a minute [sum]. Not suited to free concurrent writes to one region [sum].
* **VeriSMo**: 2 to 1, at the price of slow checking, as Atmosphere's authors tell it [src]. **Anvil** proves progress with Verus through its own temporal logic [sum]. **IronKV**'s Verus port serves as a benchmark for proof agents [src].
* **seL4**: 20 to 1, 11 person-years plus 9 for tools. **CertiKOS**: 14.9 to 1 (both quoted from the Atmosphere paper [src]). **Hyperkernel**, **Serval** and **Jitk**: automatic proofs of finite interfaces and of BPF compilers. They show that filters are an easy target [sum].
* **LFI's verifier** (Stanford, FMCAD '25): each allowed ARM64 instruction checked by SMT against Arm's own formal model, invariant of about 20 lines. 20 hours **on 160 cores**, no bug found in the end. The authors say plain enumeration is infeasible for x86-64 and suggest symbolic operands [src].
* **VeriWasm**: checker for x86-64 code with a soundness proof in Coq [sum]. vWasm: a sandboxing compiler proven in F* [src, cited by LFI].
* **CCF** (Microsoft, NSDI '25): TLA+ joined to C++ by replaying real traces against the model; six subtle bugs before release [sum].
* **Kani on Rust's standard library**: more than 16,000 harnesses per change [sum], yet no confirmed safety bug in the report of October 2025 [src]. Lesson: many automatic proofs of simple properties are cheap and find little in well-tested code. Ours is younger.

**Proofs by agents.** VeruSAGE (Microsoft, December 2025) [src]: 849 proof tasks from real systems, the best agent solved 81 %, 7.2 minutes per task on average; 83 % on Atmosphere. The hard part was given: specifications were already written.
Models also cheated: up to 14 % of tasks used `assume` or similar without a checker, under 1.5 % with one. So a cheat check is mandatory here.

### Choice per property

| | First | Second line | Why not something stronger |
|---|---|---|---|
| P1 | Quint/TLC model of the races, then Verus on the core | `guest/reads.c`, traces against the model | Iris would cover weak memory; the lock and host calls order nearly everything |
| P2 | Verus: consequence of P1 plus typed places | `pk heir`, `relapse`, `evil users` | full noninterference of all system calls would need a specification of Linux |
| P3 | Z3 and Bitwuzla on the real filter bytes | probe on the host | none needed, this is complete |
| P4 | model with crash at each point, then Verus in PoWER style for the planner | `bin/power`, kill tests | Perennial is not for Rust |
| P5 | Kani, plus lints | fuzzing, host calls that fail on purpose | Verus gives it for free inside the cores |
| P6 | TLC with fairness; Loom for the lock | `pk herd`, time limit per section | progress proofs over real code are costly |
| P7 | Verus on the rule book, Kani on the scan | the audit that reads back real pages, tracing with threads | sail-x86 later: "no other instruction enters the kernel", on the model |
| P8 | change the design (4.6), then SMT per pattern | output against output on thousands of images | undecidable in general |

---

## 3. The eight real faults

"Would have caught" assumes the property had been written down. That is the honest weak spot: people forget the same thing in a specification that they forgot in code. The last column says how the plan guards against that.

| Fault | Caught by | Not caught by | Guard |
|---|---|---|---|
| 1. `write()` after a fork read an old page (`try_pool` changed frames, `tlb` kept the old ones) | **Verus, I2**: every frame change goes through one owner whose type demands all holders be right. The model, if our kernel's table is in it | Kani on `try_pool` alone; Loom; Miri; the old tests | the list of "holders of a translation" is part of the reviewed specification |
| 2a. Used process handed to another machine with data left | **Typed place** (`Dirty` cannot become `Ready` without wipe or same owner), proven in Verus; the model with a "whose bytes" label | Kani on the wipe alone | all guest-writable bytes of a worker enumerated from its real `/proc/PID/maps` |
| 2b. Wrong length wiped after a merge (`CMD_SIZE`, not `CMD_ALL`) | **One type for a place**; a compile-time check that wipe length = stride = file size / slots. Kani: every byte of the slot is covered | the compiler and git, as we saw | Rust and C constants from one source |
| 3. Log rewritten, contents late, crash, machines lost | **Crash model**: state "contents pending" plus action "rewrite". PoWER style: the write of the superblock needs "recovery gives all acknowledged machines", which is false there | proof of a single function without crashes; `bin/kill` with fast disks. `bin/power` and `cut` find it now | one action in the model per kind of write that `tree::trace` records |
| 4. Path read twice | **`GuestSlice` type**: copy once into host memory, no way to look in place. Kani or Verus with "each read returns anything" | Miri unless a thread changes it at that moment; tests | lint: no raw guest pointer outside `guest.rs` |
| 5. Rewriter took data for code | **Design**: guest reads see the original page, and only reached instructions are rewritten. SMT per place, with "no byte moved is a jump target or read as data" as a condition to discharge, else trap | SMT on the instruction alone: 530 rewrites were equivalent, and Postgres was still wrong | run with and without rewriting, compare output |
| 6. FIFO openers woke each other for ever under the lock | **TLC with fairness** on the wait/wake scheme; also a safety form: "within a section, a wake needs a change of state", with a falling counter | Kani, Verus (safety only, unless termination is asked for), Miri | the bound `ROUNDS` proven once for all calls, so the next bad call cannot hold the lock |
| 7. Panic when files ran out, neighbours lost | **Host calls that may always fail**, in Kani stubs and in a test build; lint against `unwrap`, `expect`, `panic!`, indexing in named modules | a proof that assumes `pidfd_open` succeeds: the classic mistake | list of host functions with all errors allowed by default |
| 8. `&[u8]` over memory that guest threads write | **No such reference can be built**: one copy function on raw pointers; lint. Miri with a second thread that writes | Kani and TLA+: neither sees data races | grep in the check script, zero allowed |

Score: types, lints and failing host calls address 2 (a and b), 4, 7, 8, and with the new copy scheme 5: five of eight. Proof is needed for 1, 3, 6 and for keeping 2a true.

**Seen while reading, not run:**
* References over guest memory still stand in this tree at `crates/kernel/src/io.rs:136,365,419`, `kern.rs:888`, and `arch/sameisa/real/walled.rs:254,397`. The review's patch `io-no-alias` covers the first group.
* `crates/cpu/stub/calls.h` says of the helper's filter that "`mmap` may only map frames shared, or nothing; anything else is refused". The filter below it checks only the number, not the arguments. The commands come from a page that the worker cannot write, so I see no hole, but the second layer that the comment promises is missing.
* `Host::start` and `Shadow::stub` (`crates/cpu/src/native.rs`) still panic when `pidfd_open` or the start of a process fails. `arch-parallel.md` knows it.
* `Slab::ptr` checks its range with `debug_assert!` only, and it is what most `unsafe` in `mem` rests on.

---

## 4. Design changes to make now

These cost little while the merge is running and much more later. They pay even if no proof is ever written. All line counts are estimates of the core **after** the split, [own].

General form: *functional core, thin shell*. The core gets facts and returns decisions as data (`Vec<Op>`, `Plan`, `Err`). The shell makes the host calls. We have half of this already: `Op`, `Plan::new`, the queue in `Stub`.

### 4.1 One owner for page state: `crates/kernel/src/pagestate.rs`, 400 to 600 lines
Today one fact lives in five places: `PageMap`, `Cpu::tlb`, `Shadow::dirs`, `Mm::stale` and `fs.moved_since`, changed from `mm.rs` (`translate`, `fork`, `move_pages`, `drop_pages`), `pool.rs` (`try_pool`, `leave_pool`), `follow.rs` (`catch_up`), `ahead.rs`, `kern.rs` (`page_slow`), `slots_native.rs` (`switch`, `reap`) and `native.rs` (`put`, `check`, `unmap`, `protect_all`).
* One struct with private fields and about ten operations: `translate`, `replace`, `share_all`, `unmap`, `fork`, `write_ahead`, `follow_file`, `publish`, `caught_up`, `recycle`.
* **Rule: nothing else can change a frame behind a page.** `replace` itself drops the cached translation, so fault 1 cannot be written.
* Inside, use flat maps from (space, page) to entry, as Atmosphere does. Keep the radix tree in `mem/map.rs` as an implementation behind a plain map interface (its proof is a separate, later step, about 300 lines).
* `K::page` keeps its fast path unchanged: one compare, one add.

### 4.2 Typed numbers: `crates/mem/src/ids.rs`, about 80 lines
`FrameNo`, `SlotNo`, `LaneNo`, `Va`, `PageNo`, `Lsn`, `StateId`, all `#[repr(transparent)]`, constructors that check, no arithmetic between kinds. Cost at run time: none. Today `u32` and `u64` carry frames with W and X in the top bits (`native.rs`: `W`, `X`, `IDX`): make this `Entry` with `frame()`, `writable()`, `exec()`.

### 4.3 The place in one type: `crates/cpu/src/place.rs`, 100 to 150 lines
`#[repr(C)] struct Place { ctl: [Lane; LANES], cmd: Cmd }` as the only source of size, stride and file length. Assertions at compile time. `abi.h` generated from it, or both checked by one test.
States as types: `Place<Dirty>`, `wipe(self) -> Place<Clean>`, `Used { place, who, machine }` which only gives itself to an equal `Who`. Replaces the arithmetic `slot * CMD_SIZE` in `Host::start`, `host()`, `Lane`, `Calls::new`.

### 4.4 Guest memory behind one door: `crates/kernel/src/guest.rs`, 150 to 200 lines
Moves `get`, `put`, `get_str`, `word`, `gather`, `mm_read`, `mm_write` and the raw copies of `io.rs` and `ahead.rs` there. API: `GuestSlice::copy_in(self) -> Vec<u8>`, which consumes the slice. Raw pointer from `page()` becomes private.
Copy with one function in inline assembly (`rep movsb`, or the present `memcpy` called on raw pointers): Rust has no stable copy that tolerates races; the Linux people were discussing exactly this in February 2026 [sum]. That function stays trusted, about 10 lines.

### 4.5 Turns and lock: `crates/kernel/src/turn.rs`, 250 to 350 lines
From `smp.rs`: `turn`, `plan_wakes`, `next`, `flush`, `settle` as a pure function `(State, Event) -> (State, Vec<Action>)`. The shell keeps futexes, threads and lanes. Then the same function runs in the product, in Loom or Shuttle, and against the model's traces.
Give locks ranks in one table (`REST_OF`, `HOST`, `helper`, `queue`, `used`, `bits`, `Smp`) and check the order in debug builds.

### 4.6 Second wall: `wall/rules.rs`, 150 to 250 lines, taken from `arch/sameisa/real/walled.rs`
* `grant(page)`: the **only** function that makes a page executable. Input: store contents and neighbours. Contains `scan`, `border` and `Runs` (40 lines). Today `Code::fetch` pushes `exec(..)` in several places.
* **For fault 5: always run the copy, always read the original.** `awkward.rs` already does this for difficult pages by protection keys; do it for all pages where the keys exist. Rewriting then cannot change data.
  Instructions not yet reached are `int3`. Nothing is guessed. What it costs with large programs must be measured first; without protection keys the old problem remains and must be said to the user.

### 4.7 Decoders and host answers
* Decoders become total functions `&[u8] -> Result<T, E>` in files without I/O: `kernel/src/codec.rs` (131 lines), `Mm::dec`, `fs/src/codec.rs` (592), `store/src/log.rs` (gone in December 2026), `net/src/{dns,hello,proto}.rs`, the control-message and netlink parsers in `net.rs`, ELF parsing in `exec.rs`, `Lane::frame`.
* A trait `Host` with about 25 calls (`mmap`, `memfd`, `pidfd_open`, `recvmsg`, `seccomp`, futex). Product: direct calls, generic and inlined, so no cost. Test: any of them may fail at any time.

### 4.8 Allocator: `crates/mem/src/frames.rs`, about 250 lines
`Bits` (`find`, `take`, `grow`, `alloc_run`, `alloc_extent`, `trim`, `free_bit`) without raw pointers; counts and limbo beside it. `Slab` for tree nodes keeps its present form.

### 4.9 Store planner: `plan.rs`, 300 to 450 lines
From `arch/state/src/tree.rs`: `durable`, `mark`, `give_up`, `ensure`, `commit`, `compact`, `replay` as decisions over a list of writes: `Write { what, at, bytes, after: Vec<WriteId> }`. The shell does the writing. `tree::trace` nearly records this list already.

### 4.10 Rules for the workspace
* `#![forbid(unsafe_code)]` in `kernel`, `fs` and `store` except named modules (`guest.rs`, `slots_native.rs`, `smp.rs`, `io.rs` of the store). Today, lines with the word: `cpu` 144, `kernel` 32, `mem` 25, `store` 18, `net` 14, `fs` 1, `verify` 0.
* Clippy denies `unwrap_used`, `expect_used`, `panic`, `indexing_slicing`, `arithmetic_side_effects` in the core files, with a written reason for each exception. Overflow checks on in release for the cores, if the benchmark allows.
* One kernel, one store. Finish "The switch" in `arch-parallel.md` before stage 2: a proof about `crates/` says nothing about `arch/base`.

---

## 5. "Highly optimized"

### No cost at run time
* Specifications, ghost state and proofs of Verus are erased; so are Kani's. What remains is ordinary Rust, compiled by the normal product compiler.
* Hot paths that must not change shape: `K::page` hit, `Smp::lock` without contention, `Go::load` and `store`, `Shadow::put`, the lane's stop. Checks belong in the slow path (`page_slow`, `publish`), where we already pay microseconds.
* Atomics: the library of Verus knows only the strongest order [src]. On x86-64, loads and locked instructions compile to the same thing in any order; only plain stores get dearer [own]. `Slab::alloc` stores a count into a frame nobody else knows: that is an owned write, no atomic needed for the proof.
  So keep the present orders in a wrapper of about 60 trusted lines, tested by Loom. Do not weaken a proof silently.
* Gate for each stage: `bench.sh` (make, pytest, pgbench), `tx`, and `real`, old and new alternating as in `arch-parallel.md`. More than 1 % slower beyond the noise: not merged. The noise here is larger than 1 %, so use instruction counts (`perf stat`) as the first signal.
* Proofs can pay back: a proven bound allows an unchecked access where a benchmark shows that the check costs.

### Fast to check

| When | What | Budget |
|---|---|---|
| on save | compiler, types, compile-time assertions, lints | what a build takes |
| each commit | Verus on changed modules and those that use them; Kani harnesses whose source closure changed; filters by SMT | 3 minutes |
| each merge | all of Verus and Kani; models at small size; Loom; trace check; planted faults for the touched core | 15 minutes |
| nightly | larger models, Miri, Shuttle for an hour, all planted faults, second solver, other random seeds | 2 hours |

* **Cache:** key = hash of tool version, flags, module source and the specifications it uses; value = result and time. Only successes are cached. Verus can check single modules, and Atmosphere's whole kernel takes under 20 s [src], so the cache matters mainly for Kani and the models.
* **In our own machines:** a template with toolchain, solvers and a warm build; one fork per module, thrown away after. No GitHub Actions. That mote can run Java, Z3 and Verus well is untested. Because then an unproven mote judges mote's proofs, the release run is repeated on a plain host.
* **Unstable proofs** are the main thief of time. Rule: a function that needs more than 10 s, or fails with one of three seeds, is split. Quantifiers hidden behind named lemmas; bit arithmetic in its own small lemmas.
* Pin tools for weeks, not days: Verus publishes about weekly. Upgrade as a task of its own.
* The product stands on Rust 1.97.0, Verus on 1.100.1, Kani on a 1.102 beta. The cores must compile with all three. Check in stage 0.
* Downloading: the Verus release file, git reads of Verus, Kani, Isla, TLA+ and Sail, the Rust server and `tla2tools.jar` answer from this container (checked by a request each, nothing installed).

---

## 6. Stages

Effort is agent work in this environment, [own]. **How calculated:** cores of about 2,000 to 3,000 lines at 3 to 5 lines of proof each make 6,000 to 15,000 lines. Two estimates:
* From VeruSAGE: 300 to 600 lemmas and functions at 7 to 13 minutes: 35 to 130 hours, with specifications given.
* From writing speed and waiting: 1 to 4 million tokens including rewrites is 2 to 8 hours; 2,000 to 5,000 checker runs at 5 to 30 seconds add 3 to 40 hours; refactoring, benchmarks and reviews come on top.

People needed 8 months for CortenMM and 1.5 years for Atmosphere. I do not trust the low end before the pilot. One machine with 4 busy CPUs also limits how much runs side by side.

| Stage | First clear result | Sessions | Hours |
|---|---|--:|--:|
| 0 Ground | types, lints, failing host, check script | 1–2 | 3–8 |
| Pilot | two real faults break a proof; costs known | 1–2 | 5–12 |
| 1 Small complete proofs | filters proven for all inputs | 2–3 | 6–16 |
| 2 Page state | proven `pagestate.rs` in the product | 3–6 | 15–45 |
| 3 Durability | proven planner, model with crashes | 2–4 | 10–25 |
| 4 Turns, locks, progress | the FIFO fault as a counterexample; bound proven | 1–2 | 4–10 |
| 5 Second wall | `grant` proven; patterns checked by SMT | 2–4 | 10–30 |
| 6 Isolation as one theorem | P2 over the interface of the cores | 2–3 | 8–25 |
| Independent reviews, all stages | | 3–5 | 4–10 |
| **Sum** | | **17–31** | **65–181** |

Stages 1, 3 and 5 can run beside stage 2 if different sessions take them. Then perhaps 30 to 80 hours pass on the clock, limited by the machine.

### Stage 0: ground
4.2, 4.3, 4.4, 4.7 (trait `Host`) and 4.10. First result: with each host call failing in turn (first, second, n-th time), no neighbour machine is lost. Check script with cheat check: no `assume`, `admit`, `external_body`, `kani::assume` outside a list with reasons.
Stop: none, this pays by itself.

### Pilot: page state and places
Question: *what does one proven core of ours really cost, and does it catch what happened?*

1. **Model** in Quint, 200 to 300 lines: 2 machines, 2 spaces, 2 CPUs, 3 frames, 2 pages. State: page map, kernel's table, shadow, real mappings, queues, limbo, places with an owner label per page.
   Actions: write fault, `fork`, `try_pool`, `leave_pool`, unmap, publish, carry out one command, settle, kernel reads or writes, process ends, place reused, snapshot, return. Checked: I1 to I5, and "foreign bytes are never readable".
2. **Core** in Verus: `place.rs` complete; from `pagestate.rs` only `translate` for private memory, `replace`, `share_all`, `unmap`, `write_ahead` on plain maps. About 250 lines. Not included: files, SysV memory, code pages.
3. **Kani:** `Bits::find`, `Bits::take`, and the entry with its flag bits.
4. **Planted faults, each must fail, in the model and, where it applies, in the proof:**
   a. `try_pool` without `invalidate_page` (real fault 1);
   b. used process to any machine, no wipe (real fault 2a);
   c. wipe with `CMD_SIZE` (real fault 2b);
   d. count lowered before the unmaps are done (the `evil cow` hole, also real);
   e. one that the pilot's author does not know, planted by another session.
5. **Link:** the core works in the product kernel; `reads`, `fresh stale`, `evil` pass; a trace from `reads` is accepted by the model.
6. **Report:** hours, tokens, lines of specification and proof, checking time, number of unstable proofs, speed before and after, and which parts of the specification were wrong at first.

Go on if a to d fail as they should, checking stays under 60 s, no slowdown shows, and it took at most 12 hours. If the Verus part needs more than about 8 of them: **keep the model and the types, drop the code proofs of stage 2**, use Kani on small sizes and traces instead. If e is missed: repair the specification method before anything else.
Order inside: model first. It gives a, b and d within the first hours, and it is not lost if Verus disappoints. c falls to `place.rs`.

### Stage 1: small complete proofs
* Filters: compile `lock_guest`, `helper_main`, `listener`, and those of `server/src/sandbox.rs` and `net/src/sandbox.rs`; take the real instruction bytes; interpret symbolically with Z3; compare with a table a person can read. Loops do not exist in this language, so the answer is complete. Expected first in 1 to 2 hours.
* Kani on `Lane::frame`, `Mm::dec`, record decoders, message parsers. Verus or Kani on `frames.rs`: no frame given out twice, `trim` never takes a used one.
* Stop for a decoder after 2 hours without convergence: use fuzzing and move on.

### Stage 2: page state in full
Files, shared memory, `MAP_SHARED` aliases, code pages (`flip`, `code_space`), prepared plans, snapshots, several running lanes with queues (Verus state machines). Then the radix tree behind the map interface.
First result: private memory complete, in the product. Second: I4 with queues. **I4 over real code is the proof most likely to fail**, since no precedent I found covers it. Fallback: prove "one CPU at a time" in code, leave the races to the model plus traces.

### Stage 3: durability
Needs decision 10 at the top. Model: writes in flight, torn sectors, contents after record, rewrite, second crash during recovery, reuse of freed blocks. Then the planner in PoWER style. `bin/power` stays and gets the same oracle.
First result: the bug of #62 as a counterexample of a few steps. Stop: if the model and `power` agree and the code proof drags beyond 25 hours, stop there. **The tests are already strong here, so the code proof gains least of all stages.** Checksums: assume that torn data never has a matching checksum, and say so.
Replication (`crates/store/src/repl.rs`, 1,095 lines): gone in December 2026, it was never used.

### Stage 4: turns, locks, progress
TLC model of wait, wake, turns and lock with fairness; the old FIFO rule must give a loop. Loom for `lock`, `unlock`, `Bell`, `catch_up`: no lost wake-up, since `rest` and `ring` depend on order. Rank of locks checked in debug builds.
Prove only the bound: a section ends after at most 8 threads plus the longest single call. Stop there; full progress of the code is not worth it.

### Stage 5: second wall
Only if this wall ships. Rules 1 to 3 of `arch-sameisa.md` with threads as a model (rule 2 is so far "argued, not traced", which the gate review calls the point it most wants settled). `grant`, `scan`, `border`, `Runs` in Verus.
Each rewrite pattern against the original with sail-x86 and Isla, for all register values; the paper finished 92 % of its sequences within 60 s each [src]. Patterns that do not finish become traps. Stop per pattern: 30 minutes.

### Stage 6: isolation as one theorem
Over the interface of the cores: each action of machine `n` leaves the view of `m` alone. The kernel around the cores enters as a condition: it is `forbid(unsafe_code)` and reaches shared things (arena, places, `REST_OF`, `DEAD`, statics) only through listed doors. Safe Rust with one `Machine` value per machine gives much of this.
Stop: if more than 15 shared statics or doors turn up, reduce them first. A rough text search finds about 30 lines with `static` in `kernel`, `mem`, `fs` and `native.rs`, not sorted by kind.

### Probably a waste, or to be left
* **`crates/verify`** (3,694 lines, two verifiers with their own x86 decoding): soundness by LFI's method is attractive but large. If B is the engine, spend nothing. If the software engine stays for hostile code, first delete the slow reference verifier or require **both** to agree. Today either one suffices, so both are trusted.
* **The stub in C:** its pool is trusted by nobody, as a guest can spoil only its own books. The filters are covered in stage 1. Two hours of CBMC on `pool_call` at most.
* **Correctness of all system calls:** no usable specification. Comparing with Linux finds more per hour.
* **HTTP, console, SDK, image unpacking:** safe Rust; fuzzing.

---

## 7. How a proof stays honest

A study of three verified distributed systems found 16 bugs, all where verified code meets the rest, in specifications or in tools; none in the proven protocols (Fonseca and others, EuroSys '17 [sum]). So the effort goes to the edges.

1. **Specification before proof, by somebody else.** One session writes it in plain words and formally. A second one, which has not seen the code, writes down what each line allows and tries to name a bad behaviour that it permits. The proof author may not change it alone: `spec/` has its own reviewer, and the check script shows each change to it.
2. **Planted faults.** At least five per core, among them the real ones above. Each must break the proof or the model, on every merge that touches the core. Also remove each precondition and each invariant once: if the proof still passes, that line says nothing.
   `cargo-mutants` (27.1.0) can make small changes automatically; its use with Verus is untried.
3. **No empty truths.** For each precondition a concrete example that satisfies it, taken from a real run. Kani 0.69 reports some contracts that check nothing [src]. Each model must also *reach* named situations (both CPUs running, pool open, frame in limbo).
4. **`ASSUMPTIONS.md`, generated and short.** Every `assume`, trusted function, host promise, model limit, with reason, owner and the test that supports it. The build fails if one appears that is not listed. A growing count is a warning.
5. **Host promises are tested.** Example: "after `munmap` returns no thread sees the old page". One small program per promise, on each kernel that we support.
6. **Model and code tied by traces.** In a test build the core writes one line per operation; a checker replays it in the model. An unknown step is an error. Run with `reads`, `evil`, `pk again`, `power`. The reverse as well: short runs from the model, executed by the real core.
7. **The proven file is the shipped file.** No copy. The release records the hash of source, tool, solver and result.
8. **Two checkers.** Nightly: another solver for the SMT parts, other seeds for Verus. Models by both TLC and Apalache where possible.
9. **Tests stay.** No test is removed because something is proven. A failing test in proven territory stops work until it is known which assumption was wrong, and the assumption gets an entry.
10. **Careful words.** Not "mote is verified", but: "for the page state core, properties I1 to I5 are proven for the source, under these assumptions".

---

## 8. Main doubts

1. **The specification may forget what the code forgot.** Before fault 1, nobody had thought of our kernel's table as a holder of old pages. Only the enumeration of holders, the unknown planted fault and the traces help against that.
2. **I4 with several CPUs is partly new research.** The host kernel is part of the argument, and it is only assumed.
3. **The merge.** A proof on moving code is thrown away. Stage 0 now, pilot on the split-off cores, stage 2 only after "one kernel".
4. **Verus changes weekly, and proofs can become unstable.** Budget one session every two or three months for upkeep [own].
5. **The refactoring of page state is itself risky**, in the most delicate code. It must pass all 84 checks of the base with their controls, step by step, before any proof counts.
6. **My hours.** No published project has our mix of agents, code style and concurrency. The pilot's figures count, not mine.

## 9. Next steps

1. Decide: one kernel, one store, whether the second wall ships, whether the software engine still runs hostile code.
2. Stage 0 as ordinary commits during the merge. Begin with `place.rs`, `guest.rs`, trait `Host`: they prevent known faults at once.
3. Pilot, one session, with a second one for the specification review and the hidden fault.
4. Filters by SMT, in the same days: an independent and certain result.
5. Then decide on stages 2 to 6 with measured figures.

## Sources

Read in the original: [Atmosphere](https://mars-research.github.io/doc/2025-sosp-atmo.pdf), [CortenMM](https://zhou-diyu.github.io/files/cortenmm-sosp25.pdf), [VeruSAGE](https://arxiv.org/abs/2512.18436), [LFI's verifier](https://arxiv.org/abs/2508.15898), [sail-x86](https://arxiv.org/abs/2611.40606) (selected parts of each),
[vostd README](https://github.com/asterinas/vostd), [Rust standard library verification, October 2025](https://arxiv.org/abs/2510.01072) (bug section), the version files of Verus, Creusot and CBMC, Kani's change log, crates.io, PyPI and npm for versions.
Only through summaries or extracts: [PoWER](https://www.usenix.org/conference/osdi25/presentation/leblanc), [Kani 2026](https://arxiv.org/abs/2607.01504), [Kani's limits](https://model-checking.github.io/kani/rust-feature-support.html), [Verus features](https://verus-lang.github.io/verus/guide/features.html),
[Aeneas](https://github.com/AeneasVerif/aeneas), [CCF](https://www.usenix.org/conference/nsdi25/presentation/howard), [Anvil](https://www.usenix.org/conference/osdi24/presentation/sun-xudong), [Fonseca](https://www.cs.purdue.edu/homes/pfonseca//papers/eurosys2017-dsbugs.pdf), [VeriWasm](https://par.nsf.gov/servlets/purl/10228509),
[Serval and Jitterbug](https://digital.lib.washington.edu/researchworks/bitstreams/789cef8e-ae91-444f-8869-6e39d195a5cd/download), [Jitk](https://vm-web.pdos.csail.mit.edu/papers/jitk:osdi14.pdf), [SymCrypt](https://microsoft.com/en-us/research/blog/verifying-rust-cryptography-in-symcrypt-from-standards-to-code), [Apalache releases](https://github.com/apalache-mc/apalache/releases),
[Linux list on racing copies](https://lkml.iu.edu/2602.2/03066.html). Work to read before stage 2: [weak-memory reclamation in Verus](https://arxiv.org/abs/2612.17460), [VerusBelt](https://iris-project.org/pdfs/2026-pldi-verusbelt.pdf) (soundness of a large part of Verus; sequentially consistent atomics only).
Not verified: current versions of Dafny, P, Alloy, Perennial and Miri; the year of the CBMC release; whether any of the tools runs on our code.
