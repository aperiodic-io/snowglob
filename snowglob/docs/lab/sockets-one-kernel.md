# Sockets as on Linux, in the one kernel

Status: made on integration's 25c18f1, then joined with e54acfd (guest version 6). **Not reviewed by anybody else yet.** What the six patches do is in `docs/lab/arch-sockets.md` (on the default branch); here is what moving them brought.
Numbers are **measured**: 4 vCPUs, itself a VM that other work shared (Intel Xeon 2.60 GHz, model 106), Linux 6.18, no KVM, no IPv6.

## The answer

**All six patches are in `mote/crates`, one commit each, and answer as Linux does, now with network and user namespaces.** Kong, Mosquitto and Caddy over HTTP/3 run from their images; all three fail without the patches.

1. **Ports**: shared only within one network and by one user of the machine. A user namespace changes nothing: two users who are both root in namespaces of their own stay two.
2. **What lies in queues now counts against the machine's memory limit.** This was a hole for any guest: a machine of 64 MB made our process grow by **530 MB**; now by 20.
3. **The random sequences had been blind for lost wake-ups.** With every wake-up lost, 2,000 of them noticed nothing. A new kind of sequence does: 193 of 600.
4. **Cost: 5 to 6 % more CPU time** for a round trip that does nothing else: 1 % for ptrace, 1 to 2 for the patches, 2 to 2.5 for the counting. That is at or above the repository's limit of 5 %; the reason is the hole in point 2.

**Largest risk that is left**: the counting is new code between every guest and our memory, and only I have attacked it.

## Ports, two networks and two users

`tests/native/sockets/ports.c` asks 79 questions, recorded on Linux: sharing by another user, by root, on another address; by the roots of three user namespaces; the same port in two networks and who gets the connections; a socket that a process takes along into another network; names without a file.

