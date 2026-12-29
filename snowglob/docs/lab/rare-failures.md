# Failures that happen rarely, and a disk that fails

Status: 2026-12-25. Code: on a branch since removed; the tool is `scripts/rare.py`. One host for all numbers: 4 vCPUs, 16 GiB, itself a VM, Linux 6.18, root.

## State for train 4

Everything is on this branch, joined with main 9ad293d4 (one kernel, no JIT, no `--durability replay`, large images). Two groups, both cleared by the first review (0bfce080, 233d8bcd) before this join:

* **A, what loses or invents data:** 795fd579 and 8b8fca95 (a session whose file is lost or old says so; without them the server gives an empty or an old machine without a word), ca55e0b9 (the refusal of a log with a gap helps), bc7bfba3 (no cut before the list is stored).
* **B, the outside review:** S4 and S11 70749064, S6 52b98305, S7 591a4b1b, S8 c5b04595 with 38ad8b2a, S9 61fd4e17, S10 1a1f386b.

**What the join changed by hand**, and nobody else has looked at yet:

* Main refuses directories of the `replay` kind by any record it doesn't know. The list of stored sessions (`ROLL`) is such a record, so **every directory with the list would have been refused**. It is named there now; `a_session_whose_file_is_lost_says_so` fails without that.
* `taken_kib()` counts `mote_mem::resident()`: contents of files that main has put on the disk take no memory.
* A template: main's large images lie on the disk except for the first GiB. So with a data directory and more than 1 GiB of memory left, the size asked for is allowed; with less, only what is left. Inodes are bounded by the memory that is left in both cases. Without a data directory, layers wait in memory and are bounded too (`an_image_may_take_the_memory_there_is` failed first).
* Records of inputs are gone, and with them the test of their numbers. What is left of it is in `a_number_is_right_or_refused`.
* The S10 test also has a chain of proxies and an entry that is no address, as the first review proposed. It passed at once; it fails if the server
  takes the first entry instead of the last, and if it passes over an entry it can't read.

**Run on the join:** the server's suite (153 passed, 48 ignored, 0 failed), all 40 tests with real images (0 failed; among them the one of S8 and the two of S9 that
the review could not run), the tests of `mote-fs` and `mote-mem`, the unit tests of the workspace in debug. `clippy-gate.py` finds nothing that main doesn't have.
**Not run:** the kernel's suite and `perf-gate.sh` (no Docker here), and the suite with `--store tree` as the default.

## What the repairs cost

`scripts/exec-cost.py`, one quiet host, all answers checked, the programs in turns. p50 / p99 in ms; the ratio is that of the rounds' p50, with its 95% interval.

| | main 9ad293d4 | this branch (8e06d87f) | ratio, 40 rounds | the counters of S9 alone (61fd4e17 against c5b04595), 10 rounds |
|---|---|---|---|---|
| `echo hi`, stored | 1.378 / 2.355 | 1.390 / 2.427 | 1.008 (0.980 to 1.037) | 0.959 (0.929 to 0.990) |
| fork | 1.619 / 14.324 | 1.583 / 16.969 | 0.976 (0.939 to 1.016) | 0.994 (0.968 to 1.021) |
| first `echo hi` of a copy | 1.803 / 17.981 | 1.764 / 15.202 | 0.979 (0.953 to 1.006) | 0.996 (0.961 to 1.033) |
| Python makes and deletes 3,000 files | 144.5 / 182.5 | 143.4 / 184.1 | 0.989 (0.964 to 1.014) | 1.004 (0.965 to 1.045) |
| Python fills 48 MiB | 279.8 / 424.2 | 276.9 / 410.8 | 0.985 (0.965 to 1.006) | 0.950 (0.879 to 1.026) |

So a loss of 5% is excluded in every case, and S9 keeps its way of counting. Not measured: many sessions at the memory limit, where the largest is looked for with each slice.
The control: with 100 µs of sleep planted in each command the script finds 1.130 (1.069 to 1.195) for `echo` and 1.153 (1.046 to 1.271) for the first one of a copy, in 10 rounds.

**Nothing counted twice with the memory limits of the install work:** its `heap` is all private memory of the process, so it holds what `mote_mem::held::held()` counts.
Whoever joins the two: `may_grow` decides whether there is room and which key is over; `taken_kib()`, `room_mib()` and `overfull()` ask its sum instead of adding one of their own; `Cell::weight` only decides
which session of that key gives back. Read, not tried: install's branch isn't joined with this main yet.

## The answer

