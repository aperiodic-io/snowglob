# The unit of isolation, its two walls, and moving between engines

Status: finished on 2026-12-24. Throwaway code in `mote/arch/isolation`, raw output in its `results/`.
Every number is **measured** unless it says *preliminary* (few samples, or cut short) or *calculated*. Times are p50.
Host: 4 vCPUs, itself a VM, Linux 6.18, Landlock ABI 7, no protection keys. p99 is often twice p50 here.

## The answer

1. **Unit: one confined host process per guest process, under one broker per tenant.** Our kernel lives in the broker. A worker holds guest
   code and memory and can make 9 kinds of host system call; the broker needs about 37. Today a guest thread has 44 and its process 123.
2. **It is affordable.** A child forked from a confined parent inherits both walls and runs after 0.11 ms. A sleeping Python fork
   holds 0.6 MB, a sleeping Postgres fork 1.15 MB, of which 0.85 MB are pages it wrote itself.
3. **It is fast where it matters.** Unmodified amd64 `python3 -c 'print(1)'` takes 1.1 to 1.6x native, a CPU loop 1.0x. System calls are the price:
   2.3 to 3.7 us each, so a program that does nothing else is 4 to 5x slower.
4. **Candidate E works, but is not worth building for amd64.** With the same instruction set a machine can move at any instruction. A frozen native
   process already answers 1.6 ms after a fork, so the software engine has nothing left to win. Between riscv64 and amd64 a move is impossible.
5. **The two walls are not independent of the host kernel.** Seccomp and Landlock are both enforced by it. See "What is left to attack".

## The two layouts, end to end

A small Linux of our own (620 lines, one process, no threads) runs unmodified Python 3.13 and PostgreSQL 16 (`--single`) from one sealed memfd
of 122 to 771 MiB. **Inside**: this kernel sits in the guest's process and a fork is the host's fork. **Broker**: it sits in a second
process; the worker passes registers through a shared page. "One CPU" pins worker and broker thread together; otherwise both spin on two CPUs.

| | native | inside | broker, spinning | broker, one CPU |
|---|--:|--:|--:|--:|
| `python3 -S -c 'print(1)'`, whole command | 11.3 ms | 14.9 (1.31x) | 16.6 (1.47x) | 12.6 (1.11x) |
| the same under Docker's filter, uid 65534 (*preliminary*, n=9) | 13.7 ms | 1.26x | 1.56x | 1.37x |
| import json, re, asyncio, unittest, argparse (*preliminary*, n=6) | 79.6 ms | 1.13x | 1.34x | 1.24x |
| CPU loop, n=18, under Docker's filter | 373 ms | 0.95x | 1.00x | 1.03x |
| 20,000 small reads (*preliminary*, n=3) | 20.6 ms | 2.0x | 4.3x | 5.1x |
| Python: fork returns / first answer | 9.1 ms start | 0.04 / 1.6 ms | 0.8 / 1.6 ms | 0.8 / 1.8 ms |
| Postgres: fork returns / first answer | 37 ms start | 0.04 / 2.8 ms | 1.2 / 3.2 ms | 1.3 / 3.0 ms |
| Postgres: second answer in a fork | | 0.17 ms | 0.21 ms | 0.20 ms |
| Postgres: migration of 6 statements, one fork | 18 ms | 35 ms | 35 ms | 35 ms |
| Postgres: 50 forks at once, each with that migration (one run) | | 0.51 s | 1.96 s | 0.63 s |

* "Fork returns" is not comparable: inside, the caller only sends a request; in the broker layout the child exists when the call returns.
* Spinning loses as soon as there are more machines than CPUs. Share one CPU by default; spin only when CPUs are idle.
* The migration is twice native although computing is not slower. It runs in a fresh fork, so first use of pages is my explanation; I did not profile it.
* fsync did nothing on either side. Durability is the state worker's subject.
* Ignore the "KiB each while asleep" figures in the raw output of E21 and E22: they came from the host's free memory and proved unreliable. The
  sizes above are sums per process (E25) plus about 32 KiB of kernel stack and slab (E04).

## Experiments

