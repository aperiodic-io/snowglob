# Making the native engine portable

**Status — proposed work, no production changes yet.** The [experiments](ARM64.md) cover Linux reference programs and lower crates. [PORTING.md](PORTING.md) remains the support statement. Paths here start in snowglob/. The baseline for this analysis is 8cf2edd. Use the actual merge base for every change.

**First assignment.** The engine maintainer takes P0 on an amd64 Linux runner. The release maintainer reserves an arm64 Linux runner with 4 KiB pages and a second arm64 CPU family for qualification. Start P1's test inventory while P0 is open. Do not mix the clock repair with moving files.

**Two delivery decisions.** Ship the amd64 refactor on its own after P5. Keep arm64 unavailable to users until Q2. A platform means a native Linux host and guest of the same architecture. No cross-ISA execution, larger host pages, host macOS support or cross-ISA resume is in scope. No new runtime backend selector.

## Work queue

Rows are PRs in dependency order. A row is done when the named owner has attached the evidence below, the required checks pass and an independent reviewer has cleared the final change where required by [CONTRIBUTING](../../CONTRIBUTING.md). Mark a row complete only after merge. Link the PR and evidence when checking one off. Never rely on a passing aggregate when a required case did not run.

| Done | PR | Accountable area | Requires | Estimate, engineer-days | Exit decision |
|---|---|---|---|---:|---|
| [ ] | P0 Clock ownership | flurry + crystal | current main | 2–5 | Engine safety contract restored, baseline green |
| [ ] | P1 Migration checks and fixtures | tools + storage | P0 | 1–2 | Planted leaks detected, baseline fixtures reopen |
| [ ] | P2 Register operations | flurry + crystal | P1 | 2–4 | Shared call paths use named operations |
| [ ] | P3 Guest Linux ABI | crystal | P2 | 2–4 | Generic syscall and file logic no longer assumes amd64 |
| [ ] | P4 Worker and host ABI | dome + flurry | P2 | 2–4 | Worker builds and confinement verified after extraction |
| [ ] | P5 Storage and dependency boundary | storage + tools | P3, P4 | 2–4 | Existing amd64 machines upgrade and roll back unchanged |
| [ ] | A1 Confined arm64 worker | dome + verification | P5 | 4–8 | Real arm64 worker probe and filter controls pass |
| [ ] | A2 First static guest | flurry + crystal | A1 | 4–8 | Static guest runs through the actual engine |
| [ ] | A3 Linux programs | crystal + fs | A2 | 5–10 | Dynamic programs and reference probes agree with Linux |
| [ ] | A4 Live copy and restart | flurry + storage | A3 | 6–12 | Same-profile copies recover independently, foreign state refused |
| [ ] | Q1 Images, automation and packages | server + release | A4 | 3–6 | Both target artifacts install and upgrade on matching hosts |
| [ ] | Q2 Qualification | release + independent reviewers | Q1 | 8–16 | Signed release decision for the exact candidate |

**Estimate.** P0 is a separate existing blocker. P1–P5 total 9–18 days, A1–A2 another 8–16, A3–A4 another 11–22 and Q1–Q2 another 11–22. Budget **39–78 engineer-days for the port, 41–83 including P0**. The first guest is 19–39 days including P0. This supersedes the exploratory 31–62 day range because the plan now budgets separately for compatibility fixtures, enforcement, and a confined worker before guest bring-up. These are planning judgments for one engineer familiar with the system. Hardware lead time, reviewer availability and remediation of new findings are additional. P3 and P4 can proceed concurrently after P2 with separate owners. Rebuild and review their combined diff before P5. For a join use `python3 -I scripts/lost-lines.py FINAL BRANCH` with the actual joined revision and each branch tip. Inspect every hit.

Re-estimate at P5 from actual extraction effort, at A2 from observed host behavior and at A4 from the CPU profile matrix. Record elapsed engineering effort separately from blocked days. If a target needs weaker confinement, a new persistence format for existing amd64 data, or guest-visible semantics outside the agreed limits, stop and get a new design decision. Keep the last supported build available.

## Destination and permitted dependencies

