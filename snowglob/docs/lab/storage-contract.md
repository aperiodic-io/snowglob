# What storage promises

26 December 2026, a specification, approved by somebody else (native, by reading, on conditions that are in it). It holds for every engine: `files`, `tree`, or what follows. Its shape in Rust is [contract.rs](../../crates/storage/src/contract.rs). Where today's engines do less or something else is said at the end.

## Words

* **Page:** 4,096 bytes under a number. **State:** all of a machine at one moment, its pages and a description (bytes); it never changes. **Machine:** a number that stands for one state, or for none. A copy point is a machine that nobody runs.
* **The caller chooses the numbers of pages** *(proposed, 5c)*. A number is a name, not a place: the engine keeps it as given and never reads a meaning into it. Within a state each number stands once. The description may name pages by their numbers; the engine doesn't look.
* **Head** *(proposed, 5c)*: bytes beside the states of a machine, which say what the machine is (for the server: name, template, limits, owner, access). A change gives it when the machine is made, and may give a new one; a start returns it with the machine. A copy gets a head of its own. It is part of the change in every promise below, as the description is.
* **Change:** some machines get new states or go, together. Changes have an order: the one in which they were taken.
* **Durable:** `durable()` has reached the change. **Told:** somebody outside of the store has heard that it is durable, or was shown a state by a start.
* **Crash:** the process is killed or the power fails, at any moment, also during a start, any number of times. **Damage:** bytes that were durable are different, unreadable, or as they were earlier.

**What we take from the disk.** What was confirmed by a flush stays. What was written and not confirmed is, for each sector of 512 bytes, there or as before, in any order; after a kill the next process sees it, though it may still go. A new, renamed or deleted name is certain only after a flush of its directory. After a failed flush nothing is known of what was written to that file since the last good one, and a later good flush proves nothing about it. A disk that lies about a flush counts as damage.

## A. Acknowledged

**A1.** A change is acknowledged when `durable` has reached it, and never before all it needs is certain: its record, its contents, the contents of the state it was made from, and the names of files.
**A2.** Nothing else is acknowledged. That `take` has returned means only that the change has its place.
**A4.** *(5c, approved by review 4 on 27 December 2026)* **What `take` returns is a place, not a state.** A change is made from the newest state of its machine, also one that isn't written yet: the engine keeps them in order. A copy is made of a state that is **durable**: whoever copies waits for it first. So no engine has to make a state before it is on the disk (`tree` can't), and no change names a state that a crash could take back. **A state refused for lack of room (E1) is not left behind:** what was placed on it goes into the next change of the machine, so a refusal never leaves a later change naming a state that isn't stored (`tree`: `Todo::then` in staged.rs). **`tree` refuses a state only for a full share or a full store, never for a write that failed:** that one it repeats until it works (`Tree::insist`), while it acknowledges nothing and `trouble` says why; a change to that is a change of this contract. The log has one order for all, so a record that couldn't be written isn't refused alone: none behind it is durable before it. Tests: crates/storage/tests/staged.rs, `a_refused_state_goes_into_the_next_change` and `a_refused_change_leaves_no_later_one_without_it`.
**A3.** *(5c, approved by review 4 on 27 December 2026)* **Staging and waiting are apart.** `take` places a change and never waits for the disk; it calls nothing of the system but to wake a thread. The one call that waits is `wait(upto)`. **Whoever tells anybody outside of the process of a change has called `wait` for it and seen `true` before.** So a kill between `take` and that `wait` may keep the change or not (C2), and a kill after it keeps it. A test kills a process at random moments between the two and after, and checks both (crates/storage/tests/staged.rs; a loss of power: the server's search, tests/disk/search.rs). **"Told" is what the server promises in the table below, not every byte a guest sends:** an answer to `fsync` or `sync`, the end of a command, create, copy and delete are told only after `wait`; what a service that didn't sync sends over the network is not, and a crash may take it back as the table says.

The modes of the server differ in **when it asks**, not in what the store promises:

| | asks and waits before | a crash may take back |
|---|---|---|
| `delta` | an answer after `fsync` or `sync`; the end of a command; create, copy, delete | what nobody was told; of services that didn't sync, up to 30 s, or 300 s if they hardly ran |
| `off` | never: nothing is given to the store | everything since the start of the server |
| `ephemeral` sessions | never | the session |
| stop in order | the end (`rest`) | nothing, or it is said |

## B. Copies

**B1.** A state can be the origin of any number of new ones. They share its pages, and the cost is that of the pages that differ and the description, not of the size.
**B2.** No change of a machine, nor its end, changes what is read from any other state, whichever order they come in.
**B3.** A page is read exactly as it was given, or it is an error. Zeros are contents like others.

## C. After a crash, without damage

**C1.** The start succeeds. Only if the disk takes nothing (full to the last byte by somebody else, read-only, failing) may it refuse: then it says so, has changed nothing that a later start needs, and that one succeeds when the disk takes writes again. However many starts were cut short before, they have used up no room.
**C2.** Each machine has the state of one of its own changes: the last one told, or a later one that was taken. That includes "gone" and "never made". Everything in this state can be read.
**C3.** A change of several machines counts for all of them or for none: if one is at this change or later, so are the others.
**C4.** What a start shows is durable before it is shown. So a second start never goes behind the first. A flush proves nothing here: the process before may have been killed after a flush that failed, and then what the page cache has isn't on the disk and counts as clean. So a start shows only what it has **read past the page cache**, or has written again and flushed.
**C5.** Nothing is invented: no machine, page or description that wasn't given.

No order is promised **between** machines that weren't changed together. An engine with one log gives more, a cut through all changes at one place; nobody may rely on it. So **the caller** has a duty: whoever moves something from one machine to another (B gets A's state, then A goes) puts both into one change, or waits until the first is durable before he takes the second. States that were replaced before they were durable needn't be written at all.