| # | Hypothesis | Measured | Verdict |
|---|---|---|---|
| 01 | Containers offer namespaces, userfaultfd, protection keys | Docker's default profile, no capabilities: none of these, no io_uring. Yes: Landlock, seccomp and its notification, memfd seals, ptrace and `process_vm_readv` on children | **Refuted.** The second wall is Landlock |
| 02 | Confinement is too slow per machine | Landlock 36 us, seccomp 130 (8 rules) to 370 us (100 rules), namespaces 480 us | Refuted |
| 03 | A confined process can be made on demand in 0.5 ms | fork + confine 0.36 ms; with namespaces 0.94; vfork + exec + confine 1.35; **from a confined parent 0.11**; from a pool 0.06 | Confirmed. No pool needed for start alone |
| 03b | A big template makes forks slow | 100 MiB private memory 1.4 ms, 1 GiB 10.5; 100 MiB sealed memfd mapped privately 0.14; **the same with 1 % written 1.2** | Confirmed. Freeze into a memfd, keep the parent clean |
| 04 | 10,000 sleeping processes fit | about 100 KiB each; with Python-like mappings and 5 dirty pages 146 KiB | Confirmed: 1.5 GB |
| 05 | Waking slows with 10,000 sleepers | 0.11 ms with 1,000 and with 10,000; most of it is an idle CPU of this VM | Refuted |
| 06 | Switching between guest processes is dear across host processes | 1.0 us, as between threads; 1.55 with a branch predictor barrier; remapping 60 mappings in one process 152 us | **Refuted.** One address space per guest process |
| 07 | Host copy-on-write beats frames handed out by a broker | first write 1.6 us against 12.4 (same CPU) or 49 (other CPU). Per-page mappings fail at 32,759 scattered pages, and 10,000 make a fork take 12 ms | Confirmed. The broker must not own every frame |
| 08 | Real address spaces map in 1 ms | Python 52 mappings, 82 us; Postgres 242 to 246, 0.28 to 0.36 ms. Fork of a holder 0.12 and 0.25 ms | Confirmed |
| 09 | A sealed template cannot be changed | 9 ways tried, all refused; private writes stay private | Confirmed |
| 10 | Landlock alone hides neighbours | 20 attempts. Landlock alone lets 7 through (UDP, System V memory, `stat`, `sysinfo`, `uname`, priority, fork); with seccomp none | Refuted: both are needed |
| 11 | Sharing a template between tenants is harmless | a line that a neighbour just read takes 274 cycles, an unread one 388; 1 to 10 % of single guesses wrong | **Refuted.** Share templates within a tenant only |
| 12 | A broker is too slow per system call | see below | Partly |
| 13 | Seccomp makes system calls slow | 105 ns without, 97 to 128 with number, argument or address checks | Refuted |
| 14 | A worker needs few host calls | all 471 numbers tried in each layout: worker 9, kernel inside 16, broker 37, guest thread today 44, process today 123, Docker 299 | Confirmed |
| 15 | W^X can be enforced for software engines | compiler in its own process, code memfd sealed against new writable mappings, worker may only map that descriptor executable: 6 attempts refused | Confirmed. Settles W6 of the security review |
| 16 | Limits need cgroups | see below | Mostly refuted |
| 17 | An amd64 interpreter is small | see "Candidate E" | Refuted for real programs |
| 18 | A live machine can change its process at a system call | Python and Postgres ten times each, same answers. Python: find pages 3.6 ms, copy 6.1, new worker 2.6. Postgres 4.3, 18.7, 3.8 | Confirmed |
| 19 | Engines can be switched at any instruction | 2,000 switches software to native, 19,765 round trips, always the same result; 15 us each | Confirmed for one instruction set |
| 20-22 | Real programs meet N1 to N4 | table above | N1, N2 yes; N3 nearly; N4 no |
| 23 | Filling pages in ahead brings a new Postgres fork below 1 ms | forked ahead 2.0 ms; also with read and written pages of an earlier fork filled in **0.94 ms**. Without forking ahead it gains nothing | Confirmed, just |
| 24 | A hostile guest gets nowhere | host `openat`, `socket`, `clone`, `execve`, `ptrace` through our own code end the machine; a neighbour goes on. **A worker forked from the broker finds the broker's secrets in its memory** | Workers must come from a clean parent |
| 25 | All this runs unprivileged | 24 and 20 repeated as uid 65534 under Docker's profile, with 600 Python and 300 Postgres forks asleep | Confirmed |

**One system call answered by our kernel**, ns: function call 3; same process by syscall user dispatch 1,020, by seccomp and `SIGSYS` 1,360. Broker on the same CPU:
instruction patched 2,000, seccomp notification 2,320, `SIGSYS` 3,700, ptrace 3,720. Broker spinning on another CPU: 210 to 390 patched, 1,550 to 1,720 with `SIGSYS`.
Broker asleep on another CPU: 27,000 to 30,000. Protection keys do not exist here, so that layout was not measured; it would also fail N7 on such hosts.

**Limits without cgroups.** Processes: exact, `clone` is not on the worker's list (`RLIMIT_NPROC` does not bind root). Total CPU: `RLIMIT_CPU` of 1 s ended a loop after 1.00 s. CPU share: stop and continue
from the parent, asked 25 %, got 25.0; asked 10, got 10.3. Fairness: guests at nice 19 cut the broker's worst wake-up (p99) from 3.8 ms to 0.14.
Page tables: `RLIMIT_AS`; without it a guest got 128 MiB of page tables for 80 KiB of data. Memory is the weak one: `RLIMIT_DATA` counts address space, not pages, so a copy-on-write template either fits whole
or is refused. Watching each worker every 10 ms (8 us a look) caught a runaway at 75 MiB instead of 64. When the container runs out, `oom_score_adj` made the worker die and the broker live.

## What is left to attack

