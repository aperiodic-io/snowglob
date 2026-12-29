# The forked Postgres on the native prototype: a ready session behind a door

Status: finished on 2026-12-24. Continues [arch-postgres.md](arch-postgres.md) and changes a copy of candidate B ([arch-native.md](arch-native.md)).
Code: `mote/arch/postgres/native/` (two patches and three files; `native-mk.sh` builds them on top of `mote/arch/native`), tests in `mote/arch/postgres/bench/`.
All numbers are **preliminary**: 4 vCPUs, itself a VM, few repetitions, median unless noted. Stock `postgres:17` image (Debian, 17.12), no KVM, no preloaded library.

## The answer

1. **It works without touching Postgres.** Our kernel owns the sockets, so a small state machine in the host (the *door*, `door.rs`) can answer the start-up message itself and join the client to a session
   that the template had opened. No hook, no preload.
2. **It does not weaken the login, under the rules below.** With SCRAM the client must prove the same password to the door that Postgres accepted when the session was opened. All 28 login tests pass.
3. **The prototype repeated secrets, and that was a real hole.** All forks of one template sent the same SCRAM nonces from backends that were already waiting, so a recorded login could be replayed in
   another fork; cancel keys repeated even on new connections. Both are fixed: keys and nonces differ in every fork tested.
4. **50 small tests in parallel take about as long as with my library, migrations take longer.** 50 light tests take 0.20 s at 10 MB and 0.24 s at 100 MB (library: 0.26 and 0.20). 50 migrations take 2.4 and 3.3 s (library: 1.9 and 2.5).
   One test after the other, the library is faster everywhere, by 1.4 to 1.8 times. At 1 GB there was memory for two servers only.
5. **Correct so far**: 20 of 20 isolation tests, 227 of 229 regression tests (the other two need client and server to share a file system).

## Who gets the session of the template

A client can get in by three ways. The door picks the first one that applies.

| Way | Who logs the client in | Connected | First answer |
|---|---|---|---|
| Ready | The door, by the rules below | trust 0.4 ms, SCRAM 1.5 | 2.7, 5.4 |
| Waiting | Postgres, in a backend of the template that has read nothing yet | trust 3.3 ms, SCRAM 4.9 | 3.7, 5.3 |
| New | Postgres, in a new process | trust 7.5 ms, SCRAM 9.6 | 7.9, 10.2 |

Measured with a client in Python on a fork that nobody had used, through a real socket. SCRAM includes about 1 ms of arithmetic in the client.

"Waiting" is a backend that the template's postmaster had started for a connection on which nothing has been sent yet. Postgres itself does the whole login there, so it needs no rules: it saves the start of a process,
not a check.

### What is checked before a session that is already logged in is handed over

All of these, or the client goes to Postgres:

| | Rule | Why |
|---|---|---|
| a | Not one instruction has run in this fork, and nothing else has touched it. Checked when the client arrives and **again after its proof** | Roles, passwords and `pg_hba.conf` are then exactly those of the template |
| b | The start-up message is the same, byte for byte | Same user, database, options, `application_name`, client encoding |
| c | Postgres would see the same client address, and the client does not use TLS | The same line of `pg_hba.conf` applies |
| d | The client shows what Postgres had asked for: `trust` nothing; SCRAM-SHA-256 a valid proof for the same password, with a fresh nonce of the door | md5, clear text, certificates, LDAP and all others get **no** ready session |
| e | When the template was made: the role has no expiry date; no login event trigger; `log_connections` off; no preload library besides `pg_stat_statements` and `auto_explain`, for no role or database either | These act at login, and would be skipped |

