# The first ten minutes, and the first month

Status: 2026-12-25. On a branch since removed, base `0180b9c` of the integration line, with the integration line up to `1f9856a` taken in.
One virtual machine: 4 CPUs, 16 GB, Ubuntu 24.04, Linux 6.18, no KVM. Times are single runs unless a number of rounds is given.

## Answer

**A new team gets from the archive to a command in a machine in 2 to 3 seconds of machine time, by the written instructions alone**, as an ordinary user without capabilities, with the native
engine and an image from a registry of its own with login. Reading and typing come on top; no human newcomer has tried it. Before this work the same person had to build and place the native
engine by hand, could not use a private registry, and found the commands inside the document for people who make releases.

**An operator can update, go back, back up and get out of a full disk**, and each of these is tried by a script. A full disk had no way out before: deleting was refused as well.

**What will disappoint most:** commits 9 to 16 times slower than in Docker, and a copy of a running Postgres that takes 0.1 to 0.2 s, not milliseconds.
Network from inside a machine came in while this was written; it is off until the operator allows it. [LIMITS.md](../LIMITS.md) says all this.

| Part | State |
|---|---|
| 1. Native engine in archive, image and Debian package; own registry with login | done, tried by `packaging/try.sh` |
| 2. Native build in `scripts/check.sh` | done: clippy, unit tests, server tests, restricted hosts, full disk, installation |
| 3. Installation as an ordinary user; two examples | done, tried by `packaging/try.sh` |
| 4. Update, back, backup, full disk, hung machine | done: [OPERATING.md](../OPERATING.md), `packaging/update.sh`, `packaging/trouble.py` |
| 5. Known limits | [LIMITS.md](../LIMITS.md) |

## Where a newcomer stopped, and what changed

| Stop | Now |
|---|---|
| No first page; the instructions stood in the release document, systemd first | `README.md`, `docs/INSTALL.md` with five commands to the first answer; the latter is the README of the archive |
| The native engine was not in any package | it is in all three. `mote` uses it where it lies beside it; if it is missing or can't run, the message names the reason and the way out |
| The first machines were RISC-V, so the image one knows didn't exist for them | amd64 images by default on x86-64 |
| A registry of one's own was refused (private address), and a login could be given by the API only | `mote registry add HOST --user NAME`, password on standard input, kept for the server |
| Nothing said when the first template was ready, or that it had failed | both are printed, after a restart too (found by the script: it waited for ever) |
| Nothing said which engine runs | a line at the start |
| A new key was refused for up to a second | counts at once |
| A lost key, a missing `MOTE_API_KEY`, a port in use, a wrong session name: messages without a next step | each says what to do |
| A data directory in use: 30 s of silence | says so at once |
| `mote version` with a reader that stops early (`head`) crashed | ends quietly |
| `forks[0]` in Python: "not subscriptable" | works, and so do `len` and `for` |
| The Postgres examples failed in 2 of 18 runs with three at once: the port opens before Postgres lets anybody in | they wait for `pg_isready`; 32 of 32 runs, four at once |
| The documented `docker run` failed where the host allows fewer open files | the option is gone; the server says what it made of the limit |
| `--network` did not work as a service or in the container: its records go beside the data directory, which neither may write; and the service forbade the call that lists the host's own addresses, so that every connection was refused as "address is blocked" | repaired; both have that directory; `try.sh` tries it, with a machine that asks and one that doesn't |
| The SDKs could not ask for network | `machine(network=)` and `fork(network=)`; refused, not dropped, on a server that doesn't know it |
| Links in the archive that led nowhere | the release build checks them |

**Repaired in the SDKs:** `fork(16)` was sixteen requests, each of which stored the machine again. It is one now: 32 copies of a running Postgres take 0.2 s together, as one does.

## The two examples

