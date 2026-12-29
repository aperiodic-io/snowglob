# Lab notebook

Every variant tried, with its number and verdict. Numbers are from qemu-user (RV64GC), as explained in `wake.md`:
**k insns / syscalls / pages dirtied / lower bound**. Unless stated otherwise: connect with trust + `SELECT 1`, steady state.
Repeated runs differ by less than 0.5% in instructions and up to 5% in pages.

Reference, stock image: trust 1,927 / 364 / 416 / 1,789 us; SCRAM 2,559 / 379 / 452 / 2,350 us.
Reference, `build.sh base` (unpatched, our compiler): trust 1,894 / 364 / 411 / 1,759 us; SCRAM 2,525 / 378 / 445 / 2,318 us;
disconnect 5,326 / 80 / 179 / 4,701 us.

## Configuration, one setting at a time

| variant | trust | SCRAM bound | commit bound | verdict |
|---|---|--:|--:|---|
| jit=off | 1,928 / 368 / 416 / 1,789 | 2,349 | 182 | no gain, but **required**: see below |
| shared_buffers=16MB | 1,923 / 364 / 421 / 1,787 | 2,347 | 181 | no gain in latency |
| shared_buffers=1MB | 1,922 / 361 / 408 / 1,782 | 2,343 | 181 | 97 fewer pages read; too small to be useful |
| shared_buffers=32MB | | | | memory: 5.9 MB of shared memory touched, not 11.0; taken |
| huge_pages=off | 1,927 / 364 / 417 / 1,789 | 2,351 | 182 | no change; taken, so that nobody maps 2 MB pages |
| max_connections=20 | 1,927 / 365 / 410 / 1,789 | 2,348 | 182 | loser |
| max_connections=20, max_worker_processes=2 | 1,925 / 361 / 403 / 1,785 | 2,346 | 181 | loser |
| dynamic_shared_memory_type=mmap | 1,927 / 364 / 419 / 1,790 | 2,353 | 189 | loser |
| dynamic_shared_memory_type=sysv | 1,927 / 364 / 418 / 1,789 | 2,352 | 182 | loser |
| min_dynamic_shared_memory=1MB | 1,927 / 364 / 417 / 1,789 | 2,352 | 182 | loser |
| wal_level=minimal | 1,927 / 363 / 416 / 1,789 | 2,349 | 182 | loser, and costs compatibility |
| wal_sync_method=fsync | 1,927 / 364 / 416 / 1,789 | 2,349 | 189 | loser |
| wal_sync_method=open_datasync | 1,927 / 364 / 417 / 1,789 | 2,352 | 182 | one syscall less per commit; not worth a second durability path |
| full_page_writes=off | 1,927 / 364 / 416 / 1,789 | 2,350 | 182 | loser, and unsafe |
| wal_buffers=64kB | 1,927 / 364 / 417 / 1,789 | 2,349 | 182 | loser |
| wal_init_zero=off | 1,927 / 364 / 416 / 1,789 | 2,350 | 182 | no gain in latency |
| wal_init_zero=off, wal_recycle=off, min_wal_size=32MB | | | | memory: pg_wal 52 kB, not 80 MB, after 4 segment switches; taken |
| track_activities=off | 1,926 / 361 / 416 / 1,788 | 2,349 | 181 | loser |
| track_counts=off | 1,885 / 360 / 386 / 1,745 | 2,306 | 180 | best of all at 2.5%, but it switches autovacuum off; loser |
| stats_fetch_consistency=none | 1,927 / 364 / 418 / 1,789 | 2,352 | 182 | loser |
| update_process_title=off | 1,926 / 364 / 416 / 1,788 | 2,350 | 182 | loser |
| max_files_per_process=100 | 1,927 / 364 / 417 / 1,789 | 2,350 | 182 | loser |
| max_locks_per_transaction=10 | 1,927 / 364 / 412 / 1,788 | 2,349 | 182 | loser |
| ssl=off, gss off | 1,927 / 364 / 416 / 1,789 | 2,350 | 182 | default already |
| statement_timeout set | 1,927 / 365 / 417 / 1,789 | 2,350 | 183 | 1 to 2 `setitimer` per statement; harmless |
| timezone and logging to UTC | 1,926 / 362 / 413 / 1,787 | 2,347 | 182 | loser |
| scram_iterations | | | | not run: read from the source, the server does not iterate during login |
| **snowglob.conf** as a whole | 1,922 / 361 / 407 / 1,782 | 2,342 | 181 | latency unchanged; it is for idle time and memory |

