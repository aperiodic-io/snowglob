# Roadmap to production

**Focus (decided by the user): bursty, short-lived, untrusted work.**
* **A. Sandboxes for AI agents.** A real Linux with Python, bash and Postgres per task; untrusted code; rewind
  and branch when the agent goes wrong.
* **B. Branching databases for tests.** Boot and seed Postgres once, fork it 50 ways in parallel, run an isolated
  test suite or migration in each.

Everything below is ordered by what A and B need. Not a goal: long CPU-heavy jobs such as compiling large
projects, where hardware virtualization is faster. Sleeping databases remain a feature, not the headline.

| needed for | item | owner | done when |
|---|---|---|---|
| A B | fork over HTTP, `count` up to 256, each with its own Postgres address | server | 50 forks migrated in parallel over TCP, isolated |
| A | timeouts and interrupts that end everything a request started | server | conformance suite passes on the real server |
| A | limits untrusted code can't escape (memory, processes, disk, CPU, output, lifetime) | kernel, server | a test per limit, the host process survives |
| A | **independent human security review** | open | findings fixed; until then no untrusted code |
| A B | branch, checkout, undo with files, processes and an open Postgres | server | conformance suite and an agent example |
| B | new connection to a fork | kernel, patched Postgres | under 1 ms |
| A | git, pip, pytest, node | kernel, runtimes | each runs its own smoke test |
| A | outbound network behind an explicit allowlist, off by default | kernel, server | `pip install` and `git clone` work, everything else is refused |
| A | secrets that stay outside the machine, added to allowed requests on the host | net | a guest can use a key but never read it |
| B | plugins for pytest, Vitest/Jest and any command | testkit | each test gets its own `DATABASE_URL` |
| A B | benchmarks: `crates/crystal/examples/fork.rs`, agent loop with rewind, against containers | integration | one command reproduces them on a quiet machine |

**Where a new connection to a fork stands** (29 December 2026, one host with 4 CPUs, `bench/pgconn.py`). Stock Postgres 16
takes 1.9 to 2.8 ms for a new connection natively (p50, `trust`), since it starts a backend each time; to a fork in a machine 13.6 to
17 ms. Per connection the machine stops about 590 times (393 system calls that our kernel answers, 144 faults on unmapped pages, 48
on write-protected ones) at about 23 us each. Under 1 ms needs both fewer stops, as the patches of `postgres/` made in the
RISC-V time, and cheaper ones. For a service that doesn't fork per client (`bench/syncs.py`) a new connection takes 0.34 to 0.50 ms.

**What B must beat.** Postgres's own `CREATE DATABASE ... TEMPLATE` does the simple case well. Same job (10,000 rows, 50
copies, a migration and a test in each, 4 at a time) on the same busy 4-core machine, load 11-16, so only a rough comparison:
native Postgres 16 with templates on a RAM disk 5.4-6.4 s over six runs; snowglob 8.0 s in the run right after (3.7-5.5 s earlier,
at lower load). For one small database and plain queries snowglob is therefore **not** the faster choice. Its case is what a
template cannot copy: live connections and open transactions, roles and settings of the whole server, and several
services seeded together. See [ALTERNATIVES.md](ALTERNATIVES.md).
Preliminary measurements (77a30123) narrow this further. Templates isolate extensions too; copying the data
directory with reflinks isolates everything tested except live state. Ten steps with undo took 279 ms with templates and
658 ms on snowglob, because statements run slower and the first query after going back takes 20 ms; only the save itself is
faster (6 against 17 ms). So undo is no speed argument for databases yet; a fork in mid-transaction (13 ms) has no equivalent.

Up to twenty workers may run at once; when one
finishes, take the next unblocked item.

## Running
This tree: kernel, server (real machines behind the API, fork, streaming fix).
Done and merged: fs, oci, lab, console, research, mmu, postgres, pgfast, store, sdk, compat, runtimes.

## Milestones
The first list and its numbers belonged to the engines for RISC-V programs, which are gone since December 2026.
Python, stock Postgres, Node and the usual package managers run natively.
Open: the budgets in PERF.md measured again on a quiet machine, and the release gate below green.