## D. Damage

**D1.** With damage in one place (a block, or a whole file that is missing, cut short, or as it was earlier), with or without crashes, a start or a read does one of these:
 (a) **refuses**, names file and place, and leaves every byte as it was;
 (b) **names each machine** of which something told is missing or wrong, with the reason. Its number stays taken, it can only be dropped, and the others go on;
 (c) gives what C promises.
It never gives an older or other state as if nothing had happened.

**D2. What can't be noticed**, and this list is complete:
 1. Damage together with a crash, where **no witness was durable yet** for what is lost. A witness is a note in another block and another file that says how far everything was durable. The engine writes it by itself at most half a second after a change was told, as long as the disk takes writes and we run. If writes fail or the host stands still, it takes longer; `trouble` says so while it lasts. A later change is no witness by itself: it may lie in the same block or file. After `rest` everything has its witness.
 2. The whole directory as it was earlier, or several files that fit together so.
 3. One file as it was earlier, if it lacks only what case 1 excepts. An engine that keeps everything in one file can't have such a witness, and so can't keep D1.
 4. A change made on purpose by somebody who computes the checksums (32 bits; that chance does it: 1 in 4 billion for a block).

**One place** counts until it is found. A start or a read that goes on with a second copy because the first is damaged repairs the first, or says in `notes` that it couldn't: else a second damage, a year later, would be a loss that nobody could have foreseen. Damage in several places is treated by the same means and is searched for, but not promised.

**D3.** What can't be read because of the system (EIO, no permission) isn't taken for damage: it may be gone at the next try. A start refuses and changes nothing; a read is an error. With `accept_loss` it counts as damage, or one bad sector would end the store for good.
**D4.** A store of another format, or one with other contents by its name, is refused like (a). If there was a store and its files are missing, that is damage, not a new store. From an empty directory the engine can't tell, so **the caller says whether there is one** (`Start`): the server keeps that with its own data. `Existing` never makes a store. `New` also takes a directory in which a `New` was cut short, or a store to which no change was ever given, and makes or completes it; anything else is an error, so it never touches a store with something in it. The server makes its note that there is one durable **after** `open` with `New` has returned and **before** the first `take`: so every kill has a way on.
**D5.** With `accept_loss` a start goes on with what can be read, and says what it gives up. No number of an earlier record, place or file then comes to mean something else.

## E. Refused, failed, full

**E1.** A change is refused at `take` or not at all, and then nothing has changed, for anybody. Once taken it isn't refused later: it becomes durable, or the server ends before.
**E2.** A write or flush that fails acknowledges nothing. The same bytes are **written again**, to a new place or the same one, and flushed, until that works; never only another flush. Nobody restarts the server. Whoever waits learns after his patience that it isn't durable *yet*. Reading goes on.
**E3.** `trouble` says since when and why, and ends by itself.
**E4.** A change of nothing but `Drop`s is always taken, also when store, disk or account are full; room for the record is kept free. With a `Put` in it the whole change can be refused (E1). Only a disk that fails, or that somebody else fills to the last byte, can delay that it becomes durable.

The server turns a refusal and a `wait` that ends without success into 507; the first says "nothing was done", the second "could not be stored".

## F. Places

**F1.** A place (block, file, part of a log) is written over or deleted only when **no start that may still come can need it**. Three things together: no machine and nobody who holds a state refers to it; the change that ended the last reference is durable; and a start that finds that change damaged doesn't go back to a state with this place in it without a word. The usual way to the third: a witness as in D2.1 covers that change, and it is durable **before** the place is written over. A later record alone is none: damaged together with the change, it lets a start go back to a state whose place has other contents by then.
**F2.** Whoever holds a state can read it, whatever has been dropped meanwhile.
**F3.** A place in use again is written whole before anything refers to it. What was there before is never shown.
**F4.** Contents of a dropped machine may lie on the disk until their place is used again. There is no promise that they are wiped; one directory belongs to one tenant.

## G. Accounts