**JIT.** With its default settings the stock riscv64 image ends the session of any query expensive enough for JIT:
`FATAL: fatal llvm error: Unimplemented reloc type: 51` (R_RISCV_RELAX; LLVM 22's runtime linker). Seen under qemu; the
message comes from the linker, not from executing code. The acceptance test `expensive_query` finds it.

## Idle, 65 s without clients

| variant | wake-ups | k insns | dirtied | verdict |
|---|--:|--:|--:|---|
| stock | 467 | 71,226 | 4,268 | |
| bgwriter and walwriter 10 s, no logical launcher, checkpoint_timeout=1d | 29 | 69,310 | 4,134 | wal_writer_delay=10s dropped: sessions with synchronous_commit=off could lose 30 s |
| + autovacuum=off | 8 | 4 | 17 | not recommended: bloat, no statistics |
| + autovacuum=off, wal_level=minimal | 8 | 4 | 17 | loser |
| **snowglob.conf** | 135 | 68,758 | 3,291 | taken; the walwriter hibernates only after 10 s |
| **snowglob.conf + snowglob-patched.conf** | **0** | 0 | 0 | winner |

Freezing all processes for 65 s and connecting then (= the host ignores `wake_at`): expired timers add 6 to 72 k instructions.
Winner that needs no patch.

## Patches

| # | variant | trust | SCRAM | disconnect k insns | verdict |
|---|---|---|---|--:|---|
| | base | 1,894 / 364 / 411 / 1,759 us | 2,525 / 378 / 445 / 2,318 us | 5,326 | |
| 1-3 | `_exit()` after our own cleanup; `getrandom()` instead of OpenSSL's generator; init file in one `read()` | 1,386 / 188 / 431 / 1,310 us | **7,112** / 256 / 492 / 6,300 us | 25 | exit: winner. SCRAM got much worse: OpenSSL is no longer initialized before the fork, so every child does it |
| 4 | + HMAC and SHA-256 once in the postmaster | 1,387 / 193 / 424 / 1,309 us | 1,518 / 202 / 435 / 1,426 us | 25 | fixes it; now better than base |
| 5a | + spare backend, connected to its database | 606 / 102 / 257 / 589 us | 737 / 112 / 269 / 707 us | 26 | winner |
| 5b | 5a + look up role, database, settings in advance | 327 / 77 / 225 / 337 us | 424 / 83 / 226 / 423 us | | winner: 180 us for 20 lines |
| 5c | 5b + run `SELECT 1` once in advance | 271 / 68 / 209 / 284 us | 369 / 74 / 208 / 369 us | | winner; the statement is visible to extensions with executor hooks |
| 6 | + `quiet_when_idle` and the two config files | 258 / 72 / 195 / **269 us** | 356 / 78 / 189 / **354 us** | 18 | winner for idle time |

What remains of 5c is spread out: no function has more than 7%.

Measured on snowglob afterwards, k instructions to `ReadyForQuery` trust / SCRAM, and for the first `UPDATE`:

| # | variant | connect | first `UPDATE` | verdict |
|---|---|--:|--:|---|
| 1-6 | as above | 192 / 327 | 1,216 | |
| 7 | list of reported settings made once; no scan of an empty `pg_db_role_setting`; database row from the cache; first statistics report after a second | 74 / 208 | 1,216 | winner |
| | `UPDATE` once in the template | 74 / 208 | 953 | winner, and no patch |
| 8 | + spares open user tables and indexes | 74 / 209 | 649 | winner |
| | spares run statements from a setting | | | not built: planning runs functions of users with the rights of a superuser |
| | spares also look up operators and functions | | | not built; about 350 k are left above a warm session, spread over many catalogs |

Bugs found on the way, all fixed in the series:

- SCRAM regression of patches 1 to 3 (above); found by measuring both authentication methods.
- The postmaster crashed at start: `pg_hmac_create()` needs a resource owner.
- `WL_SOCKET_ACCEPT` equals `WL_SOCKET_READABLE` on Unix: the postmaster called `accept()` on a spare's channel and slept
  100 ms after the error. Found by the acceptance suite's connect time.
- `MyBackendType` was not set in a spare. Found by assertions.
- A spare held the other end of its own channel and never saw it closed, so a smart shutdown waited forever.
- One regression run "passed" with no spare ever used, because the database was created later. The runs below count uses.

Ideas not built:

| idea | why not |
|---|---|
| snapshot a connection that is already accepted | saves only fork and accept, 8% of the stock path; wrong peer address, and the authentication timeout runs during sleep |
| connection pooler (pgbouncer) in the image, stock server | plausible without patches: a wake would cost the pooler's login plus a query on a warm backend. **Not measured.** Session state and prepared statements need care |
| fewer processes (no walwriter, bgwriter, launcher) | they cost nothing once their timers are gone: 0.3 MB of private memory each and no switch on the wake path |
| more spares | each costs 1.2 MB; helps only if several clients arrive within a second. `spare_backends` allows it |
| faster `memcpy` in musl | 25% of a stock connect; better done by the engine for all guests |

## Tests

| what | result |
|---|---|
| `make check`, native x86-64, asserts on: unpatched | 229 of 229 |
| the same, patches 1-6, new settings at their defaults | 229 of 229 |
| `installcheck-parallel`, patched, 16 spares, `quiet_when_idle` | 229 of 229; 136 sessions were served by spares; no assertion failed; clean smart shutdown |
| isolation tests, patched | 128 of 128 |
| `contrib` `make check`, unpatched and patched | all pass |
| `tools/spare-test.py`: refusals, cancel, reload, DROP DATABASE, kill, shutdown | all 26 pass |
| the regression schedule against a riscv64 server under qemu-user (`jit=off`), driven by native `pg_regress` and `psql`: stock image | 228 of 229 |
| the same, patched riscv64 build with 4 spares (148 sessions used one) and `quiet_when_idle` | 228 of 229 |
| the patched `postgres` file alone inside the stock image (qemu-user) | 6 of 6 selected acceptance checks |
| acceptance suite: stock image amd64; stock with `snowglob.conf` amd64; patched x86-64 | 22 of 22 each |
| acceptance suite under qemu-user riscv64: stock image with `snowglob.conf`; patched with both files | 22 of 22 each |
| acceptance suite against a "recovery" that deletes one committed row | fails, as it must |

The one failure under qemu is `psql`, with the same output for stock and patched: the client ran as root and the server as uid 70, so
`COPY TO` could not overwrite a file of the client. With permissions opened, that part passes; the test has not passed as a
whole, because it was then run without the tests whose objects it lists.

Patches 7 and 8: `forks.md` has the runs on snowglob. Natively with assertions, 229 of 229 with default settings (patch 7) and with 16 spares (patches 7 and 8; 105 and 98 sessions used
one), and `tools/spare-test.py`, which now covers changed and locked tables and role settings, passes.

Not run: TAP tests (`src/bin`, `src/test/recovery`, `src/test/authentication`), and isolation tests under qemu or on snowglob.
