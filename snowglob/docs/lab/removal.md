# Taking out the JIT, the RISC-V interpreter and `replay`: what loses its test

**Done on 25 December 2026; what is gone, what stays and what stored sessions do: section 5.** Sections 1 to 4 are the list made **before** anything was deleted, read from 8f181d6 of the integration branch. The names in the column "native" are tests that exist;
where I only read them and did not yet break the behaviour to see them fail, the row says *read*. Nothing is deleted until its row says ported, covered or gone with its promise.

## 1. Gone together with the thing they test

These test a translator, an interpreter or exact repetition. No behaviour of the product is left that they would guard.

| Test | What it guards |
|---|---|
| `verify/tests`: decoder (3), evil (16), fast (6), mutation (3), real (3) | the checker of generated machine code |
| `jit/tests`: diff (15), refuses (1), memory (1); units in cache.rs, asm.rs | the translator against the interpreter; its cache |
| `cpu/tests`: diff (6), tlb (2), dead (1); units in interp.rs, fp.rs | decoder, floating point and address cache of the interpreter |
| `cpu/tests/stack.rs` (2) | host stack used by an engine for guest code; natively guest code never runs on our stack |
| `kernel/tests/abi.rs`: slicing_is_invisible | the same state for every length of a slice: needs exact instruction counts |
| `kernel/tests/images.rs`: postgres_is_deterministic, postgres_boot_is_deterministic | exact repetition |
| `server/tests/server.rs`: the four `*_replay` | `--durability replay`; each has `_delta` and `_tree` beside it |
| `server/tests/server.rs`: a_log_of_another_engine_version_is_refused | becomes: a stored directory of kind `replay` is refused by name and left untouched |
| `scripts/replay.sh`, `scripts/replay/`; steps `replay`, `aarch64-gnu`, `aarch64-musl`, `pages` of check.sh; the interp/JIT half of perf-gate | the same result on other processors and page sizes. **ARM hosts lose every test** until the port |
| `real.rs`: clones_are_random_and_replays_are_not, the second half | exact repetition; the first half (copies draw differently) stays |

## 2. A behaviour of the product, already tested with the native engine

| Test | Native |
|---|---|
| `jit/tests/machine.rs` (3), `cpu/tests/smc.rs` (5), abi.rs: changing_code, code_pages_across_slots, clones_run_their_own_code | *read:* `naps`, `reads` ("what our kernel reads after a fork is new"), lag `cow`, `fork`, `replace`; real.rs a_session_with_writable_code_is_recovered. None **writes code and runs it in a copy**: see 3 |
| abi.rs: kept_translations_do_not_leak | *read:* test.sh "control, old translations kept after a fork", "a later machine finds no file of an ended one", "places not wiped" |
| abi.rs: instances_have_their_own_randomness | real.rs running_programs_do_not_repeat_secrets, numbers_drawn_while_copies_are_made_are_never_drawn_twice (with control) |
| abi.rs: large_writes, files_in_memory_are_memory | *read:* test.sh "small writes to the output", "what no limit counted: files, names, queues" |
| images.rs: programs, postgres_survives_save_and_restore | real.rs shell_python_history_and_recovery, postgres_keeps_every_acknowledged_commit |

## 3. Nothing native covers it: to be ported to amd64 before the deletion

| Test | Why it matters | Port |
|---|---|---|
| **abi.rs: corrupt_input_is_rejected_or_harmless** | damaged stored machines are refused or harmless (rule 4). `Machine::decode` has one caller in `pk`, with intact data only | same mutations on a machine of amd64 programs, stopped at rest |
| **abi.rs: hostile_system_calls** (`fuzz.c`) | random calls never bring our kernel down, limits hold, the state survives saving | run `fuzz.c` through `smp::run`, 1 and 4 CPUs |
| **abi.rs: save_and_restore_anywhere, delta_encoding_and_forks** | saved, read and saved again is the same; a delta is smaller and equal | stop after random times instead of instruction counts; compare the encodings of a machine at rest |
| abi.rs: files, pipes, signals, procs, clock, net, caps, caps_and_exec, exec | our answers are Linux' | the same programs, natively and here; the reference gets better (the host's Linux instead of qemu). `signals.c`, `alias.c`, `codepaths.c`, `codeslots.c` contain RISC-V code |
| **outbound.rs** (8) | connections to the outside with a scripted host: reset before and after going back, close while connecting | the same script over `smp::run`; real.rs covers only the way that succeeds, limits and going back |
| hostile.rs: bombs | a guest that takes all it can pays for it, in memory and time | `pk greedy` covers files, names, queues, watches, sockets, pipes, threads (*read*); the rest of `bomb.c` is ported |
| abi.rs: time_can_jump, proc_is_finite | timers after the clock was set; /proc ends | as they are |
| new: code written in a copy | section 2, first row | `wxclone.c` and `rewrite.c` with amd64 code |
| `template/tests/build.rs` (6) | prepared machines; `watch.rs` finds programs that keep random numbers by looking at each call **through the interpreter** | the finder needs another place natively: our kernel answers `getrandom`, so it can tell it itself |

Unchanged, because they never needed an engine: the units of mem, fs, net, oci, store and server.

