# For whoever attacks the new parts of the server

25 December 2026, on a branch since removed. Written by the one who made these parts, who therefore can't clear them (CONTRIBUTING.md, Security). For each: what
it promises, what is hostile, how the promise was tested and with which control, and where I would begin. "Client" is somebody with an ordinary API key;
"guest" is a program in a machine. Files are below `crates/server/src` unless a path says otherwise.

## 1. Share of the disk (`share.rs`, `keep.rs`, `stored.rs`, `crates/store/src/tree.rs`: `Account`)

**Promises.** A session never has more stored than `--session-stored-mib` (or `limits.stored_mib`, if lower), the sessions of a key together not more than
`--key-stored-mib`. Whoever is at the limit gets 507 with the reason; other sessions and keys don't notice. What was acknowledged stays. What was refused was
never acknowledged and is not there after a crash. Deleting always works. Copying and deleting in turns gets nobody around it.

**Hostile.** The guest decides how many pages change and how often, how large its metadata is (number of processes, files, mappings), and when it syncs. The client
decides on names, copies, copies of copies, checkpoints, deletions at any moment, and `limits`. What is read from the store at a start.

**How it counts.** Tree: a block is on the account of the key that wrote it until nobody refers to it (`Block::account`). Files: the length of its files, and with
`--durability replay` its records in the log. A session: its own pages plus those of the copy points between it and its image.

| what is not promised, known to me | |
|---|---|
| records in the log and metadata are not counted (only pages are; in `replay` also the inputs) | many sessions with nothing in them; machines with few pages and much metadata |
| store `files`, `replay`: the limit is looked at before a command, so one command can go beyond it by what a machine can have; replay after a crash writes pages anew | |
| a session that changes pages which a copy point of its own still holds may pass the key's limit once, by at most its own size (`fresh < gone` in `Account::holds`) | |
| store `files`: the file of a copy point is written before it is refused and removed | room for one copy for a moment |
| whoever has the server's command line (`mote exec`, `--socket`) is counted on nobody | |
| a page that two keys share is after a restart paid by the first one loaded, sessions before copy points | |

**Tests.** `tests/share/mod.rs` with each kind of store, killed and started in between; control in each: the same without a limit goes through.
`a_full_session_does_not_hold_the_log`: with the planted fault "a session beyond its share makes no checkpoint" the log grew without end and the test failed.
`who_pays_for_a_page` in `crates/store/tests/tree.rs`.

**I would begin with** a crash at every moment around the change between "fits" and "does not fit" (page-delta log: `CkState::last`, `over`, `Pager::again`,
a checkpoint frozen before and written after a refusal, a checkpoint that fails); the set `lost`, which forgets the oldest of 100,000; two sessions of one key that grow at the same
time; an account that ends below zero (`Account::sub` would wrap, and that key could store nothing more).

## 2. Full and failing disk (`wal.rs`)

**Promises.** Below 5% free (at most 256 MiB) no new work is begun; reading, deleting and work that stores nothing go on. What is under way when the disk is full is not acknowledged. The server
goes on by itself when there is room, starts on a full disk, and loses nothing it acknowledged.

**Hostile.** Any other program on that disk; a guest that writes more in one command than was left. **Tests:** `tests/disk/mod.rs` (the disk is filled again and again to the last byte, and server
and disk fail at chosen calls through `tests/fail/fail.c`), `packaging/trouble.py`. The mechanism is that of [rare-failures.md](rare-failures.md); from here come only the low-water mark (`look`) and the
size of the reserve (`reserve`).

**I would begin with** the reserve as a segment that is longer than `segment_bytes`; a disk that is shared by several servers, each of which takes the same room for its own.

## 3. Registries and their logins (`registry.rs`, `crates/oci/src/http.rs`)

**Promises.** A pull does not visit private addresses, unless the operator named that registry (`mote registry add`), and then only for images from it. A stored login goes to its own registry only, never into an
error message, a log or an answer. A password is not taken as an argument, where other users of the host could read it. The file is `DATA/registries.json`, 0600, **in clear text**.

