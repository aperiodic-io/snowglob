# Forks of a seeded Postgres, on snowglob

*A report from before the engines for RISC-V programs were taken out of snowglob in December 2026 ([removal.md](../docs/lab/removal.md)). Its figures for snowglob, and programs it names that ran on them, belong to commit f9de542c and earlier.*

Boot and seed the image once, seal it, fork it, and reach every fork by a **new** connection. All numbers are from snowglob (`bench/`),
on a shared 4-core cloud machine: host CPU time of the thread that runs the fork. The client's own work (SCRAM's 4,096
iterations) and the network are not included.

**In short.** With the patched image and the JIT, a fork answers `SELECT 1` on a new connection in a median of 0.74 ms (trust) or 0.89 to
0.94 ms (SCRAM); stock takes 3.8 and 4.4 to 4.8 ms. The 99th percentile is still above 1 ms, and so is the interpreter with SCRAM.
Forks of the stock 17 image share their cancel keys; those of the patched image and of stock 18 share nothing.

```sh
scripts/image-layers.py library/postgres 17-alpine riscv64 stock                  # from snowglob/
postgres/build.sh /tmp/pg snowglob                                                    # patched server; see README.md
postgres/image.sh s stock; postgres/image.sh p stock /tmp/pg/snowglob/install/usr/local/bin/postgres
cd postgres/bench && cargo build --release && target/release/pgfork -j --warm ../../p latency,parallel,secrets
```

## Latency

Median (minimum) in us; two alternating samples of 100 forks (JIT) or 40 (interpreter), the better one shown. Expect 10 to 40% more in
a bad moment of this host. Stock is the unmodified image with `snowglob.conf`. The JIT's code cache was warmed by 40 whole sessions
and `Shared::quiesce()` first; the template had run the `UPDATE` once (`--warm`).

| | stock 17, interp. | stock 17, JIT | stock 18, JIT | patched, interp. | patched, JIT |
|---|--:|--:|--:|--:|--:|
| **fork + connect + `SELECT 1`, trust** | 6,566 (6,387) | 3,760 (3,339) | 4,292 (3,866) | 815 (770) | **732 (560)** |
| 99th percentile | 14,243 | 5,752 | 6,428 | 1,806 | 1,908 |
| **the same, SCRAM** | 8,657 (7,890) | 4,424 (4,037) | 5,286 (4,759) | 1,243 (1,192) | **890 (791)** |
| 99th percentile | 10,330 | 5,172 | 11,738 | 3,380 | 1,293 |
| `SELECT 1` again | 209 (195) | 138 (105) | 133 (93) | 176 (170) | 87 (62) |
| first `UPDATE` + commit | 5,201 (5,084) | 2,503 (2,283) | 3,174 (2,867) | 3,010 (2,962) | 1,504 (1,419) |
| disconnect | 8,485 (8,365) | 7,110 (6,785) | 7,336 (6,899) | 208 (197) | 139 (129) |

The fork itself takes 4 to 8 us.

Work in thousands of instructions, the same on both engines and in every run:

| | stock 17 | stock 18 | patches 1-6 | patches 1-8 |
|---|--:|--:|--:|--:|
| new connection + `SELECT 1`, trust | 1,970 | 2,201 | 237 | 119 |
| the same, SCRAM | 2,602 | 2,832 | 368 | 250 |
| first `UPDATE` + commit; without `--warm` 1,362 stock, 1,216 patched | 1,079 | 1,339 | 953 | 649 |

**50 forks at once on 4 threads**, JIT, until the last one has answered, three runs each: patched 16 to 32 ms, stock 17 52 to 88 ms, stock 18
59 to 108 ms. A fork then holds 0.4 MB of private memory (patched) or 1.2 to 1.4 MB (stock). The first fork on each fresh thread
takes 5 to 10 ms, because the thread's translation caches are empty. A server should keep its threads.

## Measured against calculated

`wake.md` calculated 0.27 ms (trust) and 0.35 ms (SCRAM) for patches 1 to 6. The instruction count was right (258 k against 237 k). The
time per instruction was not: measured 1.0 ms and 1.4 ms in a tight loop (3,000 forks, JIT). Per fork, trust:

- **Generated code, about half: 2.3 ns per instruction** instead of the assumed 0.9. The path runs once, over hundreds of pages in two
  processes, so host caches are cold. A second `SELECT 1` runs the same 41 k instructions three times faster than the first.
- **The engine, about 40%:** 940 TLB fills, 530 jump cache misses, 13 k instructions still interpreted.
- No host page faults and no system time worth mentioning.

So the lever is less work on fewer pages. With patches 7 and 8 the tight loop is at 0.59 ms (trust) and 0.83 ms (SCRAM), with 480 fills and 330 misses.
What is left of SCRAM is mostly SHA-256 in plain C (59 k instructions).

## Advice for the host

- **Run one connection and the application's typical statements in the template before the seal.** They fill shared buffers: the first `UPDATE` of a
  fork fell by a quarter.
- Then let 2 s of guest time pass, or the snapshot has no spare backend.
- One spare serves one client. Further connections in the same second take the normal path (about 1.3 M instructions). `spare_backends = 4` costs 1.2 MB each.
- `spare_backend_database` must name the application's database.

## What forks share

Every fork has its own seed (`Machine::instantiate`). Two sessions in each fork, 200 forks (patched) or 50 (stock):

| value | stock 17 | stock 18 | patched 17 |
|---|---|---|---|
| cancel key | **the same in all forks** | different | different |
| SCRAM server nonce, `gen_random_uuid()`, `random()` | different | different | different |

The postmaster of 17 draws cancel keys from OpenSSL's generator, whose state is part of the snapshot; 18 draws them in the backend. Whoever has a
session in one fork knows the key of the session with the same process number in the others, and can cancel its queries if they can
reach its port. Nonces and UUIDs differ because OpenSSL reseeds itself in each forked backend.

**Remedy for stock 17, without a patch:** OpenSSL also reseeds when the clock has moved by more than an hour. Boot the template with its wall clock
more than an hour in the past and call `set_wall` with the true time in each fork. Measured (10 forks): after a jump of 3,000 s the keys are
still equal, after 3,700 s all are different (`pgfork -w 3700 ... secrets`).

Not tested: other programs in the image, extensions with generators of their own, and `Clone` instead of `instantiate`, which repeats everything by design.

## Correctness on snowglob

All with the JIT.

| | stock 17 | stock 18 | patched 17 |
|---|---|---|---|
| Postgres's regression tests, server and client in the machine | 229 of 229 | not run | 229 of 229; 72 sessions served by spares |
| `acceptance/run.py`, 22 checks | 22 pass | 22 pass | 22 pass |
| machine killed under write load, recovered from the last sync | 14 kills | 4 kills | 22 kills |
| acknowledged commits lost | 0 | 0 | 0 |

- `time_passes` failed at first on 17, stock and patched, and passed after two mistakes in the harness were fixed (it set no wall clock, and let guest time fall
  behind while idle). It failed once more, by 2.3 s, on a machine with more work than cores: guest time falls behind while the guest is busy.
- What the kill test models: the host keeps the whole filesystem as of the last `Event::Sync` it handled and answers clients only
  afterwards. It does not model a disk that loses writes nobody synced.
- With `snowglob.conf` instead of default planner settings some regression tests show other query plans, on stock and patched alike. The runs above use
  `--stock-conf`.

```sh
target/release/pgfork -j ../../p serve 6000 &             # port 6001 takes "kill"; the check answers "up"
../acceptance/run.py --port 6000 --password secret --kill-cmd '...'
../tools/regress-layer.sh /tmp/pg/snowglob ../../p ../../r && target/release/pgfork -j --stock-conf ../../r run "SPARES=4; $(cat ../tools/regress-guest.sh)"
```

## PostgreSQL 18

Runs unmodified; `image.sh` adds `io_method = sync`. It does 12% more work for a new connection and 24% more for the first `UPDATE` than 17, so
there is nothing to gain in speed. 24 of the 114 hunks of the patches do not apply, mostly those of the spare backends. Not ported.