**State of the ports (25 December 2026).** `abi.rs`, `outbound.rs` and `hostile.rs` run on the native engine: 25, 8 and 1 tests, all pass, with
`cargo test --release -p mote-kernel --features native --test abi --test outbound --test hostile`. The guest's programs are amd64 and the reference is the same
program run directly on the host. Planted faults they found: `sane` left out, processes, signal mask, reseeding, a clock that jumps, files shared with a copy, one
number for all copies, the address cache not shared out, pages that moved not told (`share`, `moved`). The seven that had found
none got one each: `scripts/plants.py` plants a fault in the engine and runs the test that must notice, and all seven do
(clones_run_their_own_code, proc_is_finite, large_writes, delta_encoding_and_forks, changing_code, kept_mappings_do_not_leak, hostile_system_calls).
What they miss: the fault "a process keeps the page of a file that has moved" is noticed by changing_code and clones_run_their_own_code only by luck,
since a freed page is often given out again at the same place; kept_mappings_do_not_leak finds it each time. New: `no_number_in_a_snapshot_is_trusted` and
`a_machine_that_ran_is_never_refused` (after each step, not at each instruction). Gone without a successor: slicing_is_invisible and the determinism of Postgres.

## 4. Found while listing

* `scripts/check.sh fast` runs its unit tests with the default build, which is the JIT: the native kernel's own unit tests are run by nobody but the native commands.
* The two tests that put damaged machines and random calls into the kernel, a thousand rounds and sixty seeds at a time by default, have never run against the native engine (they drive the machine with `run_on` and the interpreter).
* A machine at its memory limit ends **the process that wants the next page**; Linux ends the largest. So a small process can go because of a big one
  (`shared.c`: its parent that only waited, 1 of 6 runs on 4 CPUs). Written into KNOWN_ISSUES.

## 5. Done

The last commit with everything below is **f9de542c**.

**Gone:** `crates/jit`, `crates/verify`; of `crates/cpu` the decoder, the interpreter, its floating point and the RISC-V vdso; of `crates/kernel` the loop on one
CPU (`run.rs`), `riscv.rs`, the software slots, its examples and `tests/images.rs`; `scripts/replay*`, `pagesize.sh`, `aarch64-musl-cc`, the old
`perf-gate.py`; the steps `replay`, `pages`, `aarch64-gnu` and `aarch64-musl` of `check.sh`; `--engine jit|interp` and `--durability replay`; programs that only drove
those engines: `postgres/bench`, `runtimes/runner`, `python/compare`, `mmu`, `bench/embed`; the documents VERIFIER and JIT_ABI.

**What remains of `crates/cpu/src`:** `calls`, `enter`, `native`, `place`, `regs`, `weigh`, the stub, and in `lib.rs` the registers and the table of what a guest may
touch. The points of the outside review about `interp.rs`, `exec.rs` and the interpreter's `FP_BYTES` concerned files that are gone.

**Feature `native`** keeps its name for the time being and is the default, so old commands go on working; without it, or on another processor or system, the build stops
with a sentence that says why. The switches in the code go in a commit of their own.

**Stored sessions.** `crates/server/tests/upgrade.py` stores with f9de542c and goes on with this version, and back again:

| Directory | What happens |
|---|---|
| native engine, `delta`, store `files` or `tree`, server stopped or killed | sessions, copies, snapshots and the memory of running programs go on, in both directions |
| engine for RISC-V, `replay` or `delta`, stopped or killed | refused with the reason; no file changed (hash of each file before and after); the old version goes on with it |

The name of the layout is a hash over source text, and the text of one writer changed while its bytes didn't. So that sessions survive, `SAME` in `crates/server/layout.rs` keeps the
old name for exactly that text.

**Lost without a replacement:** exact repetition; everything on arm64; hosts with pages of 16 or 64 KiB; the suite in `compat/`, whose programs and expected
results are for riscv64; the adapter that measured mote in `bench/`; the budgets of PERF.md, which the old gate checked against a baseline.

**Speed before and after** (f9de542c against 4dc0c01a, `scripts/perf-gate.py`, one machine with 4 CPUs, in turns, 5 rounds; rows with * 14 rounds; nothing else running;
new divided by old, more is worse). The new side also has the earlier commits of this branch, among them the one that has a process ready before a snapshot is returned to.

| | old | new | ratio | 95 % interval |
|---|--:|--:|--:|---|
| 1,000 short programs * | 1,051 ms | 1,042 ms | 0.993 | 0.967 to 1.020 |
| make -j4 | 3,783 ms | 3,692 ms | 0.972 | 0.917 to 1.031 |
| Postgres, read / write | 105.7 / 515.5 us | 105.5 / 523.8 us | 0.991 / 1.013 | 0.960 to 1.023 / 0.940 to 1.093 |
| Go build | 6,492 ms | 6,614 ms | 0.983 | 0.881 to 1.098 |
| 200,000 writes of a byte | 1,311 ms | 1,297 ms | 0.983 | 0.921 to 1.049 |
| 8 copies of 100 MB answer * | 25.9 ms | 25.9 ms | 1.026 | 0.973 to 1.082 |
| tsc on Alpine * | 8,073 ms | 8,091 ms | 1.003 | 0.964 to 1.043 |
| poll and socket, there and back | 24.5 us | 24.4 us | 0.999 | 0.973 to 1.025 |
| checkout / undo, 100 MB | 9.4 / 9.1 ms | 8.9 / 9.2 ms | 0.989 / 1.047 | 0.914 to 1.069 / 0.968 to 1.131 |
| first answer after a checkout | 3.6 ms | 2.2 ms | 0.589 | 0.525 to 0.660 |

No loss is shown. A loss of 5 % is excluded only where the interval ends below 1.05: not for Postgres writes, Go, copies, checkout and undo.
Control: with a planted delay of 10 % the gate found 2 of 3 cases in 5 rounds and called the third (writes of a byte, 1.090, 1.029 to 1.154) unclear. So 5
rounds are few for a loss of 10 %.
