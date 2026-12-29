# CI jobs with more memory than the machine has

Status of what follows the first section: built and joined with the integration state 154876de, 2026-12-25. 8582aefb is cleared by the second reviewer (d570237f on its branch); **the repair of the standstill below and the time limit for bringing a machine back came after that and are not.** The first table is from before the join, [the profile](#where-the-cpu-time-goes) from after it. Table, design and prediction were written before. Tool: `pk jobs ROOT N SCRIPT` (fourth patch in `mote/arch/faults/product/f11e803f`), job: `mote/arch/faults/ci/job.sh`.

## What holds on 26 December 2026

The runner stands on the main branch's own account of memory now (`room.rs`, one reserve, one reader). The sections below are older; where they differ, this one counts:

* **Dropped for what main has:** the second account, "prepared files stay on disk" for images below 1 GiB, reading 64 KiB together. [Step 1](#step-1-prepared-files-stay-on-disk) describes the dropped variant.
* **Nobody is ended while somebody else can make room.** Who wants more than there is waits. Machines at rest go to the disk, then the youngest that works; the oldest goes on. One is ended, with the reason, only if all that are there wait
  and nobody can go. That the limit of a *key* is reached still ends the largest at once: that limit is the operator's.
* **A nearly full disk no longer costs a job.** Before: everybody was let in, nobody could go to the disk later, and 4 of 6 jobs were ended. Now, if the disk can't take as much as fits into memory, a job is let in only if all it may need fits: what others from its
  template took, else `--job-mib`, else the machine's limit. The others wait in line, and the server says why, once. `--pause-mib` limits what machines take on the disk; 1 GiB always stays free. Test: `jobs_start_only_if_the_disk_could_take_the_others`.
  *What remains:* somebody else fills the disk while jobs run. Then one is ended after 60 s.
* **Our own heap is bounded.** Over a run of 27 minutes with 20 jobs it was 160 MiB at the start, 250 to 300 from the eighth minute on, 231 at the end. Before a764eb5a it grew from 225 to about 700 and went on growing. One run.

**20 jobs, 8 GiB for everything** (a control group of the host around the server, one run, 4 virtual CPUs): all 20 end, none lost, nothing killed by the host, 1,619 s. Docker with the same limit hasn't run yet.

**Six of the 20 had one test with another result, and it is always the same: `test_runner_restart_on_sigkill`.** Cause:

* The test starts a Python program and allows it 10 s by the time of day. With 20 jobs on 4 CPUs each job has a fifth of a CPU.
* That start, in 20 machines at once, 240 starts on each side:

| | alone, p50 | 20 at once: fastest | p50 | p90 | processor time of a start, alone and with 20 |
|---|--:|--:|--:|--:|--:|
| Docker | 0.9 s | 1.3 s | 4.7 s | 5.8 s | 0.84, 0.92 s |
| mote | 1.1 s | 6.4 s | 7.1 s | 7.9 s | 1.07, 1.39 s |

* So nobody is treated unfairly (the starts take nearly the same time), but each costs 1.5 times as much. With the test itself and Postgres beside it that crosses the 10 s; with Docker it stays just below. If only the tests of `test_master` run in all 20
  machines at the same time, 94 fail in mote and none in Docker; with 8 at once none fails on either side.
* No machine was paused in that run, so the clock has nothing to do with it.
* `test_systemconf...test_all_sections` failed in one job as well. It failed once under Docker too, in the run that serves as reference. That is the project's.

**What a user must set:** no more jobs at once than their own time limits allow. For this project 8 on 4 CPUs is safe and 20 is not. mote can't know such a limit.

**Proposal, not built: hide a pause from the time of day too.** While a machine is paused its own clock (`CLOCK_MONOTONIC`, timers, the job's time limit) stands still already; only the time of day jumps forward, as after the sleep of a laptop. A job could ask, when it is started, that its time of day
stands still as well and stays behind until it ends. Each machine has its own offset, so no copy affects another, and Linux does the same in a virtual machine that was suspended and isn't corrected. The price: the date is wrong by the length of the pauses, up to minutes, for
whoever talks to the outside (certificates, signed requests, the times of files that are compared with others). Therefore only on request, and the answer must say by how much it was behind. It would not have helped the six above, who were never paused.

## The answer

**Twelve jobs that need about 31 GB at their peaks run on a host with 16 GB, started all at once: none is lost, and all 8,016 tests end as in the reference.** GitLab's extension for VS Code, `npm ci` and Jest with TypeScript, 2 workers, each job another commit, 2.6 GiB at its peak.

| 12 jobs, all handed in at once | All done, s | The middle one, s | Lost | Wrong | CPU, s | Written to the disk |
|---|--:|--:|--:|--:|--:|--:|
| mote, all start, pausing | 875 | 560 | 0 | 0 | 3,150 | 40 GiB |
| mote, `--job-mib 2700`: they wait in line | 829 | 475 | 0 | 0 | 3,049 | |
| ... second round | 783 | 536 | 0 | 0 | 2,885 | |
| Docker, only 4 at a time | **663** | **445** | 0 | 0 | 2,463 | |
| ... second round | **634** | | 0 | 0 | 2,367 | |

Two rounds in turn, one with `--job-mib` (*preliminary*). Xeon 2.1 GHz, 4 virtual CPUs, 16 GB of which 13.4 were free, no swap.

1. **The aim is reached, but somebody who starts just as many Docker jobs as fit is faster:** 1.2 to 1.3 times. That is our engine, not the memory: a job costs 254 to 262 s of CPU time here and 205 in Docker. With only four jobs at once the two are equal after the join ([profile](#where-the-cpu-time-goes)), so most of it is the price of many jobs at once. What mote saves is knowing how many fit.
2. **Prepared files stay on disk: 2.6 GB less for each prepared state,** and the server is there in 1.6 instead of 4.9 s ([step 1](#step-1-prepared-files-stay-on-disk)).
3. **With 20 small jobs that fit into memory together, mote is slower and wrong results occur:** 1,662 s against 1,172 in Docker, and in 6 of 20 jobs one test with a time limit fails, none in Docker. No memory was short. See [below](#twenty-small-jobs).
4. One job alone is 17 % faster with the patches from before, eight at once are not.

## Where the memory is

Go build, tsc and Jest in one job, copies of one prepared machine, one run each (*preliminary*), Xeon 2.1 GHz, 4 virtual CPUs, 16 GB, f11e803f with patches 1 to 3. MiB at the moment with most own pages. All results right in every job.

| Jobs | s | Own pages of a job at its peak | Sum of the peaks | Own at once | Private | Written files | Equal between jobs | Confined processes: number, memory, tables | Host in all |
|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| 1 | 24 | 420 | 420 | 410 | 300 | 100 | 2 | 15, 62, 5 | 2,400 |
| 4 | 65 | 324 to 397 | 1,460 | 1,330 | 895 | 401 | 329 | 57, 123, 40 | 3,400 |
| 8 | 156 | 389 to 401 | 3,150 | 2,730 | 1,865 | 802 | 791 | 113, 204, 80 | 4,750 |
| 12 | 247 | 390 to 419 | 4,910 | 4,250 | 2,943 | 1,203 | 1,226 | 169, 259, 120 | 7,300 |

The 1,559 MiB of prepared files are in the last column once, whatever the number of jobs.

* **Prepared files read by the job: 210 of 1,547 MiB** (natively from a disk with an empty cache, what the host's cache holds afterwards, read-ahead included).
* **Equal between jobs: nearly all written files, but only because all build the same commit.** Not to be used: with other commits there is less, and merged pages tell a neighbour what one has.
* **Same contents for 10 / 30 / 60 s** at 12 jobs: up to 2.4 / 1.8 / 1.6 GB, nearly all of it written files. Reads can't be seen on this host, so that is an upper bound. Memory of running programs hardly ever rests: single cold pages would gain little beyond files.
* **Free, but still held: 1.0 to 1.6 GB when 12 builds had ended.** Memory only went back where 64 neighbouring pages were free. With patch 4, 8 jobs: 1,068 -> 163 MiB between others in use, host at the end 5.8 -> 5.1 GB.

**Speed of the patches with many jobs.** One job, 3 rounds: 23 to 25 s without, 19 to 21 s with them. 8 jobs, 2 rounds in turn: 119 and 125 s without, 122 and 124 s with them. **The gain of 17 % is gone when 8 jobs share 4 CPUs**; 3 to 5 % less CPU time is left. Natively one job takes 17 s (once).

Not measured: Docker beside it, Java, Postgres, different commits.

## The design

Simplest first. Each step has a control, and is dropped if its number does not come.

**1. Prepared files stay on disk until somebody reads them** ([built](#step-1-prepared-files-stay-on-disk)). The means exist: a frame can be without contents until it is first touched (`mem/src/cold.rs`). Two faults in it had to be repaired first: a sleeping machine could see zeroes (8fee6883), and one slow page held up all machines (69ce3eac).
*Prediction:* 1.3 GB less, once per prepared state: one job 2.4 -> 1.1 GB, 12 jobs 7.3 -> 6.0. The first job reads 210 MiB, 0.1 s in runs of 64 pages, 3 s one by one (56 us each): so it must read runs.

**2. At a machine's own limit the largest process ends, not the one that asks**, as on Linux. The one that asks waits until the pages are back.

**3. One account for all jobs.** Each machine has its limit, which it never passes, and a grant, which it can use now. It gets more in portions of 64 MiB. At all times:

    prepared files in memory + grants + processes and tables + reserve <= what the host gives us

So there is no race between a program that fills 4 GB/s and a disk that takes 2.5. **Whoever needs a portion and gets none waits at that page; nobody is refused and nobody is killed.** What a job gives back returns to the account at once.
A job is admitted if its limit fits in when it is alone, not if all limits fit in together.

**4. If the account is empty, a job is paused as a whole.**

* *Whom:* the youngest that is not the one waiting; if the youngest itself waits, that one. **The oldest is never paused, so one job always gets on, and all end.**
* *How:* stop its CPUs, write its own pages to one file, drop them. Its prepared files stay shared.
* *Back:* oldest first, as soon as the account has its size and a quarter more; read as a whole, not page by page (1 GB one by one would take 15 s).
* *No taking turns for ever:* a job that came back runs at least ten times as long as its pause cost before it can be paused again, unless the oldest needs the memory.
* *Its clock:* time stands still for timers and time limits inside the job. The time of day goes on when it comes back. The runner's own time limit for the job must count running time only; that is up to whoever starts it.
* *The network:* a connection to the outside may be closed by the other side meanwhile. Jobs that use one are paused last, and it is said in the log.
* *The file:* in the data directory, mode 0600, unlinked as soon as it is open, a checksum for each page, one file per job, never shared by customers. If the disk is full the job is not dropped and stays in memory; the next one is tried.

**5. Only if that is not enough:** written files that rest go to disk before private memory. They are most of what rests.

## Prediction for pausing

This disk, 1 GiB, direct, three runs: written with 2.2 to 2.8 GiB/s, read with 2.7 to 3.0. Through the page cache with `fsync` only 0.3: so direct.

| Per paused GB | s |
|---|--:|
| write | 0.45 |
| read | 0.35 |
| checksums, twice | 0.1 to 0.2 (*estimated*) |
| take frames, map them again | 0.25 (*estimated*: 1 us per page) |
| **together** | **about 1.2** |

Twelve jobs with 2.2 GB each at their peak, 26 GB together, on 13 GB: four can be at their peak at once. If every job is paused once with 1.5 GB, that is 12 x 1.8 = 22 s of the disk. The CPUs have other jobs to work on meanwhile, so I expect **5 to 10 % on the whole run**, against running them four at a time.
**It is refuted** if a job ends for want of memory, if a result differs, if the whole run takes over 15 % longer than on a machine with enough memory, or if a paused job waits longer than the two oldest take to end.

## Step 1: prepared files stay on disk

Two solutions existed: sweep's for images above 1 GiB (`arch/sweep/patches/large`), and mine for all. There is one now, for images of every size.

| Taken from sweep | Taken from here | Dropped |
|---|---|---|
| Unpacking straight onto the disk; images up to 32 GiB; clearing away after a crash or on a full disk; guest threads may `pread64` files that are open already | No lower limit of 1 GiB; a checksum for *every* page, checked at every read; 64 KiB read together | Threads of my own for reading; sweep's end of all reading at 7/8 of `--tenant-mib`, which rolled back machines of large images: reading takes memory like everything else, and the account below sees to it |

* **A template's file is never written again.** It is written under another name, synced, renamed, and opened for reading only. Its name may go while machines use it: the open file stays.
* **A damaged or unreadable page is never shown as zeroes.** The machine that wanted it is told and goes back to where it was before the call. Another one that shares the page is told too. If it can be read again later, it is.
* **Once read, the page is the same frame for all copies**, so the second job reads nothing.
* **A page of a program's code** is a page like any other: it is read before it is mapped.
* **Not built: dropping pages again that were read and never written.** The host drops *its* copy of the file by itself, but ours stays until the template goes. Taking a page away while a thread of the server reads it (storing a state does) would give zeroes, silently, and every reader would need a lock against that. What it could bring here is what the jobs read of the image, about 0.2 of 13 GB. Pausing one job brings more, and is safe.

**A first fault of mine, found by sweep's test `copies_of_copies`:** folding a copy's files skipped pages that were still on disk. A page of zeroes became a hole in the running server and stayed a page after a restart. The number of pages goes into the mark of a template, so copies of a copy counted as damaged, and **acknowledged work was gone** (5 of 5 runs; repaired, 4 of 4).

**Memory and start**, benchmark's CI image (2.7 GiB of files, Mailman and Postgres), Xeon 2.1 GHz, 4 virtual CPUs, 16 GB, 3 rounds in turn. "All in memory" is the same program with `MOTE_EAGER=1`.

| | All in memory | On disk, cached by the host | On disk, cold |
|---|--:|--:|--:|
| Start of the server, s | 4.6 to 5.2 | 1.5 to 1.6 | 1.95 to 2.0 |
| Our memory after it, MiB | 2,732 | 98 | 98 |
| ... after Postgres has started | 2,732 | 190 | 190 |
| Postgres ready, s | 2.1 to 2.5 | 2.2 to 2.4 | not measured alone |

**2.6 GB less for each prepared state** where 1.3 were predicted, as this image is larger.

## Steps 3 and 4: the account and pausing

**The account** (`server/src/room.rs`) reads what the host has free and what every control group above us allows, up to 50 times a second. `--tenant-mib` can only lower that. A sixteenth stays in reserve, at least 128 MiB, at most 1 GiB. If the limit given is above what is there, the server says so when it starts.

**When memory runs short,** in this order:

1. Free pages that were kept for the next program go back to the host.
2. A machine that wants more *waits*, and takes no CPU. Its own time limit waits with it.
3. A machine that does nothing goes to the disk, then the youngest that works. The oldest goes on. Also when memory is not short, but somebody on the disk needs more than there is.
4. A new session waits with its first request until there is room for what the last eight sessions of its template needed at most. `--job-mib` is the first guess. Waiting does not count as running time.
5. Undo histories go, those of unused sessions first: what only an undo needs holds pages that can't go to the disk.
6. **Only if all that are there wait and nobody can go to the disk, one is ended,** with `out of memory of this server` in the answer. If others on the host took the memory, or the disk is full, only after 60 s.

**What somebody notices of a paused job:**

* *Its client:* the request takes longer, nothing else. The time limit of the request stands still.
* *The time inside:* timers and time limits stand still, the time of day jumps forward when it comes back. A program that measures with the time of day sees the jump.
* *Connections between programs of one job* stand still with it. *Connections to the outside* stay open on our side, but nobody answers meanwhile: the other side may give up.

## What the tests found

| Fault | Found by | Now |
|---|---|---|
| Whoever got no memory for 10 s was ended: 17 of 20 jobs | benchmark's run with a limit of 11,000 MiB | It waits. Ended is only who nobody can make room for |
| **Everything stood still for good:** four jobs on the disk, and the room they needed was held by jobs that had ended | the first run with the 12 heavy jobs | Whoever does nothing goes as soon as somebody needs the room |
| Written files were not counted: a job with 90 MB of them counted as 0.2 | the test for the fault before | Counted at most ten times a second and for at most 1 % of the time |
| Pages that an undo would need can't go to the disk | the same | Undo histories go before a program is ended |
| Acknowledged work gone after a restart | `copies_of_copies` | see step 1 |
| With durability on, no machine could go to the disk: the store holds every page as well | the test above with `--durability delta` and `--store tree` | The store's own references are known and don't count as somebody else's |
| **Page tables were in no account:** 8 machines that only look at memory took 630 MiB of them where 300 were allowed for everything | second reviewer, by reading; the test failed first | They count, with 192 KiB for each confined process: 159 MiB at most |
| **One machine that doesn't stop held up all others:** 25 s | the same | After 100 ms another one is asked: 8 s with the same planted fault |
| **Everything stood still for good, once more:** all machines with work were held on the disk, and copies had left pages behind that nobody sent | `copies_of_machines_on_the_disk`, random copies, changes and deletions against a model; it hung | Held machines are sent again if they have more; if nobody can go on, the youngest is ended with the reason. 4 of 4 runs, up to 253 of 292 steps with a machine on the disk; the control finds wrong data 3 of 3 |
| **A machine was ended and nobody was told:** if none of its requests ran at that moment, the next one found its programs gone and answered as if nothing had been. The repair of the standstill made this more frequent | `copies_of_machines_on_the_disk`, 1 of 9 runs; then `who_was_ended_while_nobody_asked_is_told`, which failed each time | The next request is refused with 507 and the reason and has not run; in copies too. **Not after a restart of the server:** the reason is not stored |
| **One machine on the disk that somebody has in hand held up all others:** bringing it back waited for it without a limit, 51 s for ten turns of the others | the list below; `one_that_cannot_come_back_holds_up_nobody`, which fails without the limit | After 100 ms the others are asked first, and it again a second later: 11 s |
| One machine that read all of a large image left nothing to the others, and the next one that looked at a page crashed | `an_image_larger_than_4_gib`, after the join | It may read as much as it leaves, then it is ended with that reason |

Each has a test that failed before. Controls: `MOTE_NO_LINE=1` with no disk: 4 of 6 jobs are ended, one at a time, each with the reason. `PK_BADDISK=1`: a page that comes back wrong is always noticed. `PK_KEEPMAPS=1` with it: the wrong page is used.

## For whoever attacks this

* **Who may write which file.** Only `mote_kernel::away` writes a file of a paused machine, one new file per pause, opened with `O_TMPFILE` and 0600 in the data directory: it never has a name, and no guest and no second server can open it. A template's file is written once, by whoever makes the template, and only read afterwards.
* **Whose bytes are there.** One machine's own pages: those that no other machine, copy, checkpoint or template refers to, asked again when it stands still. A page that somebody else has too stays in memory.
* **When they are gone.** The space goes back to the host's file system when the machine and every copy made meanwhile are back or deleted, or the server ends, however it ends. **It is not overwritten**: whoever reads the raw disk may find it, as with every other file in the data directory.
* **A damaged page.** Each has a checksum of 64 bits, not a cryptographic one, kept in memory and bound to the place in the file. A page that is wrong is never shown: the machine is rolled back to its last checkpoint. It protects against faults, not against somebody who can write to the server's files.
* **A full disk.** What has not been written stays in memory, and the next attempt waits 5 s. `a_disk_that_fills_up_costs_no_machine` makes writes fail at the first page and later.
* **Killed while machines are on the disk.** What was acknowledged is in the log as always; the file of a paused machine is nothing that a restart needs or finds. `makes_room` kills the server then, with `delta` and with `tree`.
* **Copy or snapshot of a paused machine.** It is not brought back first. A copy made while pages are away refers to the same places in the same file and reads each page, with its checksum, when it first looks at it; whoever reads it first makes it present for all that share it. The file goes with the last page that refers to it, so a copy can keep it after its parent is back. `copies_of_machines_on_the_disk` does this at random. Copies that are still being stored count as others who hold its pages, so nothing of the machine is sent away meanwhile.
* **Where I would begin:** `only_in` in `mem/src/map.rs`. If it ever calls a page the machine's own that somebody else reads at that moment, that reader sees zeroes. Second, what `holding` in `keep.rs` and `stored.rs` says about the store's references.

Both attacks of the second reviewer are tests now (`a_machine_that_attacks_the_account_hurts_nobody`), with `--tenant-mib 600` and four neighbours. Slowest round of the neighbours, 2 runs: 300,000 pages 2 MiB apart 9.2 and 5.8 s, the same pages side by side 4.9 and 5.7; 128 threads that never rest 7.9 and 6.9 s, one thread with as much memory 19.6 and 19.8. **So one honest machine that keeps touching nearly all memory costs its neighbours more than either attack.**

## Where the CPU time goes

After the join (3e1640c4), same host and jobs, `perf` with its clock at 49 Hz on. **One run each, *preliminary*.**

| | All done, s | CPU per job, s | CPUs idle, s | Lost | Wrong |
|---|--:|--:|--:|--:|--:|
| 1 job, mote | 115 | 281 | | 0 | 0 |
| 1 job, Docker | 102 | 215 | | 0 | 0 |
| 4 jobs, mote | 227 | 212 | 61 | 0 | 0 |
| 4 jobs, Docker | 234 | 209 | 425 | 0 | 0 |
| 12 jobs, mote, `--job-mib 2700` | 810 | 245 | 520 | 0 | 0 |
| 12 jobs, mote, all start, **disk nearly full** | 1,205 | 237 | 2,276 | 1 | 0 |

There is no Docker run of 12 beside it, and the machines had only 10.7 GiB instead of the 13.4 of the first table (other things ran on the host), so 810 s is not to be compared with the numbers above.

**The largest items of the 12 jobs in line,** as shares of about 2,940 s: the programs themselves 2,369 s (81 %); the host's kernel for them 143 s (5 %); our threads that drive the machines 105 s in our code (4 %) and 73 s in the host's kernel (2 %). In our own code the largest functions are reading the clock (23 s), the kernel's lock (18 s) and handing calls to a member (16 s); counting written files takes 11 s.

* **No single item of ours explains the gap, so nothing was repaired.** The programs' own code takes 197 s per job with 12 and 214 s with one alone; all of ours together is about a fifth.
* One job alone: 21 of its 37 s in our code are busy waiting, which only happens while CPUs are free.
* **520 s of idle CPUs in 810 s** is the largest thing left to look at: 16 % of what four CPUs could have done, while jobs waited in line.

**The run with the full disk is a fault of the setup, not a comparison:** only 1.5 to 2.4 GB were free, so machines could not be paused (103 refusals). It shows what happens then: everything goes on more slowly, and in the end one machine was ended with the reason. Its job was lost, exit code 137.

**Our own heap: not shown to be bounded.** Memory of the server itself that no account names, read every 10 s:

| | Start | 4 min | 8 min | 12 min | End |
|---|--:|--:|--:|--:|--:|
| 12 jobs in line, MiB | 225 | 288 | 459 | 593 | 673 |
| 12 jobs, all start, MiB | 2 | 518 | 543 | 532 | 765 |

It grows until the end, also when jobs have finished. It is seen as less free memory of the host, so the account holds back in time, and 765 MiB are below the reserve of 1 GiB. But it takes room from the jobs, it is missing in `--tenant-mib`, and **a server that runs for days was not measured.** Whether it is a leak or memory the allocator keeps is not known, nor what 128 threads that never rest add.

## Twenty small jobs

Mailman with Postgres, 20 commits at once, about 0.4 GB each, so all fit. One round each, in turn, same host.

| Jobs | | All done, s | Memory at the peak, GiB | Jobs with another result |
|--:|---|--:|--:|--:|
| 8 | Docker | **449** | **4.2** | 0 |
| 8 | mote before (afabd6ac) | 588 | 7.2 | 0 |
| 8 | mote with this patch | 626 | 4.7 | 0 |
| 20 | Docker | **1,172** | **10.3** | 0 |
| 20 | mote before | the server is killed (benchmark's host) | | 20 |
| 20 | mote with this patch | 1,662 | 10.6 | 6 |
| 20 | ... and another program takes 2 GB in the middle | 1,777 | 10.7, those 2 included | 20 |

* **The wrong results are one to five tests of `test_master`** that wait a few seconds for a program to start. With 20 jobs on 4 CPUs a start takes too long when each step costs 1.4 times as much. Nothing of ours reported an error. No memory was short, so nothing was paused: the time of day that jumps after a pause does not explain these 6.
* 82 % of the CPU time went to programs, 17 % to our server's threads; 11 % of the CPUs were idle although 20 jobs wanted to run (*one look of 20 s*). Where those 11 % go is not known.
* 626 against 588 s: 6 % slower than before, one round. **Not explained yet.**

**Tried and dropped: a time of day that catches up slowly.** After a pause it jumps, and whoever waits until `time()` says that 10 s are over gives up at once. With a clock that runs a tenth faster until it is right, a program saw at most 0.2 s too much in 2 s instead of 5.3. But then the machine tells the wrong time, up to minutes, and `more_than_fits_waits_on_the_disk`, which asks for 2 s, failed with 5. A machine that wakes up jumps on real hardware too. **So a test that measures with the time of day can still fail because of a pause.** That may be why all 20 were wrong when another program took 2 GB; not examined.

## Largest risk

A grant must cover *everything* that costs the host memory: pages with contents, page tables of confined processes, our own heap. Page tables and processes are in it now; our own heap is not, and is seen only as less `MemAvailable`, up to 20 ms late. What is not in the account ends in the host's killer, and that takes the whole server, not one job.

**Tests on the state with the time limit and the told reason:** server 55 units and 75 server tests pass. With real images 48 of 49 pass in one run; `no_name_and_no_address_leads_to_this_host` could not start its server because its port was taken: the helper looks for a free port and gives it back, and the test opens other listeners before the server starts (*argued, not shown*). Alone it passes 4 of 4. `tests/native/test.sh "" quick`: 260 pass, none fails, `forks` did not run (its program is not in the repository), for which the script ends with "SOMETHING FAILED".

**A limit:** pages that several copies share belong to none of them and stay in memory even if all of them sleep. Many copies of one large machine can still fill it; then new copies are refused (507) and in the end one machine is ended with the reason. CI jobs start from a template and are not concerned.

**Not built yet:** our own heap in the account.

**Not tested:** the twelve jobs again after the join, connections to the outside during a pause, Java. **The least examined part:** `room.rs` believes `MemAvailable`; a host that reports too much of it ends the server as before.