## After the focus items, in order
1. **Integration owner**: wire all crates together, `scripts/check.sh` (fmt, clippy, tests, fuzz smoke,
   perf gate) as the local replacement for CI, pre-push hook, reproducible release build.
2. **Robustness**: each crate owner keeps randomized tests for malformed input, limits and
   engine agreement. **Open: independent security review.** The automated attempt stopped early
   (docs/SECURITY_FINDINGS.md), so isolation has not been adversarially tested. This needs a
   qualified human reviewer before anyone runs untrusted code on snowglob.
3. **Performance**: whole-system profiles of Python and Postgres; the price of a system call and of a page fault; template
   working-set prefetch.
4. **Compatibility**: LTP subset, musl/glibc test suites, language images (Go, Rust, Ruby, Perl, OpenJDK),
   `pip install`, git; outbound networking behind an explicit allowlist.
5. **Operations**: metrics, structured logs, upgrade and log-format versioning, backup/restore,
   replication of the WAL to a second host, quotas, systemd unit, container image, static binary.
6. **Docs**: README, security policy, threat model, operator guide, licence audit.

## Isolation, beyond the release gate

Proposed on 2 January 2027: options, not commitments. None of it replaces the release gate, and all costs are estimates or
not known. Two facts are behind it: the host kernel is the only thing behind both walls, and all sessions of a tenant share one
memory file ([SECURITY_REVIEW.md](SECURITY_REVIEW.md)).

### New isolation designs

**A virtual machine without devices or a guest kernel.** The guest's code runs in a hardware virtual machine with no disk, network
card or Linux inside; its only way out is a call to our server. The confined process and its filters stay around it.
* *Stops:* an escape through one host kernel bug that a worker can reach; an attacker would need a KVM bug and then a second one.
  It is the only design here that holds against a guest that can make any system call.
