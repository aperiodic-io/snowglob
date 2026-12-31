# Scoping a native Linux arm64 port

Exploration against 8cf2edd, 31 December 2026. [Supported platforms](PORTING.md) are unchanged. Start with little-endian Linux arm64, 4 KiB host pages and linux/arm64 images. Exclude translation, macOS as a host, larger pages and live state migration between architectures.

**Decision.** Keep one kernel and one engine. Select a backend at compile time in each crate that owns processor-dependent behavior. Extract call and result access on amd64 first. The next estimate should depend on a working arm64 worker running a static program on real hardware. A successful build of the lower crates does not establish that milestone.

## What ran

[Commands and probes](../tests/port/README.md). Docker on an arm64 Mac, arm64 Linux VM, 4 KiB pages. The comparison used an emulated amd64 Linux container on the same host. These are functional observations only. The older emulated experiment mentioned in PORTING.md is separate. Its patch was not found in the accessible history.

| Linux reference | amd64 | arm64 |
|---|---:|---:|
| ELF machine | 62 | 183 |
| mmap syscall number | 9 | 222 |
| sizeof(struct stat) | 144 | 128 |
| epoll_event bytes / data offset | 12 / 4 | 16 / 8 |
| O_DIRECT, octal | 040000 | 0200000 |
| O_DIRECTORY, octal | 0200000 | 040000 |
| O_NOFOLLOW, octal | 0400000 | 0100000 |
| O_TMPFILE, octal | 020200000 | 020040000 |

The same C sources returned the full epoll payload and passed the two-thread signal checks on both targets. The two Rust register tests passed on arm64 Linux. The interrupted-call test first failed when only the syscall number was restored. On arm64 the result overwrote argument zero. Keeping the original arguments fixed that case. These synthetic slots say nothing about actual trap delivery, signal frame decoding, vector state or PC adjustment.

The following ran from the unchanged archive with Rust 1.97.0 on Linux arm64. Counts exclude explicit NOT RUN results. Feature builds overlap the default runs.

| Existing tests | Result |
|---|---|
| seal, fs, base-sched library tests | 10, 7 and 22 passed |
| flake library | 27 passed, one control ignored. With hostile, 28 passed including the control |
| fs props and unread | 11 and 2 passed |
| storage library | 49 passed, six controls ignored, one not run. With hostile, 60 passed and one not run |
| fs host | Setup failed before comparison. Docker denied the tmpfs mount |
| dome library | Build failed in the amd64 worker script on -mfsgsbase. No tests ran |

The storage case a_file_that_cannot_be_deleted_costs_no_records could not set an immutable attribute. Cargo counted it as successful in both builds. The flake results include concurrent page access and copy isolation at the map layer. They do not cover worker mappings, executable page reuse or a whole-machine fork. No native arm64 guest, end-to-end checkpoint, proof, performance or independent confinement review ran.

## Where the boundary belongs

| Owner | Keep private to each target | Keep shared |
|---|---|---|
| flurry | Integer and extended state, thread pointer, call entry and completion, instruction length, clock access, executable page publication | Page ownership and lifetime, scheduler decisions, stop reasons and quotas |
| crystal | ELF identity, raw call numbers, argument conventions, signal frames, tracing, auxiliary vector, vDSO, flags and structure layouts | Linux operations on decoded values, permissions, filesystem, sockets, timers |
| dome | Worker entry, build flags, architecture-specific syscall numbers and filter expectations | Role policy, startup order, descriptor ownership and refusal policy |
| server, mold and storage | Host file flags in the helper, OCI platform, register format identity, packaging names | Image validation, WAL ordering, durability protocol and session APIs |

### First changes on amd64

1. **Name register operations.** Start at flurry/src/regs.rs and native.rs. Give crystal a concrete target-selected register type with methods for the raw call, result and stack pointer. Keep one small copied call value for an interrupted operation. The experiment uses a trait to run identical tests for both layouts. Production can use inherent methods and a module alias. Preserve original call numbers for guest filters and tracing before translating for dispatch. Audit signal.rs, ptrace.rs and turn.rs for direct slots. Keep processor state private and scoped to the current machine. Update flurry/SURFACE.md and its checks before landing new public methods.
2. **Separate guest ABI from host constants.** crystal/src/amd64.rs already owns stat and epoll. Move vfs.rs flag interpretation and io.rs reporting behind the same boundary. Check creation, F_GETFL and round trips through snapshots. A shared numeric constant would confuse direct I/O and directory opens on these two targets. mold/src/remote.rs needs host values, independent of the guest decoder. Keep its explicit refusal until the replacement is tested.
3. **Preserve compatibility.** Retain the amd64 state name while extracting code. base-server/src/hub.rs already includes register size and parts. Give arm64 a distinct architecture and state revision, including a supported extended-state profile. Reject foreign state before mutation even if register byte lengths match. Test old and new amd64 binaries in both directions and compare refused directories byte for byte.
4. **Keep one platform choice.** Derive OCI selection in mold and base-server/src/tmpl.rs, server diagnostics and release metadata from the target. packaging/deb.py already knows arm64. packaging/image.py and the release target and toolchain checks need parity. Refuse an unsupported host page size before guest startup. Do not overload the native feature to mean amd64.

### Estimates and stopping points

Planning ranges in engineer-days for one engineer familiar with the engine, assuming access to both target machines. These are judgments, not timings. Work packages are additive. Waiting for hardware or independent review and remediation of unexpected security findings are outside the range.

| Work package | Days | Evidence needed before proceeding |
|---|---:|---|
| Extract the amd64 boundary | 3–6 | Identical guest results and state compatibility, surface checks and existing controls green |
| First native arm64 worker | 5–10 | Static guest starts, makes a call and exits under confinement. Existing amd64 behavior preserved |
| Linux ABI and ordinary programs | 6–12 | Dynamic programs, threads, signals, files and epoll agree with native Linux. Run both C probes as guests |
| Copy, restart and CPU state | 6–12 | Live fork and cold restore preserve thread state, time and memory isolation across supported CPUs |
| Server, images, CI and release artifacts | 3–6 | Real arm64 image, package install and upgrade, foreign state refused untouched |
| Qualification and review preparation | 8–16 | Native hostile suites, controls, proofs in scope, ordering checks, recovery, soak and performance on both targets |

**Total planning envelope is 31–62 engineer-days.** Re-estimate after the first 8–16 days. The two largest unknowns are the worker handoff on current kernels and preserving processor state across a change of worker. Do not promise a release date from this range.

On the first worker, compare raw arguments and the resumed PC against native Linux across interruptions. Verify thread-local, floating-point and vector state. Define a supported CPU feature set and explicitly handle pointer authentication and unsupported extensions before claiming restore compatibility. On different arm64 CPUs, verify instruction-cache visibility after code changes and frame reuse, review shared-memory ordering and rerun the mapping controls. Keep the existing confinement checks in force. Any capability the port cannot enforce blocks that configuration.