Use Rust target configuration to select one implementation per crate. The build host may differ from the target. Build scripts select using Cargo's target variables and reject unsupported triples. Keep the native feature as an execution mode. Module names below are proposed. Each leaf under a target is compiled only for that target.

```text
crates/
  flurry/src/
    native.rs                 shared worker lifecycle and scheduling handoff
    arch/mod.rs               target selection, safe register API
    arch/{x86_64,aarch64}/
      mod.rs  regs.rs  frame.rs  stop.rs  clock.rs  wire.rs
  crystal/src/
    arch/mod.rs               selected Linux ABI, common decoded types
    arch/{x86_64,aarch64}/
      mod.rs  calls.rs  files.rs  signal.rs  trace.rs  elf.rs
    vdso/                     per-target source, builder and guest image
  dome/
    src/arch/mod.rs           target selection for host ABI
    src/arch/{x86_64,aarch64}.rs
    stub/arch/{x86_64,aarch64}/   target headers and entry code
    stub/                     common protocol, lifecycle and policy
```

- **flurry** owns the concrete register representation, worker-frame access, CPU capabilities and instruction-cache synchronization. Keep address-space ownership, invalidation, locks, scheduler and shared-page lifetime in common code. A stop returns a checked value to the shared handler. No host address, worker pointer or target-specific signal-frame offset crosses into crystal.
- **crystal** keeps its existing dependency on flurry and fs, stays safe Rust and sees only reviewed public operations. Its selected ABI owns guest numbers, layouts and guest signal/tracing semantics. Use named target-specific value access for the matching signal and tracing modules. Do not expose a writable register slice to shared code. Guest values never select a host syscall.
- **dome** owns worker entry, role policies and host filter installation. Factor actual target differences out of broker.rs, sandbox.rs and walls.rs while preserving one role policy. Keep flurry/src/enter.rs and procs.rs as the existing reviewed doors. Neither dome nor flurry imports crystal. No new common crate or build-time code generator is needed.
- **mold** owns native image-platform defaults and host file flags. The server and scene consume that choice. Packaging maps Cargo target to artifact labels and must agree with the program. Keep storage independent of register internals. Existing optimized implementations in flake and storage may retain target-specific intrinsics behind their private interfaces.

### Register and syscall contract

Proposed signature sketch. Keep RegsPlace and the current re-export path during conversion. Only publish methods required across crates. Review each new item in [SURFACE.md](../crates/flurry/SURFACE.md). The mock trait in [the experiment](../tests/port/arch.rs) exists to test two layouts in one process. Production uses a single concrete Regs type with private fields.

```rust
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawCall {
    pub number: u64,
    pub args: [u64; 6],
}

// Proposed inherent methods on the selected Regs type
// fn raw_call(&self) -> RawCall
// fn finish(&mut self, result: u64)
// fn restore_call(&mut self, entered: RawCall)
// fn pc(&self) -> u64
// fn sp(&self) -> u64
// fn set_sp(&mut self, value: u64)
// fn set_tls(&mut self, value: u64)
```

| Transition | Required behavior |
|---|---|
| Worker stop | Validate the frame once into owned register state. Keep the raw number and all six arguments, including high bits. Interpret the PC according to the selected backend. |
| Guest entry | Keep existing ptrace entry ordering. At the dispatch point capture the effective raw call after permitted tracer edits. Guest filters see the raw guest ABI before translation. Translate once per dispatch attempt. |
| BLOCK or MORE | Preserve arguments, deadline, partial progress and existing resumed-call semantics. Keep the call in unmodified saved registers where possible. Do not add a persisted field to amd64 Task during extraction. |
| Completion or DONE | Write the result exactly once, respecting partial I/O. DONE leaves the replacement context intact. A child receives zero in its result register with independent stack and TLS. |
| Signal, restart or tracer edit | Preserve the entered values before overwriting an aliased result. Restore only on an actual restart. The target adjusts the PC exactly once. Respect modified signal contexts and trace results. No repeated side effect or second filter decision on an ordinary resume. |
| Checkpoint | Store the target's complete resumable state. Reject unknown versions, lengths or CPU features before installing any state. Validate decode independently of ABI serialization for ptrace. |