**One of the rare failures was a fault of the product: copies of a database could share their secret random numbers when the host was busy. Looking at it closely showed more: every fork of a Node program had the same secrets as the others, busy or not.
The other failures whose cause is known were tests that measured the wrong thing. One could not be brought back, and one is open.**
A failing or full disk no longer needs a restart, and a disk that lost something it had confirmed is noticed at the next start.

No test was weakened, skipped or repeated to pass.

## What failed

"Loaded" means 6 threads that only compute on 4 CPUs, and 2 suites at once.

| Test | Seen | Cause | Verdict | Shown by |
|---|---|---|---|---|
| fifty_postgres_forks | 2 of 2 loaded runs with real images; 1 in 26 before that elsewhere | A fork ran the guest for 100 ms of **wall time** so that it draws new random numbers. On a busy host that was not enough CPU time | **product** | stopping after 8 slices fails at once; the new test `a_busy_host_does_not_make_forks_share_secrets` failed first |
| what_is_said_during_the_stop_is_kept_too | 46 of 400 loaded runs | A stop in order lost the last thing a service's client was told. Two causes: a thread for requests or the network ran a machine after the stop had stored it (all stores); and, with inputs in the log, a checkpoint made between the client's line and the answer was taken for the last state | **product** | 60 ms before the lock: 3 of 3 fail without the first repair, `delta` too, 0 of 3 with it. A checkpoint after every slice: 37 of 39 without the second, 0 of 37 with it. Both repaired, nothing planted: 0 of 200 |
| found by reading and a planted fault: a file of the log that can't be deleted | not seen by itself | The log went on deleting the files behind it, and the next start took the gap for the end: the records behind it were gone, without a word | **product** | `a_file_that_cannot_be_deleted_costs_no_records` (`chattr +i`): 86 of 400 records left before, all after. A gap that an earlier version made is refused with the way out |
| found the same way: a deleted session came back | not seen by itself with `--store files`; once in 220 with `--store tree`, by the session that works on the store, which has no such files and so another cause | The session's file could not be deleted, and the log forgot the deletion | **product** | `a_deleted_session_does_not_come_back`: back after the second start before (delta, replay), not after. 72 kills right after the answer: 0 back |
| the_last_batch_is_missed_delta | 1 of 1 whole runs beside a build | Its control takes away the file that proves the loss, and expects the server to start. If the last command happened to make the server write the session's file, that proves it as well, and the server refuses rightly | test | the position in the message stands in that one session file. A checkpoint after the first command that follows a pause: 5 of 6 fail before, 0 of 12 after |
| filters_kill (hung) | 3 of 310 | The test forked a process with threads, and the child used a lock of the standard library that another thread may hold | test | noise planted in other threads: 5 of 92 hung before, 0 of 225 after |
| every_thread_is_confined | once | It looked at threads that were just starting | test | thread starts 500 ms apart: fails 3 of 3 before, passes 3 of 3 after. **No thread was ever seen without any filter** |
| slow_strangers_hold_up_nobody | 7 of 170 | Two causes. Its limit of 400 ms measured the disk, not the server; and a connection it had opened early was rightly pushed out | test | 6 writers to the disk: 507 ms, one flush alone 388 ms; on a memory disk 35 ms. A pause of 500 ms: always. Without the rule under test the new test fails |
| a_full_store_costs_only_who_filled_it | 2 of 170 | "Full" changes within 4 ms while the store tidies up; one request met it at the wrong moment | test | a pause of 130 to 135 ms: 2 of 13; other pauses: 0 of 16 |
| hostile_programs_hit_limits | 4 of 10 loaded runs | It counted processes right after they were killed. Linux does the same: 501 of 501 are still listed | test | the same program natively |
| the exact forks in fifty_postgres_forks | 1 of 10 loaded runs | Two equal machines draw in the order in which real processors run their processes, so two of them need not agree | test (the control) | seen in the log; now two of eight must agree |
| kernel: the control of `behind` | 3 of 80 | The parent went on before the child was asleep | test | with a planted delay the control found the fault in 2 of 40 runs before, in 40 of 40 after |
| kernel: the control "old translations kept after a fork" | 1 in 3, reported by the ptrace session | Its random steps met the order that shows the fault only by luck: 3 of 6 runs of 5 s found nothing | test (the control) | `reads blocks` makes the order: the planted fault is found in every fork, without it 0 |
| kernel: `rest gone` | once | Two programs emptied one output file | test | planted pause: 12 of 12 fail before, 0 of 12 after |
| a_file_that_cannot_be_deleted_costs_no_records (2 files left instead of 1) | once, by the host kernels session, then 0 of 325 | A batch takes 82 bytes there, so record 400 fills a file exactly, and the log makes the next one while the test counts files. `stop()` of main doesn't wait for the log's thread | test; no record is at risk | a pause of 20 ms while the new file is made: main fails 6 of 6 with the same numbers, this branch passes 6 of 6, since `stop()` waits here (795fd579) |
| a_failing_host_costs_no_machine | once | The planted failure was a matter of chance: 0 of 54 calls | test | found and fixed by integration (3343f22) |
| a_disk_fails_and_gets_well_delta | 1 of 26 and 1 of 20 loaded runs, on both engines | It asked for more than 20 acknowledged commands within 300 ms of the repair. The server had recovered | test | the log and the line that failed; not brought back on purpose: 0 of 12 beside 24 busy programs. Now more than 20 within 20 s |
| fifty_postgres_forks (connection closed) | once, on an overloaded host | **Not known.** 20 and more runs since beside 12 busy threads: 0 | open | |
| kernel: a control hung instead of finding its fault; `pytest` printed nothing in the first run after its container started | once each, by the ptrace session on the old base | **Not known**, and no output is left. Not seen again in 3 full runs there and 43 of pytest | open | |
| a_forked_service_has_its_own_port_and_clients (connection reset) | once, by another session | **Not known.** 1,079 runs alone and all campaigns: 0 | open | see below |