**G1.** A stored page counts once, however many states share it, for the account of the change that brought it, from `take` until nobody needs it. Pages of zeros needn't count.
**G2.** A change that would lift an account above its limit is refused (E1), unless it needs no more pages than the whole of it, with all its parts, **really frees**: those that this account pays for and nobody else refers to, no other machine and nobody who holds a state. Pages that a copy still has are not freed.
**G3.** After a start and `charge` the sum over all accounts is the same as before, for the same states. Who pays for a shared page may differ; the server charges in a fixed order.
**G4.** What the store itself needs for a machine is limited too: the description in length, pages by their number. What waits in memory for the disk has a **hard bound**: above it `take` refuses each change with a `Put` (`Room`), whoever asks, for as long as the disk doesn't get on. `wait_for_room` is for those who would rather wait. `Drop`s need no bound, there are never more than machines. One account that is full takes nothing from others.

Not here but in the server: limits of a session, the last fifth for commands only, how many machines there may be.

## Later

After the modularization, not in its landing (decided 27 December 2026):

* **The state of `--store files` into the crate.** Since 5fb20b8 its decisions are pure functions in crates/storage/src/files.rs; the state they decide on (stored state, positions, the list of sessions that go) stays in crates/server/src/keep.rs, under the server's locks. Moving it needs an interface over the server's sessions as large as the code: about 700 lines changed in code that keeps what was acknowledged (estimate of 27 December 2026).
* **Template files, only as we spell them.** `load_templates` in crates/server/src/tmpl.rs deletes every `*.tmp` in the directory and reads every name that begins with `t-`; crates/server/src/run.rs reads `t-` names too. They are written only as `t-{id:016x}`. Session files and the log's segments have a door that accepts their spelling alone (`files::session_of`, `wal::segment_of`); templates need the same. Found by review 4 at 5a369f5, for the owner of the templates.

## Changes to this specification

* 26 December 2026, after the first review (native, of 8a5da88d: not approved, ten points). All are taken over: C1 (a disk that takes nothing), C4 (a flush after a kill proves nothing), the caller's duty in C, D1 (what is found is repaired), D2.1 (until there is a witness, not half a second), D2.3, D3 with `accept_loss`, D4 (`Start`), E4, G2 (what is really freed), G4 (a hard bound).
* Its second look, at d736bb4b: approved on two conditions, both taken over here: F1 (only a witness frees a place) and D4 (a first start that is killed). G2 counts a change as a whole.
* The same day, a **weaker** promise than before, found by the search: D2.1 said that a later durable change is a witness. It is none if both lie in one block, or if the whole file is put back. An engine that writes a witness with each change would keep the old text.

* 26 December 2026, proposed (5c, decided by the coordinating session; A3 and A4 approved by review 4 on 27 December with the two sentences it asked for, the head not yet): the numbers of pages are the caller's, a head per machine, A3. Why: `files` writes the numbers of its pager into its descriptions, and a header of the session beside its states; `tree` and the server's glue wait for the disk in `apply`. With these the same trait carries both without a change of format.

## Where today's engines differ

| | `files` | `tree` |
|---|---|---|
| D1 | `fork_point` and templates are files of their own. A start that refuses may delete a file that was never finished (`t-*.tmp`), though it says that nothing was changed | two losses beyond D2 were known and are repaired, [the reason for this work](simplify.md) |
| D2.1 | half a second | 2 ms, longer on a slow disk; after a kill alone nothing, also if the start is given an outdated read once. leader0-db in `split` may lose the last half second in that case, which the text allows |
| E1 | a state that doesn't fit is refused after it has a position (`lost`) | the same, in the server's part |
| B1 | a copy writes all that differs from the image | as promised |
| F1 | files are deleted when the deletion is durable; its record isn't witnessed yet | the same for blocks: one of the two losses |
| G1 | each copy counts its pages again | as promised |
| G2 | each copy counts all its pages, so nothing gets free by a copy | **was not kept** until 26 December 2026: pages of the state before counted as freed though a copy had them, so an account could grow beyond its limit without end. Repaired in `tree`; `split` still has it. What is left, by reading and not run: a copy that is under way holds a state that no machine has yet, and its pages count as freed. The next copy is refused then, so it is at most one machine's size for each copy that is made at that moment |
| C3 | each session has files of its own | **not kept:** a change can be there for some of its machines after a crash. Nobody was told of it, and the server puts only unrelated sessions together |
| C4 | not looked at yet | not looked at yet |
| D4 | the server knows from its own files | the same, by a note beside the store |
| D (a loss of power by itself) | **was not kept** until 26 December 2026 (b9cd85f): if the power failed just after a checkpoint, and the log ended with a state from while it was written, the whole session was reported as damaged. Loud. Found by the search, 2 times in 200 recordings | **was not kept** until 26 December 2026: killed just after it had changed to its other log, `tree` read a SUPER that only the cache of the disk had; the start after that could write over the log before, and a loss of power then left a store that was refused although nothing was damaged. Loud, and rare (3 of about 2,000 recordings of the search). Repaired: the start writes SUPER again first |
