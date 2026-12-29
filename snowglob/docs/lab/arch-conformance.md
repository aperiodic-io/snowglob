# Does the common base behave like Linux?

## 25 December: outside review, group K

- K2 on main (d7abbcfe): signals and timers, filter programs, inotify are limited; `patches/main/k2-*.patch`.
  What is still uncounted, the largest being pipe, socket and message queue bytes: end of `results/outside-review/K2.md`.
- K4 and K8: findings with patches in `patches/main/`. K5: finding, no patch. K3, K6 alarm: as Linux. K7: note.
- K9: in part. The remount patch of 63c9b75a is withdrawn; do not apply it.

Status: 2026-12-25. Code, tests and patches: `mote/arch/conformance`. All numbers are **measured** unless marked. Host: 4 vCPUs (Xeon, 2.1 GHz), itself a VM, Linux 6.18, no KVM.
The same amd64 programs ran natively in the same VM; **only what passes natively counts**. "The kernel": the one kernel in `mote/crates` (0180b9c). "Patched": with `patches/crates/00` to `11`. "Joined": the fuzzer session's branch, which holds `01` to `04` already, with `patches/difffuzz`. Sections that name a train were measured on the old base.

## The answer

**Mostly yes, with the patches. Three things were seriously wrong: a program could be lost for good, the kernel often said yes to what it did not do, and a removed file that was still mapped reported a made-up path that crashed native-FFI and JVM programs at start.** Random calls on Linux and here found 82 kinds of the second at first, now 7 kinds in 9 cases, each small (see the fuzzer below).