**The connection reset.** The server binds its port before it reads its data. If it dies in between, a test sees a bare "connection reset by peer". With a planted death this test fails so in 5 of 5 runs, and no other way was found.
**A second way was found later:** two test runs at once on one host were given the same ports (172 of 300, `two_runs_share_no_port` failed first), so a test
could talk to the server of the other run. Seen as "invalid API key" when a sweep and a suite ran side by side; whoever reported the reset ran several at once, too. Each run now
holds its ports as long as it lives.
That makes one of the two likely, not certain. The tests now wait for an answer instead of an open port, so the next time the log says `server died at start` and why.

## Random numbers of copies

A longer wait is only a smaller chance. So a copy whose Postgres did not show within a second that it has new secrets is **not made**: the fork is refused with 503. Then every way that makes a copy was tried with real programs (`tests/secrets.py`):

| Program | Before | Now |
|---|---|---|
| Node: `randomBytes`, new x25519 keys, `getRandomValues`, `randomUUID` | the same in **every** fork | never twice |
| OpenSSL in any program, JIT engine | the same in every fork | never twice |
| Postgres that is busy | got no turn at all while the fork waited for it, since that ran in pieces of 2 ms, one turn of the guest's scheduler | gets one; otherwise 503 |
| Any program after undo, checkout, or the rollback after a crash | drew the same numbers again | new ones |
| Python (`secrets`, `uuid4`), `/dev/urandom`, `getrandom` | differ | differ |

How: OpenSSL asks for its process number before it draws, and seeds itself again if it has changed. In a copy the kernel answers this one question of OpenSSL's with another number, and nobody else's. It knows the caller by the name in the program's table of functions.
The control, `PK_SAMEID=1`, takes that away, and the same test finds the repeats.

**Undo no longer repeats random numbers.** That is a change on purpose: what a machine drew before the undo may be known outside. Only a fork with `exact: true` repeats.

**Without reading the guest's files?** Looked at, since a parser of hostile input in the kernel should have a reason:

* *Another number for every caller.* Tried: in every session `kill $$` fails with "No such process", and Postgres does not start. A number that differs only once does not help either: OpenSSL compares it in each of its generators, one per thread and more, and only the first would notice.
* *`MADV_WIPEONFORK`.* OpenSSL doesn't use it. Those that do (BoringSSL in Bun and Chromium, AWS-LC) ask the system each time as long as we refuse it: Bun's `randomBytes`, everything of Chromium and the keys of Deno never repeat. So it stays refused.

**At the instant of the copy.** `tests/draws.py`: 4 threads draw without a pause while 1,000 copies are made at 100 moments, ten at a time. Everything that the copies drew (600 numbers per thread) and what the original drew since goes into one table. A number that was drawn before the copy, or was under way, is in every copy and no fault; the program reads `/dev/sysgenid` before each draw, which tells the two apart.

| native engine, on a busy machine | copies | numbers | drawn twice |
|---|---|---|---|
| Python: `os.urandom`, `secrets`, `ssl.RAND_bytes`, `uuid4` | 1,000 | 2,890,295 | none |
| C: `getrandom`, `/dev/urandom`, OpenSSL 3 `RAND_bytes` and `RAND_priv_bytes` | 1,000 | 3,668,093 | none |
| Node 22: `randomBytes`, both `randomUUID`, `getRandomValues` | 1,000 | 3,241,169 | none |
| Bun 1: the same | 1,000 | 4,883,942 | none |

