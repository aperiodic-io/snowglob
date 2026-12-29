# Proposal: the log is the only witness of the store `tree`

26 December 2026. A design with a model, no code. It answers the two losses in [STORE.md](../STORE.md), "Found and not repaired".

## What goes wrong today

Whether something was whole is said in five places: the marks in the log, two places in `SUPER`, `END`, and the third batch of a log. Each was a repair, and each has its own order towards the others. Both losses lie between them: a block is used again before a second witness knows of the batch that freed it; and a start that writes the log anew has a witness that nobody names yet.

## What others do

| | What says that it was whole | A block is damaged at a loss of power |
|---|---|---|
| SQLite, write-ahead log | each frame's checksum goes on from the one before; random numbers tell an old log from this one | [reads to the first bad checksum](https://www.sqlite.org/walformat.html). What follows is left out; the pages we read name no message. Bit errors are [left to the hardware](https://www.sqlite.org/atomiccommit.html) |
| LMDB | two pages written in turn, the higher number counts. A page is used again only if it was freed before the last state but one | no checksums ([source](https://raw.githubusercontent.com/LMDB/lmdb/mdb.master/libraries/liblmdb/mdb.c)) |
| ZFS, intent log | each block names the next one and its checksum goes on by one | ["Checksum errors are ok as they indicate the end of the chain"](https://raw.githubusercontent.com/openzfs/zfs/master/module/zfs/zil.c): the rest is left out, at the first import without a message |

So a chain is the usual way, and nobody of the three tells damage at its end from a write that was cut off. We take the chain, and LMDB's rule for used blocks, and we do refuse if a batch stands behind the bad one, as today.

## The design

1. **A batch says of those before it that they were whole.** It is written when the log before it is durable (as today), and carries the mark: contents of all changes below this number are there (as today). Nothing else says so.
2. **What must come together has one number and stands in one batch.** The mark, what is acknowledged and what a start leaves out move over whole changes, never into one. If a mark could end inside, a start would lose what was acknowledged, without any damage (native built that case).
3. **The last batch gets a follower.** If no other comes within 2 ms, an empty one is written. That is one flush, as `SUPER` costs now, and under load none. The first two batches of a new log get one as well.
4. **A freed block is used again when a later batch speaks for the change that freed it**, not when that change is durable. The later batch must have been begun after the log before it was flushed (rule 1), or this isn't safe.
5. **A start changes nothing that was there.**
   * It takes the longest state of which everything *needed* is there. Contents for which a batch speaks aren't looked at. **Needed is asked page by page:** of a change that wrote two pages, one may have been replaced later and its block used again; the other still counts.
   * It flushes all it has read. If something doesn't count, or the last batch says more than "all before me is whole", it appends one batch: "changes from *i* on don't count", or an empty one. Numbers go on above them.
   * If the last batch is empty and speaks for all, it appends nothing. **So a server that is killed at each start uses two blocks at most.** The exception: a log that has only its first two batches gets a third, for until then it counts only by the link in the other file, and what we show may not hang on that one block.
6. **Three blocks at the end of a log are kept:** two for starts, one for the link. The server begins a rewrite before it would need them; commits wait for it if it must.
7. **The old log names the new one.** A rewrite writes what lives and the rest to the other file, flushes, and ends the old log with a link: number and length of the new one. Commits wait for that, as they do now for `SUPER`. At a start a log counts if the older one links to it, or if it has a batch behind its first two, which only a named one can have. A link is refused unless the other log begins with that number and has a whole chain of that length; the size of the file says nothing. The next rewrite waits for a third batch, so it always overwrites the older state. The number of a log is random, as today, so that an old file is never taken for a new one.
8. **A note in `SUPER` says how long the log was**, for the one thing a chain can't see: a whole log file that somebody puts back as it was earlier. Two places in turn, each with generation, number and length of the log. Written after half a second of rest and at a clean end, only when a follower speaks for everything, and flushed. A start compares it **after** the log was chosen: same generation, then the number must be the same and the log at least as long; a newer generation than the chosen log is refused; an older one says nothing, for a server may die between a link and the next note. One exception: if the log counts only by a link, the note about the log *with* that link is compared in the same way. **It can refuse, never choose.**

| Today | Then |
|---|---|
| `SUPER`, two places, up to 500 times a second, by a thread of its own | becomes the note of rule 8, about once per rest. Besides it the file keeps what never changes: format and size |
| `END` | goes |
| marks | stay, in the log only |
| third batch | becomes rule 3, which holds everywhere |
| rewriting the log at each start; numbers above every note | go |
| `choose`, `newest`, `reached`, `next_state` and their proof | one function, `choose`, over two logs |

New are two kinds of record, "doesn't count" and "goes on there". I expect 150 to 200 lines less in the product. That is an estimate.

**What it still can't see:** if a block is damaged *and* the batch it belongs to has no follower yet, what was acknowledged since the last batch was begun. For one flush per commit there is nothing better; `files` has the same limit, and up to half a second.

**What the note can't see:** a log file that is put back and is not older than the last rest. What came after that rest is gone without a word. A backup or a snapshot of the disk is normally older than that; the test `an_older_file_is_noticed` asks for this.

**Cost.** Not measured, there is no code. A commit has the same two writes and flushes, minus a write to `END` and most notes. These cost 2 % with one writer and 5 % with eight ([STORE.md](../STORE.md)); the design should win that back. Somebody who rests after each commit has the follower where he had `SUPER`. The log fills faster there: 4 KiB for each. Bound: 5 %, measured with `examples/commits.rs`, or it isn't built.

## The model

[chain.rs](../../verify/chain/chain.rs), one file of 899 lines without any code of the store, tries every order of steps for small sizes and demands: what was acknowledged or shown is there, in order and whole changes only; with damage a refusal, or an error for that machine, or all for which a batch spoke; after a file was put back all that a note on the disk covers, or a refusal; without damage never a refusal, and always room for a start.

**It isn't TLC**, but a search of its own: installing TLC means reading a repository that this session has no access to. Whoever approves it should read the search too, not only the rules.

**One step** is: a change is asked for (new contents for one of two machines, for both together, or one is dropped); one block of contents is flushed; a batch, a note or a part of a rewrite is written; it is flushed; the server is killed, and a reader still sees what a loss of power may take; the power fails, and each block that wasn't flushed is there, as before, or torn, in all combinations; a start reads, flushes and writes its batch; its batch is flushed. The damage: one block of a log, of contents or of the notes that is unreadable or as it ever was before; or one whole log file, copied while the server ran and put back while it is down. States are told apart by 128 bits of a hash.

| Changes | Stops | Damage | Blocks in a log | Rewrites | Notes | States | Steps deep |
|--:|--:|---|--:|--:|--:|--:|--:|
| 1 | 2 | one block damaged | 8 | 2 | 1 | 3,584,183 | 33 |
| 2 | 1 | one block damaged | 8 | 1 | 1 | 6,129,512 | 29 |
| 2 | 1 | one block damaged | 8 | 2 | 0 | 15,067,172 | 33 |
| 2 | 2 | one block damaged | 9 | 0 | 2 | 1,413,946 | 26 |
| 2 | 2 | one block damaged | 9 | 1 | 0 | 11,463,580 | 30 |
| 2 | 4 | none | 9 | 1 | 0 | 4,494,919 | 32 |
| 3 | 1 | one block damaged | 7 | 1 | 0 | 22,714,141 | 27 |
| 3 | 2 | one block damaged | 10 | 0 | 0 | 13,459,236 | 26 |
| 4 | 1 | one block damaged | 9 | 0 | 0 | 23,123,598 | 25 |
| 2 | 1 | one file put back | 9 | 1 | 2 | 21,504,185 | 33 |
| 1 | 2 | one file put back | 8 | 1 | 3 | 1,140,024 | 31 |
| 1 | 1 | one file put back | 8 | 2 | 3 | 2,010,270 | 34 |
| 2 | 2 | one file put back | 9 | 0 | 3 | 1,911,884 | 30 |
| 2 | 2 | one file put back | 7 | 1 | 2 | 22,461,033 | 32 |
| 3 | 1 | one file put back | 10 | 0 | 2 | 16,458,657 | 31 |

All to the end, nothing found; 43 minutes and 12 GB for these and the planted faults.

Two machines and four blocks of contents in all of them. "To the end": there is no further state with these sizes. It says nothing about larger ones, and and that matters: with logs of 7 blocks the last fault below stayed hidden, which 8 showed, and so did a planted one.

**What it found in my own design**, each planted in it now:

* The link didn't say how long the new log was.
* A start looked at contents that a later change had replaced, whose block was in use again.
* A start that added nothing to a new log of two batches: when the block with the link was damaged later, the old log counted again, and a change that had been shown was gone.
* A link was lost to a power failure and the server went on in the old log; then the file with the link was put back. The start followed it, and the note said nothing. Hence the exception in rule 8.

Native changed the model on its side and found that a change of two machines, and one of two pages, need rules 2 and 5 as they stand now; and that 15 to 22 % of the starts ended the search because the log was full. Hence rule 6; such an end now counts as a find.

All 24 planted faults are found. Among them today's rule for freed blocks; a start that doesn't flush what it read, the mistake in the repair I had dropped; and for the note: not compared, compared with a log it doesn't name, written before its batch or before the follower, stale, and with one place instead of two.

**Not in it:** batches of more than one block; two damages, or damage *and* a file that is put back; both log files put back together, or `SUPER` with them; a disk that lies about a flush; more than two machines; time (that a follower comes within 2 ms); how a change is cut into pages in the real store. Rule 4 may be stricter than needed for blocks of changes that don't count: native planted a start that frees them at once, and nothing was found.

## If it isn't built

`files` stays. Its copies can be made faster by themselves: a copy writes **all** that differs from the image into a file of its own, each time. For 256 MiB of new files, on this machine, five alternating rounds: 277 ms for the first copy and 267 ms for the second, against 53 and 41 ms with `tree`. In a run with `strace` (307 ms) 60 ms went into writing 256.6 MiB and 124 ms into one flush; the rest, about 120 ms, is reading and checksums in memory, by subtraction. The commits of these pages and the log are 1 ms. (firstcopy.py; install measured 630 and 52 ms on another machine.) A second copy could build on the first one's file: [copies-in-files.md](copies-in-files.md). The first can't be helped that way: its pages are in the log or in a checkpoint of the parent.

## Recommendation

Build it, after native has approved the model and first review this page, beside today's `tree` and not in small repairs; then the same search (`power.rs`, `search.rs`) decides. The first beta doesn't wait for it.
