# Random programs, on Linux and in mote

Status: 2026-12-25; on a branch since removed. Code: arch/difffuzz. Numbers are measured. Host: 4 vCPUs, itself a VM, Linux 6.18, root, no KVM. Native engine only.

## The answer

**Random programs of ordinary calls found wrong answers that no written suite had shown, and found them quickly: 89 kinds in the first 200 programs. No crash, no freeze, nothing in a guest that reached the host; one hole between the users inside a machine. The clear ones are fixed, each with its short program as a test. What remains is mostly the order of two errors. The list is not complete: a search with new random numbers still finds about 75 kinds in 7,000 programs, and among the last ones were five clear faults, three of them silent and serious.** They are fixed too.

1. **A hole: any user of a machine could be root for files.** Fixed (55b4c7a), not yet attacked by anybody else. After `unshare(CLONE_NEWUSER)` everybody may change ids, but only to those of the new namespace; `setfsuid(0)` took the 0 as the machine's own.
   A file of root with mode 0600 was opened, read, overwritten and given another mode. It stays inside the machine: no host, no other tenant. The fuzzer saw only a wrong answer of `setfsuid` (1000 instead of 65534); reading the code for the reason showed the rest.
   This report said until then that no program gained rights. That was wrong.
2. **Programs killed or data lost without a word.** All fixed.
   - A child made with another exit signal than `SIGCHLD` could end process 1 when its parent died, and its own parent after the parent had run `exec`.
   - Writing to a closed `SOCK_SEQPACKET` socket killed the writer with `SIGPIPE`; Linux returns `EPIPE`.
   - After `shutdown(SHUT_RD)`, data that had arrived was dropped, and what the other end still sent was taken and lost.
   - `rt_sigtimedwait` handed over a signal that ends the process on Linux.
   - A signal to a process whose chosen thread ended or ran `exec` at that moment was lost, `SIGKILL` too: 88 of 24,000. Now it is passed on to another thread: 0 of 24,000.
   - At the limit of open files, `open` failed with `EMFILE` but had created the file, or emptied it with `O_TRUNC`; `accept` lost the connection.
   - A refused `rt_sigtimedwait` swallowed the signal that was waiting.
   - `close_range(CLOSE_RANGE_UNSHARE)` in a thread closed the descriptors of all threads. It is refused now, since threads have one table here.
   - A datagram socket whose partner had closed said "end of file" for ever, so a loop around `poll` never sleeps.
   - At the limit of open files, files that came with a message were dropped without `MSG_CTRUNC`, so the receiver could not know.
   - `fallocate` that zeroes a range and makes the file longer wiped the range, then failed at the limit of a file's size. The call said no and the data was gone.
   - A periodic timer set to a time of day before the machine began counted one expiry instead of all since then, and went on out of step.
   - After a failed read, a packet pipe cut all later packets in the wrong places.
3. **Limits and rights.** All fixed. Whoever held a pipe or socket could change its mode and owner after giving up root, and `fstat` named whoever asked as its owner. A file opened with access mode 3 could be read and written.
   A program started after `setfsuid` ran with the id for files as its own, so root's next program was somebody else for good, and a process with file id 0 would have started one as root (read in the code, not seen).
   `access` asked for the real user only at the last step: a set-uid program that checks a path for its user got a yes for files in folders this user cannot enter. `fallocate` left a changed file set-uid. `sendfile`, `splice` and `copy_file_range` wrote past `RLIMIT_FSIZE`; `mlockall` passed any limit; a datagram socket could send to one connected to somebody else; `setreuid` took the saved id where Linux takes the real or effective one. That id can be made the effective one anyway.
