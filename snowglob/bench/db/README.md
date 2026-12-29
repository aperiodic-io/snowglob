# When does a forked Postgres beat the usual test isolation?

*A report from before the engines for RISC-V programs were taken out of snowglob in December 2026 ([removal.md](../../docs/lab/removal.md)). Its figures for snowglob, and programs it names that ran on them, belong to commit f9de542c and earlier.*

## Preliminary comparison

Taken 2026-12-24, 4 vCPUs (Xeon 2.1 GHz), nothing else running, snowglob at 3621268 with `--durability off`, native
Postgres 17 with `fsync = off`. 50 isolated tests on 4 workers, each copy + connect + work + drop. Seconds for all 50, median of 3.

| seed, test | template (FILE_COPY, tmpfs) | template (PG 18 reflink clone) | copied data directory | snowglob | snowglob + `patches/net-thread.patch` |
|---|--:|--:|--:|--:|--:|
| 10 MB, light | **0.51** | 1.24 | 2.75 | 2.10 | 0.76 |
| 100 MB, light | 1.30 | 1.32 | 2.64 | 1.97 | 1.31 |
| 10 MB, migration | **1.75** | 2.42 | 3.42 | 8.07 | 7.55 |
| 100 MB, migration | **2.97** | 3.77 | 4.19 | 10.23 | 10.58 |

The `light` script of these runs ended with a check that scans a table in proportion to the seed, which penalises snowglob at 100 MB. It has
been fixed since, so the light rows will be measured again. Raw data: `results/preliminary.jsonl`.
`results/big-partial.jsonl` holds the only finished 1 GB contender (template, FILE_COPY, tmpfs), with the fixed script.

`patches/net-thread.patch` is an experiment, not a proposal ready to merge: the server's tests and the wake latency were not checked with it.

## Isolation

Two tests at the same time (`isolation.py`, raw: `results/isolation.json`; every check first proves that A's own action took effect).

| | rolled-back transaction | template | copied data directory | snowglob |
|---|---|---|---|---|
| Rows | isolated | isolated | isolated | isolated |
| Same unique key, same `ALTER TABLE`, same `CREATE EXTENSION` at once | blocks | isolated | isolated | isolated |
| Sequences, advisory locks | shared | isolated | isolated | isolated |
| `CREATE INDEX CONCURRENTLY`, `VACUUM`, `CREATE DATABASE` | refused | works; database names collide | isolated | isolated |
| `CREATE ROLE`, replication slots, prepared transactions | collide | collide | isolated | isolated |
| `ALTER SYSTEM` | refused | shared | isolated | isolated |
| `ALTER ROLE ... SET` | isolated | shared | isolated | isolated |
| Background workers, connection slots, `pg_stat_activity` | shared | shared | isolated | isolated |
| A backend is killed | server restarts for all | server restarts for all | isolated | isolated |
| Copy while a client is connected to the source | no copy | refused | works with `pg_basebackup` | works |

**A copied data directory isolates everything that snowglob isolates.** Server-wide state is therefore a reason to leave templates, not by itself
a reason to choose snowglob; what counts is about 0.1 s for copy and start against snowglob's slower queries.

## What templates cannot do, against the best workaround

`beyond.py`, one client, snowglob unpatched, raw: `results/beyond-10.json`, `beyond-100.json`. Milliseconds; single copies are medians of 20.

| case | seed | snowglob | best workaround found |
|---|---|---|---|
| Fork inside an open transaction (session within the machine), time to a usable copy | 10 MB | **9** | template, then replay: 16 (one `UPDATE`), 102 (migration) |
| | 100 MB | **9** | 60, 165 |
| Undo after each of 10 migration steps, total | 10 MB | 455 | **277** (template) |
| | 100 MB | 908 | **473** (PG 18 reflink clone); 832 (template) |
| Postgres + Redis seeded together, 20 tests, total | 10 MB | **330** | 550 (template, Redis flushed and reloaded) |
| | 100 MB | **370** | 1,480-1,510 |
| Crash under load: copy + recovery, per round | 10 MB | 225 | **193** (reflinked data directory) |
| | 100 MB | 225 | **192** |

* A client on the **host** is never forked: its connection stays with the parent, and the copy sees it closed and rolls back. Only sessions whose
  client runs inside the machine continue in the copies. `checkout` drops host connections as well (0 of 10 survived).
* Undo loses although going back takes 7 ms: reconnecting to a cold backend costs 14-30 ms, and the steps run 8-9 times slower.
* `exact` forks repeat random numbers and UUIDs, but **not the clock**: `clock_timestamp()` differed in three of three copies. "Replay a flaky
  test exactly" (ALTERNATIVES.md, 3.4) does not hold through this API.
* In the crash test snowglob copies in 1 ms instead of 74-83, but recovers in 215-222 ms instead of 105, with a third of the rows written. It kills
  processes; the page cache survives, so it is not a power failure. Native ran with `fsync = on` here. No acknowledged row was lost on either side.

## Where a migration spends its time in snowglob

`phases.py`: 10 MB seed, one client, code cache warm, unpatched. Raw, with the functions of every phase: `results/phases.json`.

| phase | native ms | snowglob ms | ratio |
|---|--:|--:|--:|
| connect | 3.3 | 6.2 | 1.9 |
| `ALTER`, no rewrite (3) | 2.9 | 11.7 | 4.0 |
| `ALTER`, scan | 1.3 | 12.1 | 9.2 |
| `ALTER` with rewrite | 9.8 | 57.8 | 5.9 |
| **`UPDATE` (2)** | **73.6** | **426.0** | **5.8** |
| `CREATE INDEX` (2) | 8.9 | 48.6 | 5.4 |
| `CREATE TABLE`, function, trigger | 3.5 | 15.1 | 4.4 |
| `INSERT` with trigger | 3.0 | 26.1 | 8.6 |
| scans (3) | 5.1 | 27.2 | 5.3 |

Of snowglob's CPU time about 70% is compiled guest code, 17% the interpreter, 6% dispatch and TLB fills, 5% the emulated kernel, 2% compiling and
verifying. Compiled code is spread thinly; the largest entries are `heap_index_delete_tuples` 39 ms, `pg_comp_crc32c_sb8` 14, `_bt_compare` 13,
musl's `memmove` 13 and `memcpy` 12.

### Findings for the JIT

1. **An instruction across a page boundary is never compiled**, because regions span one page (`crates/jit/src/lib.rs:145`, `max_pages: 1`). The
   interpreter then continues for up to 1,024 instructions (`hop`, `crates/jit/src/engine.rs:348`) although compiled code follows directly. One such
   `bge`, at 0x3f3ffe in `PageAddItemExtended`, causes 30 of the 46 million interpreted instructions of a migration. Reproduce: build with
   `patches/hop-stats.patch`, run `phases.py`, then `hops.py BINARY`. In a private copy, `max_pages: 2` or stopping the interpreter after one
   transfer at such addresses made migrations 6-20% faster in two passes; other work showed no gain beyond the noise. Neither was tested further.
2. **The verifier rejects three regions** of `BuildRelationExtStatistics` (0x3c15ac, 0x3c15bc, 0x3c15da): "host secret escapes". Reproduce: `VACUUM ANALYZE` with
   `SNOWGLOB_JIT_LOG=1`. Harmless for speed here.
