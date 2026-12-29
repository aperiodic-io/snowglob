# Simplify first (from 25 December 2026, 21:45 UTC)

Simplification has priority over features. Reason: the second [outside review](outside-review-2.md) and our own keep finding faults of the same few kinds, and each repair has been one more
exception in a list. Rules: a step deletes or replaces, it adds no feature; behaviour stays the same, shown by the tests there are and by one that compares old with new; one logical change of up to
about 400 lines at a time, by the merge queue (`scripts/queue.py`), each on the newest main. What a design makes unnecessary is deleted in the same step.

**23:30 UTC:** train 4 is on main (1c3ddfb0); from here every step is built on it. 3c is answered: neither library is taken (host-kernels.md), server and broker share one file of rules instead (1315ecd1).
Tonight's train 4 and the batch 4b after it go ahead: they close serious holes. Of train 4's 307 commits, about 35 touch what is rebuilt here; only the repairs of the store `tree` (D1, about 100
lines) would be thrown away, and that only if `tree` goes. Tests stay in any case: they are what the new design is measured by.

**1b, 26 December, 07:30 UTC: `files` stays the default for the first beta, `tree` is designed anew.** The search over cuts, orders, second cuts and one damaged block exists (host kernels): 172 of about 337,000 damaged disks start at an
older state without a word. All of them need a loss of power **and** a damaged block, mostly within milliseconds; with one of the two alone no loss is known. A repair tried for the larger group made honest power cuts lose data and was taken
out. That answers the question of 06:20: too many witnesses (SUPER, END, marks, a third batch). Next: the same search over `files`, on the same yardstick; then two pages for a design with one witness, held in a model before there is code. If
it doesn't get smaller, `files` stays for good and its copies are made faster.

**1b, 26 December, 06:20 UTC: a second loss in `tree`, the condition gets harder.** After a crash and with one old or damaged block a start could go back to an older state without a word; found by native, repaired in ce56ea5f, cleared.
The first review had taken this for more than we promise, wrongly. `tree` becomes the default only when one search over cuts, orders of writes, a second cut and one damaged block finds nothing, and does find each known loss with its repair
taken out; then the six hours. The date no longer counts. `files` goes a week after the switch at the earliest. If another loss turns up, the design is questioned, not repaired again.

**1b, 26 December, 05:20 UTC: aa2a604b is refused, a correction to the paragraph below.** Native, who had to approve the specification, found that acknowledged state can be lost without any damage: a server starts, the power goes within
about 30 s while something is written, and at the next start state numbers are taken for flushed that were given out twice. The model of the disk and the simulated power cuts were weaker than a real disk in this place. The repair is one
line (4f6a15ce); its author can't clear it, host kernels and the first review look at it. The power test must find this fault by itself, and the long run starts again with the final commit.

**1b, 26 December, 04:35 UTC: `tree` meets the conditions by its author's tests** (host kernels, aa2a604b, not reviewed yet): starts without a word 3 of 1,152 (`files` 4 of 1,284), the outdated read is repaired, no refusal leaves files
behind, simulated power cuts and kills green, the choice of the valid log is proven on a model of the disk. It costs 2 % of commits/s with one writer and 5.5 % with eight. It becomes the default after the review, the approval of the
specification by native, and install's long run with this commit; `files` goes a round later. To be measured: the description of all files has room in a 64th of the store only (150,000 files with long names don't fit 4 GiB).

**On main since 26 December, 04:10 UTC: 1a, 3a and the first part of 2a.**

**Decided on 26 December, 02:30 UTC. 1b: `tree` becomes the one format, on a condition,** the other way round than assumed below. Install's five rounds (0f875443, `arch/install/README.md`), `files` against `tree`: first copy of a
machine with 256 MiB of new files 630 and 52 ms, copy of a running Postgres 140 and 38 ms, a commit p50 7.2 and 7.3, p99 148 and 8.5 ms, disk with 50 Postgres copies 2,393 and 706 MiB. Against it: `tree` starts silently wrong from
damaged directories in 164 of 1,166 cases (88 with a repair), `files` in 4 of 1,284. Condition: no more silent starts than `files` in any kind of damage, the known fault with outdated reads repaired, by 27 December, 12:00 UTC
(host kernels). Otherwise `files` stays and `tree` goes. Until then `files` is the default, and nothing is deleted.
**3b: our own HTTP parser stays.** Of 19 bad requests that it refuses, `httparse` refuses 3 and `ureq-proto` 9; both let a doubled `Authorization` through.

**Handing over a change by its hash**, though each session pushes to one branch only: commit it alone on the newest main (a work tree of its own), then, on your branch, `git merge -s ours --no-edit HASH`
and push. That changes no file of your branch, but the commit is on the server with nothing below it but main. Review and queue take that hash (`git fetch`, then `queue.py land HASH`). Patches applied
with `git am` get another hash, and the clearance is lost.
**From then on the branch is a carrier only:** git takes the commit's main for merged, though its files aren't there, so a later join would lose them without a word. Work goes on in work trees made from
the newest main, never from the files of that branch; unfinished work of the branch comes over as patches.