Keep a target-neutral decoded call for common dispatch. Route target-only calls through the selected crystal module. Move the current 2000–2999 amd64 dispatch convention behind that boundary so an arbitrary guest number cannot select it by accident. Preserve errno ordering and existing namespace rules. Separate Linux guest flag decoding from the host open flags used by the image helper.

### Build and test matrix

| Stage | amd64 Linux | arm64 Linux | Refusal or control |
|---|---|---|---|
| P0–P5 | Default and hostile GNU builds, static musl candidate at P5 | Lower-crate [reference runs](../tests/port/README.md) only | The product still refuses unsupported targets |
| A1 | Same as P5 | Native dome worker and controls | Skip or wrong architecture cannot satisfy the filter gate |
| A2–A3 | Same as P5 | Explicit experimental pk build, matching guest binaries, one and several CPUs | Production packaging rejects the experimental build |
| A4 | Same as P5 plus foreign-state fixtures | Experimental engine tests on two CPU families | Foreign architecture, profile or page size rejected before use |
| Q1–Q2 | Native GNU and musl release tests | Native GNU and musl release tests | Negative cases on unsupported page sizes, mixed artifacts, foreign state and missing prerequisites |

The first ARM runner must identify itself as Linux aarch64 with 4096-byte pages and run native instructions. Use a second independent machine for CPU-dependent assumptions. Keep the tests with larger pages on hosts configured for them. A simulated refusal is useful during development and leaves the hardware case open. In CI keep privileged host and filter checks on isolated, disposable machines running reviewed revisions.

## Implementation cards

The letters in parentheses refer to the check recipes below. All rows also require B. New test names and files in these cards are deliverables, not existing checks.

### P0 — clear the existing clock boundary first (S, N, M, U, P)

- Reproduce the current surface report on the merge base. At 8cf2edd crystal/src/exec.rs uses page_ptr for clock allocation and retrieval. crystal/src/turn.rs supplies a raw pointer through flurry/src/smp.rs. If main has changed, verify any replacement against the same tests.
- First add a compile-fail case to flurry/src/closed.rs for supplying an arbitrary clock location. Extend crystal/tests/abi.rs around the existing clock copy and memory-pressure cases. Exercise concurrent reads during copy, unmap, restore and frame reuse. A planted stale-ownership fault must produce an observed wrong value.
- Replace the pointer callback with an engine-owned operation scoped to a validated, live machine page. Keep accounting, copy-on-write and invalidation on the normal page path. No address escapes the guard. Update CONTRACT.md and SURFACE.md. Do not waive the surface check. Keep this security repair independent of the port.

### P1 — make regressions visible before moving code (S, U)

- Freeze an amd64 reference executable, its version output, CPU profile and a disposable fixture corpus outside the repository. Include a blocked syscall, signal state, child with TLS, open files, snapshot and fork. Save expected guest outputs and register bytes. Prove the current binary reopens its own fixtures before comparing revisions.
- Add scripts/arch-boundary.py and a planted-test mode. Begin with a reviewed list of existing exceptions keyed by path, symbol and reason. Detect new shared register slots, hardcoded architecture labels, backend imports, raw target syscall numbers and architecture branches outside selectors. Distinguish shared Linux operation IDs from raw ABI numbers. Match syntax or compiler output where possible. A text scan alone cannot prove containment.
- Test a legal target leaf and a shared caller, then plant a leaked slot, misplaced target branch, renamed file crossing domains, unsupported target and missing proof input. The check must identify each expected failure. Use compiler privacy and compile-fail tests for the actual boundary.
- Wire the check and its planted tests into scripts/check.sh and CI. Cover new files in scripts/risk.txt, review.py, affected.txt and proof inputs. Run scripts/affected.py --self-test and scripts/review.py --self-test. Protect the checker itself. Clearances must cover the old and new locations for a move. No increased exception list in a port PR.

### P2 — encapsulate register access (S, N, U, P)