* The door keeps no password. It keeps a verifier like the one in `pg_authid`, with its own salt, made when it logged in to the template as an ordinary client.
* A wrong proof is refused with Postgres's error (28P01). If another client got in between question and proof, the client is refused with 57P03 and must connect again.
* A client that proves nothing within 60 s, or sends more than 4 KiB, is dropped. It has not touched the fork: the next one can still get the session.
* **Another user or database, or other parameters**: a ready session for each combination that is expected, or the waiting backend. Client libraries differ: the Rust driver sends `client_encoding` first, `psql` an `application_name`.
  A session is made for the exact bytes, so a template must be told which client will come.
* **TLS**: only Postgres can answer, so a TLS client goes to a waiting backend, with channel binding if it wants it. If the server has no TLS, the door says so itself, as Postgres would.
* **Cancel keys**: a session of the template has the same key in all forks. The door gives each client a random key of its own and translates it when a cancel request comes. The key of a template's ready session does nothing.
  Inside TLS the door cannot see the key; once a TLS client is there, it passes unknown keys on to Postgres, which decides.

### Random numbers

OpenSSL reseeds only when `getpid()` changes, and in a copy of a machine it does not. Our kernel now returns a different number per fork to `libcrypto` only (it looks at the caller's return address).
Everybody else sees the real one. After it, nonces, cancel keys, UUIDs and TLS randoms differ between forks. This is a trick, but it reaches a stock image; the cost is one look-up per `getpid`.
It is not needed for programs that ask `getrandom` each time.

## Freeze at rest, never run the template again, background processes late, learned memory

| Lesson of `arch-postgres.md` | In the native prototype |
|---|---|
| Freeze at rest | Has it. Between two runs no process is in the middle of anything |
| Never run the template again | Has it: a sealed machine is a value. New: the door notes how far it had run and compares |
| Background processes late | Better than mine: they are copied for nothing, and run when their timer expires. A fork that nobody uses never runs |
| Learned memory | Had it, from one trial. New: the trial comes in **through the door**, once by the ready session and once by a waiting backend. It should be a *small* test: learning from a migration made the first answer 5.2 ms instead of 2.6 and the light test 17 ms instead of 11, and did not make the migration faster |
| Shared memory in one piece | **Lacked it.** `lay_out` put shared memory in order, and `seal` then merged equal pages of cache and data files, which tore it into 2,900 pieces per process. Kept apart: 27,800 mappings became 2,070 |
| Clearing up later | **Lacked it.** A confined process was emptied (5 ms) before the next fork could use its slot. Now in pauses of 20 ms, like the refilling of spare processes |

The last two brought the first `SELECT 1` through a real socket from about 6 to 1.5 ms, and from 7.5 to 2.6 ms with the pages that the light test needs made writable in advance.

## 50 tests

`bench/native.py`. One server process per CPU, because the prototype has one runner per process; each worker uses one. Each run three times, the middle one shown. "Library" is pgfork with its ready session, in the same minutes.
Every test connects, works and drops its fork; none failed. Times are for all 50.

| Data | Test | Native | Library |
|---|---|---|---|
| 10 MB | light | **0.20 s**, 4 workers; each: connect 0.1, first answer 2.9, work 10 ms | **0.26 s**, 4 workers; each: connect 0.3, first answer 0.8, work 11 ms |
| | 20, one after the other | 0.40 s | 0.25 s |
| 10 MB | migration | **2.36 s**, 4 workers; each: connect 0.2, first answer 3.5, work 169 ms | **1.91 s**, 4 workers; each: connect 0.3, first answer 0.8, work 136 ms |
| | 20, one after the other | 3.53 s | 2.28 s |
| 100 MB | light | **0.24 s**, 4 workers; each: connect 0.1, first answer 3.7, work 11 ms | **0.20 s**, 4 workers; each: connect 0.2, first answer 0.8, work 10 ms |
| | 20, one after the other | 0.42 s | 0.23 s |
| 100 MB | migration | **3.31 s**, 4 workers; each: connect 0.2, first answer 4.2, work 249 ms | **2.50 s**, 4 workers; each: connect 0.3, first answer 0.7, work 185 ms |
| | 20, one after the other | 5.01 s | 2.94 s |
| 1 GB | light | **0.53 s**, 2 workers; each: connect 0.2, first answer 5.7, work 12 ms | **0.23 s**, 4 workers; each: connect 0.3, first answer 0.8, work 11 ms |
| | 20, one after the other | 0.42 s | 0.24 s |
| 1 GB | migration | **28.94 s**, 2 workers; each: connect 0.3, first answer 13.4, work 1091 ms | **11.52 s**, 4 workers; each: connect 0.3, first answer 0.8, work 890 ms |
| | 20, one after the other | 17.37 s | 12.21 s |

**1 GB is not a like-for-like comparison**: 4 GiB per server left room for two, so two workers against four. The row with one worker is the fair one there.
The light native runs at 1 GB overlapped with a compiler run; an earlier run without one gave 0.59 and 0.44 s.

Where the time goes, one migration at 10 MB: 142 ms, of these 103 in the guest, 25 changing mappings, 5 in faults. One `UPDATE` over 5,000 orders takes 98 of them. It stops 2,481 times because it writes a page
for the first time, 10 to 15 us each. A copy made with `fork()` pays less for that, in the host kernel. A light test: 10.6 ms, 5.8 in the guest, 1.4 changing mappings, 259 system calls.

Memory: each server process holds a whole template: 1.1 GiB resident at 10 MB (with a pool of pages filled in advance), 1.6 at 100 MB, 4.0 at 1 GB. A single server for all CPUs would hold it once.

## Tests

| | Result |
|---|---|
| Login, `door.py` | 28 of 28: passwords right, wrong, of others; queries without a proof; replay of a recorded login; two clients at once; a password changed by the first client; cancel keys, also for TLS clients; TLS with channel binding; md5, clear text, reject, expiry; login trigger; backends that gave up; a fork of a fork; 3,000 broken messages |
| Isolation, `isolation.py native` | 20 of 20, with crash recovery, shutdown and forks of forks |
| Regression, `regress.py mote` | 227 of 229 against one fork on one CPU, in 86 s with the start. `psql` and `largeobject` fail: the client writes a file and the server reads it, and a machine has its own file system |

Not repeated on this prototype: the hostile superuser (`attack.py`) and the kill and signal test (`stress.py`), which are about my library; the walls of candidate B are examined in `arch-isolation.md`. Nobody else has reviewed the door.

## Limits

* Inside TLS the door cannot replace cancel keys. New connections have their own; the waiting backends' keys are the template's, the same in all forks. Someone who knows one could cancel a query in a sibling, but only if the sibling's port lets them in.
* `ident` and `peer` logins mean nothing here: the door invents the client's port.
* `random()` of a session that had used it before the template was made repeats. The door runs `DISCARD ALL` but a session cannot forget its seed. `add_ready` never calls it; a trial or a seeding script in the same session would.
* A crypto library that is linked statically, or is not called `libcrypto`, still repeats itself.
* Passwords for ready sessions must be ASCII. A ready login writes nothing to Postgres's log.
* The door trusts the address that the host tells it. Behind a proxy, all clients look alike, for the door as for Postgres.
* `listen_addresses = '*'` fails with the Debian image (an assertion in glibc about IPv6 addresses in our kernel's answer); `0.0.0.0` works. A bug of our kernel, not looked into.
* The dirty processes that wait for clearing still map frames of forks that are gone. They never run again before they are emptied, and belong to the same server.

## What to take over

1. `fork_id` in the kernel, at once: every candidate that copies a running machine has this hole, not only B.
2. The door, as a part of the host, not of the kernel. It uses only `connect`, `conn_send`, `icount` and the events.
3. `freeze_except`, `tidy`.
4. Next: one server for all CPUs, and larger steps when a big statement writes much memory. Both done: [arch-postgres-calls.md](arch-postgres-calls.md).