| | today, one process per tenant | kernel inside | kernel in broker |
|---|---|---|---|
| First wall | checker of machine code, software TLB | process boundary and filter | process boundary and filter |
| Then the guest holds | the tenant's process: all its machines, 44 host calls | its own machine, 16 host calls | its own machine, 9 host calls |
| Next wall | seccomp, Landlock | Landlock | to the tenant: a small protocol read by safe Rust; to the host: Landlock |
| Host kernel | 44 calls, no guest code reaches them unless the checker fails | **`mmap`, `futex`, `sigreturn`, page faults directly from guest code** | the same, with fewer calls |
| Shared memory | everything of the tenant | sealed template | sealed template and one page of 32 KiB per worker, which the broker must read once and never trust |
| Parsers | system calls, ELF, images, the compiler | the same, harming only this machine | the same in the broker, which holds the tenant |
| Can falsify the machine's log | after breaking out | **yes, always** | no |
| Timing | within the tenant's process | shared template, caches, cycle counter | the same |

* Native guests touch the host kernel by design. A hole in `mmap` or `futex` defeats both walls. Only checked code (A, C) puts something in front that is not the host kernel; the price is speed.
  Whether N6 accepts this is the parent's decision. gVisor makes the same choice.
* The host calls numbered 335 and 336 (uretprobe, uprobe) pass any seccomp filter on Linux 6.18. Outside a probe they gave `SIGILL` and an error.
* A forked worker does not inherit its parent-death signal. When my broker was killed, its workers stayed. Put a tenant in a process group and end the group.
* Landlock before ABI 6 does not cover signals and abstract sockets; there only seccomp does.

## Candidate E

* **Same instruction set only.** Of 788,992 words in the writable memory of a small Python process, 18,774 point into code: return addresses, function pointers, method tables.
  They mean nothing to another instruction set, nor do its registers, structure layouts and calling convention. A riscv64 machine can become native only on a riscv64 host.
* **Any instruction will do**, not just system calls: registers, flags and mappings are the whole state. At a system call our kernel already holds most of it.
* **An amd64 interpreter is a project.** Seven programs (Python, libc, libm, Postgres, libcrypto, git, bash) contain 1,392 instruction forms; the 400 most frequent cover 99.0 %. Python's start
  executed 208 forms in the first 450,000 instructions (*preliminary*, stopped by time). My prototype covers the 30 or so mnemonics of one integer test: 4.6 ns per instruction, 18x slower than native.
* **Skip it.** Start native from a frozen process. Moves between processes and to disk need only E18. Keep riscv64 in software as a separate product mode if exact replay stays a requirement.

## Against the targets, for the broker layout

| | Result |
|---|---|
| N1 | Python start 1.1 to 1.6x: met with one CPU, just missed (1.56x) in the worst case. `pytest` and `git` not run |
| N2 | 1.0x: met |
| N3 | Python 0.8 ms, Postgres with one process 1.2 to 1.3 ms: just above. All 9 processes of a real server would take about 2.3 ms (*calculated* from E08), so create a guest process only when it runs. Durable forks not tested |
| N4 | 3.0 ms; 0.94 ms if forked and filled ahead. Single-user mode, not a network connection |
| N5 | met: about 0.3 MB beyond the pages a Postgres fork wrote |
| N6 | two walls against other tenants; against a bug in the host kernel only one |
| N7 | met: uid 65534, no capabilities, Docker's real filter. Not run inside an actual container, nor on an older kernel |
| N8 | unmodified amd64 programs run; images not tested. riscv64 images would need the software engine |
| N9 | not met and not tried. The guest reads the host's clock and cycle counter. The counter can be made to trap; the order of threads cannot be repeated |

## What I would build

1. One broker per tenant with mote's kernel, confined by Landlock and its own short filter, in one process group with its workers.
2. A clean launcher, split off before the broker holds any secret, from which every worker descends.
3. One worker per guest process: static, no library, 9 host calls. Host copy-on-write over sealed memfds, one set per tenant. Forks come from frozen workers at a system call.
4. Broker thread and worker on one CPU. Patch the `syscall` instruction in place, which takes a call from 3.7 to 2.0 us; answer reads of unchanged data in the worker later.
5. For Postgres, a few forks made ahead with their pages filled in.
6. For memory limits, cgroups where the container allows it, watching otherwise.

"Kernel inside" is simpler and its system calls cost a third (1.4 against 3.7 us), but its guest can rewrite its own kernel and so its own log. I would use it only if a machine's history need not be trusted.

**Largest risk:** the host kernel. Guest code runs next to it with 9 calls and page faults, and both walls are the host's. **Second:** my kernel had one process and no threads. Threads, signals, guest `fork` and shared
memory between guest processes are where this layout gets hard: shared pages cannot be the host's private copies, so forking a real Postgres with its shared buffers needs another answer. The native and postgres workers must confirm that part.

## Running it

`cargo build --release` in `mote/arch/isolation`, then `target/x86_64-unknown-linux-gnu/release/iso NAME` with one of `probe steps start density switch trap hand maps seals surface learn wx limit cold e2e warm migrate hostile many engine cover trace`.
`--docker` drops to uid 65534 under Docker's filter. Postgres needs `--what pg --pgdata DIR` with a cleanly stopped cluster.
