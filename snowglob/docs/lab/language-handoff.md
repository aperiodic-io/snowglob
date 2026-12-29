# The language mote is written in: a handoff

Date: 26 December 2026. Base: 26189585. Marks: **[src]** read in a primary source (a README, specification or source file, or a clone of it), **[sum]** only a summary or a search extract, **[own]** my judgement or calculation. Nothing was built, compiled or proven for this page, and neither trial it proposes has been started.

This page answers one question and leaves the work list alone. Where it and [verification-plan.md](verification-plan.md) differ on *which tools*, this page is newer; on *what to prove and in which order*, [verification-work.md](verification-work.md) is still the list.

## The question, and the answer

Asked on 26 December 2026: whether mote could be rewritten in a new language that has formal verification built in, instead of Rust, and what would be missing.

**Answer: no. Keep Rust, and deepen Verus.** Not because such a language does not exist — two do, and one of them is close to what mote wants — but because each fails on the one thing this repository cannot trade: the proof must be about the shipped file, `unsafe` and assembly included, and the wall is made of system calls rather than of syntax. A rewrite would also cost 83,442 lines of product Rust and 16,446 lines of tests, and would add proof obligations before removing any.

Decided on this page's evidence. The two trials in §5 stay worth running whatever is decided later; nothing else here closes a door.

## 1. What the language must do

These are taken from the product and from the rules in [CONTRIBUTING.md](../../../CONTRIBUTING.md), not from a wish list.

| # | It must | Where that comes from |
|---|---|---|
| 1 | Prove the **shipped** file, not a copy or a model of it | [CONTRIBUTING.md](../../../CONTRIBUTING.md): "the proven file is the shipped file"; today `place.rs` and `pagestate.rs` |
| 2 | Prove `unsafe`, because that is where the danger is | 555 `unsafe` sites in `crates/`; the copy that must not be optimised is one instruction (`crates/mem/src/raw.rs:12`), as is the `movdir64b` path (`crates/lab/src/copy.rs:52`) |
| 3 | Reach the system calls: seccomp-BPF, Landlock, `fork`, `execveat`, futex, `io_uring`, `prctl`, `close_range` | `crates/server/src/sandbox.rs`, `crates/cpu/src/native.rs:31` (registers of a guest taken out of `struct ucontext` in a signal handler) |
| 4 | Carry threads, atomics, mutexes and condition variables, thread-local state and mutable globals | 66 `thread::spawn`, 21 `thread_local!`, 50 `Condvar`, 498 `Arc<` in `crates/` |
| 5 | Reason about races and protocols, with the real run checked against the model | `verify/pages` (TLC) and `pages/trace.py`; items 11 and 12 of the [work list](verification-work.md) |
| 6 | Cost nothing at run time | mote is 1.1× to 1.6× native ([recommendation.md](recommendation.md)); a proof annotation has to vanish when compiled |
| 7 | Fit the CI budget | `.github/workflows/ci.yml:5`: at most 90 runner minutes for a whole run; proofs run once a night |
| 8 | Interoperate both ways, and cover the ordinary software | `crates/cpu/stub/stub.c`; the Rust SDKs; `rustls`, `aws-lc-rs`, `zstd`, `lz4_flex`, `ruzstd`, `ureq`, `rcgen`, `toml` |
| 9 | Be drivable by agents, which write most of the code here | a prover that answers with a counterexample before it asks for a proof |

## 2. What was looked at