- Port both [call tests](../tests/port/calls.rs) to the real amd64 Regs. Add sentinel tests for every untouched register, partial completion, interrupted call, tracer-edited args, clone result and restart PC. Compare against native Linux. A missing original argument must fail a test that actually resumes.
- Move flurry/src/regs.rs into the selected backend. Adapt native.rs, lib.rs, hands.rs, smp.rs profiling and pk/src/bench.rs. Convert crystal/src/kern.rs, turn.rs, proc.rs, signal.rs and ptrace.rs to the methods above. Keep code that genuinely needs target registers in crystal's target leaf. Make the backing fields inaccessible to shared callers in this PR.
- Move the existing amd64 register codec beside its private fields, preserving writer text and byte order. Leave generic codecs in wire.rs. Check the wire fixtures before and after the move. Remove public slot constants after the last user. Add compile-fail tests for direct slot access. Delete corresponding P1 exceptions.

### P3 — isolate the guest ABI (S, N, U, P)

- Add native comparison cases for the same raw flag bits through open, fcntl and stat, epoll payload offsets, filter inputs, unknown calls, ELF rejection, signal return and tracing. Include the aliases seen in [the measured table](ARM64.md). Verify failed calls leave no resource or file change.
- Split crystal/src/amd64.rs by responsibility into the target leaves above. Have lib.rs load arch/mod.rs as the selector and move the special dispatch arm out of dispatch.rs. Convert vfs.rs and io.rs flag handling together, including O_LARGEFILE reporting and composite flags. Audit exec.rs, procfs.rs, filter.rs, memsys.rs, ptrace.rs and signal.rs for remaining target assumptions. Keep the vDSO source, rebuild command and output paired.
- Update scripts/sums.py and its baseline for moved functions in the same commit. Check the old and new inventories explicitly. A disappeared proof or arithmetic check blocks the move. Require zero shared guest register indices and no new raw numeric host flags.

### P4 — isolate the worker ABI (S, N, W, M, U, P)

- First record the existing worker-frame round trips, filter decisions by role and malformed-frame refusals. Preserve both normal and planted dome probe builds. Test C and Rust agreement on size, alignment and field offsets for every shared record.
- Move target constants, Lane frame decoding, register load/store, Stop decoding, FP discovery and target clock operations from flurry/src/native.rs into its selected backend. Keep the shared lifecycle and synchronization in place. Move dependent proof harnesses with the shipped implementation. Audit calls.rs, shadow.rs, enter.rs and procs.rs without changing the order of confinement.
- Split dome/stub/{abi.h,calls.h,enter.h,pool.h,stub.c} only where the CPU matters. Select compiler, flags and headers in dome/build.rs and stub/build.sh from the build target. Verify every probe uses the same target. Match policy outcomes on amd64 and require the planted faults to be detected. No new permission is part of this extraction.

### P5 — freeze the compatibility boundary (S, N, M, U, P)

- **First regression case.** Add a fixture to the base-server layout tests with a second backend's encoder. Changing only that encoder must leave the amd64 layout ID unchanged. Changing the selected writer or a shared field must change the appropriate ID. Unknown backend directories must fail inspection.
- base-server/layout.rs currently walks Rust sources recursively regardless of cfg. Select common files plus exactly the target subtree for layout calculation in base-server/build.rs. Test the actual selected source list. Keep the engine fingerprint separate from the storage identity. Preserve the existing amd64 data line, including size and parts in hub.rs. A source rename may change the engine fingerprint. Use SAME only after byte comparisons and bidirectional upgrade evidence.
- Finish isolating the register codec from flurry/src/wire.rs behind the target boundary. Its current decode sets x[0] to zero. That rule is amd64-specific and would erase arm64 argument zero. Write the nonzero x0 round-trip test first in A4, when adding the arm64 reader. Keep ordinary codecs shared. Recheck crystal/src/state.rs and codec.rs.
- Join P3 and P4, inspect scripts/lost-lines.py results and rerun combined gates. Remove transitional accessors and exceptions. Require a clean build with no arm64 source selected, including builds with hostile. **This is the separately releasable amd64 milestone.**

### A1 — verify confinement on actual arm64 Linux (W, M)