* `sdk/examples/agent.py`: tries variants in copies of a machine, keeps one.
* `sdk/examples/postgres_tests/`: a pytest suite; the database is prepared once and every test gets a running copy. 25 tests in 4.1 to 4.5 s (6 runs, both stores), about 9.5 s when three installations run beside it.

`try.sh` runs both with the commands of the document. Their packages (`pytest`, `psycopg`) come from PyPI, Postgres from the test's own registry.

## Update, and back

`packaging/update.sh OLD NEW` starts a machine with running programs and files under OLD, stops or kills OLD, starts NEW, goes back, and puts a backup back; both stores.

| from, to | stopped | killed |
|---|---|---|
| software engine, a version of the day before | taken over; and back | store `tree`: taken over. `files`: refused with the way out, no file changed |
| native, the same layout (before the merge with host-kernels) | taken over; and back | taken over; and back |
| native, before and after that merge | refused, no file changed, the old one goes on | the same |
| both engines, before and after the one kernel (`state/4`, `state/6`) | refused, no file changed, the old one goes on | the same |
| native, a program patched to another layout | refused, no file changed, the old one goes on | the same |

The first two rows are older pairs; between any of them and today's version the answer is the refusal.

**Control:** a "new version" that appends to a file before it refuses: found in all four cases. The third row also found a wrong message: it sent the operator to look for another processor, where only the version
differed. `mote version` prints the layout as the line `data`, so that one can know before.

So a merge like that one makes stores unreadable to the next version. That is right while there are no users. **During the beta each such change costs the users their machines**; there is no conversion.

## Full disk

| | before | now |
|---|---|---|
| store `files`: delete on a full disk | refused (507), even after a restart | works |
| store `tree`: start on a full disk | the server did not start | starts, deleting works |

**Corrected on 25 December 2026.** This was solved twice, here and in [rare failures](rare-failures.md). One mechanism is left, that one: the log goes on by itself on a new
file, without a restart. From here it has two things: commands and new machines are refused before the last 5% (at most 256 MiB), and more is set aside for deletions, up to 64 MiB instead of 4.
Nothing acknowledged was lost (killed with 0 and with 166 of 700 MiB free, before the change).
**Repaired on 25 December 2026:** all machines shared the disk without a limit, so one could stop the others' commands (rule 5 of CONTRIBUTING.md). Now each session has a share, and each key if the operator says so. See
the next section.

## A share of the disk for each

What was counted before was only what a machine adds to its image; named checkpoints and copies multiplied it without a limit.

| | what counts | at the limit |
|---|---|---|
| session | its pages, those of its named checkpoints and of what it was forked from | copies, checkpoints and uploads end at four fifths; beyond the limit nothing is stored |
| key | every page its sessions wrote, once, until nobody refers to it | the same, for all sessions of that key |

`GET /v1/disk` says for each session and copy point what it holds and what of it nobody else has. A named checkpoint is counted within its session, not by itself.
Tested with all three ways of storing, killed and started in between: one session fills its share, others get their 20 commands, an upload, a copy and a new session at once; a key likewise; copying and
deleting in turns ends at the limit too; without a limit the same goes through. Found by these tests: pages that were outdated counted twice after a start; a limit raised by the operator did not reach existing sessions. Only with other work
on all CPUs beside them (6 of 17 runs failed, none since): with `replay`, a record written just as a checkpoint ended was counted twice until the next one, and a session that is refused got no next one; and a server
that had just started answered 401 to a new key, because it let clients in before the thread that looks up keys ran.

Speed (`arch/install/steps.py 12 STORE`, a command that writes one line and is stored, 3,600 on each side in turns of 300, one client, nothing else running, 4 CPUs):

| store | before: p50, p99 | after | after, with `--key-stored-mib` |
|---|---|---|---|
| files | 2.56 ms, 5.08 ms | 2.51 ms, 4.70 ms | 2.53 ms, 5.27 ms |
| tree | 2.74 ms, 5.37 ms | 2.77 ms, 5.07 ms | 2.74 ms, 5.17 ms |

