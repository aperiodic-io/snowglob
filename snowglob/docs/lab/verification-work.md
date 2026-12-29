# Formal verification: work plan

Date: 24 December 2026. From the merge into one kernel on, formal verification works from this list.
Why these properties and tools, what others paid, and the doubts: [verification-plan.md](verification-plan.md). This page says what is done in which order, and when a piece is done. Where the two differ, this page is newer.
Started on 25 December 2026, right after the merge. Hours are agent work, estimated and not measured; the pilot's figures replace them.

## In short

* **Start:** when step 3 of [one-kernel.md](one-kernel.md) is green, and the open changes to the wall are in: place as one type, `Lane::frame()`, the second lock (Landlock) of the workers. Not earlier.
* **Two streams that do not touch the same files.** One proves the heart: who owns a page, and that places are wiped. The other proves the edges: every value that crosses the wall, the filters, durability, locks.
* **First results that count:** the checks on foreign values and filters in the first hours, the pilot capped at 12 hours.
* **Each stream checks the other.** The one who writes a proof never approves its specification, and gets one fault planted that it does not know.
* **After the pilot there is a decision with figures**: go on as listed, or keep models and types and drop proofs of code for page state.

## Priority list

The number is the priority. Whoever is free takes the first open item; if that is blocked, the first open one whose files nobody holds.

| # | What is proven, in plain words | Where | Tool | Hours | Needs |
|--:|---|---|---|---|--:|---|
| 1 | Every number that an isolated process hands us is inside its allowed range, for **all** values, and our kernel never panics on it | `Lane::frame`, `Pages`, `Lane::store`, messages of the starter, results of commands, words of offers | Kani | 2–4 | start |
| 2 | *Ground:* tools pinned and running in our own machines, `spec/`, list of assumptions, check for cheats, part of `check.sh` | `mote/verify/`, `scripts/` | – | 2–4 | start |
| 3 | **Pilot, model:** a page seen in any way is the right page; nobody reads another's bytes | page map, our kernel's table, workers' mappings, queues, limbo, places | Quint, TLC | 2–5 | 2 |
| 4 | The filters of all confined processes let through only the agreed calls, for all inputs | `crates/cpu/stub`, `server/src/sandbox.rs`, `net/src/sandbox.rs` | Z3, checked by Bitwuzla | 3–6 | 1 |
| 5 | **Pilot, code:** a place goes to somebody else only when every byte is zero; the smallest core of page state | `place.rs`, new `pagestate.rs` (about 250 lines) | Verus | 3–7 | 3 |
| – | **Decision after the pilot**, see below | | | 1 | 5 |
| 6 | Guest memory is read once and never looked at in place; lengths and offsets of system calls cannot wrap | new `guest.rs`, `io.rs`, argument checks in `memsys.rs` | types, lint, Kani | 4–8 | 4 |
| 7 | Private memory complete: fork is a copy of one moment, a writable page has one owner | `pagestate.rs`, `mm.rs`, `pool.rs`, `ahead.rs` | Verus | 8–20 | decision |
| 8 | Stored or received bytes, damaged in any way, give an error and never a panic or a wrong machine | `kernel/src/codec.rs`, `fs/src/codec.rs`, store records, DNS and other parsers in `net` | Kani, else fuzzing | 4–10 | 6 |
| 9 | No frame is given out twice, none in use is given back to the host | `mem`: `Bits`, counts, limbo | Verus or Kani | 3–6 | 7 |
| 10 | What was acknowledged is there after any crash, also a second one during recovery | the store that ships | Quint model with crashes, then the planner | 10–25 | 8, store chosen |
| 11 | The same as 7 with several CPUs and commands still waiting | `pagestate.rs`, `Stub` queues | Verus state machines, else model and traces | 7–20 | 7, 9 |
| 12 | The kernel lock always comes back soon, no wake-up is lost, locks have one order | `smp.rs`, `Stub::catch_up`, new `turn.rs` | TLC, Loom | 4–10 | 10 |
| 13 | Isolation as one statement over the proven cores | their interfaces | Verus | 8–25 | 11, 12 |
| 14 | Second wall: no executable page contains an entry to the host | `wall/rules.rs` | Verus, SMT | 10–30 | only if that wall ships |

The order follows damage times how badly tests find it. 1 and 4 come early although they protect less than 7, because they are small, certain, and independent of the pilot. 1 is first of all: on 24 December a wrong check of this kind was on the main branch, and 5 million rounds of a fuzzer had not found it.
10 stands behind 6 and 8 because the crash tests are already strong there.

## The items in detail

Every item is done when: the proof runs in `check.sh`; each planted fault makes it fail; the assumptions are listed; a second reviewer has approved the specification; the product is not slower (`perf-gate.sh`; instruction counts first); and one page of report says what is proven, for what sizes, and what is not.

**1. Foreign values.** First make the list: every place where our kernel reads a word, length or message that a worker wrote, taken from the code by a script, so that a new one shows up. Then one harness per place, any 64-bit value, no assumption about it.
*Planted:* the old `fp + len <= SIZE`; a check without alignment; a length that is one word too long; a lane number that is not checked. *Stop:* a place that does not finish in 10 minutes is split or gets fewer bits, and the report says so.
*Not covered:* two values that change between two reads; the harness lets each read return something new, so reading twice is found.