1. **A process could stop for ever, and SIGKILL did not end it.** When a thread other than the first calls `exec` while the first still runs on another CPU, the kernel could drop the process from its queue. The test for it lost one in 10 of 10 runs, with the fix in 0 of 10. Earlier versions of this report said that `exec` with threads holds: that was wrong, it failed about 1 run in 25.
2. **A user could keep a hand on a set-id program.** A helper that shares folder and root with it could change them while it ran as root. Linux takes the rights away in that case; now we do too. This was open in the kernel, inside the guest only.
3. **Old images could not list a folder.** `getdents` was missing; C libraries before 2.28 use nothing else. `ls /` failed in Debian 9 and CentOS 7 and works now. All 373 call numbers were asked: 103 end as `ENOSYS`, each with a reason in `calls.tsv`, and `calls.py` fails if another one appears.
4. **Two databases that did not start do now.** CockroachDB 24.1 (needs `/proc/diskstats`) and Couchbase 8.0 (needs the processor's real abilities in `/proc/cpuinfo`) took data and answered queries as natively. CockroachDB also kept its data through a stop and a SIGKILL. One run each. **A third kind crashed at start** — OpenSearch, Cassandra and Neo4j through JNA's libffi — because a removed-but-mapped file showed as `/dev/zero (deleted)` in `/proc/PID/maps`; libffi reopened `/dev/zero`, mapped zeros as code and jumped there. Now the real deleted path is shown (train 4, `maps-deleted.patch`).
5. **Four ways to ask that data lasts were not kept**: `sendfile`, `copy_file_range`, `splice` and `fallocate` on a file opened with `O_SYNC` or `O_DSYNC` said done and never told the host. Fixed; `durable.py` asks all 25 cases.
6. **True now**: load, idle time, memory and bytes in `/proc`; `nice`, which did nothing; the stack limit, which was always 8 MB, so that programs with a raised one crashed.
7. **In numbers**: the table below.
8. **The cost**: none that we could measure, see "Speed" below.

What still fails is nearly always refused, not wrong. `ptrace` is what users will ask for next.

## On the one kernel

| patch | what | fails without it |
|---|---|---|
| `00-getdents` | folders for C libraries before 2.28 | `own/dents.c` |
| `00-lost` | the lost process; applies alone | `own/execrace.c`, sometimes `own/forks.c` |
| `01-calls` | the second half of the old `fixes.patch`: unknown flags, fields and arguments refused, limits, `MSG_MORE` | `own/refuse.c`, LTP, the fuzzer |
| `02-names` | names of removed files in `maps` and `fd` (JNA, Neo4j and Cassandra crashed), memfd names, folders of CPUs, `coredump_filter`, owner of pipes, durability | `own/named.c`, `durable.py` |
| `03-numbers` | the numbers in `/proc` | `own/truth.c` |
| `04-files` | timer slack, personality, one NUMA node, open files, a disk list with one idle device | `own/truth.c`, CockroachDB |
| `05-sched` | `sched_setattr`, `sched_getattr`; nobody leaves the idle policy or clears "reset on fork" without the right | `own/schedattr.c` |
| `06-attributes` | `user.`, `trusted.` and `security.` attributes, in snapshots and images too; `security.capability` is refused | `own/xattr.c`, unit tests |
| `07-cpuinfo` | what the processor says of itself, by `cpuid` | `own/cpuinfo.c`, Couchbase 8.0 |
| `08-nice` | shares by Linux's weights when others want the CPU: nicer by 5 gives 3.07 : 1 (Linux 3.03), by 10 9.4 : 1 (9.05); alone a program keeps all. It belongs to the thread, as on Linux | `own/nice.c` |
| `09-stack` | the stack follows `RLIMIT_STACK`, up to 256 MB, at once and after `exec` | `own/limits.c` |
| `10-setid` | point 2 above; `fallocate` clears set-id bits | `own/filecaps.c` |
| `10-tools` | the usual lines of `/proc/meminfo` (`procs` showed "inf" %), reading `adjtimex`: "not synchronised", as nobody here knows better | `own/tools.c` |
| `11-filecaps` | file capabilities: `setcap`, `ping` without root, images that bring them. **Apart, and not to be taken before the second security review** | `own/filecaps.c` |

**Speed** (`mt`, 4 threads, 9 rounds in random order, medians; all patches but `10-tools`, against the kernel without; in brackets the unpatched program a second time): futex ping-pong +1.1 % (−0.2), pipe −1.8 (+8.1), plain calls +2.6 (−0.5), contended mutex −1.5 (0.0), map and unmap −4.3 (−9.8). All of it is noise of this machine; a loss below some 5 to 10 % would not show for pipes and memory.

**Also run**, with all patches: the server's tests with native machines (`real` 18, `server` 31, `second` 1 and one that is ignored by default), the unit tests of files and images, `forks` 40 times and `execrace` 10 times on the final set and on the joined branch: nothing failed. The base's `test.sh quick` with `00` to `08`: 4 failures on a busy machine. Three of them (`busy` and two controls) were repeated on a quiet one with all patches but `10-tools`, 3 times each, beside the kernel without: `busy` passed each time, the controls found what they should but for one run. The control "our kernel panics when it has no files left" fails without the patches too. "hostread: old contents" is the test's own limit of 2 ms: under load it failed in 12 of 14 runs with an earlier state of the patches and 9 of 14 without; with 20 ms in 0 of 28.

### Where the numbers in /proc come from

A guest must not learn about the host or other machines from them. Read in the code, not attacked:

| file | from |
|---|---|
| `loadavg`, `stat`, `uptime`, `PID/stat`, `PID/io` | counted by this machine's own kernel for its own programs. Its CPU time runs on the wall clock, so a busy host makes it larger; a guest can see that with any clock |
| `meminfo`, `PID/status`, `smaps` | this machine's limit and its own pages. Sharing with other machines is not shown |
| `diskstats` | fixed text, all zeros |
| `cpuinfo` | **the host's processor**: vendor, model, abilities. The `cpuid` instruction tells every program the same. The number of CPUs is the machine's own. If `cpuid` is ever closed to guests, this has to follow |
| `adjtimex` | fixed values and the guest's own clock; not the host's state |

### Calls that the host answers itself

335 (`uretprobe`) and 336 (`uprobe`) pass every seccomp filter of a new host. They answered as natively, `SIGILL` and `ENXIO`, and do nothing outside a probe. `hostcalls.c` makes 3,075 calls (amd64, x32, 32 bit, the old vsyscall page) behind a filter that refuses all, and fails if any other gets through. It asks the host it runs on, so **run it on every new host kernel**.

### Still wrong or missing, known

* System time is always 0; time in calls counts as the program's own. Counting it means one more write on every call; not tried.
* `/proc/net/dev` counts nothing. `VmPeak` is the present size. `RssFile` and `Mapped` are upper bounds: whole pages of mapped files, touched or not. A folder takes 0 blocks in `du`, on most disks 4 KB.
* `fallocate` promises room that later writers can still take.
* The stack limit set by *another* process (`prlimit PID`) counts only from the next `exec`.
* Access control lists are refused (`ENOTSUP`), since storing them without obeying them would be the old habit. Attributes of `security.` cannot be set inside a user namespace.
* `membarrier` offers nothing and says so. Audit, netfilter and generic netlink sockets are refused with `EPROTONOSUPPORT`, which audit libraries take as "no audit here".
* **First-namespace root holds every capability (all 40), by decision — the reference for root is a privileged machine, not a default container.** A mote sandbox is a machine of its own, not a container sharing a host kernel: its rights act only on its own kernel, and agents expect mount, namespaces and `nice` to work, so root keeps all capabilities on purpose. Compare root against `docker run --privileged` or a VM; compare an ordinary user against a default container. So the capability-gated calls a *default* container denies to root (the alarm clocks, the kernel log, `SYS_ADMIN` mounts, ptrace across users, raising `nice`, `mlockall` past the limit) are allowed for mote's root and that is correct under this reference. The per-call checks added below are right for the unprivileged boundary, which is what a default container constrains. One thing to watch, handed to the sweep: a program from a popular image that behaves *worse* because it has more rights than under Docker — tries a privileged path and stops at a later mote error instead of the clean `EPERM` it would get in a container.

**Linux AIO is the first of the 23 open calls.** ScyllaDB ends without it (the sweep's finding); MySQL and nginx ask for it and go on without. How large (*argued*, nothing built): six calls, about 300 lines and tests. Files are in memory, so a read or write can be done inside `io_submit`; what needs care is `IOCB_CMD_POLL`, which has to wait like `poll`, waiting in `io_getevents`, the eventfd that is told, durability for `IOCB_CMD_FSYNC` and `O_DSYNC`, and the state in snapshots. The ring in the program's memory can stay empty: libaio looks for a magic number there and makes the call if it is missing. Whether ScyllaDB does the same has to be looked at first. `/proc/sys/fs/aio-max-nr` and `aio-nr` belong to it.

### Review of the joined branch

What I found in the ten files that both sides changed, by running my programs, the suites and the fuzzer on it:

* **Ids per thread (`patches/difffuzz/14-ids.patch`) opens no hole.** It moves the real, effective, saved and filesystem user and group ids, the groups, every capability set, `keep_caps`, securebits and `no_new_privs` to the thread, as on Linux, with the leader's ids kept for `/proc` after it ends. Built against the same `a2253a6` baseline with and without it and run through the whole differential battery (about 890 id-and-capability checks a round, eight rounds, uid 1000 in a user namespace of its own): **zero new "yes where Linux says no".** The only differences it makes are the 22 values and 4 after-states that the set-id fix below corrects. So a per-thread id is now a real Linux credential, not a shared one.
* **The set-id fix was needed and is small.** On the difffuzz line (the `setfsuid` security fix `55b4c7a`) the author's claim that the other id calls "translate already" held under test. But a namespaced or unprivileged writer kept the set-id bits across a write, because `drop_suid` asked a namespace-local `CAP_FSETID`; `fallocate` never cleared them at all. Patch `patches/difffuzz/15-setid-on-write.patch` (and `patches/security/setid-on-write.patch` for `55b4c7a`) asks `CAP_FSETID` in the first namespace and clears on `fallocate`; `own/setid.c` checks its 30 set-user-ID cases native and patched 30 of 30, the base 20 of 30. (The 7 set-group-ID cases the file also now holds are the separate train-3 `setid-sgid.patch` below, on the integration line.)
* **A waiting `connect` said it had succeeded** (`patches/difffuzz/13-connect.patch`): a non-blocking connect to an outside address that was still in flight reported `EISCONN`/ready instead of `EINPROGRESS`/`EALREADY`. Fixed; the base's `outbound` test goes from 4 of 8 to 8 of 8.
* **The rest of the gap is older, not from the join.** Against native, the `a2253a6` line still shows about 43 "yes where Linux says no" and 243 different values; these are the difffuzz-branch fixes it does not yet carry (confirmed: `setfsuid` still leaves an untranslated filesystem uid where native and the fixed line show `nobody`), not anything the ids or connect work introduced.

## The table per area (old base, train 22)

LTP system calls, the Open POSIX suite and our own tests, by area; the C library and Go suites by suite (Go: single tests). Train 22, one round each.

| area | pass natively | base, 4 CPUs | patched, 1 CPU | patched, 4 CPUs |
|---|---|---|---|---|
| futexes, threads | 471 | 454 | 450 | 449 |
| signals | 688 | 671 | 686 | 686 |
| fork, exec, wait, exit | 162 | 122 | 131 | 131 |
| scheduling, limits | 108 | 65 | 82 | 82 |
| timers, clocks | 188 | 126 | 134 | 134 |
| memory | 171 | 128 | 152 | 152 |
| epoll, poll, pipes, events | 187 | 146 | 152 | 151 |
| sockets | 56 | 20 | 29 | 29 |
| System V and message queues | 97 | 40 | 45 | 45 |
| users, capabilities | 104 | 59 | 64 | 64 |
| files, folders, /proc | 444 (base: 441) | 310 | 331 | 332 |
| C library (libc-test) | 231 | 227 | 231 | 231 |
| Go's own library, by single test | 5986 | 5957 | not run on 22 | 5960 |

* On the unpatched base LTP's own library ends nearly every test at once, because a write to `oom_score_adj` is dropped (89 of 1,151 pass). To compare fairly, the tests there were made to skip that step.
* "futexes, threads" is lower with the patch because 21 tests ask for real-time scheduling: the base said yes and did nothing, the patch says `EPERM`, as a container without that right does. No other test that passed on the base fails with the patch.
* One test, `aio_suspend_9-1`, fails on 1 CPU in 16 to 18 of 20 runs with and without the patch, natively (4 CPUs) never. Not looked into.
* Two runs of one version differ by up to four tests. `results/differences-*.txt` lists every test that differs, with its message.

Own suite `mote/compat`, scripts and CPython's tests, of the older base f4b8d1e (patched on train 22 and 4 CPUs: 200 of the 210):

| | pass natively | base, 1 CPU | base, 4 CPUs | patched, 1 CPU | patched, 4 CPUs |
|---|---|---|---|---|---|
| C programs | 118 | 109 | 109 | 112 | 112 |
| CPython's tests | 71 | 62 | 62 | 66 | 66 |
| shell and Python scripts | 21 | 19 | 19 | 20 | 20 |

Three of the five CPython files that remain (`os`, `posix`, `shutil`) only skipped more tests than natively, for want of extended attributes and namespaces. `time` passes too, with another number of skipped tests; `termios` is a real difference (two wrong arguments accepted).

## Silent wrong answers

A result with a success code that Linux does not give. Fixed ones are in `patches/fixes.patch`; "test" is the program that fails without the fix.

| what | who notices | state | test |
|---|---|---|---|
| **inotify**: a watch is accepted, nothing is ever reported | every file watcher, `tail -f`, dev servers | fixed: real inotify | `own/inotify.c`, LTP `inotify*` |
| **CPU affinity** accepted and ignored; every thread told it is on one CPU | thread pools, benchmarks, NUMA libraries | fixed | `own/small.c`, `own/cpu.c` |
| **CPU clocks** of threads and processes ran with the wall clock; `SIGPROF` missed the running thread | profilers, `time`, limits | fixed; signals go to running threads in turn | `own/cpu.c` |
| **Missed ticks** of a POSIX timer were not counted (`timer_getoverrun` 0) | real-time loops, profilers | fixed | `own/timers.c` |
| **Resource limits** other than files accepted, not enforced: `AS`, `DATA`, `NPROC`, `FSIZE` on truncate, `MEMLOCK`, `CPU` | runners that rely on them against runaway tests | fixed; the stack limit with `09-stack` | `own/limits.c` |
| **Edge-triggered epoll**: a new edge reported only the event that caused it, not the whole state | event loops that wait for write readiness | fixed | `own/fds.c` |
| Signal frame: no error code, trap number or fault address; `SS_AUTODISARM` accepted and ignored | garbage collectors, JITs and crash reporters that ask "was it a write?" | fixed | `own/sigctx.c`, `own/sigctx2.c` |
| TCP: a reset or data that nobody read looked like a normal end of file; poll flags of half open connections | clients that tell "done" from "broken off" | fixed | `own/small.c` |
| `/proc/PID/task/TID/*` showed the whole process | thread names in debuggers, `top -H` | fixed | `own/small.c` |
| Writes to `/proc/sys` and `oom_score_adj` accepted and dropped | service managers | fixed (`EROFS`, real value) | LTP |
| `personality`, unknown flags of `pidfd_open`, `faccessat2`, `fchmodat2`, `timerfd_settime`, `mmap` with an unknown type | programs that probe for features | fixed | LTP |
| **memfd seals** accepted, not enforced, read back as 0 | Wayland, `systemd`, sandboxes that share memory | the Chromium session's patch | LTP `memfd_create01` |
| `MSG_MORE` ignored: parts of a UDP message go out one by one | DNS and QUIC libraries | fixed | `own/refuse.c` |
| Unknown options of known levels in `setsockopt`/`getsockopt` succeed | feature probes | the Chromium session's patch | LTP |
| `ioprio_set`, `setfsuid`, `setfsgid`, `mlockall` do nothing | backup tools, NFS servers | fixed | `own/refuse.c` |
| System time is always 0 in `times`, `getrusage` | `time`, build statistics | **open** | LTP |
| `clone` with `CLONE_FILES` but not `CLONE_THREAD`: a descriptor closed on one side stays open on the other | hand-made thread libraries | the Chromium session's patch | `mote/compat` `process/clone` |
| `futex` wake or requeue on an address without memory succeeds | nobody we know | fixed | `own/refuse.c` |
| Memory from the pool can still be read after `munmap` | use after free goes unseen | known, by design | – |

The calls that `chromium.md` section 4 lists are left to its session.

## The fuzzer: random calls, Linux beside the base

`fuzz/fuzz.c` makes sequences of up to 20 calls out of about 190 kinds, with arguments that are mostly plausible and sometimes wrong, as an unprivileged user. `fuzz/fuzz.py` runs each sequence twice on Linux and twice on the base and compares results, errors, memory and file state. After a call that worked on one side only, the rest of that sequence is not counted.

**Control:** the same 9,000 sequences on train 22 without the patch find every fault again that the patch fixes.

| kind of difference (kinds / cases) | train 22 | with the patch |
|---|---|---|
| **silent: error on Linux, success here** | **82 / 3,644** | **7 / 9** |
| crash: the program ends here | 2 / 23 | 0 |
| success on both, another answer | 9 / 59 | 8 / 49 |
| another state or success on Linux only | 37 / 3,167 | 30 / 309 |
| refused by both, another error number | 292 / 4,006 | 227 / 2,215 |
| missing call | 11 / 1,432 | 4 / 24 |

What it found that a real program could meet, all fixed:

* A signal sent with `rt_sigqueueinfo` to a negative process id **ended the caller**; a CPU limit of 0 killed at once instead of after a second.
* `read`, `write`, `pread`, `pwrite` with a length or place that overflows did a part and said so, or wrote at the wrong end; Linux says `EFAULT` or `EINVAL`.
* `open` with `O_CREAT` and `O_DIRECTORY` failed but left a file behind. `O_NOFOLLOW` followed the links in `/proc`.
* Unknown flags were accepted by `statx`, `utimensat`, `fchownat`, `copy_file_range`, `renameat2`, `mprotect`, `madvise`, `futex`, `mlockall`; clocks and schedulers that do not exist, and processes that do not exist, got a yes from `clock_*`, `timer_create`, `sched_*`, `ioprio_*`.
* `epoll_create(0)`, `select` with a negative time, `sendto` on a connected socket with another address, wrong protocols in `socketpair`.

A last round on the final build with 9,000 other sequences: 8 silent kinds, 24 cases, no crash. What is left: `fallocate` on a flag that depends on the file system, order of checks with a null path, flags of `preadv2`/`pwritev2`, `ftruncate` on something that is no file, `O_TRUNC` on a read-only `/proc` file, `F_SETFL` and `F_SETOWN` in rare cases. Differences in the error number are nearly all the order in which two mistakes in one call are looked at.
`fuzz/known.json` holds 11 differences that are right or belong to others, each with its reason; it hides them, so it is the place to doubt first.
Socket options and memfd seals are left out on purpose: the Chromium session's patch `chromium/base/promises.patch` does them and has its own comparison of 67,584 option calls.

## What the LTP failures are

LTP cases that pass natively and still fail with the patch. `./split.py` sorts them by their messages; those called silent were read one by one.

| kind | cases before (train 13) | now | what |
|---|---|---|---|
| refused honestly | 231 | 228 | next section |
| test set-up | 39 | 38 | needs a disk device, a mounted file system, 5 GB, a file only root of the host has |
| other error number or order | 26 | 20 | refused on both sides, such as `EPERM` where Linux says `EINVAL` first |
| wakes late | 9 | 0, but 8 in the container and in other rounds | a machine at rest needs 0.2 to 2 ms to come back; left to its session |
| **wrong answer with a success code** | **40** | **12** | below |

The 12: `setsockopt01 getsockopt01 accept02 memfd_create01` (the Chromium session's patch); `times03` (system time is always 0) and `getrusage03` (the most memory of ended children is not kept); `mincore05` (says resident for a page of a file that was never touched); `epoll_wait16` (one event wakes every waiter with `EPOLLEXCLUSIVE`: more work, no wrong result); `timer_settime03` (overruns of a 1 ns timer); `bind02` (a port below 1024 for a user; Docker allows that too); `send02` (`MSG_MORE` in one of its cases); `sched_rr_get_interval03` is an honest refusal that the sorting takes for a wrong answer.

**Corrections to the first version of this report.** `inotify12` is not "two watches of one file", which always worked, but writes to a file that was unlinked while open; fixed. `setfsuid`, `ioprio_set`, `mlock`, `MSG_MORE`, the ambient bit and `getcwd` outside the root are done now, not refused.

## For users: supported, refused, never

"Used by": which of 20 programs here contain the call, by `who.py` in their machine code: glibc, git, Java 21, Node 22, Python 3, PHP, Perl, Postgres 16, Redis, Go, tar, cp, gdb, strace, curl, OpenSSL, cargo, systemd, make, clang. **A lower bound**: a number that comes from a variable is not found, nor what a library brings that was not looked at. Containing a call is not needing it.

| call | here | used by | what happens |
|---|---|---|---|
| threads, signals, futexes with owner death and hand-over, epoll, timerfd, eventfd, signalfd, inotify, pidfd, memfd, System V IPC, POSIX timers, `splice`, `copy_file_range`, file locks, seccomp filters (train 20) | **supported** | all | – |
| `clone3`, `rseq`, `openat2` | refused, `ENOSYS` | glibc | it uses the older call, as on an older Linux |
| `io_uring_*` | refused, `ENOSYS`; Docker refuses it too (`EPERM`) | Node | falls back to threads |
| extended attributes and file capabilities | **attributes supported** (`06-attributes`); capabilities wait for the review (`11-filecaps`) | Java, Python, setcap; tar, cp and rsync through a library | – |
| **`ptrace`** | refused, `EPERM` | gdb, strace, Go's tests | no debugger inside. Worth having one day |
| `process_vm_readv`/`writev` | refused, `ENOSYS` | strace | debuggers only |
| `pkey_*` | refused, `ENOSYS` | Node | V8 goes on without |
| real-time scheduling, `nice` below 0 without the right | refused, `EPERM` | audio, databases that try | as in Docker |
| `perf_event_open` | refused, `ENOSYS` | gdb | profilers with hardware counters do not work; Docker refuses too |
| POSIX message queues `mq_*` | refused, `ENOSYS` | glibc only | the largest group in the test suites, in no program here |
| `get_mempolicy`, `mbind` | refused, `ENOSYS` | Java, Python | they take it as "one node", which is true |
| file leases, `F_NOTIFY`, `vmsplice`, `userfaultfd`, `io_submit`, `landlock`, `fanotify`, `kcmp`, `pidfd_getfd`, `futex_waitv`, `name_to_handle_at`, `keyctl` | refused | glibc has wrappers for some | none found that needs one |
| an epoll inside an epoll | refused, `ELOOP` | systemd's event loop, Wayland (*argued*, not measured) | **cheap to miss, worth doing next** |
| `SIGIO` for sockets (`FIOASYNC`) | **accepted, no signal ever comes** | nginx asks for it once at start | the one promise we know and kept, because refusing stops nginx (*argued*) |
| `mount`, `umount2`, `pivot_root`, `setns`, `clock_settime`, `reboot`, modules, `kexec`, `swapon`, `bpf`, `iopl`, `quotactl`, `acct` | **never**, `EPERM` or `ENOSYS` | systemd, container tools | belong to the host. Namespaces have a session of their own |

Of the calls of amd64 Linux 103 are answered with `ENOSYS`; `calls.tsv` holds the list, `calls.py` checks it.

## On the integration branch

`./on.sh DIR` lays `patches/integration/` on the branch and gets the tests ready. One round, of what passes natively:

| suite | train 22, 4 CPUs | patched, 4 CPUs | patched, 1 CPU | patched, in Docker, 4 CPUs |
|---|---|---|---|---|
| LTP | 762 of 1,151 | 853 | 852 | 846 |
| Open POSIX | 1,370 of 1,505 | 1,385 | 1,385 | 1,385 |
| libc-test | 227 of 231 | 231 | 231 | 231 |
| own | 9 of 18 | 19 of 20 | 19 of 20 | 19 of 20 |
| the base's `test.sh quick`, checks | not run without the patch | 94, all as expected | | |

The one of our own that failed there was `limits`, for the stack; fixed since by `09-stack`. Skipped in `test.sh`: `forks`, which wants another root. It ran four times with the last versions; in one of them its control "old translations kept after a fork" found nothing, though it should find wrong data. Alone it found some in 21 of 21 runs, equally often with the patch and without (medians 7 and 7), so that was chance; the control is weaker than it should be under load. **Real programs**, the same script on Linux and on the patched base: `cp -a` (modes, times, hard and symbolic links), `tar --xattrs` there and back, Python's `shutil.copytree`, `ls`, Java's `NetworkInterface` (names, flags, MTU, addresses). One difference: `os.setxattr` was refused then; it works with `06-attributes`. `rsync` is not installed here.

`docker.py` makes the container from local files; it runs as user 65534 with `--cap-drop ALL` and `no-new-privileges`, and prints `Seccomp: 2`.

**Speed** (`mt`, 4 threads, 25 rounds in random order, medians; the same unpatched program twice differs by 1 to 3 %): futex ping-pong −5.8 %, pipe −2.4 %, plain calls +3.8 %, contended mutex +1.8 %, map and unmap +0.5 %.
A first version lost 10 % on futexes and pipes. The reason was a second list of times that every switch wrote, a line of the cache that goes from CPU to CPU. The time under the lock shows it better than the rate does: 1,605 ns a call before, 1,821 with the first version, about 1,650 to 1,700 now.

**A program that sleeps wakes later there.** A machine that rests gives back its threads after 2 ms (`PK_LINGER`) and its processes after 50 ms (`PK_REST`). Median lateness of `nanosleep` by LTP (train 13): 1 ms: 0.17 ms (natively 0.06); 100 ms: 1.9 (0.07); 1 s: 1.9. This is what resting costs, not a fault; another session has it.

### Train 3: between users, and set-id on a write

More "yes where Linux says no", found by running the same programs as uid 1000 beside native and fixed on the integration line. Each is a patch in `patches/integration/` with a test under `own/` that fails on the base and passes with it; the kernel crate's own tests stay green on every one.

| what the base allowed an unprivileged user | Linux | patch / test |
|---|---|---|
| open or list another user's `/proc/PID/fd` and `/fdinfo` (the open descriptors of root or another user) | `EACCES`; the owner still reaches its own, even once a uid change made it undumpable | `procfd-permission.patch` / `own/procfd.c` |
| arm an alarm clock (`timerfd_create` of `CLOCK_*_ALARM`) | `EPERM` without `CAP_WAKE_ALARM`; `timer_create` of them is `ENOTSUP` here | `alarm-syslog.patch` / `own/alarm-syslog.c` |
| read the kernel-log size (`syslog` `SIZE_BUFFER`) | `EPERM` without `CAP_SYSLOG` | same |
| `ioprio_set` the real-time class, or any process that is not the caller's own (it was a success stub) | `EPERM` without `CAP_SYS_NICE` or a matching real user id | `ioprio-permission.patch` / `own/ioprio.c` |
| keep the set-group-ID bit on a write by someone not in the file's group, with no group-execute bit | cleared, as the set-user-ID bit is (mandatory record locking, which gave that bit a meaning, left Linux in 5.15) | `setid-sgid.patch` / `own/setid.c` |

The reference throughout is a **default Docker container**, not a bare host, and that moved two of these. **Low ports were not the simple "below 1024".** A container sets `net/ipv4/ip_unprivileged_port_start` to 0 in its first network namespace, so even an ordinary user binds `:80` there; a namespace a guest makes gets the kernel default 1024, where a port below it needs `CAP_NET_BIND_SERVICE` in the owning user namespace. That is now a per-namespace sysctl, shown in `/proc/sys` and read-only there as in a container (`ports-unprivileged-start.patch` / `own/ports-sysctl.c`, verified against `docker run ubuntu:24.04` for the first namespace and against the kernel for a guest one). **The alarm/syslog checks gate the unprivileged boundary, which is the one a default container sets.** A default container grants root only ~14 capabilities (CapBnd `0xa80425fb`: no `WAKE_ALARM`, `SYSLOG`, `SYS_ADMIN`, `NET_ADMIN`...), while mote grants first-namespace root all 40. That difference is **by decision, not a gap**: a sandbox is a machine of its own, so root is compared against `docker run --privileged` or a VM (all capabilities), and an ordinary user against a default container. These patches therefore check the capability at the unprivileged boundary and leave root unrestricted, which is correct under that reference. See the known-differences note above.

### Train 4: live `/proc`, tty timing, and a crash

Behavioral differences, each now implemented on the integration line with a self-judging test under `own/` that fails on the base and passes with the patch; the kernel crate's tests stay green on every one.

| what the base did | Linux | patch / test |
|---|---|---|
| a removed file still mapped or held by an fd showed as `/dev/zero (deleted)` in `/proc/PID/maps` and `/ (deleted)` in fd links — JNA's libffi reopened `/dev/zero`, mapped zeros as code and crashed OpenSearch, Cassandra and Neo4j at start | the real path with ` (deleted)`; a memfd as `/memfd:<name> (deleted)` | `maps-deleted.patch` / `own/maps-deleted.c` |
| `/proc/PID/cmdline` and `environ` were a snapshot taken at `exec`, so a server that rewrites its `argv` (postgres, nginx, sshd) showed the old title to `ps` | read live from the process's stack, for itself and another process | `cmdline-live.patch` / `own/cmdline-live.c` |
| a non-canonical tty ignored `VMIN`/`VTIME`, returning what was queued the moment one byte arrived | wait for `VMIN` bytes when `TIME` is 0, return at once when `MIN` is 0, else a tenths-of-a-second timer (survives a checkpoint) | `vmin-vtime.patch` / `own/vmin-vtime.c` |
| `/proc/PID/status` omitted `RssAnon`/`RssFile`/`RssShmem`, `VmData`, `VmStk`, `VmSwap` (glibc, the JVM and Node read them) | present; `VmExe`/`VmLib`/`VmPTE` left out, not guessed | `status-vm-fields.patch` / `own/vmstatus.c` |

`maps-deleted` keeps the last path of an unlinked-but-live inode (fs snapshot version 2→3); `cmdline-live` records `arg_start..env_end` on the process (four `u64` in the Proc snapshot) — both are Proc/fs-format changes to sequence with the branch's MAGIC. `/proc/PID/status` now gives what mote can get right: `VmData`/`VmStk` from the mapping walk, and since mote's `VmRSS` counts only private pages (file pages are shared through the file's page map, a pre-existing choice) `RssAnon == VmRSS` with the file/shmem splits 0; `VmExe`/`VmLib` need the loader's `start_code`/`end_code` and `VmPTE` needs page tables, neither kept, so they stay absent rather than estimated. A FIFO whose writer is killed already matches native (drains, then end of file); `own/fifo.c` confirms it.

**Two of these change a stored format, and both refuse an old store rather than misread it.** maps-deleted adds a field to each inode and bumps the filesystem snapshot VERSION 2→3; fs decode already refuses a version it does not know. cmdline-live adds four fields to `Proc`. `Proc` is below `Machine`, and the kernel snapshot's MAGIC folds in only `Machine`'s own field names, so it does not move for a `Proc` change — the manual number must be raised by hand, which the base's own comment says to do. Caught in the act: without that bump an old store keeps the live MAGIC and the new, longer `Proc` decoder reads it in silence. The patch raises it `0x…0009`→`0x…000a`, so an old store is refused by the existing check; `tests/abi.rs::a_store_with_the_previous_magic_is_refused` re-heads a valid store with the old number and checks decode returns `None` (and fails if the bump is reverted). Integration sequences the one final number if another train-4 patch also changes a sub-`Machine` type.

**So it cannot happen again, a test now covers every stored type, not just `Machine` (`snapshot-layout-guard.patch`).** The silent-misread was possible only because nothing tied "a field changed on a type below `Machine`" to "the number must move" — a developer had to read a comment. The `codec!` macro now emits a `CODEC_SIG` (name + field list) for every struct and enum it defines, and `codec.rs` folds the `CODEC_SIG` of `Machine` and all 36 types stored under it into one pinned hash in `the_stored_layout_is_unchanged`; change a field of any of them and that test fails, telling you to raise the manual number and update the pin together. It is a test on purpose, not folded into the MAGIC: a hash in the MAGIC would move the stored bytes' leading number, which is what the snapshot fuzzer walks (see the largest-remaining-risk section), so the guard is kept where it cannot disturb what ships. `corrupt_input` still passes unchanged with it applied.

**The patches cost nothing a speed gate should see, and integration measures that natively.** The authoritative check is integration's own native perf-gate, run over the whole of train 4 before the format hash is fixed: a loss above 5 % is then searched. That is where the number of record stands, because these patches ship on the native engine, and the one benchmark harness for it (`arch/native/nk`) is pinned to the native session's base and does not build against the integration tip, so I did not run it here. The reason to expect no loss is structural rather than measured: the cases a gate watches are `Machine::clone` and a sleeping backend answering a query, and `Machine::clone` shares base inodes and the process table through `Arc`, so the larger `Inode` (maps-deleted) and `Proc` (cmdline-live's four fields) are not deep-copied on a clone; none of the patches touch the socket/query path a wake exercises; and `clone` runs no guest code through any engine at all, so its cost is identical under native, jit or interpreter by construction. Corroborating only, not the gate: a 31-round `arch/difffuzz/pinned.py` run on the jit engine (the engine being retired) over the riscv64 postgres image showed tip-vs-all-patches identical at the low end — `clone` min 0.279 µs both (p50 0.287 vs 0.288), `wake_open` min 157.4 vs 156.6 µs, `wake_connect` within 0.1 % — and an earlier 68-vs-58 µs p50 reading was host noise (`pinned.py`'s own note is that only min/p10 is the code). Raw jit numbers in `results/perf-regression.txt`.

## Freezes, wrong errors, missing calls

* **A process lost for ever.** The kernel keeps a list of who runs on which CPU. `exec` from a second thread gives that thread the number of the process, which the first thread may still have on another CPU. Taken from the queue in that moment, the new one looked like "still running elsewhere" and was dropped. `own/execrace.c`: 10 of 10 runs on the kernel without the patch, 0 of 10 with all patches, 0 of 6 with `00-lost` alone. `own/forks.c` met it in 1 of 25 runs before and 0 of 60 after. The old base has the same lines; not tested there.
* **Freeze: two programs that open one FIFO.** Each woke the other for ever inside `K::next`, with the lock held: the whole machine stood still, and so did the host's side of it. Found because LTP `pipeio` did not end; `own/herd.c` does it at once on 1 and 4 CPUs. Fixed by one line in `open_fifo`, now in the base, together with a bound on the rounds of that loop.
* **`EINTR` where Linux gives a result.** If what a call waits for arrives together with a signal, Linux looks for the result first. The base looked for the signal first: `wait()` with a `SIGCHLD` handler without `SA_RESTART` gave `EINTR` 194 to 200 times of 200, natively 0; reading a byte that was followed by a signal 60 to 267 of 300 times. Now 0. Test: `own/both.c`.
* **Priority-inheritance and robust futexes** were missing (`ENOSYS`). Now lock, try, unlock with hand-over to the first waiter, and `EOWNERDEAD` when the owner is killed on another CPU (`own/pi.c`). No priorities are inherited, as there are none; requeueing to such a futex is still missing.
* **Missing, honestly refused**: POSIX message queues (the largest group in the table), `openat2`, `userfaultfd`, `process_vm_readv`, `kcmp`, `pidfd_getfd`, `futex_waitv`, `landlock`, `keyctl`, `vmsplice`, `F_NOTIFY` and leases, real-time scheduling (`EPERM`, as in a container without the right). `splice` accepts only pipes and files, so Go copies from socket to socket by hand.

## What is new in the base

Our own tests, each compared with Linux in the same VM. "base" is the base without our patches on 4 CPUs.

| | tests | base | patched |
|---|---|---|---|
| Signals to threads on other CPUs, `sigwait`, `signalfd`, stop and kill | `sigrace`, `stopkill` | as Linux | as Linux |
| `fork`, `vfork`, `exec`, `posix_spawn` while other threads run | `forks`, `execrace` | **a process lost**, seen only on the one kernel, late | as Linux |
| Shared file mappings, truncating under them, append, pipe atomicity | `files` | as Linux | as Linux |
| `mprotect`, `munmap`, `mremap` while others use the memory | `remap` | as Linux | as Linux |
| Vector registers and rounding across switches, code rewritten in place | `state`, `regs` | as Linux | as Linux |
| Timers | `timers` | overruns lost | as Linux |
| Priority and robust futexes | `pi` | missing | as Linux |
| Many waiters for one thing | `herd` | **froze**, now as Linux | as Linux |
| Epoll, descriptors over sockets | `fds` | edges differ | as Linux |
| Result and signal together | `both` | **differs** | as Linux |

**Races, many times.** The twelve tests that race ran 10 times each, patched, on 4 CPUs: 120 of 120 pass. `both` ran 60 times: 60 of 60. The base's own memory tests on the patched kernel found no foreign word and no bad block (`evil unmap`, `dontneed`, `protect`, `fork`, `cow`, `pool`, `poolfork`; `pk snap` with 60 threads, with and without delayed memory commands). `evil scribble` ends with status 137 on both, patched or not.

After these and the table only one line for writes to closed connections changed; the socket tests, libc-test and Go ran again after it.

**Speed**, patched against base (both of the version before the last merge), alternating, 5 rounds, 4 CPUs, medians: calls −3 %, futex ping-pong +11 %, pipe ping-pong +10 %, contended mutex 0 %, map and unmap −9 %. The rounds of one version differ by up to 30 %, so this is noise (`results/speed.txt`).
A contended priority-inheritance mutex is slow: 12 to 20 s where Linux needs 5.6 s, since every hand-over goes through the kernel.

## Not shown

* The owner's own `docker.sh` was not run, as it needs images from the network. Its memory and `reads` tests ran in our container by hand: all well.
* Nothing was run on another processor or an older host kernel.
* LTP tests that need devices, modules, other file systems or IPv6 fail natively here and do not count.
* Real programs (make, Postgres, Chromium) were not timed with the patch, only the small loops above.
* Not run: the kernel's own selftests as a whole and stress-ng. LTP, POSIX, libc-test, CPython and Go took their place.

## The largest remaining risk

**Answers that are wrong together, not one by one.** The fuzzer compares single calls in short sequences of one thread. It says nothing about two threads or processes at once, about blocking calls that are interrupted, or about calls that it does not make. The three worst faults we ever found, the lost process, the frozen machine and `EINTR` from `wait()`, were of that kind and would have passed it. The lost process also passed 120 of 120 runs of our own race tests once, and showed itself only later, in 1 run of 10.
Next: sequences on two threads with the order fixed by hand, and large programs with their own tests (Node, Java, Postgres) beside Linux.

Second: **`fuzz/known.json` and the options of others.** What stands in there is not looked at again.

Third, found while hardening the snapshot format: **the decoder accepts corrupt snapshots that then hang or panic the kernel, and `tests/abi.rs::corrupt_input` passes at its default 1000 rounds only by the luck of the current MAGIC value.** That test mutates a valid store, decodes it, and runs what decodes, expecting rejection or harmless behaviour under a 60-second patience and a finite instruction budget. Its mutations are seeded, but which bytes it reaches depend on the store's leading MAGIC, so the MAGIC is effectively part of the seed. Two real faults hide just past where it looks: a chance MAGIC steers it onto a `pipes` store that decodes and then **loops forever inside the second `run_on`** without spending its budget (a budget-escape in the run path); and at `FUZZ=120` (6000 rounds) on the plain integration tip a `procs` store decodes to a machine whose own re-encoding `decode` then **rejects** (`reload`'s "own encoding rejected"), an encode/decode round-trip the decoder should preserve or refuse up front. Neither is reached at the default rounds with the shipping MAGIC, which is why the suite is green. These are decoder/run-path robustness faults, owned by the snapshot/kernel side rather than conformance; the fix is for `decode` to validate the invariants it relies on (so such stores are refused at the door) or for `run_on` to honour its budget on every path, and for `corrupt_input` to run more rounds and across a few MAGIC values so its pass does not depend on one. Handed to that owner; this is why the stronger format guard above is a test and is kept out of the MAGIC.

## Again

`mote/arch/conformance/README.md` says what to build once. **`./one.sh DIR` repeats everything about the one kernel, in 13 minutes here.** For the old base: `./on.sh DIR` and there `./all.sh` repeats everything (about 40 minutes, *calculated*), `./all.sh quick` the patched base on 4 CPUs with the fuzzer (under 9 minutes).

## gVisor's system call tests (26 December 2026)

259 of 266 programs build without Bazel (`arch/conformance/gvisor.py`; seven don't compile or link). Run as root natively (`adapters/native`) and on mote 62a16fc7 with 4 CPUs, 90 s for each program,
compared case by case (`gvcompare.py`). Natively 14,859 cases report, 11,769 pass. **2,654 of those do not pass on mote**, in 128 programs:

| On mote | Cases | What it is |
|---|---|---|
| skipped | 1,083 | the test itself finds something missing and skips. Not looked at |
| not reached | 417 | an earlier case of the program hung or ended it, or the 90 s ran out |
| refused: `EPROTONOSUPPORT`, `ENOSYS`, `ENODEV`, `EAFNOSUPPORT`, `EOPNOTSUPP` | 587 | netfilter, landlock, cgroup2, packet and raw sockets and others we don't have |
| refused or answered with another errno (`EINVAL`, `EPERM`, `EACCES`, ...) | the rest | **not analyzed**; `EINVAL` includes `splice` from a socket and into a netlink socket |
| a wrong value | 122 | **not analyzed** |

Only the cases that hung were followed up, each alone and against Linux:

| Case | Result |
|---|---|
| `PipeTest.BlockPartialWriteClosed` | **silent difference, repaired**: no `SIGPIPE` for a partly written call (`pipe_partial`) |
| `PrctlTest.PDeathSig` | **silent difference, repaired**: the signal came when the parent *process* ended, not when the *thread* that forked did (`pdeath_thread`) |
| `TcpSocketTest.SendUnblocksOnSendBufferIncrease` | difference by design: a send buffer larger than our default is reported by `getsockopt` but makes no room in the stream (`net.rs`, `capacity`) |
| `SpliceToPipe` (TCP), `NetlinkRouteTest.SpliceFromPipe` | refused with `EINVAL`: `splice` with these sockets is missing |
| `ProcessVMTest.TestWritevSubProcess` | refused with `ENOSYS`: `process_vm_writev` is missing |
| `PtraceTest.AccessVmUsesAttachCreds_CapDroppedAfterAttach` | **hang, repaired**: a tracee of a stopped process never ran after `PTRACE_CONT` (`guest/trace.c`, stored format `0x…0011`). The case then fails on `PTRACE_POKEDATA`, which is refused |
| `Inotify.EpollNoDeadlock` | **silent difference, repaired**: listing a directory told no watcher (`list_access`) |
| `PtyTest.SwitchCanonToNoncanonEmptyInput`, the futex and `TCPLinger2` cases | pass alone: the program's 90 s had run out |

**Run again after the repairs** (mote at 10c0bdef): 118 of 259 programs pass, 2,590 cases do not, 148 of them marked silently different. The page and the table are of this run.

**Sorted by machine** (same day, mote at 26b10f43): [gvisor-differences.md](gvisor-differences.md), made by `arch/conformance/gvsort.py`. 2,616 cases: 1,051 in programs that test what mote does not offer, 945 gaps the program learns of,
74 refusals with another errno, 366 not reached, 6 hangs, 2 unsorted and 172 marked silently different. "Silently different" is what the script concludes from the test's output, not a finding: read by hand so far, several follow from an
earlier case, some are behaviour Linux allows (`SEEK_DATA` on a file system that says all is data), and four were faults, repaired after that run (`leftovers`). **Most of the 172 are not read yet**; the `/proc`, `TIME_WAIT` and `TCP_CORK`
ones are the largest groups.
