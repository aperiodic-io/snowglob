# Forked Postgres: which mechanism is best?

Status: prototype works end to end. Code and all scripts: `mote/arch/postgres`. Part of [architecture.md](architecture.md).

**Answer: freeze a running, unmodified Postgres and copy its processes. A library of about 1,200 dense lines of C, loaded with `LD_PRELOAD`, does it without root, KVM or
patches.** A fork with a connected session takes 1.2 to 1.8 ms and then answers a new client in about 0.45 ms. 50 light tests take 0.14 to 0.20 s, against 0.49 s
with template databases on 10 MB and 7.6 s on 1 GB. Everything in the isolation list is isolated, open transactions go on in every copy. **It is a mechanism for
fast forks, not a wall for untrusted tenants:** an optional confinement held against all 31 attacks tried, but it is one wall, the host kernel, where N6 wants two.

## How to read the numbers

Measured on 4 virtual CPUs (Xeon, 2.3 GHz), 15.7 GiB, Linux 6.18, PostgreSQL 17, tmpfs and `fsync=off` unless said. All are **preliminary**: short runs, one
machine, no quiet host. The same code measured up to 50 % slower later in the day, so ranges are given where runs differed; compare only numbers from one row.
Values marked *calc* are calculated. 50 tests always run with 4 workers. Template databases at 1 GB were measured by the parent task on another machine of the same kind.

## How it works

1. **Freeze.** Every Postgres process sleeps in `epoll_wait`, where it holds no lock. The library parks each one there. The template never runs again; its
   processes only make copies of themselves, some of them ahead of time.
2. **Fork.** The parked postmaster and one idle, connected session ("ready session") are copied with `fork()`. Copies of the checkpointer and the other background
   processes follow when somebody signals them, or 50 ms after the first client. Process numbers are virtual, so Postgres sees the ones it knows.
3. **Shared memory** is copied on first touch, 16 KiB at a time, for the whole fork. Chunks that a trial run needed are copied ahead.
4. **The data directory** is a stack of layers with a map of 8 KiB blocks. A fork writes to its own layer. No file system feature is needed.
5. **The first client** gets the ready session: its start-up message is answered with the recorded greeting. Another user, database or option goes to the postmaster
   as usual. A session that was in the middle of a transaction gets a port of its own and goes on there.

## Experiments

