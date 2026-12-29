# The cost of the per-tenant branch-predictor flush, measured

What a confined mote process would pay if it force-disabled indirect-branch speculation and
store-bypass (so the kernel issues an IBPB barrier on each context switch to and from it) and ran
under a per-tenant core-scheduling cookie. Scripts here; run them with [`run.sh`](run.sh).

This is Part 0 item 6 / plan item 9 of [../../security-practices.md](../../security-practices.md). The
mechanism is `prctl(PR_SET_SPECULATION_CTRL, PR_SPEC_INDIRECT_BRANCH, PR_SPEC_FORCE_DISABLE)` (and
`PR_SPEC_STORE_BYPASS`) in the worker and the kernel process, plus `prctl(PR_SCHED_CORE, …, one
cookie per tenant)`. It is **not yet wired into the engine**; this measures the primitive so the
per-workload cost can be predicted from each workload's stop count.

## Machine

Measured 2026-12-24 on the session's cloud container: Intel Xeon @ 2.10 GHz (Sapphire-Rapids-class:
AVX-512, AMX), **4 vCPUs, SMT off (1 thread/core)**, **KVM guest, full virtualisation**. Hardware has
**enhanced IBRS** (`ibrs_enhanced` in flags) and IBPB conditional. `/sys/.../vulnerabilities`: almost
all "Not affected"; `spectre_v2`: "Enhanced / Automatic IBRS; IBPB: conditional"; `spec_store_bypass`:
"disabled via prctl". Both `PR_SPEC_INDIRECT_BRANCH` and `PR_SPEC_STORE_BYPASS` `FORCE_DISABLE`
succeed here (`GET` goes 3 → 9).

## What this VM cannot show

- **SMT is off**, so there is no sibling thread. STIBP against a sibling and a per-tenant
  core-scheduling cookie (which stops two tenants sharing a core's two threads) **protect against
  nothing here and cost nothing here** — their real cost (forced idle when a core's siblings can't be
  paired) and their real benefit (MDS/L1TF/port-contention between tenants) need a host with SMT on.
- **Enhanced IBRS** means indirect-branch isolation is already partly hardware-automatic; the number
  below is the *added* explicit IBPB barrier per switch. A CPU without eIBRS has a different baseline
  and a different mitigation cost.
- **KVM guest**: `/sys/.../vulnerabilities` reports the host's chosen view, not the silicon — "inside
  a VM the host's truth is hidden." The real multi-tenant threat (one tenant poisoning the predictor
  another tenant or the host reads) lives on the host and is not reproducible from inside.
- `rdtsc`/perf are virtualised, so absolute nanoseconds are indicative, not bare-metal.

## 1. Per-stop primitive (two processes, pinned to one CPU, pipe ping-pong)

Each round-trip is two context switches between two distinct address spaces; with force-disable the
kernel issues IBPB on each. 200 000 round-trips × 5 rounds, control then force-disable, alternating.

| | ns / round-trip (2 switches) | ≈ ns / switch |
|---|---|---|
| control (p50) | ~2 100 | ~1 050 |
| force-disable (p50) | ~3 580 | ~1 790 |
| force-disable (p99) | ~4 430 | ~2 210 |

**Added by the force-disable: ≈ +1 470 ns per round-trip (p50) → ≈ +0.7 µs per context switch, up to
≈ +1.1 µs at the tail.** A mote guest stop is one worker→kernel→worker switch, so this is the cost a
guest syscall would pay once the lock is on: **≈ 0.7 µs per stop, ~1.1 µs worst case**, on this CPU.

## 2. Macro workloads (native, `launch` sets force-disable then execs)

This lands the cost on the *workload's own* context switches — not on mote guest stops (those need the
engine wired). 5 alternating rounds, median ms.

| workload | control p50 | force-disable p50 | note |
|---|---|---|---|
| `grep -rl` over `mote/crates` | ~7 ms | ~7 ms | CPU-bound, few switches: no measurable difference |
| `pytest` (200 trivial tests) | ~363 ms | ~409 ms | high variance (control 351–577); not a clean signal |
| `npm ci` (no deps) | ~209 ms | ~218 ms | ~+4 %: most process-churn, so most switches |

The lesson: the cost scales with **how often the process switches**, not with wall time. A CPU-bound
pass pays nothing; a fork/IPC-heavy one pays a few percent.

## 3. What it means for mote

Every guest syscall is a stop = a worker↔kernel switch. So the mote cost of the lock is
**(number of guest stops) × ≈ 0.7 µs**, and mote already counts stops (`STATS.served`). grep, `npm
ci` and `pytest` differ only in their stop counts; the exact per-workload figure is a multiply away
once the feature is wired into the engine and those workloads run as guests (as in `real.rs`). That
engine-wired run is the honest open item — the primitive above bounds it, this VM cannot produce the
cross-tenant-protection numbers (no SMT), and a loss above 5 % on a stop-heavy guest would make the
force-disable a per-tenant opt-in rather than a default, to be settled on a real multi-tenant host.
