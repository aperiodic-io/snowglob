# Whose index: `files`, `tree`, leader0-db or redb

26 December 2026. Measured against [the contract](storage-contract.md); an experiment in arch/storage, nothing in the product was changed. One cloud machine, 4 CPUs (Xeon, 2.1 GHz), ext4 without barriers on a virtual disk, so a flush is cheaper here than on a disk of one's own; nothing else ran.

**Afterwards, the same day:** redb is out; its numbers stay here, its adapter is in commit e0b2c5b. Between leader0-db and `tree`'s new design nothing is decided. The search was too weak and was changed, and `files` runs in it now: see [the second search](#the-second-search). "Is it right?" below is the first one.

**Result: by the rule set before, no candidate is taken.** leader0-db comes close: nothing wrong was found, and inside the server its commits are as fast as `tree`'s. But the first copy is slower by more than 5 %, two promises of the contract are missing and need changes in leader0-db itself, and with that code taken over there would be more lines of ours, not fewer. redb is slower, and damage can end the process. So the rule says: `tree`'s [new design](store-chain.md) is built. What it should take from here is at the end.

## The candidates

`split` (arch/storage/split) keeps pages in a file of their own, and a store of somebody else keeps the rows that say which machine has which page. Contents and rows are written at the same time, with **one wait**. The index can then be there without the contents after a crash; so each commit carries how to undo it, and a start undoes from the newest until all contents are there. A note in a file of its own (`END`, at most every 100 ms) says how far everything was durable. The index is leader0-db (Apache-2.0, commit 93b8026, not changed) or redb 4.6.0 (MIT or Apache-2.0).

## Is it right?

The same random changes on each engine against a simple model; the power fails at any moment, also in a start and after a kill; then one block or file is damaged (`search.py`, seeds 31 and 32). `files` can't run in it, since it is part of the server; it has the server's own search.

| | `tree` | leader0-db | redb |
|---|--:|--:|--:|
| starts looked at | 10,638 | 8,983 | 10,304 |
| older or other data without a word | 0 | 0 | 0 |
| a change of several machines there in part (C3) | **259**, 55 of them without damage | 0 | 0 |
| the process ends by itself on damage | 0 | 0 | **9** |
| refused, and files changed all the same (D1) | 0 | 0 | **411** |
| planted faults found | 2 of 2 | 9 of 9 | 1 of 1 |
| the server's 20 tests with `--store tree` | all | 2 fail | 3 fail |

* **C3 in `tree`:** nobody was told of these changes, and today the server puts only unrelated sessions into one. It isn't a loss, but nobody may build on it.
* This search didn't find the two losses that are known of `tree`; the model of the chain did. So a 0 here is no proof. The second search finds them.
* **"Without a word" excepts D2.1**, what was told last and has no witness yet. The contract became weaker there during this work, because the first `split` broke the old text; the change is listed in it.
* **leader0-db fails** `a_disk_that_lies_tree` (it can't go on with a damaged log, so `--accept-loss` does nothing: D5) and `a_full_disk_tree` (its log grows, so while somebody else takes each free byte nothing can be deleted; the contract allows the wait, `tree` doesn't need it).
* **redb fails** the same two, the first because it never noticed that the disk had lied, and one more where a missing file is called an empty index.
* The server's tests found what my search had not: a start of `split` wrote contents again after an outdated read, which damaged what had been told. Repaired.
* The product passes its 31 disk tests with the changed model of the disk.

## The second search

The first one didn't find the two losses that `tree` once had. So they were put back into the engine, as aa2a604b and 4f6a15ce found them, and the search was changed until it met them, without a recording made for them. What it lacked:

| It lacked | Now |
|---|---|
| a store that goes on after a kill: one life, then the end | up to 40 lives, each looked at by the next start |
| work after a loss of power | in a third of the changes from one life to the next, with what was left |
| a read in a start that returns what was there before the last write, or fails | in three of five starts after a kill |
| an older whole version of a page left by the disk; it left only the newest or the one from before the first write | any version, also "all as at one moment, and little since" |
| cuts soon after a start, where a store writes over what it needs least and trusts most | a third of the cuts |
| a store that has been emptied or compacted at its end | often |