| # | Hypothesis | Measured | Verdict |
|--:|---|---|---|
| 1 | Template databases, FILE_COPY on a RAM disk, are hard to beat | 50 light tests 0.49 s (10 MB), 1.3 s (100 MB), 7.6 s (1 GB); 50 migrations 1.96, 3.7, 14.6 s | the baseline; grows with the data |
| 2 | A pool of databases prepared ahead hides the copy | connect + `SELECT 1` 3.3 ms; drop 2.8 ms | good for small data, costs a full copy of the data per database |
| 3 | WAL_LOG beats FILE_COPY for small databases | almost empty: 13.9 against 5.3 ms; 10 MB: 23.3 against 10.9 ms | lost, on a RAM disk |
| 4 | PostgreSQL 18 clones files on XFS | 50 light tests 1.29 s (10 MB), 1.45 s (100 MB); 50 migrations 2.7, 4.4 s | hardly grows with the data, but slow |
| 5 | Copy the data directory, start a server | 50 light tests 1.7 s (10 MB), 3.8 s (100 MB) | lost |
| 6 | The same with reflinks | 2.8 s and 2.8 s; one fork: copy 24 to 85 ms, start 23 to 26 ms | lost; starting is half of it |
| 7 | A tuned start gets below 10 ms | 26.2 ms usual, 24.0 smallest settings, 22.7 after a crash (recovery is cheap), 23.5 single-user | lost: any start costs over 20 ms |
| 8 | Overlay file system without root | mounts and copies up in a user namespace on this host | works, but still needs a start (7); Docker's default filter forbids the mount |
| 9 | FUSE for the data directory | `/dev/fuse` belongs to root, an ordinary container has none | dropped: breaks N7 |
| 10 | Private mapping of the shared memory | 1 us to map, but each process then has its own copy | wrong for more than one process; right for single-user |
| 11 | Copy the shared memory at once | 43 to 71 ms for 128 MiB | lost |
| 12 | Copy it on first touch, for the whole fork | 12 to 16 us to map; 16 KiB: 12 us first process, 4 us each other one | **won**; 4 KiB makes more faults, 64 KiB copies too much |
| 13 | A running stock server can be frozen and forked | postmaster 0.55 to 1.1 ms; 229 of 229 regression tests, 20 of 20 isolation checks inside a fork | **won** |
| 14 | New connections are then the main cost | connect to answer through the postmaster 3.7 to 4.7 ms in a fork, 3.4 ms in an ordinary server | yes; hence 15 |
| 15 | Copy a session that is already connected | fork 1.2 to 1.8 ms, then 0.45 ms from connect to answer (p95 0.7) | **won**: N4 met by the stock binary |
| 16 | An open transaction survives | fork + answer 3.6 ms (max 4.8); on a busier machine 6 to 7 ms. Cursor, temporary table, locks, uncommitted DDL go on; COMMIT in one copy, ROLLBACK in the next | **won** |
| 17 | The patches in `postgres/patches` are still needed | connect to answer in a fork 4.2 ms patched, 4.7 stock; a second connection 1.8 against 2.3 | small gain; not needed with 15. Their own spare sessions do not work in a fork |
| 18 | Forks of forks | three deep, each with changes; correct | works; confined forks cannot be forked yet |
| 19 | Undo after each of ten migration steps, session alive | 133 ms in all (10 MB), 234 ms (100 MB); templates 374 and 730 ms | **won**: about 8 to 13 ms per save and back |
| 20 | 1 GB of data costs the fork nothing | 50 forks 43 ms; 50 light tests 0.17 s; 50 migrations 9.7 s (templates 7.6 and 14.6 s) | **won**; what is left of the migrations is the statements |
| 21 | Memory per fork | not used 0.5 to 0.9 MB; answered once about 1 to 3.5 MB; after a light test 4 to 9 MB | near N5; rough, from free memory |
| 22 | 400 forks nobody uses | 0.32 to 0.49 s to make; one of them answers in 1.3 to 1.9 ms | works |
| 23 | Durable forks | fork 3.1 to 3.9 ms, first durable commit 2.5 to 3.2 ms, together 5.7 to 6.9 ms (max 12.1). 6 forks killed under load: 21,479 rows, no acknowledged one lost; back in 56 ms | works, slightly over 5 ms. Processes were killed, not the power, and this disk syncs in 0.2 ms, faster than most |
| 24 | One postmaster, many branches | not built: the floor is what `CREATE DATABASE` of an empty database costs, 5.3 ms; roles, settings, slots, transaction numbers and crashes stay shared | dropped: slower and isolates less |
| 25 | Branches below Postgres (pages, WAL) | a layer of blocks plus the fork's own WAL is what 23 restarts from. A page server alone still needs a start or recovery per branch, over 20 ms | right for durability, wrong as the way to fork |
| 26 | Embedded: PGlite 0.6.4 (WebAssembly, one process) | first start 3.4 s, clone of 18 MB 0.37 to 0.41 s, 0.24 GB per clone; one session | lost |
| 27 | Official `postgres:17` image in an ordinary container (not root, no capabilities, default filter, read-only root) | fork + connect + answer 2.7 to 2.9 ms; confined as well 3.7 ms | **won**: N7, N8 |
| 28 | A hostile superuser can be confined by Landlock and seccomp | 25 of 32 attacks work without it, 0 of 31 with it (one does not apply); + 0.5 to 0.6 ms per fork, 1.1 to 2.5 for one with its session | one wall, see below |
| 29 | A fork runs as fast as an ordinary server | `pgbench`: read-only 0.98 to 1.01x, writes 1.00x, a new connection each time 0.87x; confined 0.94 to 1.08x, 0.95x, 0.89x | yes |
| 30 | Signals and kills at the worst moment | first version could hang for ever, and did. Now 350 forks, 2,704 signals: 7 did not answer, all where stock Postgres gives up as well | found two deadlocks, fixed |

Not tried: CRIU (not packaged here, needs privileges; the parent measured 48 ms), a multi-threaded Postgres (none is ready for use), threads inside a session (JIT is off).

## Against what people use

| | Templates (best tricks) | Copy of the data directory, full or reflinked, the better one | **Frozen server, copied** |
|---|---|---|---|
| Fork, 10 MB / 100 MB | 15 / 64 ms | 40 to 85 ms + start 23 to 48 ms | **1.2 to 1.8 ms, any size** |
| Connect to first answer | 3.4 ms | 3.4 ms | **0.45 ms**; 3.7 to 4.7 ms for another user or database |
| 50 light tests, 10 MB / 100 MB / 1 GB | 0.49 / 1.3 / 7.6 s | 1.7 / 2.8 s / - | **0.14 to 0.20 / 0.26 (1) / 0.17 s** |
| 50 migrations | 1.96 / 3.7 / 14.6 s | 3.1 / 5.1 s / - | **1.5 to 1.9 / 2.6 (1) / 9.7 s** |
| Roles, `ALTER SYSTEM`, slots, two-phase names, `CREATE DATABASE`, crash of a backend | shared or fail | isolated | **isolated** |
| Live sessions, open transactions | no | no | **yes** |
| Stock binary | yes | yes | yes, plus one library |
| Superuser SQL, C extensions | not contained | not contained | contained with the option, by one wall |

(1) Without a ready session; not measured again with it.

Migrations gain least: 130 ms of work per migration with 4 at once is Postgres itself. No way of forking makes that shorter.

## Is untrusted SQL contained?

By default no: a superuser can run programs and stop the neighbours. With `PGFORK_SANDBOX=1` every process of a fork, before it runs anything of the client:

* may open only the libraries, the template's files (reading) and its own layer (Landlock); cannot connect or listen;
* may make about 100 system calls (seccomp); no `execve`, `socket`, `ptrace`, `io_uring`, `chmod`;
* sends `kill` to a parked, trusted process of the template, which allows it only inside the fork;
* sees the template's memory through a sealed file that can no longer be made writable.

`attack.py` attacks as superuser and from a C function that avoids the library: all 31 held, and neighbour and template go on
(with, without). Two holes were found only by writing the attacks: `chmod` on
the template's files, which Landlock does not cover, and a shared log file. **I wrote both sides, so this is not proof; somebody else should attack it.** 227 of 229 regression
tests pass confined; the other two expect different error texts for an outgoing connection and a missing directory.

What it does not give: a second wall; limits on CPU, memory or disk (needs cgroups or a watcher); secrecy of the template, which every fork can read by design, so one
template must never serve two tenants; protection from cache timing. Confined forks cannot open connections (`dblink`, logical subscriptions) or be forked again.

## Against the targets

| | Target | Result |
|---|---|---|
| N1, N2 | commands, Python | not touched; statements run at native speed (29) |
| N3 | fork 1 ms, durable 5 ms | **just missed**: server alone 0.55 to 1.1 ms, with a connected session 1.2 to 1.8 ms (confined 1.8 to 2.5); durable 5.7 to 6.9 ms with its first commit. Postgres only, no Python beside it |
| N4 | new connection, answer in 1 ms | **met: 0.45 ms** median, 0.7 ms p95, for the template's user and database; 3.7 to 4.7 ms for others |
| N5 | 1 MB per unused fork | **met or close**: 0.5 to 0.9 MB (one early run 1.1) |
| N6 | two walls | **not met: one** (host kernel) |
| N7 | ordinary container | **met**, also confined; confinement needs a kernel with Landlock ABI 4 (Linux 6.7) |
| N8 | unmodified images | **met** for the official amd64 image; glibc only; as built here it needs glibc 2.38 |
| N9 | exact replay | **no**: time, scheduling and random numbers come from the host |

## What it means for the engines

* **B, native under our kernel: fits best.** The gains are ideas, not library tricks: freeze where no lock is held, never run the template again, copy an already connected session, copy
  background processes late, learn the hot memory. Our kernel already owns processes, files, sockets and shared memory, so copying them needs none of the virtual process numbers, `LD_PRELOAD`
  hooks or fake System V memory. It also supplies the second wall and the restrictions of this prototype on extensions and `dblink` disappear. The bar for B: 0.45 ms from connect to
  answer (its first port needs 26 ms) and 1.0x on `pgbench`.
* **C, D:** the same design works, but every process copied needs its page tables, and shared memory needs either 12 us per touched chunk (12) or our own page tables. Nothing here favours them for Postgres.
* **A:** cheap forks, but migrations are nearly all computing, where it is slowest.
* **E:** not needed for Postgres; the native fork is fast enough.

## What I would build

1. **In B's kernel**: "freeze at rest" and "copy a tree with a ready session" as operations of the kernel, tested with `isolation.py`, `regress.py`, `stress.py` and `attack.py` from here.
2. **Until B is ready, or for people who trust their own tests**: this library as a small product of its own for CI. It needs a maintained build (old glibc, arm64, PostgreSQL 14 to 18), a
   client for the control socket, cancel keys per fork, tablespaces, and TLS in the ready session.
3. **Not** a patched Postgres, a shared postmaster or a page server.

## Largest risk

**The library relies on how Postgres and glibc behave inside, and errors there are silent.** It stands in for about 35 file calls and for process and memory calls; one that is missed, in an extension or a
new version, writes to the template or reads an old block, and nothing reports it. Three such errors appeared during this work although all regression tests passed: a wrong copy of memory in one mode after
an unrelated change, and two deadlocks with signals. In B this risk becomes smaller, because the kernel sees every call, but B then carries the risk of being a complete kernel for a real Postgres.

## Known limits of the prototype

**The ready session checks no password.** Found after the first version of this report: the library compares user and database only and hands over the session, whatever `pg_hba.conf` asks for. With `trust`, as in all
measurements here, nothing is lost. With passwords, do not use a ready session of this library: without one, every client goes through Postgres's own login. The version on candidate B does check, see
[arch-postgres-native.md](arch-postgres-native.md). SCRAM nonces were not tested here either.

Copies share the template's cancel keys. Tablespaces outside the data directory are not isolated. Input that a client sent before the freeze and Postgres had not read stays with the template. The ready
session ignores a client's `application_name`. TLS sessions go through the postmaster. The template stays frozen; go on in a fork. Renaming a directory of a lower layer fails. Shared memory is limited to
1 GiB and to one large segment. JIT, huge pages and extensions with threads are untested. Copies of a session that had already used `random()` repeat its numbers; UUIDs differ.