**Hostile.** The image name from the client; everything a registry answers: redirects, token endpoints, sizes, digests, layers. A named registry may redirect to other private addresses ("and wherever it
refers to"): a client who can write into that registry can choose where the server asks. That was a choice; look whether it is a good one.

**Tests.** `tests/registry.rs`: a registry of one's own with and without a login, a wrong one, and as the control one that is not listed.

**I would begin with** redirects of a named registry to `169.254.169.254` and to the server itself; names that `Reference::parse` and the HTTP client read differently; the mirror of Docker Hub.

## 4. A new key counts at once (`auth.rs`: `look`, `watch`)

**Promises.** A key made by `mote keys` works on its first request. Threads that talk to clients open no files: one thread does it for them. Many wrong keys make the server neither slow nor let anyone in.

**Hostile.** Everybody who can connect, without a key: each unknown key asks for one look at the file. One look serves all who asked before it began, and nobody waits longer than a second.

**Tests.** In `tests/first.rs` and `tests/server.rs`; the first failed before the change (401 for up to a second).

**Known, not repaired:** the server writes the file once a minute (counters). A key that `mote keys` adds between its last look and that write, some milliseconds, is lost. A lock between the two programs would close it.

**I would begin with** thousands of connections with wrong keys beside one with a right key; a key file that changes while it is read, or is damaged.

## 5. What the packages let the service do (`packaging/mote.service`, `image.py`)

**Promises.** The service runs without root, sees nothing of the host but its two directories, and the rules of `--network` are kept by a process of its own whose records mote can't write.

**What was opened for `--network`.** The address family `AF_NETLINK` (the process learns the host's own addresses to refuse them; without it every connection was refused) and the
directory `mote.network`. **Hostile:** a confined worker that a guest has taken over. It must have neither: its own confinement comes from `sandbox.rs`, not from the service.

The engine's second lock asks for `capset`, which the service forbids. That stopped the start once; now the engine accepts the refusal when there is nothing to give up, and the service stays strict.

**Tests.** `packaging/try.sh` for archive, image and Debian package, with a connection that the rules allow and one they don't.

**I would begin with** netlink from inside a worker, and a write to `DATA.network` from the server's own process.

## 6. Refusals (`hub.rs`: `other_state`, `same_state`)

**Promises.** A data directory of another version or processor is refused with the right reason, and nothing in it changes. **Hostile:** a damaged or foreign file, including the version text that is
repeated in the message. **Tests:** `packaging/update.sh` with old and new both ways; control: a version that changes one file is caught.

## 7. The log of the server (`crates/say`, `session.rs`: `Crashes`, `front.rs`: `give`)

**Promises.** What a guest or client can cause goes through one door: 5 lines of a kind for each machine in a minute, below 1 MiB in an hour for all together, the rest as a count. A text of theirs stays on
its line: control characters, line ends and what is invisible or turns the direction are written as `\u{..}`; a line ends after 700 bytes. They can't hide warnings about the disk, which have room of their own.
A machine that crashes more than three times in a row rests, up to 30 s; one tenant's process that keeps ending is started less and less often.

**Hostile.** The words of a panic, names, errors that a registry or a client chooses; how often and under how many names.

**Which lines.** All in `server`, `store`, `cpu` were read. Outside the door on purpose: those at the start and the end, one for each session that can't be recovered (as many as there are sessions), those that only a variable of
the operator switches on (`MOTE_JIT_LOG`, tracing), and the one before a tenant's process aborts, which the pause of the front limits. The broker writes nothing else than its audit log.

**Tests.** `tests/log`: a loop of crashes beside a neighbour (before: two lines for each crash without end; now 385 bytes in 8 s, 9 crashes instead of thousands), new machines that crash all the time, 40 commands at the same
moment (control: without the second look all 40 crash), a tenant that keeps ending. `crates/say`: an hour of attack on a clock of its own; nothing is left out without being counted.

**Known, not repaired.** An attacker with many machines uses up the common part, so for that minute others' crashes appear only as a count. New machines have no pause: only the log is limited there, and the rate of the key.
Each tenant's process has its own limit.

**I would begin with** a panic while the door is locked, stderr that nobody reads, and the words of a panic in a process made by fork.

## 8. The log of connections (`crates/net/src/audit.rs`: `note`, `tick`; `broker.rs`: `log_named`)

**Promises.** Nothing a guest does in a loop fills the disk with this log, and nothing is left out: what is the same within a minute is one entry with a count, the first is on disk before the connection is made. More than 300
different places in a minute are refused, not left out. Without room for the log (less than a tenth of the disk free, at most 512 MiB) no connection is made, also not to a place that is noted already.

**Hostile.** Names and paths a guest chooses, how many and in how many sessions; the status that a server answers; the worker, which sends the names of refused questions and rewinds.

**Tests.** `crates/net/tests/broker.rs`: `a_loop_of_connections_costs_a_few_lines` (the numbers of the entries against what the server counted; control: `again_ms` 0 gives 1,200 lines), `different_destinations_are_limited`,
`no_room_for_the_log_means_no_connection`. `packaging/trouble.py`: 400 connections of a real machine, 1.3 KB, control 218 KB.

**Known, not repaired.** `kill -9` of the broker loses the counts of the last minute; the next one says that. `close` lines aren't counted against the 300, since there are no more than connections: at most 10 in a second. A tenant's
sessions share 1,200 places a minute, so one can use up the others'. The files are kept for ever unless `files` is set.

**I would begin with** a session that ends and begins again under the same or a new name to get a new 300, a clock that jumps, and two places whose lines are the same text.

## 9. Memory (`crates/server/src/room.rs`, `hub.rs`: `may_grow`, `session.rs`: `enforce`, `crates/mem/src/bits.rs`: `note`, `crates/cpu/stub/stub.c`: `oom_first`)

**Promises.** One customer can't make Linux end another's processes or the server. Each page is counted on the key that took it, until it is free, also after a restart. New machines are refused before memory is short, machines that take
pages are stopped, whoever has the most first. If Linux has to act after all, it ends confined processes before the server, and with `--multi` the largest tenant's server, never the front.

**Hostile.** Everything a guest can do to use pages: new memory, writing what it shares with its copies or its history, files; how many machines; whatever our kernel allocates for it. Not hostile: `/proc` and the control group.

**Tests.** `packaging/memory.py`: a group of 1,536 MiB as the host, 50 machines that write 96 MiB each as fast as they can in three ways (`--how`), a neighbour with a program that must go on; with and without `--multi`. At most 1,273 MiB
used, nothing ended by Linux, all of the neighbour's commands right. Before: the server ended after 6 answers. Control, `-- --memory-reserve-mib 0 --tenant-mib 100000`: the server is ended (one process); with `--multi` the attacker's
server is ended, again and again, and the neighbour still notices nothing. `packaging/trouble.py`: the limit of a key, copies that share, a restart. `room.rs`: greedy ones never leave a small one without room, 1 to 39 of them.

**Known, not repaired.** Memory of our own in no page is counted for the process, not for the key: tables, sockets, the log's buffers. For a tenant with a network 192 MiB are set aside for sockets. In one process the
neighbour's commands take up to 1.7 s during the attack, since all wait for the same log; with `--multi` 0.1 s. A machine may take 1 MiB after the limit before it is stopped, and other processes of the host are
noticed after 20 ms at the latest while somebody works: that is what the reserve is for. Idle machines aren't put to sleep on the disk. Recovery reads everything before it looks at any limit.

**I would begin with** a page that is freed on one thread and taken on another at the same moment, many keys one after the other (from the 65,535th on they share a number), the zygote ended by Linux while it has the
score of a guest (between two system calls), and memory that a guest makes our kernel take for itself: many small files, sockets, threads.