**2. Ground.** Versions of Rust, Verus, Kani, Quint, TLC, Z3 pinned with hashes; Verus and Kani need another Rust than the product, so the first question is whether our files compile with all three. Proofs live beside the code they are about: **the proven file is the shipped file**, no copy.
The check for cheats refuses `assume`, `admit`, `external_body` and `kani::assume` outside `ASSUMPTIONS.md`. Budget: 3 minutes per change, 15 per merge. *If Verus can't read our files within 3 hours:* say so at once, that decides the pilot.

**3. Pilot, model.** Two machines, two address spaces, two CPUs, three frames, two pages; actions and invariants I1 to I5 as in the plan. The list of everybody who remembers a translation is written by a second reviewer from the code, without seeing the model.
*Planted:* a fork that leaves our kernel's table as it was (real); a used process for any machine (real); a count lowered before the unmaps are done (real); one unknown. The model must also reach the situations it is about: both CPUs running, a frame in limbo.

**4. Filters.** The real bytes of each filter, read from the built program, not from its source. Result: a table that a person can read, call by call, with the allowed arguments, proven equal to the filter. *Planted:* the old filter of the helper, which did not check the full sum of start and length; one that forgets the architecture; one that allows a call at another address.
With it goes what a filter cannot say: which descriptors stay open in a worker, and what Landlock refuses. That is tested, not proven.

**5. Pilot, code.** `place.rs` whole. Of page state only `translate` for private memory, `replace`, `share_all`, `unmap`, `write_ahead`. *Planted:* wiping a part only (real); handing on a used place without wiping. The core then works in the product, and a trace of the test `reads` is accepted by the model.

**Decision after the pilot.** Limit for 3 and 5 together: 12 hours. Go on with 7 and 11 as written if all planted faults failed, also the unknown one, checking takes less than 60 s, and nothing got slower. If the code part alone takes more than 8 hours: keep the model, the types and the traces, drop 7 and 11 as proofs of code, and take items 9, 10 and 12 instead.
If the unknown fault was missed: repair how we write specifications before anything else.

**6. One door to guest memory.** One type that can be read once, one function that copies, a lint that forbids any other way. Then harnesses for start plus length in every call that takes both. This changes many files of the kernel, so it is done in small steps, each behind the whole test suite.
*Planted:* a path read twice (real); `start + len` without a check.

**Known gap that step 7 must close.** All machines of a tenant share one file of frames. The filter of the helper checks where a frame is mapped and with which rights, but not which one (the offset; review of 24 December 2026), and neither does Landlock. That a machine gets only its own frames, or those shared on purpose, therefore rests on `memsys.rs` alone. A run-time check of this is built first; the proof takes over its statement.

**7. Private memory.** One owner for page state, private fields, about ten operations; nothing else can change the frame behind a page. The refactoring comes first, on its own, with all tests and controls of the base. Only then the proof. *Planted:* one fault per operation, and the writable page with two owners.

**8. Decoders.** Total functions from bytes to a value or an error, no input or output inside. Two hours per decoder; after that fuzzing around the clock instead, and the report says which ones were only fuzzed.

**9. Frames.** `find`, `take`, `grow`, `trim`, counts, limbo. *Planted:* a frame counted down twice; `trim` that takes a used one.

**10. Durability.** The store has to be chosen first: today `files` is the default and `tree` an option. A proof is written for one of them only. Model: writes in flight, torn sectors, contents later than their record, rewriting, a crash during recovery, **and showing results before they are durable**, which happened twice on 24 December.
*Planted:* the rewritten log with late contents (real); output shown before the commit (real); a mapping that syncs itself without our knowledge (real). *Stop:* if model and power tests agree and the code part passes 25 hours.

**11. Several CPUs.** The hardest item, and partly without a precedent. Fallback is stated above; it is no failure to take it.

**12. Turns and locks.** Scheduler decisions as a pure function used by the product, by Loom and by the model. *Planted:* the FIFO whose openers woke each other for ever (real); a lost wake-up. Proven is only the bound of a section, not progress of everything.

**13. One statement.** What a customer wants to hear, with all assumptions beside it: nothing machine `n` does changes what machine `m` can read, except time and lack of resources.

## How the work goes

* **Handovers.** A handover is a commit: state, next step, what was tried.
* **Files:** one stream holds `mem`, `cpu/src/place.rs`, `kernel/src/{pagestate,mm,pool,ahead}.rs`, the other the rest. A change to a file under proof is agreed with its holder first. A change that breaks a proof is not merged until the proof or the specification is right again.
* **Specification first, approved by a second reviewer,** who writes down what each line allows and tries to name something bad that it permits. The planted unknown fault comes from the second reviewer as well.
* **Attacked by somebody other than its author.** A proof replaces no test and no attack. A failing test in proven territory stops work there until it is known which assumption was wrong.
* **Reports:** after each item, and every two hours of work: done, hours spent, what failed, what comes next. A fault found in the product is reported at once and before everything else.
* **Words:** never "mote is verified", but "this property is proven for this file, for these sizes, under these assumptions".

## State

| # | State | Hours used | Result |
|--:|---|---|--:|---|
| 1 | started 25 December | 0 | – |
| 2, 3 | started 25 December | 0 | – |
| 4–14 | open | – | 0 | – |

The work went to whoever already knew the code. The author of the native-engine part wrote part of what is to be proven, which makes the approval of its specifications by a second reviewer matter more.

## How long

Items 1 to 5 and the decision: 13 to 27 hours of work. Up to item 12: 53 to 126, without the reviews of each other. Everything beyond the pilot is a guess until the pilot has been measured.