The control is a server that renews nothing (`PK_SAMEID=all`): with ten copies every one of these kinds comes back thousands of times. With `PK_SAMEID=1` only OpenSSL's do, and without our module (`NO_MODULE=1`) only Node's and Bun's UUIDs and Bun's `getRandomValues`.
The JIT engine passes the same with Python, 100 copies and the control; the other programs have no image or compiler there.
100 copies and the control are in the suite: `numbers_drawn_while_copies_are_made_are_never_drawn_twice`. A vDSO with `getrandom` doesn't exist in our kernel, so there is none to test. Only forks were tested this way, not undo and checkout.

**The languages** (`SECRETS_OF="bun deno ..." secrets.py`; fork, fork of a fork and of a branch, undo, checkout, restart after a kill):

| Never the same twice | |
|---|---|
| Node 18, 20, 22, 24 | with our module, also `randomUUID` |
| Bun 1 | with our module; without it `getRandomValues` and all UUIDs were the same in **every** copy |
| Go 1.24, also with `fips140=on`; Ruby 3.4; PHP 8.4; Erlang 27; .NET (PowerShell); MariaDB 11; MySQL 8.4 (`random_bytes`, the salt it greets with); sshd (its cookie); gpg-agent (keys); nginx (TLS random, key share and ticket); Chromium; Python 3.12; Postgres 17; Java 21 | nothing to do |

| **Still the same in every copy** | |
|---|---|
| Deno: `getRandomValues`, `randomUUID`, `randomBytes` | its generator lies in the program's memory, and it has no variable by which it could be told. Its keys are new |
| Redis: `ACL GENPASS` | the same |
| Rust: `rand::rng()` 0.9 and `thread_rng` 0.8 (`uuid`, `ring`, `getrandom` are fine) | the same. 0.8 would start afresh after a `fork` of the process, which a copy of the machine isn't. Tried by hand with forks only, not in `secrets.py` |
| Java: the kind DRBG, if asked for by name | the same |

On the JIT engine, which needs RISC-V images: Python, Postgres, Go (without `fips140`), Ruby, PHP and Redis, with the same results. The others have no such image.

**Can the kernel help Deno and Redis?** No. Redis reads `/dev/urandom` once and counts on from there with a hash; nothing asks again. Deno's generator (`rand`) asks again after 64 KiB, or if a handler of `fork` in the program ran, and only the program can run that. (Both from what I know of their sources, not looked up again.) Starting the process again in the copy helps: tried, three copies and the original all differ.
So the answer of a copy names them: `repeats_random`, and `"fresh":"strict"` refuses. It says what is known to repeat, and not which programs got new numbers: of a program we don't know we can't tell, and a list that looks complete would be believed.

**Node with an environment of its own.** The module reaches threads and children. A worker thread with `env: {...}` lost it, since it then reads no `NODE_OPTIONS`; now the module hands itself on (`secrets.py`, `bare_worker`, failed first). A child process with an environment without the variable does without the module, and so does a program whose user set `NODE_OPTIONS`; the answer names them.

**nginx' key for session tickets** is drawn at its start and so the same in every copy, like the certificate's key. That is no repeated draw, but whoever holds one copy can open the tickets of the others. HTTP_API.md says to start nginx again.

**A program can ask.** `/dev/sysgenid` holds another number in each copy; the name is the one that AWS-LC and s2n look for. Examples in [HTTP_API.md](../HTTP_API.md).
`AT_RANDOM` (the canary of the stack) is new only in programs started after the copy, as after a fork on Linux. A vDSO with `getrandom` does not exist here.

**Also not random, but shared:** `boot_id`, `/etc/machine-id` if the image has one, and the next free port and process number are the same in all copies, as in restored virtual machines. Each copy has a network of its own, so equal ports do not meet.

**Cost.** A fork ends its preparation as soon as the guest has drawn new numbers, as before; if a program never rests, that takes up to a second. `getpid`: 5.81 µs instead of 5.71 (p50, 5 rounds, within the noise; the script for it is not in the repository, so take it as a hint).

## How often everything was run

Before the last fixes, server suite: native 82 and 52 runs, JIT 88 and 30, tree 28, all loaded. What failed in them is in the table, or was a new test of this work that was too tight and has been corrected.
**Long runs (19072ab, native, more busy programs than CPUs):** `fifty_postgres_forks` 200 of 200 passed (12 busy, p50 21 s, p99 28 s), the server suite 24 of 24 (2 at a time, 5 busy), JIT 25 of 26, tree 19 of 20 (both failures: a_disk_fails_and_gets_well_delta, see the table), native on a quiet host 5 of 5. 