4. **"Done" for what was not done**: `madvise` of unmapped memory, unknown flags of `statx`, `fchownat`, `utimensat`, `getrandom`, `F_SETOWN` to nobody, positions behind the last one. Fixed.
5. **Copies: one breach, fixed.** This report said before that there was no difference. A longer search found one: a machine that went back to a checkpoint could tell which pages had been written after it, since we make pages in advance that will probably be written, and `mincore` shows which exist. 13 of 60 runs of a short program saw it; no contents came through. The same list serves children of a process and copies of a trial machine (`Machine::learn`); that last way was not tried.
   Now only pages that are there are made ready. Cost: none that shows. `pk back` 0.11 ms before and 0.12 after; first question to a Python of 64 MB after a return 7.0 and 7.4 ms, single runs 6.5 to 8.1, with the same number of stops (medians of 8 rounds, alternating; the test images were made on this host and not in Docker).
   A wrong number, also fixed: the resident size a process sees grew with every return to a checkpoint (1,052 to 2,628 pages where a run without returns says 323). Only the count was wrong, no memory was held.
6. **Host memory** does not grow without end (below).

## How it works

A generator makes programs of about 40 steps on files, folders, pipes, sockets, epoll, signals, memory, processes, threads, timers, rights and limits. Later steps use what earlier ones made; values sit near limits, pointers are sometimes bad, buffers short, descriptors closed.
The same static program runs the steps natively (`runc`, Docker's capabilities, no seccomp, empty environment) and in mote, and prints every result, what was written, and at the end the state of descriptors, files, ids and maps. Times, process numbers and ports are replaced by names.
A difference is cut down to its shortest program and gets a name, so that each kind is told once. The search then steps past it and goes on in the same program.

Three oracles: Linux; the same program with the machine copied in the middle; no panic, freeze or growth. `race` lets two threads enter a call on one shared thing at the same moment: mote may give any result Linux gives in one of many runs.

## The controls, and what they caught

| control | planted | result |
|---|---|---|
| `plant.sh` | two wrong errnos of files, one of `setpgid`, old bytes that come back when a file grows | all four found in the first 2 minutes, searching the areas they are in. Over all areas 6 minutes were enough once and not another time, so it now goes on until it finds them, 16 minutes at most |
| `plant-race.sh` | a file's position is not moved on if another thread used it less than 5 us ago | found, and only with the fault |

They were needed, against our own tool:

- **The race mode had never raced.** The driver waited for the first call before it started the second. Every earlier run of it proved nothing. Since the fix: 940 programs in the last run, no new kind; in an earlier one of 260, 51 set aside because they differ without a race too.
- **The race mode took luck for a fault.** Four finds were answers that Linux gives as well when the same calls come in another order, but had not given in 1,800 runs. Now all orders are run one after the other, and only an answer that fits none counts. All four fit one; the planted race fits none in 285 and 275 of 300 runs.
- **The search could overrun its time threefold.** A program that stops process 1 leaves a machine in which nothing can run; the runner started it again and again. It looked like a freeze of our kernel and is none.
- **`plant.sh` could run nothing and say "not found".** It hid the search's error. It now stops with it.
- **The first list of known differences was too wide.** It let any wrong errno of 19 calls pass, a planted one among them. Entries now name both answers.

## Results of the runs

| run | result |
|---|---|
| 400 programs, before any fix | 104 kinds of difference |
| the same, after the first fixes | 49, but with the list that was too wide |
| `nightly.sh`, 12 minutes, new random numbers | 5,600 programs, 132,160 steps: 101 new kinds |
| `nightly.sh`, 16 minutes, others again, after fixing those | 5,400 programs, 138,969 steps: 85 new kinds |
| the same, others again, with 4c221d2 merged | 7,000 programs, 159,110 steps: 74 new kinds; no new kind in the race mode, both controls found |
| the short programs of `cases/`, joined with the integration line up to e54acfd | 101 of 101 as on Linux; the same when copied, sent back to a checkpoint and stored |
| the conformance suite's own programs | 23 of 24; `limits` fails with and without these changes |
| the conformance suite's fuzzer | 681 differences instead of 782; not repeated since |

So the search has a long tail. Of the 74 most are the order of two errors, the container's file systems, or limits of the host. Five were clear faults of ours and are fixed: the timer, `access`, `fallocate`, hang-up after `shutdown` both ways, `rt_sigqueueinfo` from a thread to itself. The rest of ours is listed under Open.
Two reported crashes were signals to process 1 that ended the machine; the generator does not make them any more. A few finds stay without an entry in the list, since one would hide a real fault: a longer file after a failed write (the host's ext4), an address in use after a close (Linux waits, we do not), and hashes of memory that holds thread numbers.

**Host memory.** One machine ran the same 40 programs 60 times. The guest's use returns to zero and the pages held for it went from 485 to 505 in one step, between rounds 29 and 39. The process itself grew by about 2 pages a round.
A trace of all allocations shows what stays: the log of moved file pages, which ends at 16,384 entries (256 KB, `fs/src/lib.rs`, has a test), and lists of free cells, which grow with the largest use so far. Not a leak.

**Speed.** The fixes cost nothing that shows; conformance's patches, which this branch carries (5fd55aa), do. Median of 11 rounds in turns on one CPU, JIT, riscv64 images, `arch/difffuzz/pinned.py` (gone with the JIT; last in 81922e5), us, p50 / p99:

| | integration (4c221d2) | first fixes (afa6677) | with conformance's patches (5fd55aa) | this branch |
|---|--:|--:|--:|--:|
| `clone` | 0.26 / 0.37 | 0.24 / 0.35 | 0.29 / 0.60 | 0.30 / 0.59 |
| `wake_open`: a sleeping Postgres answers | 57.6 / 120 | 57.7 / 123 | 68.0 / 137 | 68.1 / 134 |
| `warm_select` | 30.6 / 71 | 30.2 / 73 | 30.4 / 71 | 30.2 / 71 |

The 10 us of a wake are a regression by our rule (above 5%), and the reason is not found. It is not the load average and not the new counters: without them it stays. `perf-gate.sh` calls all cases the same, since its noise on this host was 24 to 126% for these cases. The native engine was not measured, nor the branch after it was joined with the integration line up to e54acfd (new scheduler).

## Later on 25 December

Branch at 8dd8a66, on top of the integration up to e54acfd. All runs below on the native engine, amd64 guest.

**Rights, inside one machine.** Fixed, attacked by nobody else yet.

- After `setfsuid` only `open` used the new id. The way through folders, making and removing names, `chdir`, `chroot` and `access` went on as the effective user: a file server that becomes its client read in its own 0700 folders on the client's behalf (a63ee67).
- The death signal and the readable memory survived a change of ids that raises rights (the security session's 0b1b513 and 814772b, joined with `setfsuid` here; found again by the area `rights`).

**Wrong without a word.**

- An open file of `/proc` had the device and inode number of some pipe or socket, so `cat`, `cp` or `tar` could take two files for one (6fb5e0b).
- The upper half of a register counted where Linux takes an `int`, in about 60 calls (86aeda7).
- A file just opened for reading, whose answers lie ready in the worker, gave data for a length of -1 (fa42ddc).
- A repair that stands above only as a refused call (`c3c5c84`) was data loss: `sendfile` into a file open for appending was accepted, and `cat a >> b` uses it. This report did not say so.
- A buffer that ends before its length was sent as far as it went: `sendto` of 4 bytes with a length of -1 sent what lay up to the end of the memory, and pipes, TCP, `writev`, terminals and `/proc` did the same. Linux moves a stream in pieces and a piece whole or not at all, else `EFAULT`; so do we now. Pieces are 4,096 bytes for pipes and 36,544 for Unix streams (measured on 6.18); TCP's depend on what was sent before, we take 32,768.
- The same in the other direction lost data: a datagram read into a buffer that ends early gave the first bytes and dropped the rest without a word. It says `EFAULT` now. For a stream or a pipe nothing was lost; what does not fit stays now, with the descriptors that came along.
  A difference stays: Linux knows where each write ended and gives the whole ones before the end, we may say `EFAULT` with nothing taken.
- `write` to a file of `/proc` whose text ended early was taken as shorter text.

**New ways to search,** each with what it gave after its repairs.

| command | what it does | result | control |
|---|---|---|---|
| `lengths.py` | every structure and buffer, every length | 22,518 programs, no difference without a reason | |
| `fuzz.py uppers` | the same program with other upper halves | 4,680 programs, 60,743 changed calls, no difference with us | the case `upper-halves` failed before |
| `fuzz.py wide` | upper halves that Linux does look at | 6,442 programs, nothing cut off | `lseek`, `ftruncate`, `pwrite64` made narrow: all three found |
| `edge.sh` | numbers at their edges, overflow checks on | three rounds without a panic; the kernel changed between the second and third | four repaired faults put back: all four found |
| area `rights` | threads that become different users | the source of the two rights faults above | |

The driver itself died natively in about 2% of runs, since Linux put the heap over its fixed addresses (fa30be4). Finds before that with a native end without a step were this.

**Cost of cutting arguments to their type** (86aeda7 against its parent, `guest/cost.c` under `pk`, 20 rounds in alternating order, one guest CPU on host CPUs 2 and 3, p50 / p99 in ns):

| call | before | after |
|---|--:|--:|
| `getpid` | 4268 / 12324 | 4158 / 10953 |
| `read` of 1 byte | 4308 / 12995 | 4265 / 11780 |
| `futex` wake | 4221 / 12288 | 4183 / 10711 |
| `pread` answered without a stop | 1071 / 1549 | 1067 / 1596 |
| `mmap` and `munmap` | 2133 / 3405 | 2137 / 3409 |

**Checked** on 4f00e81 (after it: formatting, one borrow, the measurement program):

- `tests/native/test.sh` with every part: all pass. The server's tests with the native engine and images: all pass.
- With the JIT engine 4 of 31 tests in `real.rs` fail; the same 4 fail at the same lines without these commits.
- `check.sh`: formatting and clippy fail as on main; nothing added.

**Not run:** `perf-gate.sh`, ARM, the cross builds, `advisories`, the kernel's `images` tests (no images at its path).

## Open

The full list, with both answers, is `arch/difffuzz/known.txt`. By weight:

- **Ids and rights belong to the process with us, on Linux to each thread.** A program that lowers the rights of one thread by the bare system call lowers them for all; one that means only one thread to keep them loses them. And if one thread takes its rights back, all have them: a thread that gave them up for good can then hold more than on Linux. Programs that use libc do not see this, it changes all threads. Not changed: it needs a field in the snapshot format.
- **Not enforced:** `MCL_FUTURE` is accepted, but later mappings are not counted against the limit of locked memory. (`RLIMIT_DATA` stood here too; since the merge it is enforced.)
- **Wrong, seldom noticed:** a private futex wake reaches a waiter that did not say private; a buffer that is readable only in part is sent as far as it goes, at places where Linux refuses it; `/proc/self/maps` shows a file's newest name instead of the opened one; no descriptors left (`EMFILE`) is told after other errors; `tkill` of a thread that ended; the owner of descriptors without a file other than pipes and sockets; times of a pipe or socket cannot be set; a socket gets the inode number of a closed one again; no hang-up from `poll` after a refused connection; `wait4` with a bad address for the usage leaves the child, Linux has taken it; connected to 0.0.0.0, `getpeername` says 0.0.0.0 and not 127.0.0.1; the nice value belongs to the process.
- **Missing, refused honestly:** giving up a TCP connection with `connect(AF_UNSPEC)`, binding a listening socket again after `shutdown`, `sendfile` into a datagram socket, `pread` of `/dev/full`, a thread with its own table of descriptors, `vmsplice`, `MSG_COPY`, `setns`, files of namespaces, `/proc/self/mem`, some mixes of clone flags, urgent data, some flags of `preadv2`.
- **Order of checks** where two things are wrong at once: 187 entries.
- **Not made by the generator any more**, since a list entry for them would hide lost memory: memory that is only executable (can be read on Linux here, not with us) and `MAP_GROWSDOWN` (does not grow with us).
- **By choice:** process 1 of a machine can be stopped and killed like any other; Linux protects the first process of a pid namespace. A write to new memory also makes the next few pages, which `mincore` shows. Linux makes one.

## Not tested

- `shutdown(SHUT_RD)` on a connection to the outside: changed, without a test.
- ARM, and the programs of `cases/` on the JIT engine.
- `Machine::learn` and the page lists it hands to copies.
- More than two CPUs in a machine, races between processes and not threads, and races while a machine is copied.
- Programs that load the whole machine: a search on a busy host reports calls as blocking that do not.
- Nobody else has attacked these changes yet. Those of sockets, signals and ids need it before they reach the main branch.
