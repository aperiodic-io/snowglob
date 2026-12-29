# Proposal: a copy in the store `files` builds on the last copy

26 December 2026. A design, no code and no model. `files` is the store that stays, whatever becomes of [`tree`](store-chain.md).

## Today

A copy is stored as a file `t-NUMBER`: all pages in which the machine differs from the **image** it came from. The next copy of the same machine differs from the image in the same pages and writes them all again. With 256 MiB of new files that takes 277 ms for the first copy and 267 for the second, on this machine (firstcopy.py, five alternating rounds): in one run with `strace` 60 ms for writing, 124 for the flush, about 120 for reading and checksums in memory, by subtraction. Each copy takes 256 MiB of the disk.

A file `t-` can already name another one as its base: that is how a copy of a copy is stored. Only the machine that was copied stays on the old base.

## The change

**After a copy the parent goes on from the file of that copy**, as if it were a copy itself. The next one then writes only what changed since.

1. The copy is stored against the parent's base, as today: written beside, flushed, renamed, the directory flushed.
2. The records that create the copies go to the log, as today. **New: with them a record "from here on the parent's base is `t`".** Both are in one commit; before it nobody hears of the copy.
3. What the parent logs from there on, and its next checkpoint, are differences to `t`. A checkpoint is a new file each time and names its base, as today.

What the parent changed between the moment of the copy and that record is found by comparing with `t`, not by remembering: the first record after it has every page that differs. That also covers what we change in a copy on purpose, such as Postgres' random numbers.

**The first copy stays as slow as it is.** Its pages are in the log, or in a checkpoint of the parent. If the parent has rested and that checkpoint is up to date, `t` could name it instead of writing it again; that is a second step, and it makes a session's file one that others need.

## What a shared file means

| | Today | Then |
|---|---|---|
| **Deletion** | `t` goes when its last copy is gone and that is durable | the parent needs it too, and each later copy. Deleting all copies frees nothing until the parent has moved off. The rule itself stays: whoever needs a file holds it (`Arc`), and it goes when nobody does; then perhaps its base |
| **A crash before the record** | a file that nobody names; the start deletes it | the same. The parent's last state counts, with its old base |
| **A crash after it** | copies are there | the same, and the parent's checkpoint is older than its new base. The start reads that against the old base, then the records in order, those behind the new one against `t`. So the log holds `t`'s place until the parent has a checkpoint behind it, and **the old base may go only then** |
| **Independence** | nobody writes to a `t-` | the same: a file is never changed after its rename. Parent and copies write to files of their own. Memory is shared as with a template: read-only, copied at the first write |
| **What was deleted** | in the copies' files | in `t` as well, for as long as anybody needs it: a file that the parent deletes after a copy still takes room |
| **Damage** | a bad block in `t` stops its copies | it stops the parent and all later copies too. They answer 409, nobody else does. More sessions hang on one block than today; with `tree` that is so as well |
| **Limits** | a copy counts what differs from the image | must stay so: what a session is charged for is what differs from the image, not from `t`. Otherwise a guest gets room by being copied |

**The chain must not grow without end.** A session copied each minute would hang on thousands of files, with pages that nobody sees any more. So: at most 8 files, and no more than twice what the parent has in use. Beyond that its next checkpoint is written against the image, in the background, which costs what a copy costs today, and no copy waits for it. Copies that exist keep their files. 8 and 2 are guesses to be measured.

## What would have to be shown first

* **Tests that must fail without the piece they guard:** the old base deleted too early; a start between record and checkpoint; a copy, then a change in the parent, then a copy, and all three compared with what Linux has; all copies deleted, then the parent started again; limits after ten copies; a damaged `t`.
* The search in `crates/server/tests/disk/search.rs` with many copies of one session, a cut at any moment, and one damaged page.
* **Speed:** the second copy of the case above. I expect the 256 MiB to be neither written nor flushed; whether they still have to be compared in memory depends on parent and copy having the same frames, which I haven't checked. If they are compared, about 120 ms stay, and then this isn't worth it. **Measure that first, with ten lines that are thrown away.**
* Start after a kill with a chain of 8, against today.

## Recommendation

Not for the first beta. It helps whoever copies one large machine again and again, as an agent that branches does, and nobody else. It touches the order of deletion, which has held so far. If `tree` is built as proposed, this isn't needed: there a second copy takes 41 ms, and the first 53.
