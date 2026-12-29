# Wake path

*A report from before the engines for RISC-V programs were taken out of snowglob in December 2026 ([removal.md](../docs/lab/removal.md)). Its figures for snowglob, and programs it names that ran on them, belong to commit f9de542c and earlier.*

**Calculated, not measured on snowglob.** Measurements, and why they are higher: `forks.md`.

What a sleeping database has to do between a TCP connection and the answer to `SELECT 1`, and what a commit costs.

**Result.** With the stock image a new connection cannot meet the 1 ms budget: the lower bound is 1.8 ms (trust) and
2.35 ms (SCRAM), almost all of it CPU time for starting a backend. No setting changes that by more than 3%. With the
patches and one spare backend in the snapshot the bounds are **0.27 ms and 0.35 ms**. A client that kept its connection
through the sleep needs 0.05 ms, stock or patched.

## How it was measured

- Counts come from qemu-user 9.2.4 with a plugin (`tools/motecount.c`): riscv64 instructions, syscalls, process switches
  and distinct 4 kB pages read and written, from the moment the client calls `connect()` until the last byte of the
  answer is sent. The server was quiet before, and every page counts as clean at that moment, as after a clone.
- The guest CPU is plain RV64GC. qemu's default CPU has Zba/Zbb and others and gives lower numbers.
- Lower bound = 200 ns x pages dirtied + 50 ns x syscalls + 300 ns x switches + 2.5 x native CPU time.
- Native CPU time = 0.35 ns per riscv64 instruction. This is measured, not assumed: the same image for amd64 ran the
  warm operations at 0.28 to 0.49 ns of user time per riscv64 instruction (`tools/native.py`). **It is the weakest
  factor.** For a whole cold connect and disconnect the amd64 machine used 1.7 ms of user time plus 1.8 ms in its kernel,
  because caches and branch predictors are cold.
- Not included: the network, waiting for the client's next packet (3 round trips for SCRAM), page faults that only read,
  translation of code not translated before. So real latency will be higher than the bound.

## Stock image, `postgres:17-alpine` riscv64

| action | k insns | syscalls | switches | pages dirtied | pages touched | bound us |
|---|--:|--:|--:|--:|--:|--:|
| first connection after server start + `SELECT 1` | 14,880 | 1,396 | 5 | 746 | 1,431 | 13,240 |
| connect, trust, + `SELECT 1` | 1,927 | 364 | 5 | 416 | 1,241 | **1,789** |
| connect, SCRAM, + `SELECT 1` | 2,559 | 379 | 5 | 452 | 1,334 | **2,350** |
| `SELECT 1` on a new backend | 112 | 15 | 2 | 96 | 497 | 119 |
| `SELECT 1` on a warm backend | 42 | 6 | 0 | 49 | 333 | **47** |
| `SELECT` by primary key, warm | 152 | 10 | 0 | 136 | 585 | 160 |
| `UPDATE` of one row + commit, warm | 183 | 15 | 0 | 105 | 610 | **182** |
| disconnect (after the client left) | 5,312 | 83 | 7 | 187 | 949 | 4,691 |

The bound for connect with trust consists of 1,686 us CPU, 83 us pages, 18 us syscalls and 2 us switches. The commit's is
161 us CPU, 21 us pages and 1 us syscalls; its one `fdatasync` is where the host must make the replay log durable, and
that time comes on top.

### Where a connection's 1.9 M instructions go

| k insns | step |
|--:|---|
| 136 | fork and leaving the postmaster's state behind |
| 155 | attach to shared memory, empty caches |
| 163 | relation cache for the shared catalogs |
| 115 | authentication (trust); SCRAM adds 630 |
| **1,167** | relation cache for the database, read from `pg_internal.init` (172 of the 364 syscalls are its 1 kB `readv`s); then permissions and settings |
| 67 | commit of the startup transaction, parameters, `ReadyForQuery` |
| 106 | `SELECT 1` with empty catalog caches |
| 18 | postmaster and other processes |

By function, 25% is musl's `memcpy`, 9% `fread`, 5% AES: OpenSSL reseeds its random generator in every child.

Three things that are easy to miss:

- **The first connection after a server start costs 13 ms.** Startup deletes `pg_internal.init`; the first backend rebuilds
  it. Take the template snapshot after at least one connection to the application's database.