- Start with a failing arm64 build of dome and target-specific tests of the existing role policy. Port worker entry, headers and filter expectations as a reviewed unit. Reject unsupported page size, endianness and address layout before starting a guest. Test the refusals independently from the success path.
- Extend verify/filters/run.sh, capture, table, kernel comparisons, proofs and planted checks for native arm64. The current x86-only runner exits 77 on arm64, which counts as not run. Require the real probe, its controls and independent review on both hosts. Test clean worker reuse and inherited descriptor cleanup. Do not substitute emulation for hardware evidence.
- Keep flurry's unsupported-host guard for arm64 until A2. Add a dedicated native arm64 CI job for the standalone dome target here, then extend it in A2–A4. Port the normal and planted surface metadata target selection before running the A2 kernel checks. Where rules require atomic changes to both sides of the worker protocol, land the compatibility changes together and keep the intermediate build unavailable to users.

### A2 — first real guest (S, N, W, M)

- Add a static guest that validates arguments, writes a known response, exercises a real stop and exits with a checked status. Check it first on Linux, then through pk. Require a Linux-matched signal interruption and no repeated effects. Failure to enter the guest is not a successful refusal test.
- Implement the arm64 frame and call adapters, minimal guest ELF and ABI support, thread state and executable-page publication. Verify address limits in flurry and seal together. Handle host capabilities explicitly. Ensure a safe refusal for any incomplete feature. Keep server startup, snapshots and public packages disabled on arm64. Require explicit build-time opt-in for the development target. Add a packaging test that rejects this configuration even if the existing runtime switch scan is clean.
- Unblock the actual pk dependency graph first. pk depends directly on mold. Replace the x86-only host flag constants and guard in mold/src/remote.rs with tested native values before attempting the arm64 pk build. Verify symlink and temporary-file handling. Build the minimum complete crystal backend required for compilation, with explicit refusal of incomplete operations. Make the test runner architecture-aware before interpreting results. Address pk/src/main.rs timing assumptions and agent/src/main.rs root selection. Re-run amd64, including filter checks. **Stop here to price the remaining work from a functioning confined guest.**

### A3 — validate the Linux ABI (S, N, W, P)

- Port the matching crystal leaves and vDSO. Compare native and guest executions of tests/port/abi.c and context.c, with the same libc and compiled binaries. Supply procfs in both. Add them to the real guest harness with a timeout. Include interrupted and restarted I/O, alternate signal stacks, tracing, TLS, flags, threads and dynamic loading.
- Run a static utility and dynamic shell, Python and Git from digest-pinned images. Record explicit refusals separately from wrong values. Expand tests/upstream selection for this target. No unsupported ABI may silently succeed. Keep server and persistence gates shut.

### A4 — qualify copy, state and restart (S, N, W, M, U, P)

- Define the arm64 state name as a distinct architecture, schema revision and CPU profile. Start with a conservative set of supported state. Expose a CPU capability only if the worker can preserve it across all supported operations. Resolve vector lengths, pointer authentication, thread state, timers and optional extensions explicitly. Refuse incompatible configurations before guest entry or restore.
- Add real fixtures for same-profile success, wrong ISA with matching byte length, mismatched profile, truncated state and unknown revision. Exercise both directions using native hosts and disposable directories. Recheck that a failed restore is repeatable and leaves the original usable. Include nonzero x0, blocked calls and live service state.
- Test executable-page changes, frame reuse, fork under load and worker replacement across two CPU families. Require a control for each isolation or ordering claim. Review every shared-memory handoff. The reference-count model covers only that protocol. Enable persistence for the experimental build only after these results.

### Q1 — integrate server, images and distribution (B, N, W, U, R)

- Test wrong-architecture and multi-platform OCI manifests first. Use one selected platform in mold/src/lib.rs, scene/src/builder.rs and base-server/src/tmpl.rs. Repeat the A2 image-helper flag tests through the server. Check server check.rs, serve.rs and main.rs diagnostics and startup refusal. Exercise a real image through the HTTP API.
- Extend scripts/lib.sh, scripts/check.sh, scripts/surface.py, toolchain checks and CI to build and test each target natively. Today host(), the musl step and surface metadata assume x86_64. Update both normal and planted paths. Keep target caches separate and label logs with the actual runner and target.
- Add aarch64-unknown-linux-musl in packaging/release.sh, OCI labels in image.py and target-aware assertions in try.sh. Verify deb.py's existing mapping. Build one target per native job in isolated output directories. release.sh clears its destination and runs the matching binary to learn metadata. Collect artifacts outside that directory. Never reuse one target's data line or overwrite another target's manifest. Remove temporary build switches only when the production paths pass. Keep publication disabled.

