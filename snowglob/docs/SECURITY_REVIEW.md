# Brief for an independent security review

For a reviewer who has not seen snowglob before. It says what the system is now, what it must protect, what each boundary
rests on, and where we think it is weak. It replaces the earlier brief, which described the RISC-V engines, the compiler and
its verifier — all removed in December 2026 ([removal.md](lab/removal.md)).

**How this was written.** By reading the code and the architecture reports ([recommendation.md](lab/recommendation.md),
[arch-isolation.md](lab/arch-isolation.md)) of the main branch at 9469a79c, 25 December 2026. No exploit was run *for this page*;
every claim is *by reading* unless it says otherwise, and "covered" means a test exists, not that it passed. The one exception
is the process wall (§3.1), whose tests were run for this brief. Paths are relative to `snowglob/`. Symbols drift; search for them.

**Status.** No full review has been done. An independent review of 25 December is being worked off point by point in
[lab/outside-review.md](lab/outside-review.md); §5 summarises its open points. `ROADMAP.md` forbids strangers' code until a review
is done and its findings fixed. Our present advice is to run only trusted code on the native build; §1 fact 1 and §5 say on what
that advice rests, and that it is advice, not a proven limit.

## 1. The system in one page

snowglob runs **unmodified amd64 Linux programs directly on the processor**, at close to native speed, without a hypervisor,
without KVM, and without root. Each program runs in a **confined host process**; every system call it makes is caught and
answered by **snowglob's own Linux kernel, written in safe Rust, running in user space** — never by the host. A machine (its
processes, memory, files, sockets) is an ordinary Rust value whose whole state can be copied in milliseconds, so a
session can be forked, checkpointed or rewound cheaply. The two uses are sandboxes for AI agents and databases
forked for tests.

```
HTTP client -> [front] -> broker (one per tenant): snowglob's kernel, safe Rust
                            |  shared 32 KiB page  ^  syscalls caught (SIGSYS / seccomp notify)
                            v                      |
                       worker processes (one per guest process): the guest's own machine code
                            |                      |
                            +-- host page table as TLB (Shadow) --+--> frames in one memfd (copy-on-write)
```

| Crate | Role |
|---|---|
| `cpu` | the native engine: runs guest machine code in a confined process, `Shadow` keeps the host page table as a large TLB, `stub/` is the code inside that process |
| `flake` | 4 KiB frames in one memfd; reference counts; copy-on-write `PageMap`, the basis of cheap copies |
| `kernel` | snowglob's Linux: system calls, address spaces, signals, sockets. Safe Rust, few `unsafe`, inside the broker |
| `fs` | in-memory filesystem and its on-disk encoding |
| `mold` | pulls and unpacks container images |
| `net` | the outbound-network broker (egress to operator-allowed hosts) |
| `base-server` | HTTP API, console, keys, log, checkpoints, host sandbox (`sandbox.rs`), the `--multi` front, the `pk`/broker plumbing |
| `store` | the newer durable store |
| `scene`, `agent`, `pk` | prepared machines; the agent/CLI; process management |
| `lab` | experiments, not shipped |

**Three facts matter most.**

1. **The native engine's isolation rests entirely on the host kernel — by design.** A guest runs its own machine code beside
   snowglob's kernel and reaches the host directly through `mmap`, `futex`, `rt_sigreturn` and page faults. Both walls — the
   process boundary with its seccomp filter, and Landlock — are enforced by the host kernel, so **one fault in the host kernel
   defeats both** ([arch-isolation.md](lab/arch-isolation.md), "What is left to attack"). Native code has never had a wall of
   snowglob's own in front of it: an instruction-rewriter that would strip every host-calling instruction was tried and stays out,
   because its rewriter changed results silently ([recommendation.md](lab/recommendation.md)). The RISC-V software engine was a
   *separate execution path for another instruction set*, not a wall around native code; it and exact replay were removed in
   December 2026 — their removal did not take away any wall that native guests had. **Present advice: run only trusted code on
   the native build.** This is advice, not a proven limit, and it rests on two causes kept apart in §5: one **by design** — the
   host kernel is the sole backstop, and co-tenant timing is not covered — and one **open and fixable** — the severity-A
   findings; until those are closed, `--multi` and `--demo` must not be exposed to strangers.
