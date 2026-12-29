# The price of a call, and one server for all CPUs

Status: finished on 2026-12-24. Continues [arch-postgres-native.md](arch-postgres-native.md) on the common base `mote/arch/base` ([arch-parallel.md](arch-parallel.md)).
Code: `mote/arch/postgres/calls/` (a patch over the base, `calls.patch`, built by `calls/mk.sh`; `callt.c`, benchmarks) and `mote/arch/postgres/pgs/` (one server for all CPUs). Door: [arch-postgres-door.md](arch-postgres-door.md).
All numbers are **preliminary**: 4 vCPUs, itself a VM, few rounds, median unless said. Stock `postgres:17`, no KVM, no preloaded library. "native" = the amd64 guest run directly, our ceiling.

## The answer

1. **pgbench was 4.6x behind native because every round trip is two handovers.** A SELECT is ~2 stops of the guest, a TPC-B transaction ~15. Each stop is a thread handover into our kernel and back. The guest itself is fast; the cost is the stops.
2. **Answering recv/send/lseek and small mmap/munmap inside the confined process, without a stop, roughly halves the gap.** A patch over the base (the *leases* of [arch-postgres-native.md], now per lane and per thread, plus mapping shared pages and the next ones ahead) brings reads from **4.65x to 2.34x** behind native on 4 CPUs, writes from 4.76x to 2.91x, an ORM-like suite from 3.12x to 1.80x. On one CPU reads go from 3.85x to 1.76x.
3. **A realistic mix is already close.** Queries of 1-50 ms, prepared statements and a Django-like suite run at **1.0 to 1.5x** native with or without the cures: there the per-call cost is lost in the work. pgbench is the extreme, not the normal case.
4. **One server for all CPUs beats two separate ones like for like, and halves the memory.** At 1 GB, 4 workers: **0.32 s** light and **15.1 s** migration in one process on four CPUs (**4.6 GB**), against 0.58 s and 30.6 s for the native prototype's two servers (8.0 GB, which is why it could only run two). The library (pgfork) is 0.23 s and 11.5 s.
5. **Building it turned up two real holes in the base, both fixed in the patch.** A dropped fork's confined process was handed to another fork with its memory still in it (a cross-tenant leak); and dropped forks never freed their host slots, so a long run panicked with "too many confined processes" and the 1 GB case hung. Both are closed, and 5,000 forks in a row now leak nothing.

## The price of a call (1 CPU, split of one round trip)

| | SELECT 1 | TPC-B |
|---|---|---|
| Stops per transaction | 2.0 | 15.6 |
| Where | epoll_wait, ppoll | 7 epoll_wait, 7 ppoll, 1 pwrite |
| Calls answered without a stop | 8 | 52 |
| Write faults per transaction | — | 0.36, and 0.01 with mapping ahead |

Our kernel's own time is flat and small; what remains after the cures is the two handovers that a request and its reply still need. A stop is a signal-free thread switch (registers in the control page), about 1-2 us; the guest runs 3-6 us.

## The cures, measured (tps, median, factor to native; "leases" = recv/send/lseek/mmap in the process, "around" = also shared pages mapped writable with neighbours and pages ahead)

**4 CPUs, 4 clients** (`calls/results/calls-4cpu.txt`):

| Workload | native | base | leases | around |
|---|---|---|---|---|
| SELECT | 176.8k | 4.65x | — | **2.34x** |
| SELECT prepared | 280.6k | 5.29x | — | **3.15x** |
| write only | 35.0k | 4.76x | — | **2.91x** |
| TPC-B | 15.1k | 3.35x | — | **2.08x** |
| TPC-B prepared | 8.0k | 1.38x | — | **0.91x** |
| ORM-like suite | 8231 | 3.12x | — | **1.80x** |

**1 CPU, realistic mix** (`calls/results/calls-1cpu-mix.txt`), factor to native, lower is better:

| | native | base | around |
|---|---|---|---|
| query ~1 ms | 492 us | 1.25x | 1.28x |
| query ~10 ms | 48 us | 1.03x | 1.26x |
| query ~50 ms | 15.8 us | 1.31x | 1.32x |
| Django-like suite | 1.58 s | 1.48x | 1.49x |
| SELECT (pgbench) | 47.5k tps | 3.85x | **1.76x** |

The mix is within 1.5x everywhere; the gap only opens on back-to-back tiny queries. (`around` helps the tight loops and does not hurt the mix. TPC-B prepared is at native, within the noise.)

## One server for all CPUs (`pgs/`)

The door and the template of [arch-postgres-native.md] now sit on the common base, and one process runs every fork's machine across all CPUs, instead of one server process per CPU. A fork stands still (its clock too) until a client needs it; then it goes hot on N CPUs. A front thread per fork polls its clients; the vcpu threads call back into the host when a machine has something to say.

1 GB, like for like (`results/one-server-1gb-fixed.txt`, `results/one-server-1gb.txt`):

| | one server (pgs) | native prototype, 2 servers | library (pgfork) |
|---|---|---|---|
| light, 4 workers | **0.32 s** | 0.58 s | 0.23 s |
| migration, 4 workers | **15.1 s** | 30.6 s | 11.5 s |
| server memory | **4.6 GB** | 8.0 GB | — |