With that it finds both by itself, without a recording made for them: 4f6a15ce taken out 2 times in 600 recordings with 8 cuts, aa2a604b taken out once in 400. Rarely, since both need a kill and then a loss of power or an outdated read soon after the start. For `tree` the search no longer excuses the last half second after an outdated read in a start: with a witness at each commit `tree` has to do better, and that was one of its losses. leader0-db is excused there, as D2.1 allows.

`files` runs in it now (`search/src/files.rs`): the server's own hub, log, checkpoints and start, with the scripted machine of its tests in place of a guest. Until now that machine handed over all of its pages anew at each state, so no test reached the part of `files` that writes only what changed. It can keep them now (`Fake::that_keeps_pages`); the other tests use it as before.

Each planted fault is found: 11 in `split` (`--plants`), 4 in `tree`, 5 in `files`, among them the two losses above and the one below (b9cd85f taken out: once in 100 recordings, seed 63; with it, none).

The same changes on each, seeds 63 and 64, 100 recordings with 25 cuts each:

| | `files` | `tree` | leader0-db |
|---|--:|--:|--:|
| starts looked at | 16,970 | 19,682 | 13,991 |
| older or other data without a word | 0 | 0 | 0 |
| the process ends by itself | 0 | 0 | 0 |
| a change of several machines there in part (C3) | 312 | 448 | 0 |
| refused, and a file changed all the same (D1) | 123 | 0 | 0 |

Found on the way, each repaired with a test that failed first. None was silent:

* **`files`, the default:** if the power failed just after a checkpoint, and the log ended with a state from while it was written, the whole session was named as damaged and lost (b9cd85f). 2 in 200 recordings. Over the server's API too, since 27 December (`power_fails_at_any_moment_delta_pages_kept`, `MOTE_SEARCH=40`): without the repair once in about 3,200 cuts, with it never. A kill doesn't reach it in practice (`kill_9_loses_nothing_delta_pages_kept` passes without the repair).
* **`tree`:** a store was refused as damaged with nothing damaged: a kill, then a loss of power in the start after it (9f0268f). 3 in about 2,000.
* **`tree`:** an account could pass its limit through copies (830af16).
* **Not repaired:** `files` deletes a file that was never finished (`t-*.tmp`) in a start that refuses. Against D1 (a), harmless.
* **The search itself was wrong** at first. My adapter for `files` took one machine's refusal for an answer to the whole change. A test of the server took a refused copy for a lost one (`each.rs`). The disk model failed on a note that a kill had cut in half. All corrected before the numbers above.

## How fast?

The engines alone, five rounds in turns (`bench.py`), p50 / p99 in ms:

| | plain writes | `tree` | leader0-db | redb |
|---|--:|--:|--:|--:|
| a page | 0.04 / 0.3 | 0.23 / 0.90 | 0.26 / 1.00 | 0.38 / 1.20 |
| a page, 20 machines at once | | 1.81 / 4.33 | 1.93 / 4.86 | 2.42 / 4.98 |
| 30 pages | | 0.51 / 1.28 | 0.50 / 1.37 | 0.69 / 1.50 |
| 1,024 pages | 2.0 / 3.3 | 3.98 / 6.19 | 4.32 / 6.35 | 4.32 / 6.33 |
| 256 MiB at once | 30 | 275 | 296 | 287 |
| a later copy | | 0.28 / 0.98 | 0.33 / 1.09 | 0.40 / 1.37 |
| a start | | 186 | 72 | 68 |
| written per byte of contents: a page; 30 | | 3.8; 1.12 | 4.6; 1.15 | 12.0; 1.37 |

(Plain writes are of the first of three such runs.) Against `tree`, leader0-db was between 10 % faster and 13 % slower for one page in two runs of the repaired engine, and 7 % slower with 20 machines in both. That is near the noise, and not better than the limit.

Whole servers, Postgres 17 and Python in real images, five rounds in turns (`arch/install/stores.py`), median. `files` and redb are from an earlier run in which all numbers were a little higher, so its own `tree` stands beside them:

| | `tree` | leader0-db | | `files` | redb | `tree` then |
|---|--:|--:|---|--:|--:|--:|
| Postgres, a commit, p50 / p99 ms | 8.5 / 12.2 | 8.5 / 12.5 | | 9.1 / 185 | 10.8 / 15.1 | 9.5 / 14.9 |
| 4 clients, commits/s | 121 | 122 | | 87 | 105 | 111 |
| 50 copies commit, commits/s | 577 | 561 | | 351 | 472 | 615 |
| SQLite, a commit, p50 / p99 ms | 4.3 / 6.0 | 4.3 / 7.7 | | 5.1 / 18.2 | 4.8 / 7.5 | 5.0 / 7.8 |
| first copy of 256 MiB, ms | 63 (57 to 74) | 71 (59 to 77) | | 766 | 65 | 74 |
| the next copy, ms | 58 | 62 | | 378 | 69 | 74 |
| 12 CI jobs, s | 9.1 | 9.1 | | 11.2 | 10.7 | 13.7 |
| after a kill all 50 Postgres answer, s | 6.3 | 6.1 | | 11.7 | 6.9 | 7.1 |
| disk: 256 MiB and two copies; after deleting, MiB | 520; 264 | 264; 8 | | 999; 229 | 265; 8 | 519; 263 |

The durability modes don't differ in the store, only in when the server waits, so only `delta` was measured. Bytes written are the disk's own count: `/proc/PID/io` counts a whole large folio for each byte that changes in it, up to a hundred times too much for a small log.

## What it costs to have

| | `tree` | leader0-db | redb |
|---|--:|--:|--:|
| lines of ours, without tests and comments | 1,607 | about 1,250 | about 1,300 |
| lines of the index | | 1,253 | 34,500 |
| new packages for the server | | 16, `tokio` among them for two small functions | 1 |
| threads beside those that write | 1 | 2 | 1 |
| system calls that the filter kills for | none | none | `fcntl` with F_OFD_GETLK, F_OFD_SETLK |

`tree`'s new design expects 150 to 200 lines less than `tree` has, an estimate.

What was open about leader0-db: **one commit at a time** is no harm, `split` puts all who wait into one. **A failed write is final**: `split` writes the whole index anew in another folder, without a restart. **Damage in the last commit** is noticed through `END`. **Descriptions** are one row each, written whole with each change, as in `tree`; the bytes per Postgres commit are the same (577 and 579 KiB).

## Against the rule

| taken only if | leader0-db | redb |
|---|---|---|
| nothing is silently wrong | yes, as far as searched | yes, but it can crash |
| commits lose at most 5 % | in the server yes; alone 7 to 13 % in three of four cases | no |
| the first copy loses at most 5 % | no: 8 % alone, 12 % in the server, within the noise there | 4 % alone |
| clearly fewer lines of ours | 22 % fewer if leader0-db stays somebody else's; 56 % **more** if it is taken over | about 20 % fewer |

The two missing promises need a log that is made in full before and used again, and a way to save the beginning of a damaged one. Both are changes of leader0-db, so it would have to be taken over.

## For `tree`'s new design

1. A change of several machines needs one record that counts whole or not at all (C3).
2. Its two logs have a fixed size, 256 MiB together in a store of 8 GiB. They are nearly all of what stays on the disk after deleting (264 MiB, against 8), and `split` starts 2.6 times as fast. Smaller logs would help with the first; why its start is slower wasn't looked into.
3. An account could grow beyond its limit through copies (G2; found by reading in the review of the contract). Repaired in `tree` (830af16), `split` still has the fault.
4. `search.py` runs on it unchanged, as long as the functions keep their names.

## Not tested

Other file systems and disks with real flushes; stores beyond 8 GiB; `files` in the first search, and a full disk in the second (the search makes it fail only now and then); damage in two places; the durability mode `ephemeral`; leader0-db with more than one open log for long (its files are merged from 32 MiB of log on, which these runs rarely reach).