**26 December, 13:45 UTC. On main: 2b's first part and the rest of 2c** (rounds 3 and 4, 43425ae4). Decided since:

* **2b, the rest: gifts are removed, not rebuilt** (a branch since removed). They bring 10 % on `grep -r` and nothing shown on nine other programs, and need a list by hand that had a hole (K3), a shared mapping and rules in the proofs. The loss on `grep -r` is accepted.
* **1b, storage becomes a crate with a written contract**. Then `files`, `tree`, and pages in a file of their own with the index in the user's `leader0-db` or in `redb` go through the same tests and measurements. Taken is only what is nowhere silently wrong, loses at most 5 % and leaves clearly fewer lines of ours. `tree`'s new design (approved as a model for one damage at a time) isn't built before that.
* **6, confinement as a crate of its own**, after 2b and 2d: a contract for each kind of process, then moves only, with the filters read back from the host bit for bit the same, then one table of rules. The process for images (7) is its first new user; a trial of `mseal` belongs to it.
* **7, images are fetched and unpacked in a process of their own**, confined, for one image. Today a thread of the tenant's server does it.
* **Proposed, not decided:** the boundary between kernel and worker as a crate (`place.rs`, `enter.rs`, `pagestate.rs`), resources (`room.rs`, `sched.rs`), the entrance (`front.rs`, `door.rs`, `http.rs`, `auth.rs`; first the question whether a ready proxy does it), `crates/lab` out of the workspace.
* **Not taken from a report on reuse:** gVisor or LiteBox as a base, `erofs-rs`, `oci-client`, LFI; `landlock` and `seccompiler` stay as decided in 3c.

| Step | What | Done when | Owner |
|---|---|---|---|
| 1a | Delete what the product doesn't use in `crates/store`: `store`, `repl`, `chain`, `log`, `page` and what only they need (about 4,400 lines; `tape` stays, `tree` uses it, corrected on 25 December) | builds, all tests; what else needed them is named | host kernels |
| 1b | One storage format. `files` is meant to stay. First measured, both sides on one machine, 5 rounds: first copy and commits of Postgres, SQLite, start after a kill, 12 CI jobs. **Not deleted before the coordinating session has seen the numbers** | numbers, then decision | install, with state's notes |
| 2a | **Memory that counts itself.** Collections of the kernel whose size a guest decides live in one type that charges machine and customer when it grows and gives back when dropped; a plain `Vec` there doesn't pass a check. `/proc` texts are made when read | the list in K2 is empty, or each rest has a figure | conformance |
| 2b | **Shortcuts that expire by themselves.** A gift or a pool carries the numbers of the file's contents, of the rights and of the mappings it was made with; whoever changes one of these counts up inside the only function that can change it. `changes()` with its list of calls goes. Each shortcut is measured alone; one that brings less than 5 % on real programs goes | K3 can't be written any more; the numbers per shortcut | engine. **Ended otherwise, 26 December:** gifts are removed instead of rebuilt, and `changes()` with them ([why, and the loss on `grep -r`](shortcuts.md)); the pool and learned touches stay |
| 2c | **A page that can't be read is an error, not zeros and a mark.** `Result` instead of `LOST`, a checksum for each page of an image on the disk, checked at each read | `take_lost` is gone; cost measured | faults |
| 2d | **One owner of page state** ([plan 4.1](verification-plan.md)): `pagestate.rs` with private fields. After 2b | nothing else can change the frame behind a page | native, host kernels |
| 3a | Our own SHA-256, HMAC, JSON and checksums in the server give way to the libraries that are linked already | old and new compared on random input, then the old ones deleted | host kernels, after the specification of 2d |
| 3b | HTTP: whether `httparse` or `ureq-proto` can carry the server and the outbound filter, shown on the cases of S3 and O6 first | decision with evidence | install |
| 3c | Rules that confine processes: `landlock` and `seccompiler`, each only if the proven filters stay equal (`verify/filters` compares them) | the same calls allowed, shown | host kernels |
| 4 | The CI runner, on this base | its row in open-work | faults |
| 5 | Large files split along their owners, one at a time, when nobody else works in them; moves only, no changes in the same commit | | each owner |

**References.** gVisor's tests of system calls (Apache 2.0): the same programs natively and here, differences go on the list; conformance, after 2a. Firecracker's jailer for the order in which a
process is confined. CapybaraKV for a proven log. Code is copied only where the licence allows it, with credit; projects under MPL or GPL are read, not copied.

**Not done, and why:** a library for stored state (`postcard`): it replaces the reading of bytes, not the rules about them, and changes the format once more; first the constructors that can't build a
wrong state. Overflow checks in release builds: when two rounds of random calls find nothing new. The web console as a program of its own: after the first release.
