# On which hosts mote runs

Status: 2026-12-25. On a branch since removed, native engine, base `f15d788` of the integration line. The rounds on 5.14, 5.15, 6.8 and Debian 13 on Intel ran before that merge, on `b706324`. Scripts: `arch/hosts`.

## State, 25 December, evening

Joined with main at e31e919e (one engine, no JIT). The points of the [outside review](outside-review.md) that belong to this work, F1 to F5, are written; security has attacked F1 (f6d61b63: sound, with one gap in the test's list, closed since). **F2, F3, F5 and what was added to F1 wait for an attack by somebody else.**

* Lane B: numbers and lengths of a stored record are proven (4c4ba031), and seven kinds of numbers that were believed are refused (fcbdf3be). [sums.py](../../scripts/sums.py) (step `sums` of `check.sh`): no new sum that can wrap in the seven files that take numbers from guests; the 286 that were there have been read, by me only, and none can wrap on a guest's number. Damaged bytes for eight readers that no proof covers, with 13 planted faults ([noise.py](../../scripts/noise.py), [what must hold](../../verify/edges/README.md)). Next: the rest of items 6 and 8 of the [list](verification-work.md).
* Lane A's specifications: pagestate.rs approved, with a condition on the check around it; place.rs waits for a specification of `number()`.
* Corrected: this said that guest pipes take some 600 MB of the host while the limits count 31. Main had limited them already (arch-parallel.md): 189 MB here (`pk hoard ROOT 4 6 pipes`). What lies in them is counted by 548ceacf: 142 to 145 MB in 4 runs on df052f0d, of which the limits know 128.
* Open: when far more programs want a confined process than there can be, and our kernel doesn't know the limit, machines lose their first program (`pk crowd` with `PK_FILES=0`).

**How to run it:** [verify/filters](../../verify/filters/README.md) (`run.sh`, `run.sh plant`), [verify/edges](../../verify/edges/README.md) (`places.py`, `kani.py`), `tests/native/test.sh ROOT quick` with a ROOT that has a shell (alpine's files and the programs of `guest/setup.sh`), other kernels with `arch/hosts/vm.sh` and `try.sh`.

## Answer

**mote runs on every kernel tried, from 5.14 to 7.4, on six releases of four distributions, as an ordinary user and as the packaged service.** On those before about 6.11 it needed a repair first: there any guest could take a thread of the server for ever.
Nothing tried lacks a wall. From 6.12 on nothing is slower either; before that each stop of a guest costs one or two calls or wake-ups more. A processor from before 2012 is refused with the reason.

**Ask the host itself:** `mote check` says in about 0.1 s what works, what is slower, what is limited and what is missing, by trying it. `mote serve` asks the same at its start. A version number proves nothing: distributions add features to old kernels,
and containers and services take them away from new ones.

## What was tried

| Host | Kernel | Programs | Hostile, 1 / 4 CPUs, of 15 | Unit tests | Server's 32 tests | `mote check` says |
|---|---|---|---|---|---|---|
| this one, not emulated | 6.18 | pass | 15 / 15 | pass | pass | everything works |
| AlmaLinux 9.9 (RHEL 9), SELinux enforcing | 5.14 | pass | 13 / 13 | pass | 31, *time* | 2 slower |
| Ubuntu 22.04 | 5.15 | pass | 10 / 14 | pass | 30, *time*, *memory* | 2 slower |
| Debian 12 | 6.1 | pass | 14 / 12 | pass | 31, *time* | 2 slower |
| Amazon Linux 2023 | 6.1 | pass | 13 / 14 | pass | 30, *time*, *memory* | 2 slower |
| Ubuntu 24.04 | 6.8 | pass | 10 / 12 | pass | 31, *time* | 1 slower |
| Debian 13 | 6.12 | pass | 14 / 12 | pass | 30, *time* twice | works |
| Debian 13 on an emulated AMD EPYC | 6.12 | pass | 14 / 14 | pass | 31, *memory* | works |
| Ubuntu 24.04 with the newest stable kernel | 7.4 | pass | 14 / 14 | pass | 29, *time* twice, *memory* | everything works |

The rest of the hostile guests had too few samples; **none found wrong data**. The failures of the server's tests, none of which appears here on 6.18:

* *time*: `slow_strangers_hold_up_nobody` wants every answer within 0.4 s and got it in 0.4 to 0.8 s; no request failed. `unused_sessions_expire` failed once on Debian 13 and on 7.4 after a fixed wait, and passed alone 2 of 2 on each.
* *memory*: in `large_replies_and_uploads` Linux ended the server, because the machine of 3 GB was full (seen in the kernel's log on 5.15 and 7.4). On AMD it passes 2 of 2 with 5 GB; on Amazon Linux I did not repeat it with more. **The server takes 1.3 to 1.4 GB in this test here too**
  (`VmHWM`, 3 runs), up to 2.0 GB on the slow host. That is not a matter of the kernel, but it deserves a look: 12 clients with files of up to 0.8 MB.
* On the kernels up to 6.8 `mote check` also says that the clocks are limited: they don't trust the cycle counter of this QEMU, 6.12 and later do.

How to read it:

* **All of these were emulated** (QEMU without KVM, 2 processors). That says whether something works, **nothing about speed**, and it makes races rarer or more frequent than on real hardware. "Slower" in this report is a count of calls, not a measurement there.
* The distributions' current cloud images of 24 December 2026, with their own kernel and settings. The program was a static build (musl), the same file for all hosts of a round; between rounds only `mote check` and the merge changed.
* *Unit tests*: the engine (4), the memory (10) and the server's parts (26).
* *Programs*: `mote run` with an Alpine image, 1 and 4 CPUs, as an ordinary user. *Hostile*: the guests of `arch/engine/hostile.py`, which attack the confined process from inside, over the server's API.
  "Too few samples" is not a pass: the guest was too slow under emulation to reach the number of rounds it asks for. No wrong data was found where it was counted.

**Once more with the merged state** (`1f9856a` and this branch up to `74a6c99`, second lock included), on 25 December, emulated as before:

| Host | Kernel | Programs, service, restrictions | Hostile, 1 / 4 CPUs, of 15 | Engine, memory, server's parts | Server's tests that can run there |
|---|---|---|---|---|---|
| AlmaLinux 9 | 5.14 | pass | 11 / 12 | pass | 32 of 33, *memory* |
| Ubuntu 22.04 | 5.15 | pass | 14 / 14 | pass | 33 of 33 |
| Ubuntu 24.04 | 6.8 | pass | 14 / 13 | pass | 33 of 34, *time*; alone it passes 2 of 2 |
| Debian 13 | 6.12 | pass | 14 / 14 | pass | 34 of 34 |

None found wrong data. Seven tests of the server build a library with the host's C compiler to take threads or space away; the static program can't load one, so they ran on 6.18 only. On AlmaLinux and Ubuntu 22.04 the service was tried again after repair 8, with the final build.
Repair 11 came after these rounds: with it everything was run again on 6.18 (both engines), and on 6.8 the tests of the lock and the service.

Restrictions of the host, tried on all of the emulated hosts unless the row says otherwise:

| Restriction | Result |
|---|---|
| Ordinary user, no capabilities | works |
| User namespaces forbidden (`user.max_user_namespaces=0`) | works: mote uses none |
| Docker's default seccomp profile, all capabilities dropped, uid 65532 (host 6.18, Docker with control groups v1) | works |
| Control groups v1 or v2 | no difference: mote uses none. `mote check` reads the limit of processes from either |
| `kernel.yama.ptrace_scope=3` | works: mote doesn't use ptrace |
| `vm.overcommit_memory=2` | works |
| `vm.memfd_noexec=1` | works. 6.8, 6.12, 7.4 |
| `vm.memfd_noexec=2` | **refused, naming the setting**: guests' memory files must be executable. 6.8, 6.12, 7.4 |
| 256 open files, 100 processes | works for a few programs; `mote check` says "limited" and which limit to raise. Real limits only on 5.14, 5.15, 6.1, 6.8 and 7.4: before that my script passed without any where `sh` is `dash` |
| SELinux enforcing (AlmaLinux 9), AppArmor (Ubuntu) | works |
| The service of `packaging/` on systemd 249 and later | works after two corrections, see below |

## What we need from the host

"Seen" is what happened when the feature was taken away: on a kernel without it, or here with a filter that refuses the call (test `the_host_is_checked`).

| Feature | Since Linux | For | How we find out | Without it |
|---|---|---|---|---|
| seccomp notifications | 5.0 | every system call of a guest stops there | a child installs such a filter | refused. Seen |
| only one listener for a process | all | | the same: `EBUSY` | refused: a container manager answers calls itself. Seen |
| their wake-up on the same processor | 6.6 | speed of a stop | the ioctl that switches it on | works, "slower". Seen on 5.14, 5.15 and 6.1 |
| waiting ends when the confined process is gone | about 6.11 (*) | a killed guest gives its thread back | a child waits for a process that has ended, 50 ms at most | **hung for ever; repaired**, now one `poll` more for each stop. The hang seen on 5.14, 5.15 and 6.8 |
| `poll` reports that | 5.9 | the same | not asked: every kernel with `close_range` has it | not seen, no such kernel tried |
| Landlock | 5.13, and switched on | the server's user's files stay closed to a server that a guest has taken over | a child restricts itself and tries to open `/` | **refused, unless the operator passes `--allow-no-landlock`**. Seen |
| Landlock knows about truncation | 6.2 | files for reading only | not asked: our own filter refuses it everywhere | **a readable file could be emptied; repaired**. Seen on 5.15 |
| a signal for each write to a pipe (`F_SETSIG`), also when it is full | 5.14 | interrupt a guest and end its process, without a call that names one (11.) | five writes to a pipe in a child | refused: "a guest is interrupted when its time is up". Read in the source of 5.13 to 7.0; tried on 5.15 and 6.18 |
| `clone` with a descriptor for the child, `pidfd_send_signal`, `close_range` | 5.2, 5.1, 5.9 | the parent of the confined processes ends one that didn't start; close what it must not inherit | each called in a child | refused, naming the call. Seen for the last two |
| executable memory files (`memfd_create`) | 3.17; `MFD_EXEC` 6.3 | all memory of guests | created and mapped with the rights we need | refused, with the reason. Seen with `vm.memfd_noexec=2` |
| memory both writable and executable | all, unless forbidden | guests that make code (Node, Java) | mapped in a child | works, "limited": **such guests are ended**. Seen under `MemoryDenyWriteExecute=yes` |
| `MADV_REMOVE` | 3.5 | give memory back | called in a child | refused. Seen |
| fsgsbase, switched on by the kernel | 5.9, processor from 2012 | threads of guests | the kernel's own flag (`AT_HWCAP2`) | refused by name; seen with a processor of 2008 (`Nehalem`) |
| a cycle counter that the kernel trusts | processor and hypervisor | clocks of guests | the kernel's list of clock sources | works, "limited": clocks may be wrong. Kernels up to 6.8 didn't trust it under QEMU; no jump was seen in these minutes, nor looked for |
| open files and processes | | number of programs at once | the limits, and the control group's | works, "limited"; refused if no process can be started at all. Seen |

(*) Seen: 5.14, 5.15, 6.1 and 6.8 don't; 6.12, 6.18 and 7.4 do. The versions in between were not tried.

The Linux versions of the calls come from their manual pages. The oldest kernel tried is 5.14, so **5.9 to 5.13 are not claimed**.

## Found and repaired

1. **On kernels before about 6.11 a guest could stop the server.** When a guest's process had to be ended, for instance because it made a system call from the wrong place, our thread kept waiting for it for ever. Two such guests took both of a server's two places; other sessions of the same server
   still answered on some hosts, but the thread, its place and the request were lost each time. It is the worst finding here, since any guest can do it. We now ask `poll` first where it is needed. Fault and test: the engine's unit tests hung there (600 s), and pass; `evil block` got no answer in 40 s, now 1.0 to 1.3 s.
   `PK_ASK=0` takes the repair away again. What it costs, measured here on 6.18, where it is not needed (`arch/hosts/ask.sh`, 200,000 stops, 7 alternating rounds): median 5.3 µs for a stop without and 5.4 µs with it, less than the rounds differ (4.7 to 6.1 µs).
2. **Before Linux 6.2 a file that may only be read could be emptied**, by a server process that a guest has taken over: Landlock doesn't know truncation there. Our filter now refuses to open for reading and emptying at once. Test `what_may_only_be_read_cannot_be_emptied`, failed on 5.15 before. AlmaLinux 9 passes even
   without the rule. The odd access mode 3 is refused as well, by reading the kernel's code; it was not shown to do harm. Changing a file's mode is not covered by Landlock on any version.
3. **The service did not start on Ubuntu 22.04**: systemd 249 doesn't know the group `@sandbox`. The calls are now named.
4. **Under the service, guests that make code were ended** (`MemoryDenyWriteExecute=yes` also holds for the confined processes). It is switched off; mote's own filter forbids such memory for mote itself. `arch/hosts/rwx.c` is the guest, `try.sh service` the test.
5. **A store moved to a host with other processor features was called damaged** and set aside under another name. The size and kind of the register state are now part of the layout's name. For a day the whole server refused such a directory. Now it starts: it leaves the
   old state alone, keeps its own in `cpu-SIZE-PARTS` below the data directory, and lists the others' sessions as `not_usable_here` with the reason ("with AVX-512, which this one lacks"). Their names stay taken, so that back on the old processor there are not two. Templates are
   made or loaded again for the new processor; API keys and downloaded layers are shared. Test `sessions_of_another_processor_wait_unharmed`: both kinds of store, after a clean stop and a crash, there and back, every file compared byte by byte (but for `keys.json`, which counts the use of the keys).
   **Those sessions still can't go on there**, see [the proposal](#moving-sessions-between-processors).
6. The native engine did not build against musl. It does, so one program runs on every C library.
7. `mote check` blamed `memfd_create` where `vm.memfd_noexec=2` or a used-up limit of processes was the cause. It names both now; its test failed first.

8. **With the second lock (`94de0be`) the service of `packaging/` didn't start** on any host: systemd refuses `capset` with the other privileged calls, and the lock ended itself. If the call is refused we now look whether there is anything to give up.
   Whoever holds capabilities is refused as before, naming the call. Seen on AlmaLinux 9; `the_host_is_checked` failed first.
9. **One confined process killed while it started ended the whole kernel process** after 30 s in which nobody got another one. Linux does that when memory is short. Now the parent is asked after 100 ms of silence. Test `one_killed_while_it_starts_harms_nobody_else`: the old code ended after 3 kills.
   A start costs the same: 319 µs against 316 µs (p50, median of 7 alternating rounds of 300; the rounds spread from 288 to 356).
10. `learn()`, which finds out whether waits end by themselves (1.), took any error for a yes, so a host that refuses the call would have got the hang back. Only the one right answer counts now. In the other direction a wrong answer costs a call for each stop and nothing else.

11. **A server that a guest had taken over could end other processes of its user**, other tenants' kernels included, and connect to sockets that have a name but no file. The engine needs the call that ends a process, and a filter can't tell whose. From Linux 6.12 Landlock can; before that `mote check` says
   "limited". Test `others_of_the_same_user_are_out_of_reach`, failed before; on 6.8 it finds both open, as the check says there.
   My first version was wrong and was never committed: set after the parent of the confined processes had started, it took the server's own guests for strangers, and a guest in a loop could not be ended. All 41 tests of the server passed with it, since they don't run the engine; the hostile guests stood still.
   So the lock now comes before that parent, and `mote check` (which the server runs at its start) locks itself in the same way and refuses the host if it can't end its own processes. With the wrong order it did.
   **Closed on every kernel since** (point F1 of the outside review). "The engine needs the call that ends a process" was wrong. The server has no call left that names another process: no `pidfd_open`, no `pidfd_send_signal`, `tgkill` only to itself. Each thread of a confined process makes a pipe, asks the host for a signal to itself whenever somebody writes to it (`F_SETSIG`, `F_SETOWN_EX`), and gives our kernel the other end. A byte interrupts the lane, or ends the process. Only the confined process can say whom the signal goes to, before it gets its filter, and it names itself.
   Two ways that the review didn't name were open, too, and are closed: a descriptor of the directory `/proc/PID` does as well as one of the process, and `SO_PEERPIDFD` (Linux 6.5) gives one of whoever is at the other end of a socket. `nothing_is_done_to_others_by_the_back_door` failed first for all of them, `a_worker_that_lies_is_ended_and_nobody_else` tries a confined process that says it was another one, and [verify/filters](../../verify/filters/README.md) proves the filter.
   The attack on it found that a server could still ask how its neighbours are planned (`sched_getaffinity`, `sched_getscheduler`). Looking for more of that kind we found the clock of another process' CPU time: `clock_gettime` takes the number of a process, turned round, as a clock. All of them refuse others now, in the server and in the broker.
   What remains before 6.12: the filter is one wall, not two. `mote check` says so, and `serve --multi` when it starts.
   Its price is one more descriptor for each lane, so fewer programs at once where the limit for open files is small: with 4 CPUs and 4,096 files 409 instead of 681 (`pk crowd`). Where our kernel doesn't know the limit (`PK_FILES=0`, a control) and 1,200 programs want those 409, 1 to 5 of 5 machines lost their first program; the kernel before the change, held to the same 409, lost 1 to 3 of 5 (4 alternating runs each). So that is no fault of the pipes, but it isn't what the test claims either: it holds for some 640 processes. Starting a confined process takes as long as before: 636 µs, before 632 µs (`worker_start_cost`, the median of 7 alternating rounds of 300, p50; p99 868 and 872 µs; one machine, nothing else running). How long an interruption takes in the whole server wasn't measured; the write itself took 695 ns and `tgkill` 908 ns in a program of its own.

12. **A server, front or broker that was taken over could act on other processes of its user** by calls that aren't named after it: `fcntl` makes a descriptor send SIGKILL to anybody, `tgkill` (front and broker), `prlimit64`, `setpriority`, `sched_setaffinity`. It could start processes too, in a namespace of their own. Found while
   writing down what each filter allows. Now each names only ourselves or is gone. The broker's test for this was hollow: it asked for its parent's number, which is forbidden by itself.
   Test `nothing_is_done_to_others_by_the_back_door`: 51 ways, from `kill` to System V memory, each first without walls (so that we know it works) and then behind those of server, guest thread, front and its client threads; `others_are_left_alone` the same for the broker. It found 14 open and, once longer, 7 more. What it doesn't list it doesn't try.
   The parent of the confined processes has a filter of its own since (F3 of the outside review), which they inherit. On hosts before 6.12 Landlock left it Unix sockets by name, everywhere io_uring and user namespaces. It also ends on an order that names a place or a number of lanes that can't be.
13. **A server started as root kept all rights of root** behind the walls, where Landlock sees neither the mode of files nor sockets, and by which it could read any process' environment on newer kernels. The confined processes never had them, the service and the container image aren't root. Server and front now give up all
   capabilities for good (bounding set, securebits), change no modes and make sockets for IPv4 and IPv6 only. So a server started as root can't write a directory of somebody else any more: it says so, with the command that runs it as that user. `a_socket_with_a_path_answers` looks at a running server.
   The starter of `--multi` stays root, since the broker gets a user of its own; it hears nothing but names of tenants. The launcher of the broker does too; it hears single bytes.

**How the waits were tried since** (1.): a process is ended 2,000 times at any moment around the `poll` and the receive, with signals in between (`a_wait_ends_with_the_process_at_any_moment`). It passes on 6.18 both ways, on 5.14 and 5.15 with the `poll`, and hangs there without, as it should.
**The same through the real server** (`arch/hosts/midstop.py`, exactly `9fde091`, emulated): the confined process of a guest that makes calls without end is killed at random moments, beside a neighbour machine. Every request was answered and the neighbour went on: two runs each, 5.14 263 kills, 1.4 s at most; 5.15 267, 1.6 s; 6.8 269, 2.5 s. The same with the start that asks the kernel who sent a message (`7123516`): 5.14 266 kills, 0.44 s; 5.15 261, 1.6 s; its hostile guests, engine and server parts pass on both, but for one test of ours that was already repaired elsewhere (`78e7616`).
Control `PK_ASK=0`: no answer after the first or second kill, 2 of 2 on each of the three. In about 1 of 5 kills there our kernel was just answering, and the guest went on in a new process.
With the `poll` forced on (`PK_ASK=1`) all of the server's tests and all 15 hostile guests (1 and 4 CPUs) pass on 6.18. Two threads never wait on one listener: each lane has its own, and it belongs to the CPU that runs on it (by reading). Our other waits: the receive of a new process' descriptors (9.); the end of a process is
looked for with `poll` and no wait; the watchdog sleeps at most a second while there is something to sweep.
On 5.14 a process that has ended counts as there until its parent has taken note. Ours ignores `SIGCHLD`, so that is at once; it must stay so.

**`hostread` of `tests/native/test.sh` was a fault of the test.** It read a file twice that the host replaces, and called any difference old contents: 2 of 246 runs on the base (`f15d788`) and 7 of 306 on this branch. (Until 25 December this said "not explained".) A busy host simply writes late.
Now the host notes when each write was finished, with the cycle counter that the guest reads too, and a read that began later must see it. On `9fde091`, 3 at once with `PK_LAG` 0 and 100: **660 runs, 487,836 reads, no old contents**; the host was late in 116 of them. Control `PK_NODONE=1`, which leaves the answers in advance in place while the host writes: found in 66 of 66 runs.
The order of the two reads doesn't tell: with the control all old contents are followed by newer ones, just as when the host is late. And the old guest hardly tested answers in advance: who sleeps loses them, and after a few unused ones our kernel makes none. With the protection off it found nothing.

## What Landlock lacks in which version

What we promise: a server that a guest has taken over reaches no file of its user but its own data, and no other process.

| Not covered | Before version (Linux) | Closed by |
|---|---|---|
| anything | 1 (5.13) | nothing: refused, unless `--allow-no-landlock` |
| moving files between directories: always refused | 2 (5.19) | not needed: we don't move files that way across what may be written |
| emptying a file that may only be read | 3 (6.2) | our filter, on every kernel |
| TCP | 4 (6.7) | in part. The front neither listens anew nor connects, and the program for outbound network takes no port (`no_port_is_taken`; before 25 December it could take one from a neighbour, not listen there). **Open and not promised**: the server listens, and fetches images |
| commands to devices (`ioctl`) | 5 (6.10) | our filter: only four particular ones pass; from version 5 on Landlock as well |
| signals to others | 6 (6.12) | our filter, on every kernel (11.); `mote check` says that it is one wall of two |
| sockets with a name but no file | 6 (6.12) | our filter, on every kernel: behind the walls there are no new Unix sockets |
| connecting to a socket that is a file, such as that of Docker, `ssh-agent` or a database | in none seen here | our filter, likewise |
| changing the mode or owner of files elsewhere | in none seen here (up to 7) | our filter, on every kernel: no call for it is left |
| the command line of other processes | 1 (5.13) | nothing: only the starter may read `/proc` beyond itself. Without Landlock (`--allow-no-landlock`) open |
| how the turns of other processes are planned | | **open, only to read** (`sched_getparam`) |

So: **give mote a user of its own**, on every kernel. The table was made by reading `sandbox.rs` and the manual pages. Tried are the rows about files, emptying, modes, signals, sockets and command lines (`nothing_is_done_to_others_by_the_back_door`). The confined processes of guests are not concerned: their filter lets none of these calls through.

### Our own rules, and not a library's

Asked by the list for simplification (`simplify.md` on the main branch, 3c). The server and the program for outbound network each had their own code for the same thing. Now both write their rules with [walls.rs](../../crates/dome/src/walls.rs), about 170 lines with comments; 183 lines less in the two users. That the filters are the same as before is proven, not compared by eye: `verify/filters` reads them back from the host and finds no difference to the table, and all of its planted faults. The two crates were read and not taken:

* `seccompiler` 0.5.0: one filter has one answer for the calls that fit its rules and one for all others. Ours give up to ten answers, as each library wants the errno of a host that doesn't have the call. That would be one filter for each errno, asked one after another at every call.
* `landlock` 0.4.8: about 5,100 lines and, with what it needs, ten new packages, in place of about 60 lines of ours. What is tested stays: each part of the lock takes its own and nothing else (`each_part_takes_its_own`), and one that can't be closed is an error.

The table was behind: since images of up to 32 GiB (8f6e282e) threads that run guests may call `pread64`, for pages that are read late. Those of the front that read from clients could as well, for nothing; not any more. The step `filters` had not been run on that join.

### One user per tenant: what it would take

With `--multi` the kernels of all tenants run as one user, and the brokers as another. 12. closes the ways we know. With a user for each tenant Linux itself would refuse the whole class, also what nobody thought of, on every kernel. **Not built.** Only a mote started as root could do it, as an addition to the filters:

* The starter stays root as it is now, takes the next free number of a range (`--tenant-users FIRST-LAST`, checked against `/etc/passwd`), writes down whose it is, never gives one out twice, and changes to it before it starts a tenant's server. Another number the same way for its broker.
* `tenants/NAME` belongs to that user, mode 0700. Existing directories change hands once, at a start that asks for it; a half-finished change has to be able to go on.
* The front finds clients' keys in those directories and may no longer read them. Either the starter hands them over, or they move to a place of their own; that is the larger part of the work. The cache of layers, one per tenant today, stays with the tenant.
* `ulimit -u` then counts per tenant, which helps too.
* Without root there is no such range (`newuidmap` needs one set up by root, and a namespace). There the filters remain the only wall.

## Processors

| Processor | Register state | Result |
|---|---|---|
| Xeon with AVX-512, no AMX (this host) | 2688 bytes | works |
| QEMU `max` (AVX2, protection keys) | 2696 bytes | works |
| AMD `EPYC-v3` (AVX2) | 832 bytes | works, full round |
| without AVX | 1088 bytes | works; programs and hostile guests (13 / 9 of 15, the rest too few samples, none wrong) |
| without XSAVE | 512 bytes | works; programs only |
| Intel of 2008 (`Nehalem`), no fsgsbase | | `mote check` says why it is impossible, nothing starts |

**Not tried: AMX, and AVX-512 anywhere but here**, since QEMU's emulation has neither. A processor with AMX adds 64 bytes to the state, just what we have room for (2,816 bytes); its 8 KiB of tiles come only when a program asks Linux for them, and the guests' requests end at our kernel. That is from Linux' documentation, not seen.
(Until 25 December this said that the state would be 11 KiB.) The size is read from the confined process at the start, not assumed, and `mote check` prints it. ARM: the native engine doesn't exist there.

## Moving sessions between processors

**Proposal, not built.** State: 25 December 2026. Prototypes in `arch/hosts` show what works.

**What holds today**, tried with a real move (`move.sh`): a data directory made here with a running program and a copy of its session, taken to an emulated AMD processor and back, with both kinds of store. There the server starts, lists the two as `not_usable_here` with the reason, refuses commands to them and serves new sessions.
Not one of the old files had changed, but for the count of the keys' use. Back here the program went on where it was, and so did the copy.

The problem has two halves:

1. **The registers.** The parts of the saved state (XSAVE components) mean the same on every processor and only lie at different places. Copying part by part is enough. `xsave.c` took known values from this host (AVX-512) to emulated ones with other parts (QEMU `max`, AMD `EPYC-v3`) and back: 16 of 16 registers right both ways.
2. **What programs have seen.** glibc looks at CPUID once, at the start, and picks its string functions by it. On a processor with AVX-512 these use registers that others lack, so even a program that knows nothing of AVX-512 can't go on elsewhere: `xsave.c` found those parts in use in a program that only loads AVX registers, and refused.
   Converting registers alone would help nobody: the next call would end the guest with an illegal instruction.

So a session can move only if its programs never saw more than the target has. Either the target has everything (an older to a newer processor of the same maker), or **the operator chose a common set, and guests are shown no more**.

**CPUID can be answered by us:** Linux can make it fault (`ARCH_SET_CPUID`), the stub already has a switch for it that nothing sets, and this host allows it. `cpuid.c` runs programs that way without AVX-512, AMX and protection keys: the shell, Python and Node work, and the state saved under it loaded on the other processor. Limits:

* **It costs.** A program start asks 66 times (`true`) to 99 times (Node). Here a question takes 9.9 µs of the processor and 29 µs answered by a signal handler (p50, `cpuidcost.c`, 9 alternating rounds, 3 runs, nothing else running), so 1.3 to 1.9 ms more for each program start. This is a virtual machine in which both trap to the hypervisor; on bare metal I have not measured.
* **Not everywhere.** The processor has to offer it (`cpuid_fault` in `/proc/cpuinfo`), and a virtual machine has to pass it on. The emulated hosts don't have it. Where it is missing, the option has to be refused, not ignored.
* **It is no wall.** A program that uses AVX-512 without asking still can. Its state then has those parts in use, and the move is refused. A program that asks XGETBV sees the truth, since that can't be made to fault; those we tried look at CPUID first.

What to build, if wanted, in this order:

1. Every stored machine and template carries the CPUID leaves its guests could see and the places of its register parts (some 200 bytes). This changes the format, which belongs to the session "state". Without it nothing later can be decided, so it is worth doing before there are stores to keep.
2. Opening on another processor: if ours has every feature in that list, convert and go on; otherwise `not_usable_here`, as now. A stored state is hostile input: every place and size is checked (`convert` in `xsave.c`).
3. An option such as `--cpu-features avx2`, which hides the rest and is refused where CPUID can't fault. Off by default because of the cost.

Until then: keep hosts that share a data directory on the same kind of processor.

## `mote check`

```
Linux 6.18.44-fc-v5705, x86_64, native engine
works       system calls of guests are caught and answered by us (seccomp notifications)
works       a confined process starts, stops at a system call and hands its registers to us: 2688 bytes of registers beyond the general ones
works       our own process gives up most system calls before a guest runs (seccomp)
works       files of this user stay out of reach of a server that a guest has taken over (Landlock)
works       room for many programs at once
mote runs here.
```

* What `run` and `serve` ask at their start costs little: `mote run` with `echo` took 236.9 ms with and 235.2 ms without (p50 of 60 alternating rounds, p99 249 and 269, `arch/hosts/start.sh`, nothing else running).
* It ends with 0 if a server would start with the same flags, otherwise 1. Every question is asked in a child process, because most answers can't be taken back.
* A missing wall is never accepted silently: `NO WALL` ends with 1, and only `--allow-no-landlock` lets it pass, with a warning.
* `mote serve`, `run`, `recover` and `bench` print what is slower or limited, and refuse with the same words if something is missing.
* Test: `the_host_is_checked` refuses one call after another and expects its name in the answer.

## A machine that waited for ever on a busy host

Found on 25 December while another program kept the host busy: `pk rest ROOT busy` (16 machines that compute, and `true` beside them) sometimes never
ended. One machine had work and no host thread, and nothing would ever have given it one, for as long as the others computed. It
concerns machines of one server process, and with `--multi` each tenant has a process of their own (by reading: `front.rs` starts one for each,
the queue is a static in it), so nobody could do it to another tenant, as I first wrote (1a27922f). It was there before the last changes. Two faults in `Crew` (`crates/kernel/src/smp.rs`):

* A thread that had been called and did not run yet still counted as idle. The next CPU with work called it again instead of getting a thread of its own.
* CPUs that compute give their thread back only if somebody waits, and those that had never had a turn were not counted. With no more threads
  than places nobody made room for them.

Now calls that are on their way are counted, and a CPU that no thread is coming for counts as waiting. Tests in `tests/native/test.sh machines`:
`PK_DROWSY=600` lets a called thread run 600 ms late, as a busy host does; `PK_CREW=1` and `2` leave that many threads. Before the change the late
threads and `PK_CREW=2` and `4` hung in 3 of 3 runs each, after it none did, nor did 40 runs beside six
programs that compute, where the old state hung in the 4th and in the 1st (`PK_CREW=1` was not run on the old state). Speed, old against new, 9 rounds in turns
(`tests/native/pairs.py`): short programs 0.998 [0.940, 1.060], a call 0.969 [0.931, 1.010], a pipe 1.002 [0.976, 1.027], a stat 1.004 [0.962, 1.047].

## A call that the host makes again

If a signal reaches a confined process while we answer its call, the host gives up the notification and makes the call again: a **new**
notification with the same arguments, and our answer to the old one gets `ENOENT`. We answered such a call twice once, or took the lost
answer for the end of the process. Seen by running on 6.18 only (`pk pause ROOT 4 2`; control `PK_ONCE=1`); the other kernels were tried
before this was known, so nothing is said about them.

## The rules shared by server and broker on older kernels

`crates/net/src/walls.rs` (1315ecd1, whose message still says that hosts before 6.18 were not tried): on AlmaLinux 9 (5.14), Ubuntu 22.04 (5.15) and 24.04 (6.8), emulated, the 74 tests of `net`
and the 11 of the sandbox pass, and `mote check` ends with "mote runs here".

## Not tested

* Speed on other kernels, on real hardware. The clock with an untrusted cycle counter over hours.
* gVisor, Kata, Podman, Kubernetes; Docker on another host than this one; control groups v1 with a newer distribution; kernels with other hardening (grsecurity); Google's container OS, which is built without Landlock in 6.6 and 6.12 according to [arch-sameisa.md](arch-sameisa.md), so mote would ask for the flag there.
* A long run: each host was used for minutes.
* The JIT engine on other kernels: it needs none of the notifications. Here on 6.18 its build passes its tests (31, 28 and 41).
* `tests/native/test.sh quick` ran here only, on Alpine without a compiler, Python or Postgres: its hostile, snapshot and control parts pass, but for two controls that failed once under load and found their wrong data 4 of 4 times when repeated.
  The parts that need those programs did not run.
* Whether the hostile guests find a hole that only one of these kernels has: a pass here means that known attacks fail there too.

## Again

`arch/hosts/vm.sh boot NAME IMAGE [CPU]`, `wait`, `push NAME DIR`, `ssh NAME /tmp/t/try.sh PART...`, `stop`. `DIR` needs `mote`, `deps/` (the test programs `cpu`, `mem`, `serverlib`, `server`), `examples/`, `data/` (a data directory into which `mote run` has pulled the image), `evil`, `rwx`, `block`, `hostile.py`, `mote.service`;
everything built for `x86_64-unknown-linux-musl`. An image starts in 2 to 5 minutes, a full round takes 15 to 30. Give a machine 5 GB if the server's tests shall pass, and run nothing else in it meanwhile: two of my failures came from that.
