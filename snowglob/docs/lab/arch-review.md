# arch review: can a hostile guest harm our kernel or read another machine's memory?

Scope: the boundary between a guest and **our** kernel process (`pk`), which holds all machines of a
tenant — `mote/arch/base` and `mote/crates/kernel`. The wall toward the **host** kernel is another
session's work and is out of scope here. Review done entirely in the VM against our own prototype,
native amd64 engine, 4 vCPUs, no KVM/docker.

## Answer (the short version)

**No demonstrated break was found.** Across >40M concurrent-argument-mutation syscalls, a two-machine
secret-leak probe (~1M fresh pages scanned), the full stock hostile suite, and an external
freeze-and-reconstruct check of the kernel's own belief about guest memory (931K pages, 0
inconsistencies), a hostile guest with native code and several threads could neither crash/wedge the
kernel process nor observe another machine's memory. The two properties that carry this — the arena
**scrubs every frame on allocation**, and **limbo** defers a frame's decref until no running confined
process still maps it — are both load-bearing and were confirmed by negative controls: with limbo
disabled (`PK_NOLIMBO=1`) the stock `dontneed` probe immediately leaks **34281 foreign words**, and the
same test reads 0 with limbo on. The kernel bounds every guest-controlled allocation and length I could
find, so in a release build (overflow wraps, `debug_assert!` off) I found no guest-reachable explicit
panic, oversized `vec!`, or divide-by-zero to abort the shared process.

**One residual hardening item (not a demonstrated vulnerability):** `crates/kernel/src/io.rs` aliases a
guest page as a live Rust slice in three copy paths (`gather`, `read_reg`, `write_reg`). The length is
bounded to one page and the pointer is resolved strictly inside the calling machine's address space, so
this is **not** a cross-machine read and **not** a kernel-integrity bug — the only exposure is a
within-machine data race on the guest's *own* frame (a sibling guest thread running native code can
rewrite the bytes mid-copy). It is strict-model UB on a byte copy, benign on x86 in practice, and
closed by routing the non-alias path through the same fixed bounce buffer the `alias` branch already
uses. This matches the prior finding in `SECURITY_FINDINGS.md`; I did not turn it into a leak.

**Largest remaining risk** (argued, not proven): the whole tenant shares one non-poisoning spinlock and
`panic=unwind`. Any guest-reachable panic *while a vcpu holds the lock* would wedge every machine in the
tenant (a tenant-wide DoS, not a cross-tenant or confidentiality break). I could not reach such a panic
from a guest, but the surface is large (every syscall path) and a fuzzer cannot prove its absence. This
is the thing most worth a defensive pass: deny-by-default on unhandled syscalls and an audit that no
guest-controlled index/slice/`unwrap` sits under the lock.

## Threat model (half page)

**What the guest controls.** A guest runs native amd64 in a confined host process ("stub"/"lane") and
reaches us only by faulting or trapping into `pk`. Within that it fully controls: its CPU registers at
every syscall/fault; the *contents and timing* of its own mapped memory, including pages passed as
syscall arguments, which other guest threads can rewrite concurrently (the stub is not frozen during a
copy); the control pages it is allowed to write (signal frames, `uc`/`fp`), which `Lane::frame()`
bounds-checks; its in-stub pool books (small mmap/munmap answered in-process) — spoiling them harms only
its own memory; and the messages/arguments it sends the broker. It runs several threads and can fork,
so it can race any two-step kernel operation and can hold references to a frame while asking for
operations on it. It cannot execute kernel code, choose which frame backs a foreign address, or stop a
vcpu.

**What must hold.** (1) *No cross-machine confidentiality break*: a frame handed to machine B must never
contain machine A's bytes — upheld by scrub-on-alloc plus refcount/limbo preventing reuse while still
mapped. (2) *No cross-machine integrity break*: writing one machine's page must never change another's —
upheld by COW forced whenever a frame's refcount > 1, which limbo keeps > 1 until every running stub has
carried out its queued unmap. (3) *Kernel-process integrity*: no guest input makes the kernel panic,
abort (oversized alloc), wedge (panic under the global lock), or run unbounded work/memory. (4) *No
confused-deputy via the stub*: the kernel must not trust anything a stub writes for a security decision
— the helper thread reads a read-only command page, and `frame()` re-validates guest-supplied offsets.
(5) *TOCTOU safety*: any value read from guest memory and used for a bound must not be re-read after the
check (no read-twice). The review targeted (1)–(5) directly.