2. **snowglob's kernel is host code.** A memory-safety or logic error in it is an error in the host process. It is safe Rust with
   few exceptions, and everything a guest hands it (registers, counts, the 32 KiB shared page, stored bytes) is hostile input.
3. **One broker process per tenant; one worker process per guest process.** The broker holds snowglob's kernel and is never
   shared between tenants. Without `--multi` there is a single tenant and no boundary between its keys.

## 2. Assets and attackers

Assets, by value: code execution in a broker or the front; host memory (keys, other machines, the broker's secrets); other
tenants' data; other sessions' data in the same tenant; API keys and sign-in cookies; durability and integrity of
acknowledged work; availability.

| Attacker | Controls |
|---|---|
| Guest program | all guest code, registers, memory and system-call arguments; files; the 32 KiB page it shares with the broker |
| Image author or registry | manifests, layers, archives, ELF files |
| Network client without a key | bytes on the API port and on exposed service ports |
| Key holder | everything the API offers in its tenant, including which image to pull and which hosts egress may reach |
| Another tenant | a guest and a key of their own on the same host |
| A server the guest talks to (egress) | the bytes of an answer, which a best-effort scan checks for the operator's secret |
| Someone who can write the data directory | out of scope as an attacker, but damaged files must fail cleanly |

## 3. Trust boundaries and what they rest on

### 3.1 Guest process to the host kernel — the two walls *(run for this brief)*

- **Seccomp.** A worker that runs a guest may make about 9 kinds of host call; the broker about 37 (`dome/src/sandbox.rs`,
  lists `GUEST` and `PROCESS`; `net` has its own). Everything else is killed or refused with the errno Linux would give.
- **No call names another process.** `kill`, `tkill`, `tgkill`, the `rt_*sigqueueinfo` calls, `pidfd_*`, `process_vm_*`,
  `ptrace`, `setpriority`, `sched_set*`, `perf_event_open`, `fcntl(F_SETOWN/F_SETOWN_EX/F_SETSIG)`, the owner `ioctl`s,
  `SO_PEERPIDFD`/`SO_PASSPIDFD`, and a `pidfd` opened through `/proc/<pid>` are all refused — processes of the same user are
  other tenants' kernels. `fcntl` is a six-command allow-list that excludes the signal-owner commands by name. Workers are
  interrupted and ended by writing to pipes, not by signalling a pid. The enumeration lives in `dome/src/others.rs::ways()`
  and the walls are checked by `nothing_is_done_to_others_by_the_back_door` and `no_other_by_number_call_reaches_a_neighbour`
  (`dome/src/sandbox.rs`), with controls (without the walls both a neighbour and the test's own child are reached). Both
  pass on Linux 6.18. *Known small gap:* `sched_getaffinity` and `sched_getscheduler` are read-only but still take a bare pid
  and are not yet in the enumeration (outside review F1; being closed).
- **Landlock** is the second wall and, from ABI 6 (Linux 6.12), also scopes signals and abstract sockets; `/proc` is narrowed
  so a confined server sees nothing about other processes. Below ABI 6 only seccomp covers signals and abstract sockets.
  Without Landlock the server refuses to start unless `--allow-no-landlock` says otherwise.
- **Known holes in the host kernel itself** (not snowglob's): calls 335/336 (`uprobe`/`uretprobe`) pass any seccomp filter on
  Linux 6.18; outside a probe they fault. A hole in `mmap` or `futex` reaches the host directly (fact 1).

### 3.2 Guest process to host memory

- The guest runs real instructions; its page table **is** the TLB. `Shadow` (`flurry/src/shadow.rs`) records what is mapped, the
  broker invalidates it exactly where it would invalidate a software TLB, and a fault fills it. A page may be writable only
  while its frame has one reference; every step that shares a frame (fork, clone, encode) clears write tags.
- Frame contents are overwritten at allocation, not at free (`mem/`): a reused frame is wiped before anyone else sees it.
- The guest can write its own shared pages directly; snowglob's kernel treats them as hostile and bounds every access.

### 3.3 Copies never affect each other

- All frames live in one memfd; a copy of a machine shares them copy-on-write until one side writes (`mem/`). A machine is a
  small record plus the pages unlike its template. Sealed templates are shared **within a tenant only** — a cache line a
  neighbour touched is measurable, so templates are never shared across tenants ([arch-isolation.md] E11).
- Random seeds and clocks: forks of a template sealed after a program seeded its own generator repeat its randomness by
  design for `exact` forks; this is a documented property, not a bug, but worth a reviewer's eye.

### 3.4 Guest to its tenant's broker

- The worker and the broker share control pages of 32 KiB for each lane. **The broker reads a word once and never trusts it**
  (AGENTS.md rule 1): every offset and word there is hostile input checked at use. In this layout a guest cannot falsify
  its machine's log, because the log is the broker's and the guest never holds it.

### 3.5 Tenant to tenant

- One broker per tenant, each as the same host user, kept apart by seccomp (no call names a foreign process) and Landlock.
  The `--multi` front routes a connection to the right tenant's broker and the broker checks the key again.
- Timing is **not** covered (N9): a guest reads the host clock and cycle counter and shares caches with co-tenants on a core.
  The per-tenant process is the unit; cross-tenant speculation cover beyond process isolation is out of scope for now.

### 3.6 HTTP clients, keys and the front

- The HTTP parser is snowglob's own (`base-edge/src/http.rs`): bounded head, header count and body. Bodies above a small bound need a
  valid key first; all held bodies are bounded together; chunked bodies are decoded as they arrive.
- Keys are random, stored as SHA-256, compared in constant time (`base-server/src/auth.rs`); cookies count for changes only with a
  matching `Origin`. The front believes a tenant name in a cookie only with its own signed tag (outside review S1).
- Unauthenticated endpoints exist (`healthz`, parts of the console); the optional `--socket` rests on file permissions.

### 3.7 Images and registries

- Digests are checked on every blob, manifest and layer; limits cover bytes, entries, layers and ranges, and unpacking has a
  time limit (`oci/`). Private and host-metadata addresses are refused after name resolution; credentials do not follow a
  redirect to another origin. Archives unpack into the in-memory filesystem only.

### 3.8 Durable state and damaged files

- What was acknowledged must survive a crash of the machine, the server and the host in the modes that promise it (AGENTS.md
  rule 3). The server's log/image path and the newer `store` carry this; the store was cut at every point between writes over
  230,000 simulated disks with nothing acknowledged lost (real disks untested, [recommendation.md]).
- Damaged or foreign stored bytes are refused and left alone, costing at most one session, not the server (outside review
  M1/K1). Checksums detect damage, not tampering; nothing on disk is encrypted or authenticated.

## 4. Every `unsafe` area

`kernel` logic, `fs`, `oci` and `net` are (almost) all safe Rust and treat their input as hostile. The concentration of
`unsafe` is the native engine and the memory arena.

| Area | Where | Stated invariant |
|---|---|---|
| **native engine** | `flurry/src/{native,shadow,procs,watchdog}.rs`, `flurry/src/{enter,place,regs,calls}.rs`, `dome/stub/*` | the worker's registers and pages are exclusively the engine's during a run; `Shadow` matches the real page table; the stub makes only the calls on its list |
| **mem: arena, slab, map** | `flake/src/*` | indices come from `alloc`; contents change only at reference count 1; nodes change only when exclusively owned |
| **kernel: guest copies** | `crystal/src/{kern,io}.rs` | the page is live and the length stays inside it; when a file is also mapped, data goes through a buffer so no slice overlaps |
| **server: libc, descriptors, processes, sandbox** | `base-server/src/{serve,front,sandbox,net,run}.rs` | async-signal-safe between fork and exec; structures match the kernel ABI |
| **store: buffers** | `store/src/*` | owns its allocation; reserved before writing |

Nothing here has run under Miri, a sanitizer or a race checker.

## 5. Known weaknesses and open findings

Two kinds of thing are kept apart here (per fact 1). **By design** bounds what the native build is *for*; it does not close.
**Open** findings are faults to fix; the still-open points of the independent review of 25 December are authoritative and dated
([lab/outside-review.md](lab/outside-review.md)), where "A" is reachable by a stranger or customer, or loses acknowledged work.

**By design (not faults; do not expect these to close):**

- **The host kernel is the whole trust base of the process wall** (fact 1). Native guests touch `mmap`, `futex`, `rt_sigreturn`
  and page faults directly; a bug there defeats both walls. [arch-isolation.md](lab/arch-isolation.md) notes gVisor makes the
  same choice; the owner (N6) accepts it, and it is the first of the two reasons the present advice is "trusted code only".
- **Timing between co-tenants** (N9). A guest reads the host clock and cycle counter and shares caches on a core with
  co-tenants; the per-tenant process is the unit, and no cover beyond it is claimed.

**Open now (faults; the severity-A ones gate exposure: until they are closed, do not give strangers `--multi` or `--demo`).**
This is the second reason for the "trusted code only" advice, and unlike the first it is meant to go away.

- **Server (owner "server").** S1 to S11 are repaired and cleared, on main since 1c3ddfb0 (outside-review.md): `--socket` for its
  owner and with limits (S8); ports, links out of `/work` (the guest's own files: no path leads to the host's) and build and pull
  within the tenant's limit (S9); `--proxy` and `Secure` cookies (S10); `key.admin` for making and revoking keys (S6). For S11 the
  server and the front use what the host's Landlock has, and say at the start which version that is and what their rules
  handle (07c387aa; the first version, 6c0e5b46, claimed ports for the server, whose rules leave them alone: review 3). Checked against the code on
  28 December, 43aeb77a; when this list was written on 25 December, they were still on branches.
- **Filters (owner "host kernels").** F1, F2, F3 and F5 are repaired and cleared, on main since 1c3ddfb0: the server's own
  `prctl`, `prlimit64`, `clone` and `socket` by argument, and no `connect` for the front (F2); the parent of the confined processes
  under a filter of its own (F3); the broker without code mappings or signals to others, and without a start without Landlock
  unless `--allow-no-landlock` says so (F5). What stays: the server's `connect` and `bind` reach any port, which it needs for
  services and images.
- **Outbound network (owner "install").** O1–O7 are repaired and cleared, and come to main with their work branch. A server that cooperates
  with the guest can still pass a secret through — see `docs/NETWORK.md`.
- **Storage (owner "state").** The lost-states list forgets the oldest after 100,000, so a later `commit()` could acknowledge
  one never stored (D1, open); `SNOWGLOB_STATE_ID` does not cover `outbound.rs`/`dns.rs`, so a changed format would be misread
  rather than refused (D2).
- **snowglob's kernel (owner "conformance").** Memory not fully counted (K2): signals, timers, filter programs and inotify are counted on a
  branch and not attacked yet, bytes in queues on main; open files, locks, semaphores, processes and threads are not; `follow.rs` does not compare protection bits (K7, open half); `inotify` edge cases (K5); TSYNC thread
  number in a nested pid namespace (K4); several lesser conformance points (K8/K9). The A-class `clone` and control-message
  points (K6, K1) are repaired and on main.
- **Native engine and memory (owners "engine"/"faults").** `arch_prctl` with a bad address (N5) and the watchdog holding
  process numbers (N3, severity A) are repaired and were attacked without a finding, and are on main since 1c3ddfb0; the A-class
  double-hand-out of frames 0/1 and a full arena ending a tenant's other machines (E1–E4) are repaired there too.

## 6. Assumptions to challenge

1. **The host kernel as sole backstop.** Is one process per tenant, with 9–37 host calls and direct page faults, an acceptable
   wall for the code snowglob is meant to run? Where exactly does guest code reach `mmap`/`futex`, and what does a bug there give?
2. **Write tags and copy-on-write.** Is there a path from "frame has one owner" to "frame shared" that leaves a write tag? Look
   at every host call that changes memory without clearing tags, and at `Shadow` invalidation on fork/clone/encode.
3. **The control pages.** Is every field the broker reads from it bounded and never trusted on a second read?
4. **Tenants.** Do the front and broker read the same credential from the same bytes? Is template sharing really confined to
   one tenant, and is the timing leak between co-tenants acceptable?
5. **Images and snapshots.** Can an archive exceed its limits through holes, hard links or whiteouts? What does a decoder
   allocate before it refuses nonsense? Does ELF parsing cover what later code indexes without checks?
6. **Durability.** Can a crash between two writes, or a torn write, lose something acknowledged, in each promised mode?

## 7. Out of scope

- Hardware faults, physical access, the host's administrator or a host-kernel compromise **as an attacker** (but a host-kernel
  *bug* is in scope as the thing the walls cannot catch).
- A malicious writer of the data directory (but not clean failure on damaged files).
- A guest slowing its own machine; correctness of guest results unless it breaks isolation.
- `crates/lab`, `bench/`, examples and the client SDKs.
- Internals of dependencies (rustls, zstd, flate2, …); how snowglob uses them is in scope.
- Strangers' untrusted code at full speed: not claimed for the present state (fact 1).

## 8. Building and testing

Rust per `packaging/toolchain`, Linux, **amd64** (no RISC-V cross-compiler or qemu is needed any more; there is no JIT, no
verifier and no replay). From `snowglob/`:

```sh
cargo build --release --locked -p snowglob-base-server
cargo test --locked --workspace
scripts/check.sh fast            # formatting, lint, unit tests, licences, links
scripts/check.sh full            # all tests; --list shows the steps
```

Tests skip themselves when something is missing and say `SKIPPED` or `ignored`; `check.sh full` fails if a test could not run.
Most relevant to a wall: `dome/src/sandbox.rs` unit tests (the process wall and its controls, run for this brief);
`base-server/tests/server_access.rs` (`access_rules`, tenant isolation), `base-server/tests/server_crash.rs` (a crashing guest harms nobody); `crystal/tests/{abi,hostile}.rs`;
`mold/tests/*`; `net` broker tests; `mem` fuzz. `SNOWGLOB_REAL_DATA` (server) and `SNOWGLOB_IMAGES` (kernel) enable the real-image paths.

## 9. Suggested order of work

| # | Area | Files | Why here |
|---|---|---|---|
| 1 | Host sandbox and start-up order | `base-server/src/{sandbox,serve,main,front}.rs`, `dome/stub/` | the walls, and how much a later bug costs; start-up ordering (F3, O4) |
| 2 | Native engine and the page table as TLB | `flurry/src/{native,procs,shadow,watchdog,enter,place,regs}.rs` | the first wall now; `Shadow`, faults, write tags |
| 3 | Memory | `mem/` | small, mostly `unsafe`, the basis of copy isolation |
| 4 | Guest copies and the control pages | `crystal/src/{guest,kern,io}.rs`, `dome/stub/{stub.c,pool.h}` | every guest→kernel transfer |
| 5 | HTTP, keys, front, egress | `base-server/src/{http,api,auth,front,net,outbound}.rs`, `net/` | reachable without a key; secret handling |
| 6 | Images | `oci/` | hostile input, safe Rust |
| 7 | Snapshots, log and store | `fs/src/codec.rs`, `crystal/src/codec.rs`, `base-server/src/{wal,image,hub,stored}.rs`, `store/` | durability and damaged-file handling |
| 8 | Rest of snowglob's kernel and filesystem | `kernel/`, `fs/` | largest; sample `io`, `net`, `exec`, `signal` first |