No loss that could be told from noise. Not measured: many clients at once, machines with much memory, `GET /v1/disk` on a large store.

**The format of stored state changed (layout 7):** data of earlier builds is refused. Not limited: the log and the metadata, and with `replay` the one command that goes beyond. What to
attack is in [attack-install.md](attack-install.md).

## Commits

`arch/install/commits.py`, 6 alternating rounds of 1.5 s, one client, stock Postgres 17, rows counted at the end:

| | p50 | p99 | commits/s |
|---|--:|--:|--:|
| mote, store `files` | 7.97, 7.06 ms | 108, 100 ms | 102, 116 |
| mote, store `tree` | 8.13, 7.57 ms | 13.3, 14.0 ms | 119, 127 |
| Docker, same disk | 0.89, 0.47 ms | 2.6, 1.4 ms | 1029, 1839 |

Two runs, the second after the merge with the one kernel. The jump at p99 with `files` is not explained.

## Tests that failed first

`first.rs` (messages, key, `head`), `registry.rs`, `second.rs`, `engine.rs`: each failed on the code before. The transport tests of both SDKs for the single request, and Python's for `forks[0]`. `trouble.py` failed for both
stores. `try.sh` failed for service and container with `--network`. `try.sh` found the silent restart. The unit test of the refusal's advice was written after `update.sh` had shown the fault; it was not run against the old code.

## Not tested, not done