* *Does not cover:* hosts without `/dev/kvm`, as on many cloud machines, so it can only be an option. KVM joins the trusted code.
* *Tried:* nothing of ours. [Hyperlight](https://github.com/hyperlight-dev/hyperlight) runs small virtual machines of this kind;
  running unmodified Linux programs in one, with our kernel answering, is new.
* *Start and stop:* [SECURITY_REVIEW.md](SECURITY_REVIEW.md) accepts the host kernel as the only backstop, and that decision has to
  change first. Then a trial on a host with `/dev/kvm`; stop if starting or trapping costs too much.

**Sealed generations.** When a machine is copied, its memory file is sealed against writing for good, and each copy writes to a
file of its own. The host kernel then lets nobody make a shared page writable again.
* *Stops:* a forgotten write right to a page that copies share: it becomes a refused copy, not a leak. Mistakes within the file
  that a machine still writes to are not covered.
* *Open problem:* Linux refuses the seal (`EBUSY`) while any shared mapping made from a writable descriptor is left, even a
  read-only one. A private mapping, or a read-only one made from a read-only descriptor, doesn't stop it. Our server keeps one
  memory file for all sessions of a tenant and maps it writable (`crates/flake/src/bits.rs`). The design therefore needs a file
  for each machine and another way for the server to reach memory, which we don't have.
* *Costs:* freed pages of a sealed file come back only with the whole file, so long-lived machines need compaction; each level of
  copying adds a file, so long chains need merging.
* *Tried:* how Linux 6.18 treats the seal, with test programs outside snowglob. Nothing inside snowglob.
* *Start and stop:* not before the open problem has an answer. Then behind a switch, and the default only after measuring copies,
  restarts and memory.

**One kernel process for each session.** Today one process holds the kernels and memory of all of a tenant's sessions. Split it:
a confined process for each session's kernel and engine, others for HTTP and keys, storage and network, each with only the
descriptors it needs.
* *Stops:* a fault in one session's kernel reaching other sessions' kernels, keys, storage or the network.
* *Does not cover:* host kernel bugs. Other sessions' memory stays within reach as long as they share one memory file.
* *Costs:* more processes and memory, and one more hop for some calls.
* *Tried:* design only.
* *Start and stop:* first measure how many sessions fit with a process each; don't split if that is too few.

**A small, proven memory keeper.** One tiny process owns all memory files and decides who gets which; session processes ask it
and can't take memory. It runs under one lock and knows nothing about Linux, so that all of it can be proven.
* *Stops:* the aim is that even a taken-over session can't reach another's memory, as long as the host kernel holds.
* *Needs:* a process and memory files of its own for each session, from the two designs above.
* *Costs:* about 1,500 lines to write and prove (estimate).
* *Tried:* design only. [Atmosphere](https://mars-research.github.io/doc/2025-sosp-atmo.pdf), a microkernel of this shape,
  was proven.
* *Start and stop:* after 1.0 and last, once the split shows what it must do.

The virtual machine and the memory keeper are options for after 1.0. Suggested order: first the two trials (the virtual machine, and
sessions per host), then sealed generations, the keeper last.

### Proofs of what keeps guests apart

An estimated 15% of the shipped code can be proven usefully, and it holds most of what separates guests (counted on 2 January 2027;
the split is our estimate). Today's [proofs](../verify/README.md) are real but cover little of it. In order:
1. **Exact reference counts:** a frame of memory is free only when nobody can reach it. The proofs of the page map cover part of
   this.
2. **Page map to real mappings:** a worker never has more mapped than the page map allows, also between steps. The hardest, as
   several CPUs work at once; under a lock first.
3. **The gate:** whatever is in a guest's registers, only our own two host calls leave the process; checked on the compiled code.
4. **Guest memory and registers:** every raw pointer stays inside its frame for as long as it is used.
5. **Decisions and decoders:** addresses, network rules, credentials, passed descriptors, archives. Each is useful by itself.

* *Stops:* mistakes of our own in the proven code. Items 1 and 2 decide whether one guest can reach another's memory.
* *Does not cover:* the host kernel, the processor, timing channels, the compiler or mistakes in what we specify. It would not make
  "snowglob is verified" true.
* *Costs:* for items 1 to 4, roughly 15,000 lines of proof and over a person-year. That scales Atmosphere's rate and is likely low,
  as our code doesn't run under one lock. Agents can write part of the proofs; specifications stay human work.

### Continuous adversarial testing

Attack our own walls all the time, not once before a release.
* **Fuzzing the host kernel** through the calls that a worker may make, to find bugs that a guest could reach (2 to 4 weeks).
* **Coverage-guided fuzzing** of decoders and of sequences of system calls against our kernel (1 to 2 weeks, then always on),
  with mutation testing and sanitizers, which find empty tests and races.
* **Outside review and a bounty**, for what we can't see ourselves; the bounty needs a budget and follows the independent review.

* *Stops:* crashes, wrong answers and holes in code that no proof covers. Passing tests never show that none are left.
* *Tried:* random tests with fixed seeds exist. No full review has been done. Fuzzing of the host kernel has not been tried.
* *Stop:* none; it goes on as long as the product does.

## Benchmark angles
Clone vs first output vs total time (crossover with KVM) · tail latency under open-loop load · noisy
neighbours · density at 1k/100k/1M sleepers · branch-and-explore · bytes written per durable commit ·
recovery time vs log length · CPU seconds per task · wake storms (N sleepers woken together) · TLB and
code-cache pressure with many different templates · long soak for leaks.

## Release gate
Independent security review done, its findings fixed · fuzzers clean for 1 h each · acked commits
survive `kill -9` in 1,000 trials · Postgres acceptance suite passes · SDK tests pass · 24 h soak
without memory growth · every published number reproducible by one command · limits documented.

## After 1.0: native arm64

Linux arm64 hosts running arm64 images, 4 KiB pages. 1.0 is amd64 only ([PORTING.md](PORTING.md)): neither use above needs
arm64, and the port moves the code that the release review and the proofs cover. The plan, its probes and its estimate
(39 to 78 engineer-days) are proposed in [pull request 196](https://github.com/leader0-hq/snowglob/pull/196). In order:

1. **Split by processor, amd64 only** (P1 to P5 of the plan, 9 to 18 days): a release of its own, with stored machines unchanged.
2. **A first static program on real arm64 hardware** (A1, A2). Estimate again here before going on.
3. **Linux programs, copies and restart** (A3, A4).
4. **Images, packages and qualification** (Q1, Q2), with the release gate above met on arm64 too.

The plan's first step, a repair of who owns the guest's clock page, does not wait for the port.