On the state after the joins (native; 4 at a time beside 5 busy programs unless it says otherwise):

| What | Runs | Failed |
|---|---|---|
| each call to the disk fails once, delta and tree | 69 + 88 + 4 + 4 | delta 0, tree 6: only with a disk that forgets what it confirmed, see the open points |
| the same, one at a time on a quiet host | 13 | 0 |
| a disk that lies, delta and tree | 74 | 0 |
| what is said during the stop, repaired | 200 + 200 | 0 (before: 46 of 400) |
| kill, stop and deletion tests on 3b (f9de542c), quiet | 12 rounds of 19 tests | 0 |

Real images on the last state of this branch before the join with 3b: 36 of 36.

## A disk that fails

| | before | now |
|---|---|---|
| Write errors, `--store files` | nothing acknowledged until a restart | 507 after at most 5 s; goes on by itself |
| Write errors, `--store tree` | requests hang without end | the same |
| Full disk | the same as above, and **the server did not start again** | deletions are accepted (4 MiB set aside); starts, and shows what it has |
| 1.5 s for each flush | right | right (test stays) |
| The disk confirmed a write and lost it | **7, 8 and 70 acknowledged writes gone without a word** (replay, delta, tree) | the server does not start, names the place, changes nothing; `--accept-loss` goes on without the end |
| Killed while making its store | the rest took the room of the next one: never started again on a small disk | cleaned up |

How it works:

* **A failed batch is written again to a new file**, never the same one. After a failed flush the kernel may count the lost data as written.
* **A batch is written only when the one before it is durable.** So a valid later batch behind a hole proves that something acknowledged is missing. In the log each batch starts with a mark (33 bytes) that carries a random number of this directory: what a guest writes can't look like one. A test forges marks with the wrong number, and with the right one as its control.
* **The space set aside becomes the next part of the log.** Deleting it to make room did not work: another program took the room first.
* The keys were rewritten at every start, which needs room. Now only when they change.

### Each call fails once

`tests/disk/each.rs`: a call to the disk fails (EIO, no room, a short write, half a write with an error, a read that returns old data, a read error),
once, three times or from then on, at every place of a start, of commits, a checkpoint, a fork and a deletion. Then the server is killed, or stopped in order, and the power fails:
at once, or after another start and more work. `tests/fail/disk.c` writes down every call, `tests/disk/model.rs` works out from that what the disk holds.
It follows Linux: after a failed flush the pages count as written and never get there, and a name is there when its directory was flushed.
The model is checked against the real files after each round; a run without a fault has to be right.

| `MOTE_DISK_EACH=8`, native, busy machine | main 84e90c5 | this branch before | now |
|---|---|---|---|
| replay | 200 wrong in 300 runs | 100 in 630 | 0 in 330 |
| delta | 176 wrong in 375 runs | not measured | 0 in 384 |
| tree | 212 wrong in 465 runs | not measured | 0 in 528 |

