# The book: a second record of who maps what, kept while our kernel runs

Not a proof. A check in builds for tests (`--features hostile`), switched on with `PK_BOOK=1`: [flake/src/book.rs](../../crates/flake/src/book.rs).
Our kernel decides from its page map, its counts and what it believes a confined process has mapped. The book believes none of them. It is written from the commands that the process's helper carries out, at the one place where they are carried out (`Stub::catch_up`), from each entry into guest code, and from each frame that is given back.

**What it checks,** at every such event, ending the test with a panic that names the processes and the frame:

| | While a program can run in a confined process |
|---|---|
| (a) | no frame that it has mapped is free, or was free since it was mapped. A page counts as mapped until the command that takes it away is done |
| (b) | a frame that somebody may write is mapped by nobody else, but for shared mappings within one machine. Also for two that take turns on one CPU, and for a fork's child, which holds its parent's frames from the fork on, before it maps them (`book::forked`): a right to write that the parent kept across the fork breaks it when the parent runs next |
| (c) | no right to write is older than the last copy of its machine. The copy has the same frame, whether it has mapped it or not |
| (d) | no frame that it has mapped still waits for its contents from the disk |
| (e) | an address space that takes a process prepared in advance has, once it heard what changed since, the same frame for each page mapped there, and may write to it if it is mapped so |

**It notices real mistakes of the engine**, each put back by a switch and none written into the book:

| Switch | Mistake | Test | Noticed by |
|---|---|---|---|
| `PK_NOLIMBO=1` | a frame is given back before other CPUs have lost it | `evil unmap`, 4 CPUs | (a) |
| `PK_KEEPSTALE=1` | `catch_up` keeps a page that moved, though its frame is now another file's, or another machine's | `punch 2000 file` and `pk handed`, 2 CPUs | (a) |
| `PK_NOCOW=1` | fork leaves the parent its right to write | `reads`, 1 and 4 CPUs | (b) |
| `PK_NOSHARE=1` | a copy of a machine leaves the original its right to write | `pk snap`, `pk copied`, `pk rest ... snap` | (c) |
| `PK_COLDMAP=1` | pages are mapped ahead without asking whether their contents are there | `pk late` | (d) |
| `PK_UNCHANGED=1` | what changed since a process was prepared is not looked for | `pk returns` | (e) |

For the third there was no test: `pk rest ... snap` says "10 of 10 copies unchanged" with this mistake when the book is off.

**What it doesn't see**

* What our own kernel reads and writes through its own table (`PK_OLDREAD`): that is `reads` and the model.
* What is in a page. A process with the right frame of the wrong page passes.
* What became of the frames of a process prepared in advance before an address space takes it (`Shadow::install`): a preparation holds no frame, our
  kernel compares numbers when it takes the process and gives no command for those that fit, which is right. From then on they count as mapped, and (e) compares
  them (`fits` in flurry/src/follow.rs). For (e) alone the book asks our kernel: its own list of what is mapped, not the commands and not the host's page tables. Until 27 December 2026 the book kept the time of the preparation, and said (b) about a parent that had
  written to its own page before its child took the process: a false alarm in about 3 of 100 runs of `pk again` with 60 returns on a busy host.
* The same later, at each `catch_up`: our kernel keeps a page whose frame is the one that the file or the address space has there now, compared by
  number, though that frame may have been given back while nobody ran there and come to the same place again (`book::kept`). The book is
  told the frame that our kernel's own page map or the file's has there, never the one mapped: a page kept wrongly then has another, and stays (a).
  The control is `PK_KEEPSTALE=1` with `punch 2000 file` (above). Until 29 December 2026 the book said (a) about such a page, at the shared page of `guest/back.c`, in about 1 of 75 runs of `pk returns` with other seeds on a busy host, and in
  CI once.
* A process that doesn't run and still has a frame mapped that its machine gave up: that is how it is meant, `catch_up` takes the page away before the process runs
  again, and (a) says so if it doesn't. Until 31 December 2026 (b) counted such a process, also of another machine and with its right to write, against a page that was
  kept by number (above) when the frame had come back to it: a false alarm. `pk handed` makes that order of events in every round, between two machines, and
  compares the contents as well; its control is `PK_KEEPSTALE=1`, with which one machine's process writes into the other's file.
* Which machine is meant, but by the place in memory of what its confined processes have in common (`Used`). A machine at rest has given that up, and until
  1 January 2027 went on by the old place. If another machine had got it, a copy of the one at rest counted as a copy of the other, and (c) named a right to write
  that was fine: a false alarm. Now whoever goes by a place holds it. `pk copied` makes that order of events; its control is `PK_NOSHARE=1`.
* A right to write that is too old because of something else than a fork or a copy of a machine.
* A right to write that the parent is given wrongly **after** the fork, on a frame that its child still holds: it is younger than the fork, and the child is
  judged with it only once it has mapped the page and one of the two runs again. Until 30 December 2026 the book knew of the fork only that way, and with
  guests built by glibc 2.43 the child often ended first, so `PK_NOCOW=1` went unnoticed by the book in about a third of the runs on GitHub's runners.
* A right to write that is given wrongly **after** the copy: it is younger than the copy, so (c) lets it pass, and a copy at rest has no process, so (b) sees nobody else. `pk snap` covers this, which compares what the copy holds and runs it; its control is `PK_SHAREDOWN=1`, with which `is_owned` takes a page for ours that the copy has too.
* A program that runs on after its command to stop and before the host has stopped it, if our kernel doesn't wait for it: the book takes our kernel's word for when it entered and left.
* The product: this code isn't in it.

**Cost:** a lock and a few lookups for each page mapped. `reads` does a third to a fifth of the steps in the same time (two runs).

The statements (a) and (b) and the first version are from a review, written at seven places of `Shadow`. It left two points open, a control by a real mistake at the copy of a machine, and private pages within one machine; (c) and (b) as it stands here are the answers.