| Candidate | As of | What it proves | Why not now |
|---|---|---|---|
| **Rust + Verus** + Kani | shipped today | The shipped file. Verus proves `place.rs` (46 functions and lemmas, 3 s) and `pagestate.rs` (14); Kani proves 30 properties in 410 s, and notices 60 planted faults in 786 s ([verify/README.md](../../verify/README.md)) | Proofs are hand work; agents write bad ones (§3.1); assembly is an axiom |
| **Rattle** (Anthropic) | research preview, 17 Dec 2026, one commit, **not maintained, not accepting contributions**, unaudited | Contracts on **MIR with defined semantics**, carried by a verified O3 backend down to the bytes; `unsafe` verified with everything else; verified zlib (1.5× libdeflate), a ray tracer, a small compiler; an x86 and Linux model that boots Linux on four processors [src] | x86-64 Linux only and **no glibc, no freestanding target**: "Rattle for kernel development" is listed as an *open question*; a foreign function's contract becomes an axiom that "voids every guarantee, including memory safety"; the front end is trusted and "silently miscompiles some programs"; AnTT's kernel is unaudited and stale caches have accepted false statements; bootstrap 4–6 h on 32 GiB, tests about 90 min and 100 GB of disk, Bazel with no package registry [src] |
| **CleverLang** | 0.4.3, 24 Dec 2026; beta since 17 Nov 2026; releases weekly | `law`s next to code, proved by a bit-vector kernel with LRAT certificates, a data kernel, or Lean; `@noabort` with an inventory of surviving trap sites; a per-build trust report (proven, checked, tested, assumed, trusted); `Secret<T>`; `clever gate`, `clever mutate`, `clever sim` | `unsafe` and `extern` are **assumed**: `unsafe_buf.clvr` is "trusted, listed by `clever trust`" (`docs/guides/PROOF_STATUS.md:485`) [src]. `@syscall`, `@sys_global`, `@sys_tls`, `@entry` and `@repr` are **private to the compiler-embedded sys unit** (`Clever/Syntax/Lexer.lean:481`) [src], so user code cannot declare a global, a thread-local or a raw call. No ordered map, no TLS stack, no zstd, no unwinding |
| **Blood** | v0.0.19, pre-alpha, MIT, created in December 2026 | Typed effects (`needs`/`provide`/`fails`), refinement types, property tests with shrinking, **model checking in the language**, simulated file systems and disks with planted faults [src] | Model checking and random tests, not a prover: there is no deductive proof of a function's result, and it is weeks old with known gaps in its ownership checker |
| **Anneal** (Google) | alpha, stage 0, 1,228 commits to 22 Dec 2026 | Rust MIR into Lean 4, "extended to unsafe Rust", over a Tree-Borrows model [sum] | Today "only a small, **pointer-free scalar subset** of Rust without returning calls"; not audited [src] |
| **Keal** (QEDIT) | experimental, Dec 2026 | Charon and Aeneas extract Rust to Lean; the model is generated, not written [src] | Same extraction subset; a methodology for patching what does not extract, not a proof for pointers |
| **Pulse / F\*** | mature | Concurrent separation logic; HACL\* and EverCrypt ship in Firefox and the Linux kernel; `hacl-pulse` re-verifies HACL\* with agents [sum] | A functional language with effects: right for the crypto and parsing cores, not for 80,000 lines of kernel and server |
| **Pancake** | Trustworthy Systems | A tiny imperative language with a **verified compiler** built on CakeML, made for device drivers; proofs by transpiling to Viper [src] | Nothing to cover a VMM's system calls, concurrency or storage; no ecosystem |
| Dafny, ATS3, Bedrock2, CN/RefinedC, Vale, SeaLean, Zigolean | – | various | No raw memory or no systems backend (Dafny); type theory without the automation or the community (ATS3); C or assembly level, which would move us backwards from Rust (Bedrock2, CN, RefinedC, Vale); Lean models of C and Zig of two or three stars (SeaLean, Zigolean) |

Non-candidates, for the record: Zig, Mojo, Carbon, Hylo, Austral, Nim, Go and C++ have no formal verification built in. Axiom Math is a verification service, not a language [sum].

## 3. The three things that decided it

**3.1 The proof has to be about `unsafe`, and only Rust does that today.** `place.rs` and `pagestate.rs` are not safe Rust; they are the pages, the queues and the wiping, and Verus proves them *as shipped*. CleverLang's design puts `unsafe` and `extern` in the list of things a build assumes, and its refinement proof for unsafe code (SPEC-v3 §11.4, stage U2) is not built. Rattle does this properly, and it is the only other one that does — but see 3.2 and 3.3.

The cost of proofs is real, and it is a cost in the *agents*: outside figures say Verus needs a person's judgement, that LLM-written Verus specifications fail in a documented way (ASE 2026, "Beyond Benchmarks"), and that the countermeasures are tooling around Verus (KVerus, StarVerus) [sum]. That argues for making Verus easier to drive, not for leaving Rust.

**3.2 The wall is system calls, not syntax.** seccomp-BPF, Landlock, `fork` and `execveat`, futex, `io_uring`, and registers taken out of a signal frame. CleverLang's own Linux runtime in Clever shows the mechanisms exist in the language — `installFilter`, `allowPath`, `park`, `kernel` — but they sit in the compiler's private sys unit (`Lexer.lean:481`), which is to say: *below* the language, in 448 `unsafe fun` of standard library that a build assumes [src]. Rewriting mote in CleverLang would move the wall from proven Rust into assumed Clever, which is the wrong direction for rule 1 of [CONTRIBUTING.md](../../../CONTRIBUTING.md).

**3.3 Most of mote is not the interesting part.** TLS, HTTP, OCI images, compression, the store's records, the console. No verified language has those, so any rewrite keeps C dependencies or their Rust equivalent — and each foreign function that replaces `rustls` or `zstd` becomes an axiom in the trust report, or 10,000 lines nobody has time to prove.

## 4. What "deepen Verus" means

Nothing in the [work list](verification-work.md) changes. These are the four places the language decision touches it.

