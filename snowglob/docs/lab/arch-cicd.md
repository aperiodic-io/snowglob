# Real test suites that want a seeded Postgres

Status: first round, 2026-12-24. Code: `mote/arch/cicd` (`run.sh` repeats everything). Lab code on a copy of the common base with four patches.
**All times are preliminary and to be repeated on a quiet machine**: Xeon 2.1 GHz, 4 virtual CPUs shared with other work (load 2 to 6), 2 of them used, 1 to 3 rounds, no medians.

## The answer

**For suites that already keep their tests apart, mote is not faster today.** Three real projects, 2 CPUs, time until all results:

| Project, its own way | Tests | Its own way | mote, one fork per worker, file or package | mote, one fork per test |
|---|--:|--:|--:|--:|
| healthchecks (Django): rollback | 1,806 | 24 to 26 s | 24 to 28 s | 63 to 69 s |
| graphile-worker (Node, jest): a template copy per file | 122 | 15 s (6 workers) | 15 to 16 s | not tried |
| river (Go): rollback, and pooled schemas emptied by TRUNCATE | 3,818 with subtests | 40 to 48 s | **99 to 106 s** | 124 s |

1. **Correct**: with the patches, all tests that pass natively passed in forks too, in every project. But river has tests with short deadlines: in one of two rounds with a fork per package 3 of them failed, and with 6 forks at once more did. Natively none failed.
2. **Rollback is hard to beat.** It costs a test almost nothing, and the connection stays open and warm. A fork per test cost healthchecks about 25 ms of wall time per test on one worker.
3. **What limits it is the first use of a fork, not the fork.** Fork: 3 to 6 ms. A new connection: 8 ms against 1.9 natively, 13 to 20 on a fresh fork, and two clients connecting at once get no more per second than one (120 against 610 to 670). River opens connections all the time: hence 2.3x.
4. **Where it wins:**
   * against TRUNCATE: 263 tests that commit take 17 to 20 s with a fork each, 36 s with Django's flush (one worker);
   * against migrating at every start: 4 s less per run. `--keepdb` promises the same, but still spent 3 to 4 s here;
   * **what rollback and template copies cannot separate**: roles, server settings, ended sessions, used up connections, crashes, shutdown. A fork separated all 12 things tried, a template copy 6, one database none.
5. **The tests can run inside the fork, with Django and all test modules loaded before it was frozen.** All 1,806 pass, in 26 to 30 s in 2 to 4 forks. That is no gain either.
6. **Four defects in the common base**, each with a patch and a test. Two concern everybody who forks: forks lived in the past, and after about 2,000 confined processes the server died.

**So:** do not sell this as "your test suite gets faster". Sell it for tests that must commit, change the server or break it, and for suites that have no isolation. First make new connections cheaper.

## How

* Postgres 17.12, the same binary natively and in the machine, `fsync=off` in both. Natively as an ordinary process with its data on disk (page cache), in the machine in memory.
* `ci` (Rust, `mote/arch/cicd/ci`) starts Postgres in a machine of 2 CPUs, which is seeded through a Unix socket with the project's own tools, then frozen. Each fork has a directory with its own socket, so a test needs only another `PGHOST`. No ready sessions as in `arch-postgres-native.md`: every connection goes through the postmaster.
* The times do not contain starting a server, nor making the frozen machine (start 1 to 3 s, migrations, freezing 0.2 s plus waiting for quiet). A CI job that starts from nothing must pay that; keeping a frozen machine on disk between jobs was not tried.
* Changes to the projects: healthchecks none (a test runner given on the command line, `hc_runner.py`); graphile-worker 27 lines in its test helper (`graphile.patch`); river none (the address in the environment).
* Versions: healthchecks 54c16e9, graphile-worker 14b3146 (0.18.1), river 9a8dce0, `riverdrivertest` without the SQLite tests, by the project's own list.

## Experiments

All *measured* and *preliminary* unless marked. "x2" is two workers. Times include the start of the test program.