**Corrected on 24 December 2026:** that check had a hole. `fp + length <= CTL_SIZE` comes out small again for an address up to one
register area (2.7 KB) below the pages, so our kernel would have copied registers from and to memory in front of them. It was found by reading;
the hostile-stub fuzzer had not tried the values next to the limit. Fixed in both copies of the engine, test
`registers_lie_inside_the_control_pages_or_nowhere`. How bad: an ordinary
program with two threads could reach it, by reading the code; it was not exploited. In front of a process's first lane lies the last lane of the place
before it, used only by machines with 8 CPUs, and always of the same tenant, as each tenant has a kernel process of its own. So one copy could have
read or changed another's registers, or ended its own tenant's kernel; nothing led to another tenant.

## Evidence

Raw log: `mote/arch/review/results/evidence.log`. Repro programs: `mote/arch/review/{repro/*.c,
rt/src/bin/*.rs}`; build with `mote/arch/review/mk.sh`.

| Test | What it stresses | Result |
|---|---|---|
| stock `evil` unmap/dontneed/protect/fork/cow/pool/poolfork | frame reuse, COW, fork races, pool | **pass**, 0 foreign words / 0 bad |
| `evil dontneed` + `PK_NOLIMBO=1` | limbo removed (control) | **leaks 34281 foreign words** — detector fires, limbo proven load-bearing |
| `repro/fuzz.c` 4 workers + scribblers + yankers, 4 CPU | read-twice, arg page vanishing mid-call, length/offset | 3.86M syscalls/run, **pk exit 0**, no panic/abort/hang (>40M cumulative) |
| same, `PK_LAG=100` | stretched race windows | **pk exit 0** |
| `rt/twosecrets` + `repro/secret.c`, 2 machines | cross-machine page leak / clobber | ~1.06M fresh pages scanned, **0 leaks, 0 clobbers** |
| `rt/mapcheck`, 150 rounds under churn | kernel-belief self-consistency, stale changed-pages list | 931,187 pages reconstructed, **0 inconsistencies** |
| `pk snap` (stock) / `+PK_TORN=1` | snapshot fidelity / torn-copy control | stock copies faithful + reconstruct `Ok`; `PK_TORN` destabilises as designed |

All guest-controlled allocations were traced and found bounded (sethostname ≤64, setgroups ≤65536,
ppoll ≤fd_limit, sendmsg cmsg ≤65536, msgsnd ≤q.max, read_reg ≤65536, sigreturn =fp_size, SysV sem
indices EFBIG-checked) — no huge-alloc abort path from a guest.

## Unproven suspicions / not demonstrated

- **Tenant-wide DoS via panic-under-lock** (above): plausible by construction, not reached from a guest.
  Mitigation is a code audit, not a repro I can hand over.
- **io.rs guest-page aliasing**: a within-machine data race, argued non-exploitable for cross-machine
  or kernel integrity; I did not produce a leak from it. Hardening patch = bounce buffer.
- `capset`/`prctl` no-ops (prior finding): intra-machine only, unchanged here.

## Coverage / what was tried without success, and gaps

- Tried to turn the io.rs race into an observable cross-machine or kernel-state corruption: **could
  not** — `page()` confines the pointer to the caller's own address space and the copy length is capped
  at a page.
- Tried the documented controls as leak oracles: `PK_NOLIMBO` is a clean oracle (34281 words);
  `NK_WIPE_LIE` turned out to be an RNG-reseed correctness fault (within-machine), and `MOTE_LEAK_CHILD`
  is only a unit-test re-exec guard — **neither is a cross-machine scrub-disable**, so twosecrets has no
  env knob to force a positive; its guarantee rests on the always-on arena scrub.
- `pk snap`'s default guest is the `mt` cooperator, absent from the minimal review rootfs; I drove it
  via `PK_GUEST=fuzz` instead, and `mapcheck` independently covers the same clone/`changed_since`/
  `check_changes` machinery under heavier churn.
- **Not testable in this VM (simulated/omitted, not cleared):** no `/dev/kvm` and no docker, so the
  under-KVM and under-docker-seccomp stub paths were not exercised here; riscv cross-tools absent, so
  the kernel crate's riscv tests were skipped. These are environment limits, reported undone per the
  brief rather than worked around.

## No base patch attached

No defect requiring a change to `mote/arch/base` (or a `mote/crates` fix beyond the already-known io.rs
hardening) was demonstrated, so `mote/arch/review/patches/` is empty. The io.rs hardening is left as a
recommendation to the crate owner, not applied, because my brief does not authorise editing
`mote/crates` and the item is a known, argued-benign hardening rather than a proven break.
