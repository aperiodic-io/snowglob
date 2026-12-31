# Scoping a native Linux arm64 port

Exploration against 8cf2edd, 31 December 2026. [Supported platforms](PORTING.md) are unchanged. Start with little-endian Linux arm64, 4 KiB host pages and linux/arm64 images. Exclude translation, macOS as a host, larger pages and live state migration between architectures.

**Implementation.** Follow the [ordered PRs, module contracts, acceptance checks and rollback plan](ARCHITECTURE_PORT.md). The implementation plan supersedes the exploratory estimate.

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