### Q2 — qualify the candidate (all gates)

- Run the full matrix below on both targets at one immutable revision. Attach native logs, proof scope and assumptions, performance results, artifact hashes and independent review disposition. Verify upgrade, recovery and rollback using the staged artifacts.
- Meet [the release gate](ROADMAP.md#release-gate) and [release procedure](RELEASE.md). A missing suite, silent wrong result, new unreviewed assumption, isolation or durability failure blocks promotion. The release owner records go or hold separately for each platform. Publish the exact host and CPU profile limits in PORTING.md, INSTALL.md, LIMITS.md and release notes only after approval.

## Check recipes and evidence

Run from snowglob/ in a clean checkout. Use separate disposable Linux VMs for privileged tests. Keep the prior binary, logs and fixture directories outside the working tree. Recipe B sets BASE. Set OLD to an absolute path to the executable built from BASE on this host. For P5 also compare against the pre-extraction P1 reference. On first arm64 qualification, use two independent candidate builds for same-revision recovery and report previous-version upgrade as inapplicable until a prior arm64 build exists. Pin the toolchain, test image digests, matching guest binaries and the supported machine profile before collecting results. For scripts that need images set SNOWGLOB_REAL_DATA to the prepared data directory. Never use a customer store.

**B — baseline for every PR.** Follow the test-first policy. Run on supported amd64 throughout. Before Q1, arm64 runs only the specific bring-up targets described below. Save the first failure, including whether the test body ran. A pure move instead records the before-and-after comparison. Use the affected output to select additional suites. Run these blocks in order in the same shell on applicable targets. Interrupt on an unexpected failure, then collect independent checks separately. Keep the full candidate run unfiltered.

```sh
set -eu
ulimit -c 0
BASE=$(git merge-base origin/main HEAD)
git status --short
git rev-parse HEAD
uname -sm
getconf PAGE_SIZE
rustc -Vv
python3 -I scripts/affected.py --diff "$BASE" HEAD
scripts/check.sh fast
```

**S — architecture and public surface.** From P1 run `python3 -I scripts/arch-boundary.py` and `python3 -I scripts/arch-boundary.py --plant`. Keep the built-in checks below. A target that cannot yet build the whole kernel runs the component checks and records the rest as not run. P5 requires the full amd64 set. Q1 requires both sets.

```sh
cargo test --locked --doc -p snowglob-flurry
python3 -I scripts/surface.py
python3 -I scripts/surface.py --plant
python3 -I scripts/sums.py
python3 -I scripts/sums.py --plant
python3 -I scripts/controls.py
python3 -I scripts/controls.py --plant
```

For the first inventory run the following from snowglob/. Review every hit, including profiling and test callers. This query is a starting point only. For example, it misses reads through a local alias and the decoder's local x array.

```sh
git grep -nE '\.x\[|\bRET\b|\bINSN\b|\.fcsr\b|\.fp_bytes|\bREG_[A-Z]+' -- 'crates/*/src/*.rs'
git grep -nE 'linux/amd64|x86_64|target_arch|amd64_only' -- crates scripts packaging verify
```

**N — guest semantics.** Rebuild the binaries before server tests. Run the new acceptance cases first and capture the Linux control and guest outputs. Use the quick hostile suite during development and the complete suite for changed boundaries and release. A2 and A3 require an isolated arm64 pk build and explicitly enumerated runnable cases until the workspace builds. Do not count unported cases.

```sh
cargo build --locked --release --workspace --bins --examples
cargo test --locked --release -p snowglob-crystal --test abi
cargo build --locked --release -p pk --features hostile
tests/native/test.sh "" quick
```

**W — confinement.** Rebuild the server with the N recipe before capturing its filters. Run dome tests, the real worker probes, filter comparison and planted checks. Verify the controls fail for the intended missing protection. Include the normal, hostile and shipped static configurations. Check that the release program contains no test switches. For A1 the existing filter runner requires a server. Add an arm64 standalone worker capture harness with the same comparison and fault controls first. Require the complete server capture by Q1.

```sh
cargo test --locked --release -p snowglob-dome --lib
verify/filters/run.sh
verify/filters/run.sh plant
python3 -I scripts/switches.py --program target/release/snowglob
```

**M — memory and ownership.** Run scripts/ordering.sh, the book runtime checks and the model and planted proofs identified in [verify/README.md](../verify/README.md). Run changed proof targets on shipped files. Record file, sizes, assumptions, features and actual prover result. Require cache-cold candidate verification with SNOWGLOB_PROOFS_ANEW=1. Add targeted hardware tests for handoffs and executable-page visibility beyond the reference-count proof. No stale mapping, cross-copy change, reuse leak or missed planted fault is acceptable.

**U — persistence.** Run on matching CPU profiles. Compare data lines and bytes of deterministic codec fixtures, then run the behavioral upgrade test in both directions. Record fixture hashes before and after each refusal, including files that upgrade.py deliberately omits. Use a separate negative test for cross-target refusal. Never invoke a foreign executable as a proxy for its state. Before Q1, A4 uses the engine checkpoint harness for arm64, followed by server tests in Q1.

```sh
: "${OLD:?set OLD to the reference executable}"
cargo build --locked --release -p snowglob-base-server --bin snowglob
NEW="$PWD/target/release/snowglob"
"$OLD" version
"$NEW" version
python3 -I crates/base-server/tests/upgrade.py "$OLD" "$NEW" "$(mktemp -d)"
```

**P — performance.** For hot path changes run scripts/perf-gate.sh --against "$BASE" on the same host, five alternating rounds, p50 and p99 with correct results and other load recorded. A loss above 5% outside noise needs an explicit trade-off decision. On the first arm64 cut there is no previous engine baseline. Record Linux reference results separately, then pin the first runnable arm64 revision for subsequent comparisons. Never infer speed from emulation.

**R — distribution.** Q1 exercises the package and upgrade steps of [RELEASE.md](RELEASE.md) on clean staged outputs. Q2 runs scripts/check.sh full with no selection or skips on each native target, then repeats the release procedure. Reconcile test names and counts against the expected inventory, including ignored tests rerun elsewhere, platform skips and empty matches. Include real images, hostile controls, crash and power-loss tests, SDKs, Postgres and soak logs. Verify the staged program's identity matches its platform, manifest and supported data profile.

## Rollback and handoff

| Failure | Immediate action | Evidence before resuming |
|---|---|---|
| amd64 regression during extraction | Stop dependent merges. Revert the smallest offending PR, including associated moves and inventories. Preserve P0. | Reproduce on the bad revision and rerun the failing gate on the restored revision. Inspect lost lines after a join. |
| arm64 correctness, confinement or proof gap | Disable the affected target in the build and publishing matrix. Keep its artifacts private. Route security findings through [SECURITY.md](../../SECURITY.md). | Repaired invariant, independent review and control detecting the original fault on the integrated revision. |
| Unexpected layout change or failed rollback | Stop writers. Preserve the original directory and use disposable copies for investigation. Never force a layout alias or open arm64 data on amd64. | Old binary resumes its own copy, compatible versions pass both directions, foreign versions refuse without modification. |
| Candidate fails after staging | Withhold the affected artifacts. Retain the last verified binary and matching backup. A first arm64 release has no earlier supported arm64 reader. | Restore rehearsal on an isolated matching host and complete candidate evidence for the replacement. |

Attach this record to each implementation PR. Keep raw logs private when they contain host or tenant information.

```text
Card / owner role / prerequisite PRs
Base and head hashes / reviewed diff / target triple / CPU profile / page size
First failing test and reason / control outcome / observed guest entry
Commands / expected and actual cases / end of logs / explicit not-run reasons
Proof files and assumptions / data line before and after / upgrade and refusal results
Performance baseline and trade-offs / independent review / rollback evidence
Decision / unresolved risks / next card and revised estimate
```
