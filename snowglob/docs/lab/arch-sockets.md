# Sockets as on Linux

Status: finished on 2026-12-24, **not reviewed by anybody else yet**. Patches against `ff0fb58`, tests and how to run them: arch/sockets.
Numbers are **measured** unless marked otherwise. Host: 4 vCPUs, itself a VM that other work shared, Linux 6.18 without IPv6. "Base" is `arch/base` at `ff0fb58`.

## The answer

**The six causes are fixed, and in 105,000 random sequences of socket calls no difference to Linux is left without a cause.** On the base 491 of 500 such sequences differed.

1. **Real programs that failed now work:** Kong starts (it shares ports among its workers), Mosquitto ends when asked instead of hanging, and a client fetched 1 MB over HTTP/3 from Caddy on all addresses. Each was run natively, on the base (fails) and with the patches (works).
2. **An option does what it says or is refused.** The base accepted nearly every option and forgot it. What we refuse, we refuse with an errno that Linux itself uses when a feature is missing, so that programs fall back.
3. **Cost: 0.2 to 2.6 % more CPU time** for round trips and throughput on loopback and unix sockets, within the limit of 3 %.
4. **Open:** IPv6 was not compared with Linux, there are no namespaces in the base, and somebody else has to attack the code. The last section lists the rest.

## The six causes

| Cause | Now | Failed on the base |
|---|---|---|
| 1. `SO_REUSEPORT` | Several TCP or UDP sockets on one port, if all set the option and belong to the same effective user. Connections and senders are spread by a hash; one sender always meets the same socket | second `bind`: EADDRINUSE |
| 2. Source address of UDP | An answer leaves from the address that was asked. `IP_PKTINFO`, `IPV6_PKTINFO`, TTL and TOS in both directions | answers from 0.0.0.0 |
| 3. `shutdown` of a listener | Wakes `accept`, `poll` and `epoll`; those waiting to be accepted are reset | nobody woke |
| 4. Options without effect | See the table below | silently accepted |
| 5. Full unix datagram queue | Not writable; the sender is woken when there is room, also in `epoll` | always writable |
| 6. The end of a TCP connection | The first send after the partner closed succeeds, what had arrived stays readable, then ECONNRESET or EPIPE as on Linux | first send failed in our scenes. The sweep's own reproduction of this cause did **not** differ on the base here |

The random sequences also found faults that nobody had listed, now fixed: `accept` ignored `SO_RCVTIMEO`; `read` leaked descriptors that came over a unix socket; a unix datagram socket could end up with a stranger as its partner, because the number of a closed one was used again; `epoll` without any event asked for did not report a hang-up; a `recvmsg` with `MSG_WAITALL` that a signal ended left its header unwritten.

## All options

`tests/opts.c` sets and reads options 0 to 99 and more on each level with ten kinds of values, on TCP, UDP, UDP-Lite and unix sockets. 3,410 of 3,960 lines differed on the base. What still differs is written down in `tests/opts.known` and is on purpose:

| | Options |
|---|---|
| **Work** | `REUSEADDR`, `REUSEPORT`, `LINGER`, `RCVTIMEO`, `SNDTIMEO`, `RCVLOWAT`, `SNDBUF`, `RCVBUF`, `PASSCRED`, `PEERCRED`, `TIMESTAMP`, `TIMESTAMPNS`, `RXQ_OVFL`, `COOKIE`, `ERROR`; `IP_PKTINFO`, `RECVTTL`, `RECVTOS`, `TTL`, `TOS`, `RECVERR` with its queue, `FREEBIND`, and their IPv6 counterparts; `UDP_SEGMENT`, `UDP_GRO`, `UDP_CORK` |
| **Accepted, change nothing a program could see here** | keep-alive, priorities, `NODELAY`, `QUICKACK`, `TCP_CORK`, `FASTOPEN` of a listener, `DEFER_ACCEPT`, `USER_TIMEOUT`, `BUSY_POLL`, `INCOMING_CPU`, routing hints. Loopback loses nothing; see "not tested" for connections to the outside |
| **Refused, ENOPROTOOPT** | socket filters and BPF, `TIMESTAMPING`, `TXTIME`, `ZEROCOPY`, pacing, times on a TCP stream, `UDP_ENCAP`, router alert, IP options, everything unknown |
| **Refused, EPERM** | `SO_MARK`, `SNDBUFFORCE`, `RCVBUFFORCE`, `IP_TRANSPARENT`, `TCP_REPAIR`: as for a user without rights over the network, also for root |
| **Refused, other** | joining multicast groups ENODEV (no interface carries them); `SO_PEEK_OFF`, `TCP_FASTOPEN_CONNECT` EOPNOTSUPP; urgent data (`MSG_OOB`) EOPNOTSUPP |

## The random sequences

`tests/seq.py` makes sequences of up to some dozen calls: TCP, UDP, all three kinds of unix sockets, `bind`, `listen`, `connect` with and without waiting, `accept`, six ways to send and receive with flags and control messages, `shutdown`, `close`, `dup`, `poll`, `epoll` by level and by edge, descriptors sent along, time limits, `SO_LINGER`, and calls in a second thread. After every call it polls all sockets. Both outputs must be equal; a difference is shrunk to the shortest sequence that shows it.