- **Autovacuum can bring that cost back.** Vacuuming some system catalogs makes the file invalid, and it is deleted. After
  65 s of idling with stock settings, the next connection took 13.4 M instructions.
- **A disconnect costs 4.7 ms**, more than two connects. `exit()` runs libgcc's destructors, which walk the `.eh_frame` of every
  library. The answer is already out, but the machine cannot sleep, or serve the next client, until it is over.

SCRAM: the 4,096 iterations run in the client. The server does a few HMACs and SHA-256; `scram_iterations` has no
influence on the server's time.

## With `snowglob.conf`, `snowglob-patched.conf` and `patches/`

| action | k insns | syscalls | switches | pages dirtied | pages touched | bound us | stock |
|---|--:|--:|--:|--:|--:|--:|--:|
| first connection after server start + `SELECT 1` | 263 | 87 | 4 | 224 | 801 | 281 | 13,240 |
| connect, trust, + `SELECT 1` | 258 | 72 | 3 | 195 | 745 | **269** | 1,789 |
| connect, SCRAM, + `SELECT 1` | 356 | 78 | 3 | 189 | 787 | **354** | 2,350 |
| `SELECT 1` on a new or warm backend | 40 | 5 | 0 | 47 | 335 | 45 | 47 |
| disconnect | 18 | 21 | 1 | 58 | 198 | 29 | 4,691 |
| the same patches without a spare: connect, trust, + `SELECT 1` | 1,387 | 190 | 3 | 435 | 1,136 | 1,311 | 1,789 |
| the same patches without a spare: connect, SCRAM, + `SELECT 1` | 1,519 | 201 | 3 | 445 | 1,206 | 1,429 | 2,350 |

A replacement for the spare starts one second after it was used (0.9 to 2 M instructions). Sealing the machine sooner means that the
next wake takes the slower path in the last two rows.

## What keeps a sleeping database awake

65 s without a client, counted per process (`tools/idle.py`):

| configuration | wake-ups | k insns | pages dirtied | timers left |
|---|--:|--:|--:|---|
| stock | 467 | 71,226 | 4,268 | bgwriter 0.2 s, walwriter 0.2 s then 5 s, autovacuum 30 s, postmaster 60 s, logical launcher 180 s, checkpointer 300 s |
| `snowglob.conf`, stock binary | 135 | 68,758 | 3,291 | walwriter 5 s, autovacuum 30 s, postmaster 60 s, bgwriter 500 s, checkpointer 1 day |
| the same with `wal_writer_delay=10s`, `autovacuum=off` | 8 | 4 | 17 | walwriter 10 s, postmaster 60 s, bgwriter 500 s |
| `snowglob.conf` + `snowglob-patched.conf` + patches, 330 s after the last client | **0** | 0 | 0 | checkpointer 1 day |

In the last row the server is not silent at once: the walwriter needs 10 s, and autovacuum looks at every database once more
(about 4 to 5 minutes with the default naptime of 1 min). Then nothing runs. A connection after that and a 65 s freeze: 282 us bound.

Nearly all instructions are autovacuum workers, one per `autovacuum_naptime` and database.

**Recommendation for the host: when the last client is gone and the guest is idle, ignore `wake_at` and let the machine
sleep until a connection arrives.** Timers that expired meanwhile fire on resume. That is harmless: after a 65 s freeze
they added 6 k to 72 k instructions before the answer (5 to 65 us). Autovacuum then runs after the wake. This needs no patch. Two limits:

- Something in the guest may count on the timer: `pg_cron`-like extensions, `archive_timeout`, logical replication.
- Guest time jumps on resume. `idle_session_timeout`, `authentication_timeout` and TCP keepalives see the whole sleep.

## Notes for the engine

- One virtual CPU means that any process woken by the connection delays the answer. There is only one hand-over in the patched path:
  postmaster to spare.
- musl's generic `memcpy` and `memset` are 30% of a stock connect. A host intrinsic for them pays off well beyond Postgres.
- A clone must not repeat random numbers. OpenSSL and `pg_prng` keep their state in process memory, so reseeding `/dev/urandom` and
  `getrandom` on clone is not enough for the stock image. Patch 2 makes every secret come from `getrandom()`; the acceptance test
  `sessions_differ` looks for repetitions within one machine, not between two clones of it.
- Between the template and the first client, run one connection to the application's database per database that matters.