One server does the 1 GB case with four workers in the memory where the prototype fit only two, and so runs it in about half the time. First answer is still 5-10 ms (the fork's first query faults its pages in), against the library's ~1 ms.

## Tests (one server, `pgs`, `PGS=…`)

| | Result |
|---|---|
| Calls, `calls/callt.c` | 22 of 22 on 1, 2 and 4 CPUs |
| The base's own suite, `arch/base/test.sh` | 40 tests and 3 controls, all as expected, with my patch |
| Login, `bench/door.py` | 30 of 30 (the 28 of the prototype, plus a short-length message and 900 silent clients) |
| Isolation, `bench/isolation.py native` | 20 of 20 |
| Regression, `bench/regress.py mote` | 227 of 229 (as before; `psql` and `largeobject` need client and server to share a file system) |
| Hostile superuser, `bench/attack_native.py` | held: SQL to read host files, connect to a neighbour; and native code — raw syscalls at every `syscall` site in the process (57 sites, 0 through), scribbling the control pages and forging leases, 3,000 random syscalls per process, fork/file/memory bombs. Neighbour's data intact, host file intact, server up |
| Cross-tenant leak, `attack_native.py … mark` | a hostile fork marks its confined processes; another fork found **0** marks (was ~11,000 before the fix) |
| Signals and kills inside, `bench/stress_native.py` | 30 forks, clients that vanish mid-query, SIGTERM/cancel and hard kills from inside, drops and copies mid-flight: 0 wrong, server up, a new fork right |
| External kills, `stress_native.py … host` | 12 forks, 60 SIGKILLs of confined processes from outside: 0 wrong, forks that died said so at once, server up |
| Wear, `bench/wear.py` | 5,000 forks one after another, 9.6 ms each, memory levels off, descriptors and threads steady |

## What the build fixed in the base (in `calls.patch`, for the owner of `mote/arch/base`)

* **Confined processes were reused across tenants.** A dropped machine's emptied process went into one shared pool; another machine could take it with the first's pages still mapped. Now the pool is keyed by owner and cleared when the owner (a worker's `Cpus`) is dropped; `Shadow` carries its owner.
* **Host slots leaked.** A killed confined process never freed its slot in the 2,048-slot table, so a long run exhausted them (panic, and the 1 GB case hung). Now each is killed by a pidfd and its slot is reclaimed once the pidfd reports the process gone (`DYING`), and the memfd pages are released.
* Small additions the one-server model needed: a host callback from the vcpu loop when a machine has output (`Smp::hook`), re-planning after code is patched (`replan`), and `known()` so a site already has a slot in every process.

## The largest remaining risk

Every fork shares one process. One panic, or running out of descriptors, memory or confined processes, stops them all — this is the weakest wall, and the attacks above are the start of testing it, not the end. Two more: a fork can leave a joined client hanging if its backend goes silent (the postmaster killed mid-login), the same as stock Postgres, so a client needs its own timeout; and under a storm of hard kills each fork does full WAL crash-recovery, so throughput collapses even though no answer is ever wrong. Nobody else has reviewed the door or the patch.

## New connections are the real cost (measured, `bench/connprof.py`)

A real workload reconnects constantly, and that, not short calls, is where a fork hurts. One new connection on a warm fork, no library, trust auth:

| | per connection |
|---|---|
| wall | 6.3 ms median, 7.1 ms p90 |
| stops (handovers into the kernel) | 253 |
| guest syscalls | 154 |
| faults | 99 |
| **pages mapped** | **1406** |
| **time mapping** | **3.3 ms** (over half the wall) |
| time faulting | 0.74 ms |

And it does not scale: 1 client 143 conn/s, 2 clients 187 (1.3x), 4 clients 196 (1.4x). Adding clients barely helps.

**Why.** A new connection is a `fork()` of a backend inside the machine. Each backend maps ~1,400 pages (its share of shared memory and its own) and faults ~100; that mapping is 3.3 ms and runs serially — the plateau at ~196 conn/s is ~5 ms per connection however many clients knock. The 253 stops are the backend's own start-up (attach shared memory, open the catalogs, set the role), each a handover.

**What does not work: pre-forking the backend.** The obvious cure — keep backends forked and waiting, hand a new client to one — was measured and does **not** help. The door already has such a pool (path 2, "waiting"). With 64 waiting backends inherited by a fresh fork, the first 64 connections (confirmed `Waiting`) cost 8.1 ms each, the same as the fresh forks after the pool drained (8.8 ms). Pre-forking saves almost nothing, because the per-connection cost is not the `fork()` — it is the backend *running its own login*, `InitPostgres` faulting its working set of catalog and buffer pages. A pre-forked backend still faults that set on the first query (copy-on-write instead of a fresh map); same pages, same time.

**What is cheap: a ready session (path 1), 0.2 ms.** The door replays a login it recorded before the freeze; no backend runs on the client's connect, so nothing faults. But a ready session fits one recorded (user, database, parameters), serves one client, and cannot be refilled after a fork (door rule a: nothing has run yet). So it does not, by itself, cover a reconnecting workload.

**The real options, none yet built.** (a) Make many ready sessions per startup in the template, so the first N reconnections of a fork are 0.2 ms — bounded by N and by template memory, no Postgres patch. (b) Shrink the login working set — warm the catalog and relcache in the template, or smaller `shared_buffers`, so even a fresh backend faults less than 1,400 pages. (c) Reuse a backend across connections (a small Postgres patch: one backend serves clients in turn, resetting its identity — pid, cancel key, `pg_stat_activity`, random — between them); the only way to make *unbounded* reconnections cheap, and what stock Postgres does not give. Target either way: ≤2.5 ms per connection, two clients at least 1.8x one, judged by the river suite.

## Blast radius: what one failure takes down

Each hot fork has its own set of CPUs and its own vcpu threads, and the build unwinds panics rather than aborting. So the wall is better than "one panic stops everyone":

**Ends one fork only.** A guest crash inside a machine (a backend or the postmaster killed) stops that machine and the fork says so (the kill tests confirm it: 0 wrong, server up). A panic in that fork's vcpu thread unwinds that thread and wedges only that fork. A panic in that fork's front thread unwinds and the poisoned lock is recovered. A hostile client is closed (`whole()` rejects impossible lengths). A machine that asks for too many confined processes ends only itself (base 5cf5f97).

**Ends every fork (the whole process).** Host out-of-memory (the OS kills the process). File-descriptor exhaustion (all forks share one table; a 300-peer cap per fork bounds it, not the sum). A second panic while one is unwinding, which aborts. A panic taken while holding a lock that a base-internal pool shares across forks. The control thread panicking stops *new* forks and commands but not the ones already running. Nothing calls `exit`/`abort` directly. So the work to do is the shared resources (one memory and descriptor budget for all forks) more than the panics.

## Option (d), ordering the template's frames: measured, and it does not help this path

**Verdict (measured).** Laying the template's frames out in virtual order at the freeze — so a fork maps each large region in one host `mmap` instead of one per page — does **not** reduce the per-connection cost, and slightly raises it: host maps per connection went 571 -> 695 with ordering on, `map_us` 3.08 -> 3.68 ms. The idea is sound in the abstract, but the base already captures its win by another route, and the login cost is in the one place ordering cannot reach.

**Two reasons, both measured.**

1. *The read-only shared regions are already free per fork.* A fork does not install its whole address space; it reuses a pre-armed spare process and `differ`s against it, and whole 512-page page-directories that are `Arc`-identical to the spare's are skipped outright. So the template's read-only pages (text, libraries, relcache, the shared segment) cost **zero** maps per connection already. Re-laying-out their frames at the freeze changes the frame numbers, breaks that `Arc` sharing, and makes `differ` re-emit pages that were free before — which is the 571 -> 695 rise (ops 815 -> 937).

2. *The cost is the backend's own writes, which ordering cannot touch.* Of the 695 maps a connection emits with ordering on, only **155 land on ordered frames**; the other **540 (78%) are frames the backend made itself after the fork** — copy-on-write pages written while `InitPostgres` runs the login. Those frames are allocated fresh, one per write, after the template was ordered; the freeze cannot order what does not exist yet. This is the "the floor for cow is a count of writes, not reads" that was called out at the start, now measured: login is write-dominated.

**How measured.** A counter of host `mmap` ops (code 9) and, among them, those whose arena frame index falls in the seal-time ordered range (`ordmaps`); the per-connection delta over 200 warm connections on one fork, Postgres 17 from `mirror.gcr.io/library/postgres:17`, 1 and 4 clients. The theoretical floor (merge maps that are virtual-contiguous and same-protection, i.e. perfect frame order) is ~300 per connection summed over its ~103 mapping batches — already ~1.5 ms, above the 0.5 ms gate, and the real path does not reach it because the backend maps incrementally in ~103 small batches as it runs, not in one sorted install.

**Correctness held.** The ordering step (reorder only fully-owned virtual-contiguous spans onto a fresh contiguous extent at seal, pin the old frames, record `note_moved` for files) passed the snapshot/fork suite with controls at lag 0 and 100 (`snap` + `control`, 23 as-expected, controls caught), and `callt` 22/22 on 1 and 4 CPUs. So the negative is about value, not a broken build. (The prototype pins old frames — a bounded one-time leak at seal — pending a proper limbo hand-off; that does not affect the maps measurement.)

**Where (d) would still pay.** Only an install that does **not** go through a shared-template spare: a cold first instance, or a large read-only region mapped after the freeze and not pre-armed. For the fork-from-armed-template login path here, the base's spare + `differ` already delivers what (d) aimed at, so ordering is redundant and mildly harmful. Recommendation: do not build (d) for this path; the per-connection win is in (b) shrinking the login write set and (a) more ready sessions, where the cost actually is.

**Largest remaining risk in this measurement.** `ordmaps` counts frames by arena index range, and post-freeze allocations can also land above the ordered boundary, so 155 is an upper bound on truly-ordered emitted maps — if anything it overstates how much ordering reached, which strengthens the negative rather than weakening it. The connection workload is `SELECT 1` after a fresh login on a warm fork; a different login (more roles, extensions) shifts the write set but not the structural conclusion that writes dominate and are post-fork.

## Option (b), shrinking the login working set: shared_buffers is not the lever

**Verdict (measured).** Smaller `shared_buffers` does nothing for the per-connection cost. At 128 MB, 32 MB and 8 MB the connection is the same: ~560 host maps, ~1,380 pages, ~3.0 ms `map_us`, ~99 faults, wall ~5.8 ms. So the 1,380-page login working set is **not** the shared buffer pool — a backend maps the pool once (shared) and only faults the slots it touches; shrinking it changes neither.

**What the working set actually is.** Process-local state Postgres rebuilds at every backend start: the relcache and catalog caches, the per-backend heap, the login bookkeeping. That is why pre-forking (path 2) did not help and why `shared_buffers` does not: the cost is a backend *running* `InitPostgres`, not memory it maps. The only way not to pay it is to not run it — inherit a backend that already did. That is a ready session (path 1, 0.2 ms) or a reused backend, i.e. options (a) and (c). "Warm the catalog/relcache in the template" only helps if the warmed backend itself is handed to the client; otherwise a fork rebuilds its own. So (b), pursued, converges on (a).

**Recommendation.** Treat (a) — many ready sessions per startup, so the first N reconnections of a fork replay a recorded login at 0.2 ms — as the next build. It is the one lever measured to reach 0.2 ms, needs no Postgres patch, and is bounded by N and template memory. (c), reusing one backend across connections, remains the only way to make *unbounded* reconnections cheap, at the cost of a Postgres patch that resets backend identity between clients.

## The fork-copy idea (copy the last child's writes into side-by-side frames)

**Already half-built, and already paying.** The kernel records what each process writes
(`mm.wrote`), hands the last child's write set to the next child at fork (`ahead`/`children`),
and pre-faults it before the child runs (`write_ahead`, gated by `PK_PLAN`, default 2). It works:
`PK_PLAN` 0 -> 2 cuts stops 496 -> 253, faults 339 -> 99, wall 8.4 -> 6.0 ms, and plateaus at 2.
So "copy what the previous child wrote" is live; it kills the *faults*.

**Cheap check: do the same pages recur?** Yes, strongly. Over 200 logins, **542 pages recur in
at least 90%** of them, lying in **94 contiguous virtual runs** (avg 751 written/login, 4,394
ever). Well above the 400 the idea needs. (Measured by logging the kernel's own `written()` at
each backend's release.)

**But the remaining cost is maps, not faults, and it sits in the install — not `write_ahead`.**
With write-ahead on, the connection still does ~560 host maps / ~3.1 ms `map_us`. Those come from
`install(plan)`, which runs *before* `go_ahead`/`write_ahead` and is built from the Mm's frames as
they are — the previous child's writes landed in scattered copy-on-write frames. `write_ahead`
then pre-faults via `shadow.put`, after the plan is already emitted, so laying *its* frames
side by side (tried: `Frame::extent` in `write_ahead`) does not move the install's map count
(567 -> 562, and wall rose 5.0 -> 5.5 ms because `extent` grows the arena every fork).

**What realizing it actually needs.** The 542 recurring written pages must be contiguous *when the
fork's install plan is built* — i.e. the copy-on-write of those pages, or a fork-time relayout
before install, must draw from a **contiguous frame pool that is reused across forks** (not
`extent` per fork, which grows the arena ~2 MB each time). That is a change in the plan/install
path and the arena allocator, overlapping the density session's slab/arena work, and it must keep
per-backend isolation when several forks run at once. Model: 560 -> ~254 maps, wall ~6.0 -> ~3.5 ms
— right at the gate, so the payoff is real but not comfortably above it.

**Verdict.** The cheap check is green and the mechanism is sound, but the realized win is borderline
(~3.5 ms, at the gate) and the implementation is a shared-arena change entangled with density's
work — higher cost than it first looks. Meanwhile (a), many ready sessions per startup, is measured
to reach **0.2 ms** (not 3.5 ms), is simpler, lives in this crate, and needs no kernel change.
Recommendation: do (a) first; revisit fork-copy-into-contiguous-frames with the density session if
the general win for every forking server (Chromium included) is wanted, since it is not
Postgres-specific.

## Option (a), many ready sessions per startup: the knob is one line, the door is not

**Baseline (measured).** A fresh fork serves exactly **one** 0.2 ms reconnection, then falls back:
connect eight times to a new fork and the times are 0.24, 8.1, 7.5, 8.5, 6.5, ... ms. One ready
session per startup, consumed by the first client.

**Memory per ready session (measured).** Each ready session is a real backend that logged in and
sits frozen. Raising the count (a one-line `PK_READY` knob in `template`) from the default to 4
took the template from 20,872 to 24,101 pages laid out for six extra sessions — **~538 pages,
~2.1 MB each**, exactly the private login write set from the fork-copy section. Shared catalog and
buffers are not duplicated; the cost is the per-backend private pages, counted against the
machine's memory limit.

**Why the knob alone is not enough.** With `PK_READY=4` (8 ready sessions) a fork *still* serves
only one 0.2 ms reconnection. The door gates path 1 on `untouched(m)` = `!touched && m.icount ==
rooms.icount` — machine-wide. The first hand-over sets `touched`, and the backend running moves
`icount`, so every later client falls through to a fresh backend however many ready sessions wait.
To get N cheap reconnections the door must hand out a *second* ready session after the machine has
run: track consumption per ready session and gate on "this session unused" rather than "nothing has
run". Each ready session is an independent backend (its own conn, pid, greeting), so this is sound
for ordinary reconnections; the risk is global DDL between them (a dropped role, a changed GUC),
which must invalidate the pool — the "never hand over the wrong session" the work must honour.

**On the client-visible pid (decided: leave it).** `new_key` mixes four random bytes into each
handed-out cancel key, so cancel keys are unique per client. The *client-visible backend pid* lives
in the ready session's recorded greeting (`BackendKeyData`); two forks that replay the same ready
session show the same pid. That is **correct, not a fault**: the forks are separate machines, and
`pg_backend_pid()` inside a session must equal the pid the greeting announced — rewriting the
greeting pid would break that equality. So the pid is left as recorded.

**Decision: keep exactly one ready session, do not build the pool.** N ready sessions
would save at most ~7 ms x N once per fork (~55 ms at N=8), while a reconnecting suite pays per
connection hundreds of times, and the door sees only the wire — it cannot reliably know that a
function or trigger changed a role, a setting or `pg_hba`, so the risk of handing over a wrong
session is not worth ~55 ms. Path 1 stays under today's strict `untouched(m)` rule: one cheap
reconnection per fork, then fresh backends. The `PK_READY` knob stays (default 1) but is not used
beyond 1. The open question is narrower and is tested below: whether even **one** idle ready session
is visible to clients that do not take it.

## Honest summary: what a reconnecting suite costs, and the advice

**One sentence.** On mote today a brand-new Postgres connection costs ~5-8 ms — almost all of it the
forked backend running its own login (mapping ~1,400 pages, ~540 of them private copy-on-write
writes, over ~100 handovers), it does not scale with clients (a serial ~200 conn/s plateau), and
only a pre-recorded "ready session" short-circuits it to ~0.2 ms but just once per fork — so a test
suite that opens a fresh connection per test pays that 5-8 ms every time.

**What does not lower it:** pre-forking idle backends (the login still runs on first use), smaller
`shared_buffers` (the working set is catalog/relcache, not the pool), and laying template frames in
order (the read-only pages are already free via the spare, and the cost is the backend's own
post-fork writes). Measured, each.

**What would:** more ready sessions per fork (needs the door gate to become per-session — bounded by
memory at ~2 MB each), or copying the recurring 540 writes into side-by-side frames at fork (a
shared-arena change, modelled ~3.5 ms, best shared with the density effort), or a Postgres patch to
reuse one backend across connections (the only unbounded fix).

**Advice for suites now.** Use a client-side connection pool (pgbouncer in transaction mode, or the
test harness's own pool): hold a handful of connections open and reuse them across tests instead of
reconnecting. That turns the per-test cost from ~5-8 ms of login into a sub-millisecond reset, needs
no change to mote or Postgres, and matches how the cheap path (a reused, already-logged-in backend)
works anyway. Reserve fresh connections for the cases that genuinely test connect/auth.

## What one idle ready session does to clients that do not take it (measured)

**It is visible, and it breaks the common test-setup move.** A client that connects *not* matching
the ready session (here to database `postgres` instead of `seed`) falls through to a fresh backend —
but the idle ready backends are still logged in and sitting on `seed`. From that client:
`pg_stat_activity` shows them (two extra `idle` client backends on `seed`), they count against
`max_connections`, and **`DROP DATABASE seed` fails**: "database \"seed\" is being accessed by other
users. There are 2 other sessions using the database." Django, Rails and many suites do exactly this
(drop and recreate the test database from a maintenance connection) at setup, so a stock server would
succeed and ours does not. Every such difference is a fault.

**The fix and its cost.** The door must end the unused ready sessions and wait until they are gone
before it lets the first non-matching client through. Measured via `pg_terminate_backend` + poll:
ending the two idle backends and waiting for them to leave costs **~9-10 ms** (one-time, on the
first non-matching client of a fork); after it, `DROP DATABASE` succeeds normally. So a ready session
helps a *matching* reconnection (~7 ms saved, once) but a *non-matching* first client pays ~10 ms to
restore stock behaviour — a real trade, and the door cannot see through the wire whether a later
function or trigger changed a role, a GUC or `pg_hba`, so it must be conservative.

## The honest sentence (with us vs native, who notices, advice)

A brand-new Postgres connection costs **~5-8 ms on mote** (measured: the forked backend runs its own
login — ~1,400 pages mapped, ~540 private writes, ~100 handovers — and it does not scale, a serial
~200 conn/s plateau), against **~1.75 ms on a native server** (measured on this machine: stock Postgres 17, trust auth,
300 sequential client-observed connect->ReadyForQuery, p50 1.72 / p90 2.02 / p99 2.85 ms — a plain
`fork()` plus `InitPostgres`); so a mote new connection is ~3.7x native on the same box, same method
(mote 6.43 ms mean, p50 6.29 / p99 9.09, vs native 1.75 ms), and the ready-session hit is ~0.17 ms,
~10x faster than native but once per fork and non-stock until evicted; the one short-circuit, a pre-recorded ready session at ~0.2 ms, works
only once per fork and makes a fork visibly non-stock (an idle backend that blocks `DROP DATABASE`
until evicted at ~10 ms). **Who notices:** suites that open a fresh connection per test (Django,
Rails, pytest-per-test, any un-pooled client) — they pay the 5-8 ms hundreds of times and can hit the
drop-database fault; a long-lived app with a connection pool does not notice at all. **Advice:** use
a client-side pool (pgbouncer in transaction mode, or one connection per test worker reused across
tests) — it turns per-test reconnection into a sub-millisecond reset, needs no change to mote or
Postgres, and sidesteps the ready-session trade entirely.

## Eviction design + the two-template idea (architecture findings)

**Why there are two idle ready sessions, not one:** the harness declares two startups
(`bench/native.py`: the driver's full param string `client_encoding=UTF8,user=postgres,database=seed`
and the bare `user=postgres,database=seed`), and `template()` makes one ready session per startup.
In production it is one per distinct client fingerprint. Both sit idle on `seed` (last query
`discard all`, the ready-session signature).

**Fork lifecycle (the constraint on the fix):** `fork NAME` instantiates the machine eagerly, before
any client connects (`serve.rs` `t.base.lock().instantiate`). A fork starts **cold** — its vCPUs
(`Smp`) only start (`heat`) when a client needs the machine to *run*. The ready-session path (door
path 1) stays cold: it replays a recorded greeting with no vCPU run, which is why it is ~0.17 ms. A
new backend (non-matching client) forces a heat.

**Eviction (the guaranteed fix):** when the first client is routed, any un-taken ready session must
be closed and must be *gone from pg_stat_activity* before that client (or any later one) is answered,
else the client sees non-stock state (extra idle backends; `DROP DATABASE`/`CREATE DATABASE TEMPLATE`
on their db refused; wrong `max_connections` headroom; etc.). Closing a ready conn needs the machine
to run (the backend processes the close and exits), so eviction forces a heat and the client's first
bytes must be withheld until the ready conns are confirmed gone. Measured cost ~9-10 ms (the backend
exit latency for the two idle backends), one-time per fork on the first client.

**The two-template idea (cheaper):** keep two frozen bases — `base_ready`
(with ready sessions) and `base_clean` (same machine with the ready backends evicted before freeze).
`base_clean` costs only the frozen pages that differ (it has *fewer* pages — the ready backends are
gone), so it is cheap. At the first client's startup, choose: matching -> `base_ready` (0.17 ms hit,
then evict the *other*, non-taken ready sessions); non-matching -> `base_clean` (stock, nothing to
evict, no ~10 ms). The catch: the base must be chosen when the startup packet is known, but `fork`
instantiates before the client connects — so the fork must defer instantiation until the first
client's first bytes (a `Life::Unborn` holding both bases, instantiated on first read). That is the
build; the eviction path above is the fallback that is always correct even for a matching client that
leaves a second ready session idle.

## Eviction built and measured: it works, and it shows the ready session is a net loss

**Built** (door.rs + pgs/serve.rs): when the first client touches a fork, the door closes every
ready session nobody took and withholds all client bytes until those backends have left the machine,
so no client ever sees a non-stock `pg_stat_activity`. The one subtlety that made it work: a full
`conn_close` ("peer is gone") gives no echo, so the fork never learns the backend left and the gate
hangs forever. Using `conn_send(X)` + `conn_shutdown` (FIN) instead makes the idle backend read EOF,
exit, and close its own end — which reaches us as `ConnClosed`, the signal that it is really gone.

**Correct** (measured against stock Postgres 17 behaviour): non-matching first client sees
idle-others=0, `DROP DATABASE seed` OK, `CREATE DATABASE t2 TEMPLATE seed` OK, total client backends
= stock; matching first client takes its ready session and the sibling is evicted (idle-others=0);
two clients at once = two real backends, no phantom; role-scoped counts are stock. The standard
pgfork stress (20 conns/1 CPU, 50/4 CPU, light + migration) ran **failed 0** with no deadlock.

**But the cost kills the win.** The eviction wait is ~10 ms, and it falls on the *first* client of
every fork — matching included, because the harness declares two startups, so taking one ready
session always leaves a sibling to evict. Measured:

| first client            | baseline (no evict) | with eviction |
|-------------------------|---------------------|---------------|
| matching (ready hit)    | 0.17 ms             | 11.1 ms       |
| non-matching (new back) | 6.4 ms              | 17.9 ms       |

In the pgfork benchmark, where every client matches, `connect` went 0.2 ms -> 9.85/21.58 ms and wall
~doubled (287->467 ms at 1 CPU, 303->599 ms at 4). So a ready session you must evict for correctness
is *slower than mote's own stock new backend (6.4 ms) and far slower than native (1.75 ms)*.

**Conclusion.** With one frozen base holding all ready sessions, correctness forces eviction and the
ready session is a net loss. Two ways out: (1) **per-startup bases** (the two-template idea taken to
its end) — each base carries only its own startup's ready session, so a matching client takes it and
`need_evict` is false (nothing idle left), keeping the 0.17 ms with no tax; a non-matching client
forks `base_clean`. This needs deferred instantiation (choose the base at the first startup packet).
(2) **Drop ready sessions** and serve every connection as a stock new backend (6.4 ms) behind a
client pool. The eviction above is the always-correct fallback for any base that still carries a
ready session a client did not take.

## Per-startup bases (built): the ready session's 0.2 ms, kept, with no eviction

The single-base ready session was a net loss because correctness forced a ~10 ms eviction on every
first client. Fix (option 1): **one frozen base per declared startup, each holding only
that startup's ready session, plus a clean base with none.** The fork is *unborn* until the first
complete start-up packet; then it picks the base whose ready session's start-up exactly matches
(user, database, every parameter), or the clean base for everything else, and instantiates only that
one. A matching client takes its base's single ready session with nothing else idle, so `need_evict`
is false and eviction never runs; a non-matching client forks the clean base, which has nothing to
evict either.

**Shape of it.** `Base { startup, machine, rooms, plans }`; `Template { bases }`; `Template::pick`
does the exact match. All bases come from one seeded server (`m.instantiate` is a clone, so cloning
the seeded machine k+1 times is cheap). A fresh fork is `Life::Unborn` with no machine; the serve
loop reads the first client's raw bytes, answers an SSLRequest with `N`, and on a complete 196608
start-up packet picks the base, instantiates it, installs its door, and feeds the buffered bytes. A
copy of an existing fork is already born (carries no bases). Clients that send nothing time out as
stock does (the 60 s retain). A cancel/garbage first packet closes.

**Results (measured, pgs with per-startup bases).** Pass criteria met:
- matching connect -> ready **0.15-0.24 ms** (benchmark `connect 0.17/0.24`), the ready-session hit,
  restored because its base has nothing to evict;
- non-matching connect -> ready **~6.4-7 ms** (min 5.5), a stock new backend;
- **evictions 0** across every test and the benchmark (the counter is in `stats`); the eviction path
  is kept only as the correct fallback;
- `DROP DATABASE seed` OK, `CREATE DATABASE t TEMPLATE seed` OK, `pg_stat_activity` and backend
  counts stock, two-at-once = two real backends, SSLRequest answered then auth proceeds;
- benchmark `light` 1 worker: `failed 0`; 60 concurrent connect+query: `failed 0` (latency inflates
  under that much simultaneous instantiation, which serializes on each base's frame refcounts — the
  same serialization the old design paid at fork-command time).

**Price (c), after the fix.** The first cut built each base with its own `lay_out`, which moves ~20 k
pages into fresh locations and *de-shares* them, costing ~125 MiB per extra base (869 -> 1120 MiB for
three bases). Fixed by laying out the clean base **once** and cloning each per-startup base from that
laid-out machine, adding only its ready session on top (`m.instantiate` is copy-on-write, so the
~20 k laid-out pages stay shared). Measured: idle RSS **869 (1 base) -> 887 MiB (3 bases) = +18 MiB,
about 9 MiB per extra base** — under the 20 MiB goal. The log confirms each clone's own pages are 649
frames (~2.6 MiB, just the ready session) against the clean base's one layout. Correctness is
unchanged by the clone: matching min 0.19 ms / p50 0.27 ms, idle_others 0, a real query returns,
non-matching ~6.4 ms, DROP DATABASE OK, evictions 0. Seeding is one seed; the extra bases add only a
clone + one `add_ready` + arm each, no second layout.

## (b) A fork needs a client first; (d) why the eviction fallback waits ~10 ms

**(b)** With deferral there is no machine until the first start-up packet, so a fork cannot do work
before its first client. Anything that must run before a client (background work, a test that execs a
command on the fork first) has to be born from the clean base; the control socket today has no such
path (its commands only inspect a fork), so this is a documented constraint of the design, not a
live case. A copy of an existing fork is already born and carries no bases.

**(d) — corrected by direct measurement.** An earlier draft here blamed a 100 Hz tick for the ~10 ms
eviction wait. That was wrong, and worth stating plainly. I timed the FIN itself in the kernel
(`host_shutdown` -> the guest's `ConnClosed`, gated by `NK_FIN`, measured by shutting real idle
backends): **p50 3.07 ms, p90 5.58 ms, p99 8.83 ms, min 2.04 ms, max 8.83 ms**, spread *continuously*
from 2 ms with **no floor at 10 ms**. A tick-quantised wait would put a hard step at ~10 ms on every
sample; there is none. Stock PG16's own backend exit after a client FIN is ~1.4 ms p50; mote's ~3 ms
is that same exit work on the ~1.5x-slower guest CPU, not a timer. So the FIN wake is prompt:
`host_shutdown` calls `wake(SockR)` and the host accessor `with` ends with `plan_wakes` + `do_wakes`,
which rings the idle vCPU's bell at once (its idle nap is a bell-wait, not a fixed tick; `PK_POLL`
defaults to 0). The ~10 ms I had measured for *eviction* was the new client's whole connect: the
Terminate processing, the 3 ms exit, draining `ConnClosed`, the gate re-check and flush, and the
socket write to the new client — not a single tick. The lesson for integration: if a FIN ever is
seen ~10 ms late, look for a host-side delivery path that mutates the socket **without** the
`plan_wakes`/`do_wakes` that `with` does; on the base arch that path rings the bell and the gap does
not appear. Since per-startup bases never evict, none of this is on any hot path here.

## (4) The socket calls of an ordinary query, and where a deferred gift pays off

Traced a stock PG16 backend's client-socket syscalls (strace) to size the socket side before building
on native's two-word gift (`k->gift` = received bytes in the lane's gift page; `k->out` = bytes the
worker appended to its control page, bit 63 live + 32-bit length; one compare-and-swap per word).

**Ordinary small query (result <= 8 KB — the OLTP hot path).** The pattern is exactly:
`recvfrom(Q)` (the whole query in one read) -> work -> `sendto` (the WHOLE result coalesced:
RowDescription + DataRows + CommandComplete + ReadyForQuery in one call) -> `recvfrom = EAGAIN` ->
`epoll_wait(-1)` which blocks for the next query. So **1 recv, 1 send, 1 block** per round-trip.
Postgres buffers the result (8 KB `PqSendBuffer`) and flushes once, so any result up to 8 KB is a
single send, and that send is *always* the last before the block. Measured, not argued.

**What a deferred gift removes.** The result-send is the last-before-block, so the stop (`epoll_wait`)
carries its bytes for free: `k->out` buys nothing on the hot path. The only unavoidable event per
round-trip is that one stop waiting for the next query, which no gift can remove (the query has to
wait for the client). The gift pays off on **bulk** traffic, where the socket does many back-to-back
ops with no block between:
- big result (~2 MB, 50 k rows): **306 sends, 303 of them followed by another send**, not a block
  (the result streams out in ~8 KB chunks); `k->out` saves ~one stop per 8 KB.
- big input (~1 MB INSERT text / COPY FROM / large bind): **129 recvs, 126 back-to-back**; `k->gift`
  saves ~one stop per 8 KB.

So the win from the socket-side gift is proportional to `bytes/8KB - 1` per message: hundreds of
stops saved on a bulk dump or load, and **zero on a small request/answer query**. For OLTP latency
the lever is the single stop per round-trip and the work between, not the send. (Measured next: how
many of recv/send/block actually become host stops in the train, which is the count the gift removes.)

### Measured: the mote cost of those calls today (the stops the gift would remove)

The kernel counts `stops` (a vCPU halt that hands control to the host) and `syscalls` (host syscalls to
move bytes); both show in `stats`. Reading the deltas around real queries on a live fork:
- **20 small queries -> 20 stops, 20 syscalls = exactly 1 stop + 1 syscall per small query.** That is
  the floor: the one `epoll_wait` block waiting for the next query. mote is already there; the
  socket-side gift cannot take a small request/answer query below one stop.
- **one ~2.3 MB result -> 357 stops, 319 syscalls**, i.e. about one stop per 8 KB chunk, matching the
  306 back-to-back `sendto` the strace showed. This is the whole value of `k->out`: it lets the vCPU
  run straight through, buffering output into its control page, so those ~356 extra guest stops
  collapse to ~1 while the host still does the ~319 real socket writes in bulk. Bulk input is the
  mirror image for `k->gift`.

So the socket-side gift is a bulk-throughput win (dumps, restores, COPY, large result sets), not an
OLTP-latency win: a small query is already one stop, and the single stop plus the work between it are
what set small-query latency. Worth building for bulk; not expected to move the connection or
small-query numbers. (The build itself waits on native's gift.rs / train 7efc329, not yet pushed.)

### Finding 2 confirmed by per-call histogram, and why mote is still 1.56x stock

A second reviewer doubted "1 stop per small query" (the strace shows four calls; a single ~3 us stop
cannot explain mote being slower than stock). Checked it directly. The kernel already keeps a per-
syscall-number counter (`CALLS[nr]`, count + ns, bumped in `fn syscall`); exposed it as `calls_report`
and read the delta around real queries on a live fork. It counts a call only when that call **stops
into the kernel** - a call served by the stub without trapping never appears.

- **50 small `select 1` -> the only call that stops is `epoll_pwait`, exactly 1.00/query** (~3 us).
  Zero recv, zero send, zero read/write stops. So recv and send are *already* stopless on the base
  kernel (the lease carries the send to the next stop; the query is read from the gift page), and the
  one unavoidable stop is the block for the next query. The "recv-with-data / send / EAGAIN" that
  might have been made stopless already are. `stops` in `stats` is per-process, not machine-rest; it
  was right. (A pgbench TPC-B transaction is ~7 statements, hence the ~10 stops seen elsewhere - one
  per round-trip, consistent with one per query here.)
- **2.3 MB result -> `sendto` stops 304 times** (+1 epoll, 1 recv). A long run of back-to-back sends
  has no following stop to ride, so each flush that overfills the lease stops. This, precisely, is
  what native's `k->out` removes: buffer into the 16 KB control page, host drains in bulk -> ~1 stop.
- **1 MB INSERT -> `recvfrom` stops 123 times** (+188 `pwrite64`, the real heap writes, which no gift
  removes). `k->gift` removes the 123 recv stops; the storage writes stay.

**So the gift is bulk-only, and OLTP slowness is not stops.** Established-connection `select 1`,
same wire-protocol client both sides: **stock PG16 p50 52 us, mote-base p50 81 us = 1.56x** (min 43
vs 67). The one stop is ~3 us of the ~29 us gap; the rest is guest-CPU and delivery overhead on the
isolation path, which the socket gift cannot touch. Throughput (client-bound, select-only): stock
~20.7 k tps 1-client, mote ~12.2 k (0.59x); 8-client stock ~24 k, mote ~19.5 k (0.80x). The lever for
small-query latency is guest-CPU/delivery, not the socket; the gift is for dumps, restores and COPY.

## (3) The door of an unborn fork: silent, half, cancel, GSS — no machine made or left behind

A fork has no machine until the first complete start-up packet, so the ways a client can connect and
*not* send one each have to leave the fork machineless. Added a `births` counter (in `stats`, beside
`evictions`) that increments only where an unborn fork instantiates its machine, and a test
(`bench/edge.py`) that drives each case and asserts `births` does not move. All pass:

- **Silent** (connect, send nothing): no machine; no backend greeting; the peer is dropped at 60 s
  (`authentication_timeout`'s span), as stock closes an idle pre-auth connection.
- **Half a start-up packet** (length header, fewer bytes): `first_packet` returns `Need`, no machine;
  when the rest arrives it births once and authenticates.
- **Cancel request first** (`80877102`): `first_packet` returns `Close` — there is no session to
  cancel and no backend to make; the connection closes with no machine.
- **GSSENCRequest first** (`80877104`) and **SSLRequest first** (`80877103`): answered with `N`
  (declined) before any machine exists; a start-up sent afterwards births and authenticates normally.
- **Control**: a real start-up *does* birth exactly one machine and serve a query, so the test cannot
  pass by doing nothing.
- **No machine left behind**: 40 silent/SSL/cancel cycles birth zero machines; server RSS grows ~10
  MiB for 40 *unborn* forks (~0.25 MiB each of peer/socket bookkeeping), never a machine. Unborn forks
  hold no machine; they are reclaimed by `drop` or when their peers time out, not by birth.

## (a) What is in a single base's 869 MiB, and the cheapest large part to remove

Decomposed the pgs process RSS with smaps_rollup and the per-mapping Rss (one server, three bases,
888 MiB on this run):

| part | MiB | what it is |
|---|---|---|
| `/memfd:frames` | **796** | the guest's physical RAM: Postgres + the slice of the Debian `postgres:17` image it faults in (libc, ICU, the binary, locale for the active collation), shared_buffers' touched pages, the seed DB, and all three bases' working sets |
| `/memfd:ctl` + `/memfd:cmd` | 45 | the control / gift-staging rings (native's ABI) |
| `[heap]` | 22 | the pgs host process's own heap: the kernel's per-frame page-management structures |
| pgs binary + misc anon | ~25 | the server text and small arenas |

So the base is not shared_buffers or spares — both are small:

- **shared_buffers**: 128 MB is reserved address space but faulted lazily; cutting it to 16 MB saved
  only **8 MiB** resident (most of the 128 MB is never touched).
- **40 armed spares**: **28 MiB** (~0.7 MiB each). With `--spares 0` and 16 MB shared_buffers the idle
  floor is 837 MiB, so neither is the bulk.
- The de-sharing fix shows as `Shared_Dirty` 138 MiB (the clean base's pages, mapped by every clone)
  against `Private_Dirty` 763 MiB; each clone's *own* new pages are 643 frames (~2.6 MiB).

**Stock comparison.** Stock Postgres 16 on this host, same cluster, holds **64.5 MiB RSS** across its
six processes. The ~770 MiB gap is the whole userland the guest runs *in RAM*: on a stock host the
image's libraries and files live on disk and in the shared host page cache (uncounted per process),
whereas mote's guest filesystem is RAM-backed, so every library and data page Postgres touches is
resident guest memory. This is inherent to running the whole container isolated in RAM, not waste; the
kernel's own overhead is modest (~22 MiB heap + 45 MiB rings).

> **Correction, 25 December 2026.** Two sentences above and the next one are wrong. Most of the 796 MiB is not touched by Postgres and is
> no working set. With one idle `postgres:17`, 446 of 502 MiB of frames are the files of the image, and Postgres uses about 23 MiB of
> those. They are in memory because the image is unpacked into it whole. So this part is not "inherent to running the container in RAM"
> either: reading pages of the image when they are first used brought the 502 down to 139 MiB. Measured in
> [arch-state.md](arch-state.md#twelfth-round-where-the-files-of-an-image-live-in-memory).

**Cheapest large part to remove.** The dominant 796 MiB is the guest's genuine working set, and the
one structural lever on it is the base image: the Debian `postgres:17` image carries ~150 MiB of JIT
machinery (`libLLVM.so` 124 MiB + `libz3.so` 26 MiB) that `jit=off` never calls, plus ICU
(`libicudata` 30 MiB, which PG17 *does* use for the default collation). A slim base (alpine/musl, or a
Debian image with libLLVM and the unused locales stripped) would cut the faulted-library footprint and
is the biggest single win; the 45 MiB of control rings are the next target and belong to native's gift
ABI (worth checking whether they are sized larger than the workload needs). Of the pure tunables,
`--spares` is the cheapest at 28 MiB, but it buys fast new-backend forks, so it is a latency trade, not
a free removal. (The exact split of the 796 MiB across libraries would need guest-side introspection;
the levers above are ranked by the host-visible evidence.)

## (b) No port-reachable leak

An attacker reaches a fork's **port** (making client connections), not the control socket (which
creates forks). Driving 4,100 connect/disconnect cycles of silent / SSLRequest / cancel-request
traffic at one fork held RSS flat at 881 MiB with forks=1 and births=0 throughout: each connection's
peer is dropped on EOF, so repeated hostile connections do not grow memory. (The +10 MiB seen in
`edge.py` was that test creating 40 *forks* through the trusted control socket — ~250 KB of per-fork
bookkeeping each, not a machine and not reachable from a port.) No leak; nothing an unauthenticated
client can hold open or accumulate.

## The 26 us budget of an established-connection `select 1`, and a pre-sleep spin

The gap on an established connection (mote ~71 us vs stock ~40 us p50 here) splits cleanly when you
compare a synchronous round-trip against a **pipelined** batch (many `select 1` in flight, so the
backend never parks between them). Same raw PG protocol client against both:

| | stock PG16 | mote pgs | mote extra |
|---|---|---|---|
| pipelined per-query (pure backend CPU + stops, no park) | 17.2 us | 23.0 us | **+5.8 us** |
| sync − pipe gap (client RTT + the wake/park cycle) | 22.6 us | 48.3 us | **+25.7 us** |
| sync `select 1` p50 | 39.8 us | 71.3 us | +31.5 us |

So only ~6 us of the gap is the guest's own work (Postgres CPU plus the recv/send stops); the dominant
**~26 us is the wake/park cycle** — when the client's next byte arrives mote must wake the server
thread, wake the confined backend, run it, then wake the server again to reply, and between queries the
vCPU has parked. Pipelining removes exactly that cost (the backend stays runnable), which is what a
short spin before sleeping approximates for back-to-back queries.

**Measured, not just argued.** The idle vCPU already has a spin knob: `PK_POLL` us (smp.rs: spin up to
`PK_POLL` checking for work before parking in `bells.wait`), default 0. Sweeping it on the single
synchronous connection:

| PK_POLL | sync p50 | sync−pipe gap | server CPU |
|---|---|---|---|
| 0 us | 69.9 us | 47.9 us | 118% |
| 20 us | 72.3 us | 47.9 us | 129% |
| **50 us** | **53.5 us** | **32.0 us** | 132% |
| 100 us | 58.1 us | 35.9 us | 135% |

A 50 us spin recovers **~16 us/query** (−23%), closing more than half the gap to stock, by keeping the
vCPU hot so the wakes are warm (~1 us, from the kernel's own late/later counters) instead of a
park/unpark. 20 us is too short to cover the inter-query gap; 100 us overspins.

**The CPU price, at 1 / 8 / 50 connections (PK_POLL 0 -> 50):**

| connections | tps 0 -> 50 | server CPU 0 -> 50 |
|---|---|---|
| 1 | 14261 -> 17399 (**+22%**) | 57% -> 93% |
| 8 | 34358 -> 36762 (+7%) | 119% -> 182% |
| 50 | 22197 -> 21026 (**-5%**) | 123% -> 172% |

The spin is a win only at low concurrency, where the vCPU would otherwise park between queries; at 50
connections it *hurts* (the vCPUs rarely park, and the spin burns CPU the busy backends need). This is
the measured case for gating it exactly as proposed: spin only just after a query was answered (within
~1 ms), never on a genuinely idle machine, and off when CPUs are short. The current unconditional
`PK_POLL` is the crude form; a gated version would take the 1-connection win (−16 us, +22% tps) without
the 50-connection harm. That is a small kernel change (the spin condition in the idle path), to hand to
integration after the move, and it is independent of the socket gift, which helps only bulk transfers.