* **Found: a name without a file was looked for in the network of the process.** Somebody who moved to another network and kept a socket of the first reached services of the second with it. On Linux the socket decides. Fixed; the fault was there before the patches.
* `ifconfig lo up` said EPERM in a new network, also to root. It works now, with the rights that netlink asks for.
* Controls: `PK_ANYUSER=1` (users don't matter) shows 12 other lines, `PK_ANYNET=1` (all networks are one) 28.

## What lies in queues

Bytes in pipes and streams, datagrams, the error queue, datagrams being put together, System V messages: all of it is memory of our own process. `queues.rs` counts it.

* **Nothing can be forgotten.** The tables of sockets, pipes and message queues note whatever they hand out to be changed, and weigh that again before a queue grows and after each call. There is no list of places that must remember to count.
* **A share.** Queues get a quarter of the machine, and only what is free. Above it UDP drops (and counts the drop), messages and corks get ENOBUFS, `msgsnd` ENOMEM, streams and pipes have less room, as with a small buffer.
* **Others go on.** An empty queue always takes 4 KB, else one hog would stop every pipe of the machine. `press.c` runs a pipe, streams and datagrams beside a hog in a 64 MB machine; all arrives, and nobody who asks `poll` first is sent in circles.
* **So the number of queues has a limit too**: with 4 KB each they may take half of the machine. Beyond, `socket` says ENOBUFS and `pipe` ENFILE. It matters below 128 MB only; above, the 16,384 open files come first.
* A stored machine whose queues are not as long as it says is refused.

Our process and the whole host, by `pk held` (page tables, the host's slab and confined processes included; the host's number is as exact as the host is quiet). Three rounds, equal within 3 MB:

| Machine | 4 processes fill | our process | host | counted | after they ended |
|---|---|---|---|---|---|
| 64 MB, not counted (`PK_UNCOUNTED=1`) | sockets | 527 MB | 530 | 0 | |
| 64 MB | sockets | **20** | 21 | 20 | 0 |
| 64 MB | pipes | **50** | 51 | 48 | 0 |
| 256 MB | sockets | 68 | 69 | 71 | 0 |
| 512 MB | sockets | 122 | 124 | 134 | 0 |

The second review's own test (item 5) was not used as it is: it looks at page tables and the slab, and this memory is in neither. Its finding, what a guest makes by only *reading*, is another matter and not touched here.

**Not counted still**: watches and events of inotify (16,384 events each), epoll sets, timers, what waits to be sent to the host. Each has a limit of its own, but none knows of the machine's memory.

## Lost wake-ups and the sequences

* `PK_LOSTWAKE=N` loses every Nth wake-up of somebody who waits on a socket. The recorded sequences now have 48 lines that show it (4 before), and `seq.py -k wait` makes more.
* **100,000 random sequences: 6 differed**, 4 for faults of ours, now fixed: an edge-triggered epoll that heard twice of the end of a connection, or of a datagram partner that is gone, and `accept` that said EINVAL on a TCP socket shut before it listened. One was a circle of descriptors, one the native side's lack of TIME_WAIT, both known reasons that were matched too narrowly.
* 60,000 more: 3 differed, 2 for one fault, now fixed: **a UDP socket that gave up its partner kept the port chosen for it and went on receiving there.** 40,000 on the state after that: 3 differed, two not again, one where *Linux* tells an edge twice. The 100,000 were not repeated on the last state.
* New reason for a difference: who waits for room at a datagram partner that then stops reading sleeps on Linux for ever, though each new `send` says EPIPE. Here it wakes.

## Speed

CPU time, both builds at the same time on one CPU, 8 to 10 rounds, median (`pair.py`):

| Round trips | patches alone | counting alone | together |
|---|---|---|---|
| TCP | +1.5 % | +1.9 % | +2.9 % |
| UDP | +2.1 % | +2.5 % | **+4.3 %** |
| unix stream | +0.6 % | +2.0 % | +2.9 % |
| unix datagram | +1.3 % | +2.2 % | +3.2 % |
| unix seqpacket | +1.1 % | +2.2 % | +3.8 % |

These are on 25c18f1, against 3e6823c, which has ptrace; the columns are separate runs. ptrace alone costs 0.5 to 1.3 %. One direction only: within the noise for streams, 2.3 % for messages.
On the joined state, against integration's e54acfd, everything of this branch together, 12 rounds:

| Round trips | median (middle half) |
|---|---|
| TCP | +5.6 % (+4.9 to +7.0) |
| UDP | +6.2 % (+5.3 to +7.4) |
| unix stream | +5.0 % (+3.8 to +5.6) |
| unix datagram | +5.0 % (+4.2 to +5.6) |
| unix seqpacket | +5.6 % (+4.8 to +6.8) |

Tried: counting only once per call instead of before and after (no difference to be seen, taken out); two slots instead of a list for what a call touched (3 to 3.7 % became 2 to 2.5, kept).

## Joined with integration's newest state

Four small conflicts. Three things came of putting the parts together:

* **A signal of a process went to a thread that stood still for its tracer**, though another could have taken it, and waited there. Integration's new rule (who ends or blocks a signal passes it on) could do the same. Linux picks a thread that runs; now we do. New check in `guest/trace.c`, which failed before. The fault was in ptrace already.
* A group stop is told now when the last thread stands; its signal for tracers comes from the same list.
* **A confined process can name any signal number, and one that doesn't exist ended the tenant's whole kernel**, since overflow is checked in release builds: 1 of 5 runs of the control `PK_DIRTY` on integration's e54acfd by itself. It is checked where it is read; `pk hostile` asks for it and failed before. That harms the tenant alone, but it is its kernel.

## A fault of this series, found by the sweep

**Netlink answers didn't say who sent them.** C libraries drop such an answer and wait for ever: Envoy and BIND hung, Couchbase didn't end. The kernel is port 0 and says so now. My comparisons had missed it since none of them asked for the sender of a netlink answer; `names.c`, built with glibc and with musl, does, and hung before.
On the real server, from their images (`sockets/server.py`): Envoy and BIND (UDP and TCP) answer as in Docker. Couchbase too, but only with the sweep's `cpuinfo.patch`: it refuses to start on main as well, because `/proc/cpuinfo` doesn't show x86-64-v3.

A UDP socket on `[::]` that serves IPv4 (Consul's DNS, Go's ":port") has 14 cases in `dual.c`. All were right; what they expect is taken from ipv6(7), not recorded, for lack of IPv6 here.

## The state that is handed over

With main at 06707c40 (train 2) merged in, on 25 December 2026, 4 CPUs, native engine: `test.sh "" quick` 245 passed, none failed; `forks`, which was skipped there, passed by itself (4 of 4); the server's native tests all passed (128, 6 marked `ignored` not run). The JIT engine wasn't run again since the merge.

Joined with integration at 5f2e1aa1 (train 3 as it stood; not part of this branch): two conflicts. In `net.rs` take this branch's side: integration's repair of short control messages is in code that `cmsg.rs` replaces, which looks at the length first. `docs/SECURITY_FINDINGS.md` is a list; the row about full pipes and socket queues goes. On that state integration's `own/extreme.c`, which panics here without train 3 (in `memsys.rs`, not in sockets), ends well on 1 and 4 CPUs, and the parts `own`, `trace` and `sockets` passed, but for one of 20,000 random sequences:

**Open, harmless as far as known:** when a client closes first, Linux keeps its port until the server closes too; here it is free at once.

## After the hand-over: groups of receivers

Not part of 7d668004. Each was found by the sweep:

* **Multicast** within the machine, IPv4. Joining was refused with ENODEV, sending with ENETUNREACH. Now two members of Hazelcast in one machine find each other. It never leaves the machine nor its network namespace: behind `eth0` is nobody but the host, which passes nothing on, so nothing is lost silently. Refused as before: groups of IPv6, and joining by source.
* **Groups of netlink**, by which a program is told of new addresses and devices. `bind` with groups was refused, so Jellyfin (.NET) ended at its start. The first network of a machine never changes, so nothing is ever sent there. **Not done:** in a network of a program's own, `lo` can go up, and members don't hear of that.
* **The end of a netlink list** comes as a message of its own, as Linux sends it.
* A connection to the **machine's own address** already came from the right one with this series. RabbitMQ 3.7 wasn't run.

`groups.c` has 143 lines of what Linux says (in a network with an `eth0` like ours, `groups.sh`), and gets the same on 1, 2 and 4 CPUs; before, 77 of them were different or missing. Two things I had assumed wrongly: a socket that has joined nothing hears a group too as soon as anybody on the machine is a member, and what goes out by `lo` comes from the machine's other address, not from 127.0.0.1. IPv4 groups on an IPv6 socket are checked against a list made by hand.

One datagram for 1,000 sockets is weighed for each of them: 21 MB in a machine of 64 MB. Memberships are in copies and in stored machines (`keep.c`). Control: with `PK_ANYNET=1` a group is heard in the other network. The stored format has another number (`...000b`).

Speed against the state before, 40 rounds on a unix socket and 18 on all kinds, 2 CPUs: no difference beyond that between two runs of the same program.

Also after the hand-over: **a client waits while the queue of `listen` is full**, as on Linux. The server used to accept it and close it at once; 34 of 40 clients were hung up on. See `docs/HTTP_API.md`.

## Tests

One command: `tests/native/test.sh "" sockets` (3 minutes; needs Docker's container `xcc` like the rest, and root for the random sequences). `sockets/check.sh PK` alone needs neither. `sockets/real.sh`: the three images.
On the kernel before the patches, scenes, sequences and options all differ (51 kinds of answers to options) and the three images fail.

Joined state: `test.sh "" quick` 240 pass, **2 failed** (both the signal number above); after that fix the parts `evil`, `snap`, `control`, `trace` and `sockets` again: 122 pass, none fails. `forks` was skipped, it needs a tree this VM doesn't have.
Server: all pass with the native engine (all real images) and with JIT (its real images partly skipped for lack of the images). The native ones ran again after the signal number was fixed, those with JIT did not. Kernel tests with the JIT engine pass.
`nsnum` (numbers in namespaces, from the ptrace work) failed once before: the same lines, two of them swapped, because its processes sleep rather than wait for each other. Under load Linux swaps lines as well, in 53 of 3,639 runs, and mote in 52 of 890; never others. `test.sh` now repeats a run that differs in nothing but order.
In an earlier run the old control "old translations kept after a fork" failed: it finds between 0 and 8 wrong values by luck, also without these changes (once in 3 runs). It isn't mine and is left alone.

**Not tested**: IPv6 against Linux, because this host's kernel has none and a namespace can't add it; connections to outside in the sequences; the hog in a machine whose pages are used up as well.