* **Nobody else has attacked it.** What needs that before a release: the logins of registries (they are kept in the data directory, readable by the server's user), the relaxed rule for private addresses of registries,
  the reading of keys by a thread of its own, and `spare.rs`.
* No newcomer who is a person. No second machine: "fresh" is a user without a home, a container without anything, and a container with systemd (Ubuntu 24.04 only). No Red Hat package.
* The registry tried is `registry:3` with a password. No cloud provider's, and no logins that expire (they would have to be renewed by a script).
* aarch64 archives were not built or tried after these changes. The release was not built twice to compare (`--verify`).
* A backup by a snapshot of the file system is argued from the crash tests, not tried. No real power cut.
* `check.sh fast` still fails with the formatting and clippy findings that were there. `check.sh full` was not run as a whole; its new steps were run one by one, `install` as its two scripts.
* Network: tried with an address of the test's own registry only, in service and container; real package indexes with `crates/server/tests/packages.py`, pip, git and npm worked with the released program. With `--multi` not at all in the packages.
* No long run: a month is what the operator's page is about, and a few minutes is what was seen.

## The archive for aarch64, and a release as a whole
25 December 2026, commit 10d089b. `packaging/release.sh --verify` ran as a whole for both processors: built twice, in different directories, with the same bytes.

`packaging/try-arm.sh` starts the aarch64 archive in an emulated machine (QEMU, Linux 6.12 with 16 KiB pages, with and without strict accounting of memory) as an ordinary user: `mote check`, the service with an image,
its confinement (seccomp; Landlock is there), a command, and its data after `kill -9`. All fine, in 10 s. **That is emulation only.** No real ARM processor ran it; the Debian package and the container image for it
were built and not started. The documents, and `only_emulated` in `MANIFEST.json`, say so. `qemu-user` can't replace that: it has no seccomp, and the server refuses to start there.

## check.sh full, every step
25 December 2026, 8c9146b to the head of this branch, 4 CPUs, no KVM. It was started once as a whole and ran out of disk in the middle (it needs about 40 GiB; it says so now), so the later steps ran in
several goes, with corrections in between. **It has not passed in one go.**

| step | result |
|---|---|
| links, shell, licences, advisories, ordering, release, unit-native, x86_64-musl, replay, fuzz, restricted, restricted-native, trouble | ok |
| tests-native, with real images (`MOTE_REAL_DATA`) | ok; the 28 tests with real images are left out without that variable, and a line at the end is all that says so |
| install | failed, repaired: joined with the engine's second lock the systemd service did not start (`capset` was forbidden). Since the join with the main branch the engine accepts that, and the service forbids it again |
| tests | JIT in a debug build: `fifty_postgres_forks`, `postgres_keeps_every_acknowledged_commit` and `shell_python_history_and_recovery` run out of time, as known. In the release build all 28 pass. A doc test in `crates/cpu/src/lib.rs` that prints an error is meant to fail to compile |
| aarch64-gnu, aarch64-musl | failed, the step repaired, then ok: under `qemu-user` no confined process starts and there is no code generator for ARM, and the step didn't leave out the tests that need either. It needs `binfmt_misc` and the compiler for riscv64 |
| pages (16 and 64 KiB, emulated) | **fails.** Two of four machines reach the limit of 600 s. With 64 KiB, run by themselves: `large_replies_and_uploads` (known), `a_log_of_another_engine_version_is_refused` (the control: "reached instruction 200 instead of 0", cause not looked for), `the_host_is_checked` (a program is missing there), and two that measure time. With 16 KiB and strict accounting `libraries_get_along`. The tests of the disk shares pass |
| fmt, clippy, clippy-native | **fail**, on files and findings of other branches; none is new here |
| perf | not run: it needs unpacked images (`MOTE_IMAGES`). What this branch changes, the way of a command to the disk, was measured by itself, above |

## /healthz took one second
25 December 2026. In a few loaded runs of `tests/disk` `/healthz` took 1.01 s. Two causes were looked at:

* **The second is not ours.** The connecting took 1.02 or 2.04 s, the answer less than 1 ms, while all threads of the server slept. The firewall's table of connections was full (`nf_conntrack: table full, dropping packet`), from the
  thousands of short connections of the tests: Linux drops the first packet, and the client sends it again after 1 s. With the table's limit 3,000 above its content 20 of 3,269 requests took 1 to 4 s, with twice the limit none of 22,505.
  It is in the operator's list now.
* **A real one, found on the way.** While the disk stalled (6 s for each flush) and 64 MiB waited for it, somebody who made a machine waited for room in the log with the list of all machines locked: `/healthz`, the list and files of other
  machines took **22.2 s, now 1 ms** (`who_stores_nothing_waits_for_nobody`, failed before). One key alone can't do it, since it may have 64 requests of 1 MB under way; two can. The store `tree` has no such wait.

## A disk that stalls, and one that is full to the last block

`packaging/disk.py`, an ext4 of its own with the data and the log of connections. Stalled: frozen (`FIFREEZE`) and thawed for 20 ms every 5 s, so that all writes of
all processes wait, the broker's too. 50 machines are made and used at once, 3 of them connect. Both stores: all done after 25 s (p50 15 s), `/healthz` at most 17 ms, lists and
files of others 12 ms, as many lines as connections, all there after a kill. Full: filled by another program that takes each block that becomes free. Four faults:

| Fault | Seen as | Now |
|---|---|---|
| A program that runs on, here one that connects, was stored into the room set aside for deletions | `DELETE` 507, in each of 5 runs | nothing of machines is stored while the disk is full |
| With a little room again, 4 MiB were set aside, and it counted as well again | 5.6 MiB had to be written before a deletion | well again only with the whole reserve |
| A broker that finds a torn line on a full disk ended, and the server with it | no start, so nobody can delete | it starts, connects nothing, and mends the line when there is room |
| The list of machines was sorted by a time that changes meanwhile; the standard library ends such a sort | `GET /v1/sessions` 500, once in 6 runs with 50 busy machines, of any disk | each time is read once |

## Who counts as one, and what isn't counted

All visitors of `--demo` are one party for memory and disk. Before, 30 of them with 1200 MiB left a customer 7 MiB (`trouble.py`, `visitors`).

`arch/engine/mem-count.py` compares what a control group sees with what the server counts (frames and its own private memory), in MiB, 4 CPUs:

| State | Spent | Counted | Missing |
|---|---:|---:|---:|
| nothing runs | 124 | 81 | 44 |
| 700 MiB in one process | 860 | 828 | 32 |
| and 100 processes | 886 | 837 | 49 |
| 40 processes share 700 MiB | 1002 | 917 | 85 |
| 60 processes read a byte in each 2 MiB, to need page tables without memory | 494 | 283 | 212 |
| all deleted | 326 | 210 | 115 |
| 200 copies after a command each | 361 | 213 | 148 |

Missing are: spare pages that are kept for the next machine (about 70 MiB, once), and the host's part of each confined process, 165 KiB for a small one, and with page tables at
most about 1.5 MiB. Shadow tables, `Cell` and buffers for building and storing are counted, the last as they are at each look, once a second or more often.

**Corrected the same day:** what a process costs is counted now, on the key whose machine it is: 192 KiB each, more than was measured, and its page tables as `weigh.rs` already adds them up. The spare pages count once, for all
together. `processes_kib` in `GET /api/console/stats` shows the sum. Test: `packaging/memory.py --how processes`, 50 machines of a key, each with 60 processes that read a byte in each 2 MiB, on a host of 1,536 MiB:

| the key may have 500 MiB, no reserve | the host spent on it | Linux ended | slowest answer of the neighbour |
|---|---|---|---|
| before (the test fails) | 1,408 MiB, all there was | 614 processes | 1.6 s |
| now, 4 runs | 689, 693, 690 and 789 MiB | none | 0.7 s |

What goes beyond 500 are the spare pages and our own lists, which the C library keeps after they were needed: they count for all together, not for the key. With the reserve, which is the default, the host's end was not reached before
either (908 of 1,024 MiB). The table above again, same script, what is missing now: 43, 27, 21, -36 (counted too much), 33, 114 and 98 MiB. After a file of 200 MB was deleted it was 399 for some seconds: free pages are given back bit by bit.

## A guest that connects in a loop
25 December 2026. With `--network` each connection wrote two lines, each rewind one, without a limit; only refusals had one (100 a minute). At 10 connections a second that is 470 MB a day for each session. Now what is the same within a
minute is one entry with a count, and different places are limited ([how](../NETWORK.md#audit-log)). A real machine, 400 connections: 1,327 bytes, 400 noted, 400 counted by the other side; with a line for each (the control) 218,014.
Tests written first; they could not be compiled against the old code, so the control is what shows that they notice. `sent_adds_up_to_what_the_guest_gave` failed now and then before this too (4 of 40): its own server hung up too early. 0 of 60 now.

## One customer takes the host's memory
25 December 2026, `packaging/memory.py`, written first. 50 machines of one key in a control group of 1,536 MiB, each writing 96 MiB: Linux ended the server after a few seconds, the neighbour's machines with it. Limits existed for each
machine and for all together (8 GiB, more than the host had), none for a key and none for what the host has. [What happens now](../HTTP_API.md), [what is promised](attack-install.md).

Three things that only the attack showed. The limit for all was looked at only when a machine asked for more memory: writing to files, or to memory that copies share, was not noticed. The record of a machine's state was made in
one piece, a second copy of all that it had changed, 429 MiB in four threads at once in no limit's sight: now it is made piece by piece, in the same format. And the order in which Linux
ends processes: "guests first" is right for one server; with several tenants it would go through everybody's guests and get no memory back, because pages belong to the server that lent them. There the largest tenant's server goes.

`replay` also warns that what a machine records has changed while `GUEST_VERSION` has not; that comes with the merged kernel changes and is for their authors to decide.

## The joined state, checked
25 December 2026, one VM with 4 CPUs, after the join with f9de542c. What each step says on 9c19fdb8, which later commits change only in tests, scripts and texts:

| Step | Result |
|---|---|
| server's tests, both stores | 101 of 101; with `tree` two of them skip themselves aloud (that store has no log and no file for each session) |
| `mote-net`, `mote-store`, `mote-say` | ok |
| tests with real images | `files` 32 of 32. `tree` 30 of 32, the other two look written for `files`. One now skips itself aloud. **Unfinished:** `a_failing_host_costs_no_machine` no longer plants faults in calls that this store hardly makes, but its result since that change was not seen |
| `outside.py`, `trouble.py`, `disk.py` with both stores, `memory.py` in 7 variants and its control | ok |
| hostile kernel tests, `test.sh "" quick` | all 236 pass; one part, `forks`, didn't run: its `ci.sh` isn't in the repository |
| `release.sh --quick`, then `try.sh` for archive, image and package | ok |
| speed | no loss, below. `perf-gate.sh` was not run: it measures the interpreter and the JIT, not this engine |

Three faults came to light only by running it all: `check.sh`'s step `disk` had never run (the script wasn't executable), the archive lacked a text that others lead to since the join, and `steps.py` waited for a line that older versions
don't print.

Speed: `IMAGE=python:3.12-alpine arch/install/steps.py`, f9de542c and 9c19fdb8 taking turns, f9de542c twice to show the noise. Milliseconds, p50 / p99:

| | before | now | before, again |
|---|---|---|---|
| a command that stores a line, `files`, 2,400 each | 2.50 / 4.25 | 2.39 / 3.91 | 2.50 / 4.16 |
| the same, `tree` | 2.62 / 4.39 | 2.59 / 4.29 | 2.59 / 4.43 |
| 20 processes in a row, nothing stored, 1,800 each | 8.62 / 14.49 | 8.61 / 15.50 | 8.39 / 14.25 |

**Open:**
* The four repairs for a full disk, the shared account of demo keys and the count of processes were attacked and cleared afterwards (081b7304, 408b2de1, 9c19fdb8). What the join below
  changed by hand was not.
* The log and the metadata are in no share of the disk: a guest that writes many small files or renames in a loop pays only for part of it.
* `--key-stored-mib` has no default with `--multi`, so a key without a limit can fill its tenant's disk.
* From about 550 busy machines every command hits its limit of time ([known issues](../KNOWN_ISSUES.md)); being repaired in the scheduler.

## Joined with one program and large images
25 December 2026, main 9ad293d4 merged into this branch, 1f012bd7. The same VM with 4 CPUs.

**The layout of the data directory is `state/8`.** Directories of every earlier version, native ones too, are refused by name and left unchanged (`packaging/update.sh` from a program with
`state/7`: the old one goes on with its directory afterwards; both stores).

Changed by hand, and new for a reviewer:
* the scan at recovery that came with main didn't know this branch's record "over its share", and would have refused every log that has one;
* pages of a large image count on nobody's account while they are on the disk. Where reading ends is asked of `room.rs` now: at seven eighths of `--tenant-mib`, over all that the
  process has. The first version of the join left a part out, so that **whoever read a large image had a neighbour's machine ended**; main's test `an_image_larger_than_4_gib` found it;
* a registry of one's own is for images by name, never for one from a file.

| Step | Result |
|---|---|
| server's tests, both stores | ok. `mapped.rs` counts the page tables of the whole host: two runs at once fail, one alone passes (twice) |
| tests with real images | 35 with `files`, 35 with `tree`, among them `a_failing_host_costs_no_machine`, unfinished above |
| `release.sh --quick`, `try.sh`; `trouble.py`, `outside.py`, `disk.py`, `memory.py` and its control, `restricted.sh`, `update.sh` | ok |
| `test.sh "" quick` | all pass; `forks` didn't run. "The same if our kernel does not know the limit" lost 1 of 5 greedy machines once; 8 more runs here and 8 of main lost none. **Cause unknown** |
| `perf-gate.sh`, `check.sh full` as a whole, `upgrade.py` | not run |

On main itself: two tests with real images had no mark `ignore`, so that a plain `cargo test` failed, and `fifty_postgres_forks` could not pass with `--store tree`.

## The first ten minutes again, with an image of one's own
The way of somebody whose image is in no registry: `docker save`, load, serve, a machine of it. Once with 50 MiB, once with 4.3 GiB.

| What they met | Now |
|---|---|
| `docker save app \| mote image load -`, the command in the help and in HTTP_API.md, failed: "missing file" | works; on main it fails still |
| nothing in the installation page says that an image can come from a file | "An image without a registry", its commands run by `try.sh` for archive, container and service |
| 4.3 GiB: 110 s without a word (here; Docker's own `save` is part of it) | a line at the start says what is read and that several GB take minutes. No progress |
| a large image as a template: "image is 4518440062 bytes compressed, the limit is 4294967296" | says how many MiB it may have, and that `size_mib` and `--image-mib` change it |
| any other file: "malformed layer: archive is truncated"; the archive of `docker export`: no hint | says what the file should be, and to take `docker save` |
| a file cut short: the same words | "the file ends too early: it was not written or copied completely" |
| a wrong path: "No such file or directory", of which file? | names it |
| `myteam/app:1` without `local:`: "access denied" | adds that an image of that name was loaded, and its name with `local:` |
| `mote image` had no `--tenant`: with `--multi` nobody could use a loaded image | `--tenant NAME` |
| `mote pull --help` and others: an error | every command answers `--help`, except `mote exec`, whose words belong to the guest |
| the help began with "Linux machines as values" | says what mote does |

After loading: the template of 4.3 GiB was ready after 22 s, the first command in its machine took 15 ms, and the machine went on after `mote image rm`. One run each, no comparison.

Left: a failed template says "building" first, so its reason comes only with the next question; the console was not walked through with a loaded image.

Tests that failed first: `an_image_from_a_file_can_belong_to_a_tenant` (four times, for the tenant, `-`, the limit, and in between for a wording that the repair had missed),
`what_holds_no_image_is_said`, `every_command_answers_help`. The hint about `local:` got its test together with the code, so that one was not seen failing.

## Joined with train 4
25 December 2026: 28dc26cf, then 906fdedf, merged into this branch; the tree formatted before by `carry-over.sh`. Same VM.

Changed by hand. **Nobody else has looked at any of it:**
* **Who gives memory back** (`Core::enforce`, `shrink`, `asked`, `Hub::blamed`, `largest_other`). The sum and the shares of keys are this branch's, the choice is train 4's: whoever holds
  the most, of that key or, if all is used up, of all. It is asked, and the one that grows goes on meanwhile, unless hardly anything is left. `taken_kib` is gone.
* **`keep.rs`**: a refusal over the share isn't a failed store, so the pages of the last good state stay known; after a real failure they don't. Lost positions are in `Lost`, which forgets none.
* **`rec::OVER` is 15.** Both branches had given 14 to a new record, `OVER` and `ROLL`, and git joined that without a conflict. A session over its share would have been read as the list of
  all sessions, and lost files not noticed. A test holds the numbers apart now.
* **`stub.c`**: the parent of the confined processes sets its score for the out-of-memory killer once, before the fence. Behind it there is no `write`, and the first start would have ended the parent.
* **`auth.rs`**: at most 4 requests wait for a look at the key file. Strangers with wrong keys held up the threads that serve others.
* **`outbound.rs`, `net/process.rs`**: the launcher confines itself and passes `--allow-no-landlock` on. **`check.rs`**: `mote check` said IMPOSSIBLE on every host, because it ended on the signal of a closed pipe.

Found on the way, in train 4 without this branch:
* it did not compile for musl, so there was no archive (`release.sh`); repaired here;
* the kernel's unit tests ended with exit code 70 and no name in 12 of 30 runs: the parent of the confined processes ends with the thread that started it, there a test's. Now 0 of 60;
* with `--store tree` a machine of 150,000 files with long names can't be stored in a store of 2 GiB, and nothing said why. Still refused, with the reason and the way out;
* `scripts/sums.py` fails with 79 sums, the same ones without this branch. **Not read, not repaired.**

| Step | Result |
|---|---|
| server's tests, both stores; all other crates; `mapped.rs` alone | 210, 210, 334 and 1 pass, none fails |
| tests with real images, one by one | `files` 41 of 41. `tree` 40, and the one of the 150,000 files after its repair |
| `disk.py` with both stores, `memory.py` in 7 variants and its control, `trouble.py`, `outside.py` | ok |
| `release.sh --quick`, `try.sh` for archive, image and package | ok |
| `test.sh "" quick` | all 301 pass; `forks` didn't run, its `ci.sh` needs files that aren't in the repository |
| `crowd` with `PK_FILES=0`, 50 rounds of this and of main 9ad293d4, taking turns | "a machine lost" 3 times here, once on main. **No machine was lost**, see below |
| `update.sh` from a program with `state/7`, both stores: refused, nothing changed, the old one goes on | ok |
| `restricted.sh`, also with the static program | ok |
| format, clippy, links, `places.py` with its controls | ok |
| `proofs`, `planted`, `filters`, `perf-gate.sh`, `upgrade.py`, `check.sh full` as a whole | not run: no `cargo kani` and no unpacked images here |

**The lost machine of `crowd`, explained.** The test called a machine lost when its first program didn't end with 0. When the host has no process left and our kernel doesn't know the
limit, a program is ended (137), which this test allows for the neighbour; now and then it is the first one of a greedy machine. The test now starts another program in each machine
afterwards: in 12 more rounds a first program was ended 3 times, and all machines went on. The four rounds before that weren't looked into any more; their output has no crash either. The control (`PK_FILES=2`, our kernel panics) still fails. Whether 3 of 50 against 1 of 50 is more
than chance can't be said from these numbers. A round takes longer here, 24.4 s against 18.3 (p50): a process needs 10 descriptors of the host since train 4, 6 on main, so main ran with 4,096
and this with 6,436 for a shortage of the same kind (643 and 681 processes). With the same 6,436 main has no shortage, and its rounds prove nothing.

Afterwards main e820eab3, with train 4 in it, was merged: nothing of the server or the kernel changed by that, so the runs above stand. Main had found the same about `crowd` and musl by itself; its version of
the test stays.

## A machine that is ended took memory just when there was none (26 December 2026)

Found while joining: `memory.py` failed in 5 of 11 runs there and in 5 of 14 here, on commit 8276bf79; in 3 of them Linux ended the server. Earlier runs, one of each variant, had
passed: **one run says little about what happens when much happens at once.** `check.sh` now does the first variant five times (`--times`).

**Cause.** The guests' pages were counted right. But SIGKILL is only noted, and a program has its memory until it runs once more; the server stored the machine before that. All that the program
had went through the log's buffer, 34 MiB for each machine and up to 128 MiB at a time, which nothing counts: 3.9 GB in 6 seconds. Now the programs end first, then the machine is stored and the
client told. A machine that is paused, or whose client doesn't read, didn't run at all, so it kept its memory and another one was ended in its place; it runs now until its programs have ended.

| `memory.py`, 1,536 MiB, 14 runs each | before | now |
|---|---|---|
| runs that failed | 5 | 0 |
| most memory in use, MiB | 1,390 to 1,466 where it passed | 1,254 to 1,356 |
| on the disk after a run (one run each), MiB | 5,357 | 186 |

Failed first: `what_ended_programs_had_is_not_stored` (1,019 MiB written for three programs, now 0) and `a_paused_machine_gives_its_memory_back`. The other variants, both stores and the control
are as they should be, one run each (`files`: eight). **Not solved:** the log's buffer itself is still in no account; it was not needed for any of these runs, `--how files` included, which fills it with
contents that belong there. A command that runs into its time limit is still stored with the memory of its programs. The neighbour's 137, which the joining session saw in 4 runs, didn't occur here, neither before nor after.