(Checks that were wrong; each run has nine, the 630 runs had six. The middle column was run with every fourth place, and for replay only.
The stop in order came later: these figures are without it. In main's tree 37 of the 47 cases with something wrong are reads that return old data.) What was behind it:

1. **A checkpoint after a failed flush** was appended to the same file, behind pages that never got to the disk; then the log was cut. After a loss of
   power everything since was gone without a word. The next one now gets a new file (`a_checkpoint_after_a_failed_flush_replay` failed first).
   My first version of that test passed on the faulty code: the failed checkpoint was smaller than a page, and the model took back the deletion of the old
   part of the log, which a file system writes down by itself within seconds.
2. **A start built on what only the page cache had.** On main the operator had to restart after a failed flush, and what was acknowledged after that was lost
   with the next power failure. On this branch the hole was noticed, and the server refused to start, which is no better for who needs it. Now a start writes the
   last batch again before it changes anything, and the log is cut only when all loaded sessions have been stored once. In the tree: the last batch, the pages of
   the states since the last mark, and `SUPER`.
3. **A read error at the start counted as damage.** The session was put aside, and a new, empty one answered under its name. In the tree the log would have been cut
   there for good (found by reading). Now such an error refuses the start and changes nothing.

4. **A deletion was told before it was stored.** The server the engine authors saw `a_full_disk_tree` fail once with "a deleted session is back" and guessed
   the cause. After a 507 the server forgot the name at once, so the next `DELETE`, a read or the list said that the session is gone, with the
   deletion not on the disk; a crash brought it back. Not rare at all: `a_deletion_is_told_when_it_is_stored_*` failed first in all three modes, each time.
   A second `DELETE` during the first got the same early 404. Now "there is none" waits for the disk like any other answer. By reading only: a late second
   `DELETE` could take a new session of the same name out of the index; it now removes only the machine it was sent to.
   **Later the same day `a_full_disk_tree` still failed with "a deleted session is back"** (3 of 24 runs on f9de542c, 6 of 45 on a later commit), and
   [KNOWN_ISSUES.md](../KNOWN_ISSUES.md) named the forgotten name as the likely cause. That was wrong. With each answer recorded, 1 of 32 runs
   failed, four at a time: 8 of its 20 deletions had been answered with 429, more than 2,000 calls in a second, and exactly these 8 sessions were there again. The test
   took every answer but 507 for a deletion. The two older series recorded no answers, so for them this is the likely cause, not a proven one. Now the test
   server doesn't limit calls and the test takes only 200 and 404: 300 of 300 runs pass. The repair above holds: with the list of leaving names switched off,
   `a_deletion_is_told_when_it_is_stored_*` fails in both stores.

5. **A machine was acknowledged whose template is not on the disk.** A server makes its first template at its first start. If that could not be stored (one
   "no space" is enough) it said so in its log and used it all the same. Every machine made from it was gone after the next start of any kind, a plain
   `kill -9` included: "its template is missing". Older than this branch, and in all three modes. The same for a template that somebody builds: it was called "ready". And
   `DELETE` of a template was answered before it was stored. Now a machine is stored after its template, which is tried again with each new machine and answered
   with 507 until it works; a build that can't be stored is "failed" and the one from before stays; a deletion is answered when it is stored.
   `the_template_is_stored_first_*` and `a_template_is_deleted_and_replaced_when_that_is_stored` failed first. The sweep found it only now, with other
   places than before (3 cases of 546 runs in replay, 4 of 657 in delta), so **the zeros in the table above say what was tried, not that nothing is left.**
   Two others had seen it without knowing: the review's "wrong 9" in 2 of 7 runs is this one, three checks in each of three rounds. It never came back for them when run alone,
   since `MOTE_DISK_CASE` tried only a prepared directory. With the word `first` behind the case it is there each time: `Io 16 1 first`, 9 wrong in replay and in delta, and 0 without the word.
   In the tree the sweep leaves out the first start, so there only the new test covers it.

`power.rs` could not see 2: it takes what a start finds for being on the disk.

What an operator has to know is in [HTTP_API.md](../HTTP_API.md#when-the-disk-fails-or-is-full).

### What is promised, for each kind of damage

For whoever attacks this. "Acknowledged" means that a client got an answer that a durable mode covers, or saw something that follows from it.
"Refused" means: the server does not start, says which file and where, and has changed nothing.

| Damage | `--store files` (log and session files) | `--store tree` |
|---|---|---|
| Server killed, host crashed, disk honest | everything acknowledged is there; what was not acknowledged is there as a whole or not at all | the same |
| A write or flush reports an error, for any time | nothing is acknowledged or shown meanwhile; 507; goes on by itself; nothing acknowledged is lost | the same |
| No room | as above; what exists can be read; deleting is possible within the 4 to 64 MiB set aside; new work ends before that, at a twentieth of the disk (256 MiB at most) | cannot happen to the store itself; its own room can run out, which costs only the request |
| A confirmed write to the log is missing or damaged, and a later one is there | refused | refused, if the later one lies within 64 MiB |
| The last confirmed write to the log is missing or damaged | refused, if half a second had passed since it or the server was stopped in order; otherwise **not noticed** (a line in the log if something unreadable is left of it) | **not noticed** |
| A session file is missing, damaged or an older one, and the log before it has been dropped | that session answers every request with 409 and says why, its name stays taken; the others work. **This table said so before it was true:** see below | a template that is missing is only named in the server's log |
| A page of a machine is missing or damaged | session files carry checksums: as above | noticed when the page is read, not at the start; never given out as good |
| A whole segment of the log is gone: the first, one in the middle or the last | refused, right after a crash too: `wal-end` is written after the first batch of each file and before one is given up, with where the log begins | does not apply |
| All segments behind some point are gone, or all of the log | refused | does not apply |
| `wal-id` lost or damaged | the log is read as before, but a hole in the last segment and a missing end are **not noticed** | does not apply |
| `wal-end` lost or damaged | the log is read as before, but a missing end is **not noticed**. One of its two places is enough | does not apply |
| The write that switches to the other log is confirmed and lost | does not apply | put right at the start, nothing is lost, if anything was written after it: rewriting puts two batches into the new log, and a third one proves the switch. If nothing was, it is the case "last write" |
| One half of `SUPER` is damaged, not just old | does not apply | refused, if the log it named has such a third batch; otherwise the other half is right |
| Both halves of `SUPER` are lost | does not apply | refused |
| Another engine version, format or processor wrote it | refused | refused |
| Somebody forges the files | nothing is promised: checksums find accidents, not intent. A guest cannot do it, since it knows neither `wal-id` nor the store's random number | the same |

**A confirmed session file that was lost gave an empty machine** (found by `a_disk_that_lies_delta`: once in 5 runs beside eight writers to the disk, never in 85 without them,
since the log has to be cut between the lie and the crash). The disk had confirmed the file and kept 0 bytes of it. The server wrote "ignoring checkpoint" into its own log, and
the client's next command got a new, empty machine under the old name. The fault is older than this branch. `a_session_whose_file_is_lost_says_so` makes it happen each time, with an
empty, a missing and an older file. Now a list of all stored sessions, each with its name and position, is in the log and durable before any part of the log is dropped. A
session that is not there up to that position keeps its name and answers 409, until its file or the whole directory is put back, somebody deletes it, or the server is started with
`--accept-loss`. The same goes for a session whose template is missing and for one whose log can't be replayed. Not covered: a file that is lost before a list has named it, if the
log then doesn't have everything either; that is the case "refused", since the log is cut only after the list.

**Can the loss of the very last write be noticed at all?** Not from what is on the disk alone, if the disk loses all traces of it: that disk is the same as one on which the write never happened.
It can be noticed if something else survives:

* **A second place on the same disk, written after the flush** ("acknowledged up to here"). It finds a single lost write, not a disk that throws away its whole cache, which is what a lost flush mostly is: both go together.
  Written before each answer it costs a second flush, so the wait for the disk doubles. Written once nothing has happened for a moment, it costs no request anything, but one more flush for each pause, and it leaves that moment uncovered.
* **A place on another device or host** finds both. That is one message for each batch, and no longer one server on one disk.

**The second write in a pause is built now**, for `--store files`: `wal-end` holds how far the log was durable. It is written when nothing has been written for 500 ms, at
a stop, after the first batch of every file of the log, and before a file of the log is given up, in two places in turn. It also says where the log begins: without that, a first
file that was lost looked like one that had been given up (`a_beginning_that_is_gone_is_noticed`, `a_last_segment_that_is_gone_is_noticed_at_once`, both failed first). A shorter pause leaves less uncovered and costs busy servers more flushes. `the_loss_of_the_last_batch_is_noticed` and `the_last_batch_is_missed_*`
failed first or have the control that without the file the same loss goes unnoticed. The rest that nobody notices: **a disk that confirms a write and loses it, if that was the last one, less
than about 0.6 s old when the server or host went down.** Nothing on the same disk can prove more without a second flush before each answer. That case is taken out of the promise.

The attack of the faults session (`arch/faults/attack/storage/damage.py`, delta, damages of 8 kinds): with the state before this 6 silent bad ends in 160, now none in 480 (another seed);
none of 60 honest crashes was refused. `tree` keeps its last batch unproven.

### What it does not do

* See the table: the last half second of writes, and `wal-id`.
* A hole in the tree's log is looked for only 64 MiB behind the readable end.
* On a full disk in delta mode more than is set aside (then 4 MiB, since 25 December up to 64 on disks from 2 GiB) may have to be written before a deletion can be noted, such as images of many sessions. Then the log says that deleting does not help, and the operator has to make room.
* With `--store files`, deleting makes room only for sessions that have a file of their own already; the log can be cut only when the other sessions are stored.
* The errors are planted by a library between the server and the C library. No real broken disk and no loss of power was tried.
* A disk that returns old data when a start reads the last pages of a tree looks like one on which they never arrived: then the end of the log is dropped.
* A copy whose creation got a 507 answers 404 as soon as that creation is stored, and its removal is stored a moment later. A crash in between leaves the copy there.
* A session that was put aside as damaged gives its name away, as before: the next request with `create_if_missing` makes a new one.
* If every read of a whole start returns what was there before the last write, the disk looks like one of an earlier moment. The sweep does not call that wrong.
* The new recovery was not attacked by anybody else yet. It decides whether a server starts, so somebody should.

### Memory: one guest could end its neighbours

Found while repairing S9 of the [outside review](outside-review.md). At the limit of a tenant the server ended whoever needed the next page, not who held the memory. A guest that had filled the limit with
old contents of its files made a harmless `cat` in another session end with 137 (`old_contents_of_files_count_too` failed first). And names, inodes and directories did not count at all: 1005 MiB at a limit of 700
(`what_describes_the_files_of_a_guest_counts_too`). Now they count, and the session that holds the most gives back: first its history, then its processes.

### A join that lost a condition

The log may be cut only when the list of sessions stored elsewhere is on the disk. A join had left the old, unconditional cut behind the new one, so on a full disk the log went and the list did not come. No test failed, and `lost-lines.py`
can't see it, since nothing was lost: a line was there twice. `the_log_is_not_cut_before_the_list_is_stored` failed first.

### A failed checkpoint, then an older one: the newest state lost

Found on 28 December 2026 by `tests/disk/each.rs`, kept pages (`delta`), every 40th place from offset 29: `NoSpace 149 3` and `NoSpace 549 3`, two hits in five runs of that offset, on a loaded machine. Repeated by themselves,
`NoSpace 120..180 3` passed 371 of 371 times. Both said that session a was "damaged: damaged page log" (409), all that it had acknowledged gone. No power loss is needed: the files of a killed server can't be opened.

What happens (`crates/base-server/src/keep.rs`, `write_checkpoint`): a checkpoint fails, here for want of room, and `Pager::storing` forgets every page number, as it must for a file that was never finished. The next
checkpoint stored a frozen state older than the newest image in the log. Its file numbered all pages anew, while that newer image, which had been acknowledged, still named the old numbers. They were only in records
before the checkpoint, which recovery no longer reads. In the kept files the newest image named page 1, `/.mote-env` as first logged, and the checkpoint held the same files as pages 29 and 30. Since when: since
`Pager::storing` forgets after a failed store (b001ec26, 25 December 2026); whether older code lost the state another way was not looked at. The table above has `delta` at 0 wrong in 384 runs: at every eighth place
this one did not come up.

The fix (#136, 51613407): `write_checkpoint` refuses a state older than the session's last record while the pager has no numbers for the newest state. The log keeps all until a state at least as new is stored, and
the next image after a failure is logged in full. `a_failed_checkpoint_does_not_lose_the_newest_state` failed first, with its planted fault (the disk refuses the checkpoint's file once); it also asks an image whose
encoder panics, the other way to such a pager (33a85bee). A review cleared it and planted two faults of its own, which the test found. The disk suite does not find the fault reliably: a review's runs of the two cases
passed with and without the fix.

## Open

* **The tree store on a disk that forgets what it confirmed:** in 6 of 165 loaded runs an acknowledged file or session was gone (often "its template is missing"). The session that works on the store knows of it.
* **Causes not known:** the three rows marked open in the first table.
* **Not run:** the server's tests with 1 GB of memory and a slow disk together with real images; the kernel's own tests on the joined state (they need Docker, which did not run here); the conformance suite against a real server; `perf-gate.sh`, which needs Docker too (`scripts/exec-cost.py` measures the server without it).
* **Not tested:** a pull that meets the limit of a tenant; the limit of 1,024 connections for all on `--socket`; memory that a helper thread takes for a session, which is not counted on it.

## Corrections

A first version of the table above said that a lost switch of the tree's log goes unnoticed. That was right, and is fixed (`a_lost_switch_to_the_other_log_is_noticed` failed first: an acknowledged change was gone).

The messages of three commits have wrong numbers; the ones here are right. 17026cd: hostile_programs failed in 4 of 10 loaded runs, not 11. 73527d7: the planted pause failed 2 of 13, not 2 of 26. 5e791c7: a mark costs 33 bytes, not 41.

**A mistake of this work, found while rereading it.** From 5e791c7 to 6d81b43 the marks in the log had the same first byte as the record that names the engine version, and the reader dropped both.
A log of another version was replayed instead of being refused, and every test passed, since none covered that refusal. Now there is one (`a_log_of_another_engine_version_is_refused`; it went with replay, `a_directory_of_the_replay_kind_is_refused` stands in its place).

## For others

* Four hostile tests of the kernel (`giftevil`) could not be built after the move to `tests/native`; fixed here.
* `what_may_only_be_read_cannot_be_emptied` forked beside other threads, the mistake that made filters_kill hang; the guard added for that one found it.

* Tests that compile `tests/fail/fail.c` read it from the source tree when they run. Changing the tree during a long campaign fails them (it did, in 2 runs that are not counted).