| # | Hypothesis | Result | Verdict |
|--:|---|---|---|
| 1 | The suites pass natively | healthchecks 1,806 of 1,806; graphile 122 of 122; river 3,671 pass, 147 skip, 0 fail (parallel 8) | yes. My first tries failed for my own reasons: missing development packages; a limit of 50 s that was too short for river |
| 2 | A fork per worker saves the migrations | healthchecks x2: rollback 26.0, 23.5, 23.7 s; fork 27.6, 25.5, 24.3; `--keepdb` 22.0, 24.4. One worker: 58.8, 45.7 against 56.4, 53.1; `--keepdb` 51.9 | **a draw**: 4 s saved at the start, lost again in the tests (16.7 to 18.3 against 21.7 to 24.7 s) |
| 3 | The same for few tests | 263 tests x2: 11.1 s against 7.7 (one round) | **won**: the start counts more |
| 4 | A fork per test is about as fast as rollback | healthchecks x2: 62.9, 64.3, 68.6 s; one worker 95 s against 46 to 59 | **lost, 2.7x** |
| 5 | A fork per test beats TRUNCATE | 263 tests, the tests alone, one worker: TRUNCATE 35.7 s, fork 16.9, 20.3, rollback 8.4, 10.2. x2: TRUNCATE 12.9, fork 10.5, 13.0 | **won with one worker, a draw with two** |
| 6 | A fork beats a template copy per test file | graphile, own way / fork: 2 workers 17.7, 17.1 / 19.9, 21.1 s; 6 workers 14.5, 15.1 / 14.7, 16.3 | **a draw to slightly worse**: 25 files, and the tests mostly wait |
| 7 | One cycle: fork against template copy (9 MB) | create 5.9 / 19.0 ms, connect 20.2 / 6.9, first query 1.7 / 1.2, drop 2.3 / 14.6 (answered at once, cleared up behind) | 30 against 42 ms: won, and connecting eats most of it |
| 8 | A fork per Go package | river: own way 39.8, 48.2 s; fork 105.8 (all pass), 99.4 (3 tests fail). The package `river`: 15 against 63 to 69 s | **lost, 2.3x** |
| 9 | A fork and a process per top level Go test | 241 of them: x2 123.8 s, all pass; x6 138.8 s, 6 top level tests fail | **lost** |
| 10 | Why river loses | one test, 4.5 s natively, 10.1 in a fork: 298 confined processes used, 146,000 page faults, 581,000 mapping changes (3.9 s). Single statements on an open session: TRUNCATE 1.3 against 1.1 ms, `select 1` 0.11 against 0.07 | new connections, not statements |
| 11 | Connecting (`pgbench -C`) | 1 client: 8.2, 7.9 ms against 1.9, 2.0; per second with 2 clients 123, 119 against 667, 614 | **4x, and does not scale** |
| 12 | Tests run inside the fork | 2 forks 28.0, 29.6 s, 4 forks 26.4 s; 0 failed | **works, no gain** over 24 to 26 s |
| 13 | Fork the warm test program for each test | 263 tests x2: 46.7, 30.0 s, 225 to 350 ms per test | **lost badly**. Nearly all of it is time in the test itself. One full garbage collection writing to the whole heap is a suspect, but `gc.freeze()` did not help. **Not understood** |
| 14 | Memory per fork | 8.8 MB if nobody connects, 9.8 MB with a session that has written (60 forks, from the host's free memory, one round) | 60 forks fit easily, but it is far from 1 MB. The server itself holds 0.8 to 1.9 GB |

The healthchecks and graphile runs with forks were made before patch 4, and the healthchecks runs before patch 3 too. Afterwards both were repeated once for correctness: all pass (graphile with 6 workers 17.7 s; a fork per test, 68.6 s, is that round). That healthchecks round with a fork per worker (32.3 s, rollback 34.3) overlapped with another test of mine and is not in the table.
The 95 s in 4 and the second round of it overlapped with each other for some seconds.

## Who notices what

`iso.py`: A does it while B is connected. *Measured*, one round, every line natively and in forks.

| Test A | One database (rollback, TRUNCATE, schemas) | A template copy each | A fork each |
|---|---|---|---|
| commits a row; commits DDL | B notices | apart | apart |
| uses a sequence and rolls back | B notices | apart | apart |
| `NOTIFY`; advisory lock | B notices | apart | apart |
| holds an old snapshot: B's `VACUUM` cannot clean up | B notices | apart | apart |
| creates a role; `ALTER SYSTEM` and reload | B notices | B notices | apart |
| ends all other sessions; uses up all connections | B notices | B notices | apart |
| kills a backend with `kill -9`; stops the server | B notices | B notices | apart |

* These cases are made up; the projects avoid them, each in its way. river gives every channel and table a schema; graphile copies a database per file.
* healthchecks has two tests that rollback cannot serve: they need an error that only comes at COMMIT. The project uses the slower `TransactionTestCase` there. With a fork per test this distinction disappears.
* Superuser rights are no problem, as each fork is a server of its own. Stopping a server in a fork was tried; **starting it again there was not**.
* UUIDs and `random()` of new sessions differ between two forks. Cancel keys repeat in this server (see `arch-postgres-native.md` for the cure); not tested here.

## Defects in the common base

`patches/`, applied by `mk.sh` to a copy; `base` is unchanged. `test.py` has a check for each, and each fails without its patch.

| Patch | Defect | Without | With |
|---|---|---|---|
| `1-apart` | `lay_out` merges equal pages of Postgres's shared memory and tears it apart. Known from `arch-postgres-native.md`, but it never reached the base | 26,180 mappings for the template of healthchecks, connect 22.6 ms | 2,733, 14.2 ms |
| `2-slots` | The place of an ended confined process is never used again. After 2,048 the server panics, and every fork hangs | dead after 2,007 forks, or 1,088 with real tests | 2,300 forks fine |
| `3-clock` | `set_wall` does not reach processes that start from a prepared layout: **a fork shows the time at which the template was frozen** | 29 of 122 graphile tests fail; clock 159 s behind | all pass |
| `4-drift` | The cycle counter is measured against the clock once, carelessly | a guest loses 0.11 to 0.14 ms per second; river's polling tests fail every time | 1 to 7 us off after 20 s |

Also seen, no patch: `native::arm` fills a process while it holds the lock that every machine needs. Refilling two or three took 18 to 26 ms and made the next fork slower than having no spares at all, so they are off here (`CI_SPARES=0`).
Patch 4 still leaves the guest without the host's later clock corrections. A product should correct the offset now and then.

## Limits

* **Connecting** is the largest cost (7, 10, 11). The ready session of `arch-postgres-native.md` answers in 2.7 ms, but only the first client gets it, and only if its start-up message is known.
* **CPU**: with 2 CPUs, both sides are busy with the test program. More forks at once only helped where tests wait.
* **Seeding**: 9 MB of mostly empty tables. Larger data would favour forks over template copies, as measured in `arch-postgres.md`; no project here has them.
* The socket in and out of the machine is a simple relay with a thread per connection, part of every number.

## Not tested

Other machines, more than 2 CPUs, an ordinary container or an ordinary user (everything ran as root), a Rails or Prisma project, extensions, a restart inside a fork, Node or Go tests inside the fork, a frozen machine kept between jobs, the interplay of the patches with the base's own tests (`evil`, `snap`).

During the first builds and the first native run of graphile I used more than 2 CPUs for a few minutes; no number above is from then.

## The largest remaining risk

**That the wish behind this is already met.** Mature suites have adapted to a shared database: their tests commit little, keep connections open, and lose little to isolation. All three projects did so. The gain would be with teams that have no isolation, or long seeds, and I measured no such project: finding one is the next step, before any more speed work.
Next technically: a backend that the template has started ahead for every expected connection, not only the first, and two connections at once.
