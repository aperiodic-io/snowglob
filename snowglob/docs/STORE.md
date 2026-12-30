# snowglob-store: sessions as references to stored pages

**Experimental** (the owner's decision of 30 December 2026): `--store tree` is outside of what [STORAGE_CONTRACT.md](STORAGE_CONTRACT.md) promises for 1.0 and may be removed;
the server says so at the start. New work, such as fairness between tenants and limits of memory, is for `--store files` only.

What `snowglob serve --store tree` keeps its sessions in; the default is `--store files`, which is not described here. One crate, one type:
`snowglob_store::tree::Tree`. A machine is a table of pages and some metadata. Machines that were copied from each other share the stored
pages, so a copy costs its metadata, and a page is stored once.

## Promises

* What `apply` returned for is there after the process was killed or the power failed, together or not at all for all that was given to
  one call. Those who call at the same time share the wait for the disk.
* Copies don't affect each other. A block is free again when no machine and nobody who holds a state needs it, and not before the
  record that says so is durable.
* Damage is refused or told: see below.
* If a write fails it is repeated until it works, and nothing is acknowledged meanwhile; `trouble()` says since when and why.
* A full store refuses with `StorageFull` and stays as it was.

It relies on: the disk keeps what it has confirmed (a mount with `nobarrier`, or a disk that lies about its cache, breaks that), and one
process at a time has the directory open. The server sees to the second with a lock; the crate doesn't.

## Files

`src/tree.rs` begins with how it works. All of them are made with their full size, in a directory beside, which is then renamed.

| File | Contents |
|---|---|
| `SUPER` | two places of 4 KiB written in turn. Each says which log counts and its random number, up to which byte that log was durable, below which number the contents of all states were, how many blocks there are, and the name of the format |
| `END` | the same about how far the log goes, written at each commit before anybody hears of it, but without a flush |
| `log-0`, `log-1` | batches of records, the first of which says which log this is; one log counts, and when it is full, what lives is written to the other |
| `data` | blocks of 4 KiB |

The name of the format has a hash over the text `LAYOUT` in `tree.rs` and what the server says about its own. **Whoever changes what is
written changes that text.** Outside of the store, `has-store` in the data directory says that there was one. A store of another name is refused, and none of its files is touched ([RELEASE.md](RELEASE.md)).

## Who may fill it

A machine that has more than twice of what is then free may not grow (`may_grow` in `crates/base-server/src/stored.rs`): its commands get 507, it goes on in memory, and it is stored again once it has less. Before, one machine could fill the store in small steps, and no new one could be made. From 15/16 on nothing new is made at all, which now takes at least eight large machines together. With `--multi` each customer has a store of its own.

## Machines with very many files

What describes a machine is mostly its files: 6.6 MB for 100,000 of them. From 64 KiB on the server cuts it into parts of 2 to 4 KiB and keeps them as pages of the machine (`crates/base-server/src/parts.rs`). Where it cuts depends on what is written there and not on its place, so
one appended line leaves nearly all parts as they were, and copies share them. The log then has only the list of parts. A part is recognised by its SHA-256, and the whole has a checksum of its own.

Measured with many.py on ext4 in a virtual machine, 4 CPUs, 20 separate machines with 100,000 files each and 50 copies of the first, one run each, store of 6 to 7 GiB:

| | `files` | `tree` before | `tree` |
|---|---|---|---|
| written for `echo x >> f`, separate machines | 28.3 MB | refused from the 14th machine on | 0.04 MB |
| its time, p50 / p99 | 48 / 90 ms | - | 44 / 68 ms |
| written for the same in a copy | 4.2 MB | - | 0.03 MB |
| start after a kill, 70 machines | 12.8 s | - | 10.7 s |

With 3 machines and 5 copies, 5 alternating rounds, the median of p50 is 44 ms with both stores: most of that time goes into describing the files, not into writing.

## Which log counts, and whether it is all there

`src/valid.rs` decides it, a pure function of the two places in `SUPER` and the beginnings of both logs. A thread in the background writes `SUPER` again right after a commit, but not within 2 ms of the last time, nor for more than a fifth of the time on a slow disk; always
after what it speaks of is durable, and at the end of the server. So it lags behind the log, and never runs ahead: a log that ends before the byte in `SUPER` has lost something, a log older than the one named is an old
one, and contents that `SUPER` speaks for were there. `END` closes the gap for a process that is killed: what it wrote there is in the page cache. After a loss of power it may be an old one, and then says less. If `SUPER` itself is the old one, the third batch of the other log proves that this counts. A rewrite writes it as soon as `SUPER` has named the new log, and a start where it is missing, so that it is there before anything goes over the older log.

States are numbered, and the notes speak of contents by these numbers. A start goes on above every number that a note or the log has: a note from before it may still be on the disk after the next loss of power, and must not speak for what came later.

Whatever would be bad news is read a second time, from the disk itself: one outdated answer changes nothing.

Proven with Kani (`verify/edges/kani.py`, crate `snowglob-store`), for all numbers, of `choose` and a model of the disk beside it: after a crash at any moment the right log is taken; with one thing as it was earlier or
unreadable (a place, both, a log, the end of the log) the start is refused or right, except for a log that lacks only what came after the last note. Not covered by the proof: that `tree.rs` writes in the order the model
assumes. That is what `tests/power.rs` is for.

## What a start does about damage

Each batch, each place in `SUPER` and each page has a CRC-32C. This finds damage, not somebody who forges it.

| Seen | Done |
|---|---|
| A file is missing or shorter than it was made | refused, nothing changed |
| A batch can't be read and a later one can | refused, nothing changed |
| One place in `SUPER` can't be read | the other place and the logs say enough, and the start puts it right |
| A log is as it was earlier, or can't be read at its beginning, or ends before the byte that `SUPER` says | refused, nothing changed |
| The whole store is missing, and `has-store` is there | refused, nothing changed |
| Neither place in `SUPER` can be read | refused, nothing changed |
| The log ends in a batch that can't be read, behind the byte that `SUPER` says, and nothing follows | taken for a write that the loss of power interrupted, never acknowledged: goes on without it |
| Contents of the last batch are missing, and `SUPER` doesn't speak for them | the same. Mostly that batch goes, but see below: more can go |
| Contents of an older state are missing or wrong | the store opens; whoever loads that machine gets an error, the others work |

With the server, a session whose contents or whose template can't be read keeps its name and answers 409 with the reason, until the directory is put back, the session is deleted, or `--accept-loss` gives it up.
Refusals can be passed with `--accept-loss`, all but a missing `SUPER` or one without a readable place: save a copy of the directory first.

**What no start can see:**

* A whole data directory as it was earlier. Nothing in it contradicts the rest; `files` can't see it either. Whoever puts back a copy goes back to that moment.
* After a loss of power: a disk that loses what it had confirmed in the last milliseconds before it (2, or five times what a write takes). After a stop in order nothing is excepted.
* A data directory of which only a few files arrived, `has-store` and the store not among them, looks like a new one.
* The end of the log and `END` lost together, right after a kill.
* A later batch behind a hole is looked for within 64 MiB. That matters only behind the byte that `SUPER` says.

**Found and not repaired, 26 December 2026.** For this reason `tree` is not the default. `tests/power.rs` cuts the power and damages one block as well (`one_thing_is_damaged_as_well`). Of about 337,000 such disks, seeds 1 to 3, 172 came up in an older state without a word:

* 14: the newest batch is damaged before `SUPER` or `END` speaks of it, and blocks that it had freed are already written over. The state before has then lost its contents too, and goes as well. Not repaired.
* 158: a start leaves out an unfinished end and writes the log anew, and the power fails in that. If now a block of an acknowledged state is damaged, contents or the end of the old log, only the new log knows that it was whole, and `SUPER` doesn't name that one yet. Noting first what was looked at was tried and is wrong: after an honest loss of power it spoke for contents that were missing.

In none of the 172 was it a block of `SUPER` or `END`. With one thread, eight steps in each of three lives and **every** block of every disk damaged in each way (`everything_of_a_small_store_is_damaged`, seed 1), 78,700 disks, none was wrong: both finds need several writers or more steps. The search takes one thing for granted: if a cut at an earlier moment leaves the same disk, nobody can tell, and what counts is what had been acknowledged by then. That is so for every store that flushes once for each commit. Not searched: two damages, a flush that lies, a block that changes while the server runs.

Controls: with one of the four known repairs taken out, seed 1 finds far more, and of kinds that don't occur otherwise. 64 are wrong with all of them in place; 854 if a log that is too short is taken, 897 if contents may be missing that `SUPER` speaks for, 218 if numbers of states come again, 170 without the third batch.

**The same for `files`.** `crates/base-server/tests/disk/search.rs` treats both stores alike, over the API: 40 steps with copies and deletions, a cut at any write, in one case of three another one while the server starts, and one page of any file damaged. `SNOWGLOB_SEARCH=40`, seeds 13 and 14:

| | `files` | `tree` |
|---|--:|--:|
| power fails: disks | 6,362 | 6,400 |
| wrong without a word | 0 | 0 |
| power fails, a page damaged: disks | 17,210 | 16,798 |
| wrong without a word | 35 | 61 |
| a page damaged after a quiet second: disks | 6,349 | 5,960 |
| wrong without a word | 0 | 0 |
| the oldest thing missing, ms before the loss of power | 5 | 5 |

Not counted as wrong, by the rule above: 1,793 and 1,766 disks were compared with an earlier moment, because a cut there leaves the same disk. In both everything that was missing had been acknowledged within the last few milliseconds. So `tree` is worse here, but not of another kind; what goes back further was found by `power.rs` only, which has more writers and a fuller store, and which `files` can't run. Control: with both refusals of a log that lacks something taken out (`whole` in `wal.rs`, `top > log.end` in `keep.rs`), `files` has 770 wrong of 2,587 with a cut and 13 of 942 with damage alone (`SNOWGLOB_SEARCH=12`, seed 5).

**Measured again, 28 December 2026, on main c4f9cabc; the numbers above are of d69efc8 on another branch and are not those of main.** c6e9ebb5, which brought this section, brought with it a repair of 1774997: a rewrite that a cut stops over the older log, while `SUPER` is as it was before, took acknowledged states back. `tests/tree.rs`'s `a_rewrite_that_is_cut_off_takes_nothing_with_it` fails on main before it (ed996829, state 1 where 2 was acknowledged, with `SUPER` and `END` as they were before, also when both places of `SUPER` can be read) and passes now; with only the cut it passes on both. The searches below don't find that case, and none of what they find is repaired by c6e9ebb5:

* `tests/power.rs`, `one_thing_is_damaged_as_well`, 20 rounds each of seeds 1 to 3 (`POWER_ROUNDS=20 POWER_WRONG=1000000 POWER_SEED=n cargo test --release -p snowglob-storage --features tape,native --test power -- --include-ignored one_thing_is_damaged_as_well`): 1,216 wrong of 607,327 disks (340, 493, 383), about three times as often as above. Damaged was always a block of `data` (885) or of the log (331), never `SUPER` or `END`. Under way at the cut: a rewrite of the log 904, a write of `SUPER` 284, something else 28. Before c6e9ebb5 this test doesn't build, because what it records came with it; so there is no before. Why there are more than on d69efc8 is not known yet: `tree.rs` and `power.rs` have changed since (among them 9f0268ff and 830af164).
* `crates/base-server/tests/disk/search.rs` (`SNOWGLOB_SEARCH=40 SNOWGLOB_SEARCH_SEED=13` and `14`, `disk::search::power_fails_at_any_moment_delta` and `_tree`), once on each side, one after the other on the same machine. Disks and wrong ones without a word, seeds 13 and 14 together:

| | `files` before (ed996829) | `files` now | `tree` before | `tree` now |
|---|--:|--:|--:|--:|
| power fails | 6,343: 0 | 6,357: 0 | 6,400: 0 | 6,400: 0 |
| power fails, a page damaged | 17,205: 13 | 17,122: 26 | 16,838: 85 | 14,539: 125 |
| a page damaged after a quiet second | 6,362: 0 | 6,384: 0 | 5,951: 0 | 5,969: 0 |
| the oldest thing missing, ms before the loss of power | 4 | 5 | 6 | 16 |

  Before, the search came from c6e9ebb5 onto ed996829 unchanged; the server's code is that of main. One run per side couldn't tell whether `files` now loses more; five rounds in turn, seeds 13 and 14 each, on the same machine with nothing else running, say it doesn't. Wrong with a cut and a damaged page, seeds 13 and 14 together, round 1 to 5: before 20, 23, 25, 32, 21 (121 of 86,280 disks); now 22, 31, 22, 15, 24 (114 of 84,920). The oldest thing missing was at most 31 ms old before and 36 ms now, within D2.1's half second; with only a cut, or only damage, 0 on both sides. All that was missing had been acknowledged at most 16 ms before the loss of power, together with damage of the newest pages: the case D2.1 of [the contract](STORAGE_CONTRACT.md), which can't be noticed. The counts vary from run to run, because what is cut are recordings of a server that runs in real time: a review had 91 wrong at seed 13 alone on 65afb40c, the oldest 9 ms, where this run had 67 and 8. The test asserts that none is wrong, so with damage (`SNOWGLOB_SEARCH` set) it fails, on both stores and both sides; in the suite it runs without damage and passes.

A proposal that would replace all this, a log that is the only witness, is modelled in [verify/chain](../verify/chain/README.md).

## Tests

* `tests/power.rs` (with the feature `tape`, which records what is written): the power is cut at every point, with writes torn and
  exchanged, also with writes that fail and within a rewrite of the log. Two controls take away a flush, and the caution after a failed write; both are noticed.
* `tests/tree.rs`: copies, a full store, a foreign format, a lost switch to the other log, commits at the same time; `an_older_file_is_noticed`: each
  file as it was at each earlier moment, or zeros, or missing; and
  `damage_is_never_silent`: random damage at random places, 400 times, `DAMAGE_ROUNDS=60000` for more.
* The server's `each_call_to_the_disk_fails_tree`: one or more calls fail, or one read is outdated (`SNOWGLOB_DISK_CASE="Stale N 1"`).
* arch/hosts/damage: eleven kinds of damage to the directory of a stopped server, for both formats.

What the notes cost, 26 December 2026, `examples/commits.rs`, 15 alternating rounds of 3 s, medians, one virtual
machine: one writer 9,497 commits/s with them and 9,658 without, p50 93 and 91 µs, p99 277 and 279; eight writers 14,892 and 15,765, p50 463 and 434, p99 1,434 and 1,364; one
that rests 5 ms after each commit p50 410 and 405, p99 975 and 989. The 5% with eight writers buy that nothing acknowledged is missed without a word.

Until December 2026 this crate also had an append-only log with checkpoints and replication to a second node, which the server never used.
It, its tests, its description and its measurements are in the history: `git show 943993ba:snowglob/docs/STORE.md`.