| # | Do | Acceptance, and control | List item |
|---|---|---|---|
| D1 | A script that lists every `unsafe` boundary and refuses a new one that has no contract, in the manner of [sums.py](../../scripts/sums.py) | The list is generated, not written; removing a contract makes the step fail. Outside figure to aim past: about 4 % of `unsafe` functions in the Rust core had a verified contract in October 2026 [sum] | 1, 6, 8 |
| D2 | Verus past the heart: the page map's ownership, then the frame counts in `mem` | Each proof runs in `check.sh`; every planted fault of a second reviewer that lies inside it must break it | 7, 9, 13 |
| D3 | The lock protocol as Verus state machines; TLC keeps liveness and the trace check of a real run | A lost wake-up and a second lock order must both be found by a planted fault; `pages/trace.py` still passes | 11, 12 |
| D4 | Run the two trials of §5 | Time-boxed: 12 hours of agent work each, and a page of numbers | – |

Assemblies, `stub.c` and the host kernel stay axioms, listed in [ASSUMPTIONS.md](../../verify/ASSUMPTIONS.md); that is unchanged by this decision.

## 5. The two trials

**T1, the comparison nobody has run.** Take one core that is already proven and pure — the page-state model, or the store's `tree` — and prove the same three properties three ways: in Verus on the shipped Rust, as CleverLang laws, and in Rattle's dialect. Count hours of agent work, lines of specification, and what each could *not* state. Hard limit 12 hours for the first two arms, which is the pilot's limit from [verification-plan.md](verification-plan.md); Rattle is only in it if its toolchain builds within the same budget, which the README puts at 4 to 6 hours before any proof.

That single table decides more than this page can: whether a language with laws beside the code saves proof effort, and whether "proofs down to the bytes" is worth what Rattle asks for it.

**T2, watch three things, until 30 June 2027.** Not a project, a calendar entry.

## 6. When to look again

Revisit only when one of these is true, and say which:

1. **Rattle** gains a maintained home (a foundation fork exists [src]), a **freestanding target** with assembly contracts, and an audit of AnTT's kernel. Then it is a candidate for the kernel's *new* cores, not for a rewrite.
2. **CleverLang 1.0** opens `@syscall`/`@sys_global`/`@sys_tls` to user code, lands the unsafe refinement of §11.4, and stops listing its own unsafe modules as trusted.
3. **Anneal** leaves the pointer-free scalar subset and covers `unsafe` with borrows, in Lean, with an audited trusted base. That is the route that keeps Rust *and* gets foundational proofs, so it is the one to prefer when it arrives.
4. **Verus stalls**: no release and no answer on the issues we depend on for six months, or our fork drifts from upstream with no way back. Then move to the Lean extraction route (Anneal, else Keal) rather than to a new language.

A rewrite of the 83,442 lines is not on any of these paths. A rewrite happens only if owning a language is made part of the product, which is a different decision from this one.

## 7. What this page does not show

* Nothing was built, run or proven here. Every version, date and figure for the other languages is from their documents, their repositories or a search extract, marked [src] or [sum] above.
* Verus's list of unsupported Rust features could not be read in full [sum]. The claim that Verus covers what mote uses rests on `vostd`, which proves the memory management and synchronisation of Asterinas's OSTD for x86-64, RISC-V, LoongArch and AArch64, including RCU reclamation under relaxed memory [src], and on our own two proven files — not on that table.
* The figures for a port — lines, sessions, hours — are **[own]** extrapolations. T1 exists to replace them.
* Speed of the other languages on mote's paths was not measured; their published numbers are theirs, on their machines, and no rule of [CONTRIBUTING.md](../../../CONTRIBUTING.md) allows them beside ours.

## 8. Where this came from

* mote's own evidence: [verify/README.md](../../verify/README.md) (what is proven and how long it takes), [ASSUMPTIONS.md](../../verify/ASSUMPTIONS.md), [verification-plan.md](verification-plan.md), [verification-work.md](verification-work.md), [recommendation.md](recommendation.md), [CONTRIBUTING.md](../../../CONTRIBUTING.md).
* Rattle: `anthropics/rattle` README, `rattle/README.md`, `rattle/docs/THREAT_MODEL.md` [src]; the same repository's licence is Apache 2.0 with LLVM exceptions.
* CleverLang: a clone of `cleverlang/cleverlang` at 0.4.3 (24 Dec 2026) — `README.md`, `docs/book`, `docs/spec/SPEC-v3.md`, `docs/guides/PROOF_STATUS.md`, `Clever/Syntax/Lexer.lean`, `lib/std/src/sys/cleverlibc` [src].
* Anneal: `google/anneal`, `docs/alpha.md` [src]. Keal: `QED-it/keal` README [src]. Asterinas: `asterinas/vostd` README [src].
* Kani and Verus in practice, Pulse and HACL\*, and Blood: summaries and search extracts [sum].