**Final build, seeds 51 to 55: 105,000 sequences, 3 differed** in a way that no written reason covered. All three were looked at: two are descriptor cycles, one is an extra edge, both explained below. The reasons were then widened to cover them, and the first 4,000 sequences of three seeds run again without a finding; the whole 105,000 were not. 34 more differed once and not when repeated: natively they depend on the moment.

About 300 of 21,000 sequences (1.4 %) meet a difference that is allowed, and **are compared only up to there**:

| Reason | About, of 21,000 |
|---|---|
| Buffers of a stream are smaller than Linux's, which grow to megabytes; so are the odd bytes that fit in the smallest `SO_RCVBUF` | 150 |
| Urgent data is refused | 43 |
| Times on a TCP stream are refused | 40 |
| A listener whose queue is full: Linux drops the first packet and connects a second later, mote connects at once (up to 4,096) | 8 |
| The native side runs without TIME_WAIT | 3 |
| Connecting a TCP socket to itself is refused | 3 |
| `epoll` by edge says once more or less that there is room, or repeats what is still true | 1 |
| A socket that lies in its own queue: Linux finds such cycles after a while and frees them, mote keeps them until the machine ends. They are counted | 1 |
| Others, each with its reason in `allowed()` in `seq.py`: a descriptor closed while another thread waits on it (EBADF or POLLNVAL, as in the base), `IP_PKTINFO` asked for after the datagram came, peeking ahead of descriptors | 1 to 3 each |

270 sequences, those found on the way among them, are kept with Linux's answers and run in `check.sh`.

## Walls and limits

* **Shared ports.** Another user cannot join a port. The control `PK_ANYUSER=1` takes that check away, and the test then finds the foreign socket on the port.
* **Every queue has a limit:** UDP by `SO_RCVBUF` with 640 bytes for each datagram, the error queue 64 KiB within the same limit, unix datagrams 11 per queue and `SO_SNDBUF` per sender, one datagram being put together per socket. With more than 512 sockets they shrink.
* **A guest that fills all of it** (`tests/flood.c`, 4 processes with 4,090 sockets each) makes our process grow to 693 MB; on the base 249 MB, with fewer datagrams held. The time was the same (47 and 49 s, one run each). A first version took twice as long as the base, because closing a socket and looking up a port searched all sockets; both are fixed.
* **Prepared answers.** Every socket call takes back native's prepared answers, by the default in `gift.rs`; none was exempted.
* **Copies and stored machines.** `tests/keep.c` fills sockets with all the new state. Two copies and two machines decoded from storage all found it complete, three times out of three. The stored format changed, so its number went up and older snapshots are refused.
* **Namespaces.** The base has none. Who may share or take a port is decided in one place, `ports.rs`, by the effective user as the machine knows it. When network and user namespaces are joined, that place has to compare them too, **and the joined result needs its own review**.

## Speed

CPU time for the same work, old and new running at the same time on one CPU (`tests/pair.py`, 8 rounds, median; in brackets the middle half). The bytes are checked. An earlier round gave the same picture (−1.4 to +2.6 %).

| | round trips | one direction |
|---|---|---|
| TCP | +1.3 % (0.7 to 2.2) | +0.2 % (−0.8 to 0.6) |
| UDP | **+2.6 % (2.4 to 3.5)** | not measured |
| unix stream | +2.1 % (0.9 to 2.3) | +0.2 % (−0.6 to 0.9) |
| unix datagram | +1.5 % (1.2 to 2.5) | +1.4 % (1.0 to 2.1) |
| unix seqpacket | +1.9 % (1.6 to 2.6) | +1.5 % (1.2 to 1.7) |

The same program against itself gives 0.0 to 0.7 %. So **we are slower by 1 to 3 % per round trip**, and that is real. Elapsed time (`tests/speed.py`, p50 and p99, 9 to 40 rounds) could not decide the question: the same program against itself differed by up to 13 % there.

## Tests

| | Base | With the patches |
|---|---|---|
| `check.sh`: scenes, options, 270 sequences | all three differ | as on Linux |
| `real.sh`: Kong, Mosquitto | both fail | both as native |
| Reproductions of the sweep, 7 for these causes | 6 differ | 5 the same; `sockopt` differs in two options refused on purpose; `dual-udp` answers rightly, but the native side had no IPv6 to compare |
| `arch/base/test.sh "" quick` | | ALL AS EXPECTED, 141 passes; the part `forks` was skipped |
| Unit tests of the kernel crate | | 4 pass |

## Not tested

* **IPv6 against Linux.** The host has none. The code is there and the sweep's program gets right answers, no more.
* **Connections to the outside.** Only loopback was compared. Keep-alive, `TCP_USER_TIMEOUT` and `TCP_DEFER_ACCEPT` are accepted but do nothing there.
* **The product's server and its API, and the JIT engine.** Only `arch/base` was built. The step into `mote/crates` is not made.
* **A control for lost wake-ups.** The scenes fail on the base, which has no wake-up there at all; no fault was planted that makes one get lost only sometimes.
* Options that need rights over the network; more than 2 CPUs in the comparison with Linux; the test of 2,300 forks in the quick run, whose program was not built.
