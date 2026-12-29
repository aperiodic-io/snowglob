# Where the time of a stop goes, 29 December 2026

A new connection to a fork of a running Postgres 16 took 14.5 ms (p50, `bench/pgconn.py`) against 2.5 ms natively, with about 540
stops of the machine. It looked like 23 µs a stop. It isn't one cost, and the stop itself is the smaller part of it.

Intel Xeon @ 2.60GHz, 4 cores, Linux 6.18.44, load 1.1 to 2.1 from our own runs, nothing else running. One host: none of these
numbers are put beside another machine's.

## How

`PK_PROFILE=1` in the environment of a server built with the feature `hostile` (`crates/flurry/src/profile.rs`). Once a second it
writes the sums for each kind of stop to stderr, the costliest first. A kind is a system call by its number, a fault on an unmapped
page, one on a protected page, or anything else. The three parts of the way back into the guest:

- **section**: our kernel's answer under the lock;
- **commands**: those that bring the guest's process up to date, mappings mostly (`Stub::catch_up`);
- **guest and host**: the run of guest code that ended in this stop, the host's round trip included.

`bench/floors.c` measures what the mechanisms cost natively.

## What a connection costs

During a burst of connections the machine keeps one CPU 94% busy: the time is work, not waiting. A connection (the backend that
the postmaster forks, its start, `SELECT 1`, its end) spends:

- 6.7 ms in guest code and the host's round trips;
- 4.0 ms in commands;
- 3.0 ms in sections.

Pinning the server to one CPU leaves the commands at 3.7 ms: they cost their own work, not a wake on another CPU.

What one stop of each kind costs, in µs: means over 205,810 stops of a server that ran `initdb`, started Postgres and took 200
connections. The counts per connection are from the steady stretch of an earlier run, measured the same way.

| stop | a connection | section | commands | guest and host |
|---|--:|--:|--:|--:|
| unmapped page | 136 | 5.8 | 10.1 | 13.1 |
| protected page | 40 | 4.5 | 10.9 | 13.4 |
| `mmap` | 51 | 5.9 | 5.1 | 18.8 |
| `munmap` | 39 | 6.6 | 13.8 | 19.9 |
| `readv` | 168 | 2.1 | 0.0 | 7.4 |
| `epoll_pwait` | 5 | 98.8 | 186.1 | 8.1 |
| `exit_group` | 1 | 130.7 | 7.7 | 32.6 |

- **A plain call is near its floor.** `readv` takes 2.1 µs of our time and 7.4 µs with the guest's own code. The mechanism, a trap
  to SIGSYS whose handler hands the stop on as a user notification, costs 3.6 to 3.8 µs natively on one CPU (below).
- **Faults and mappings cost the most.** After a fault the commands take 10 µs. One `mmap` command costs the host 1.5 to 2.2 µs, and a
  round trip to the process that carries them out about 3 µs: a batch of 1 command takes 5.0 µs, of 3 commands 9.0 to 9.2, of 15
  34 to 37 (`cargo test --release -p snowglob-flurry --lib cost_of_a_mapping -- --ignored --nocapture`). In the server a batch has
  3.4 commands and 15 pages and takes about 24 µs: the pages it maps fresh, the host fills too. A command maps one run of consecutive frames.
- **`epoll_pwait` is not slow by itself.** It's the postmaster's wait for the next connection, and the 99 µs of its section are the
  switch to the new backend: `follow::arrive` gives it a copy of the about 511 pages that its parent last wrote (`PLAN_FORK=2`),
  about 400 µs a backend. The copy pays: without it (`PK_PLAN=1` in a server built with `hostile`) a connection had 140 more faults on protected pages and took
  20.6 to 21.6 ms instead of 17.0 to 17.2 (2 runs each).

## What the host allows

`bench/floors.c`, 3 runs each. All CPUs, then everything on one CPU (`taskset -c 0`), in µs:

| | all CPUs | one CPU |
|---|--:|--:|
| bare system call | 0.09 to 0.10 | 0.08 to 0.09 |
| trapped to SIGSYS, answered by a handler | 1.13 to 1.18 | 1.16 to 1.18 |
| user notification, let go on | 34.6 to 37.5 | 2.14 to 2.18 |
| trap, then a notification from the handler | 38.2 to 39.8 | 3.62 to 3.81 |
| fault on a protected page, and its handler | 3.43 to 3.54 | 3.47 to 3.53 |
| to another process and back, by futex | 18.7 to 31.8 | 2.27 to 2.33 |

On this host a wake on another CPU costs 20 to 35 µs, natively too. The mechanism of a stop costs 40 times a system call.

## What follows from it

Under 1 ms for a connection to a Postgres fork needs more than cheaper stops. At about 5 µs of mechanism each, 540 stops are already
2.7 ms. The gain in the engine is in the faults and in the mappings: fewer commands a fault, longer runs of frames, and fewer
faults. Tuning gives perhaps 10 to 25%. A change that lets the guest's process carry out its own commands, without the round trip,
would change one of the two doors to the walls, and is left for later.
