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

Proposed on 2 January 2027; nobody has taken these items yet unless a link says so. Two kinds of fault are enough for an escape today:
a bug of the host kernel that a worker can reach, and a counting mistake in our engine, since all sessions of a tenant share one memory
file. The times are estimates.

**Under way:** the memory file for the helper thread only ([pull request 368](https://github.com/leader0-hq/snowglob/pull/368)) · exact
reference counts, proven ([issue 350](https://github.com/leader0-hq/snowglob/issues/350)) · coverage-guided fuzzing of the decoders
([pull request 359](https://github.com/leader0-hq/snowglob/pull/359)) · sanitizers at night
([pull request 365](https://github.com/leader0-hq/snowglob/pull/365)).

1. **Days each.**
   * A test for each of the [four faults](https://xint.io/blog/4-vulnerabilities-that-enabled-a-gvisor-escape) behind the gVisor escape of
     December 2026: a mapping left behind after a failed set-up, two return values taken on trust, a file opened before its type was
     checked. Reading our code found no equivalent; nobody has attacked it with them in mind.
   * `snowglob check` also warns of 32-bit system calls, `vsyscall`, and kernels without the fix of
     [CVE-2026-89603](https://osv.dev/vulnerability/CVE-2026-89603).
   * A host user for each tenant, where root starts the server.
   * An alarm for the operator when a filter kills a worker.
   * `mseal` on the stub's mappings, and keys in `memfd_secret`, where the kernel has them.
2. **Weeks.** Fuzzing of the host kernel through the calls that a worker may make · fuzzing of sequences of system calls against our
   kernel · mutation testing, which finds tests that pass whatever the code does.
3. **Proofs, after the reference counts.** What a worker has mapped is never more than the page map allows · from any registers of a
   guest only our own host calls leave the process (`dome/stub/stub.c`) · every raw pointer into guest memory stays inside its frame.
4. **Designs, each to be measured before it becomes the default.**
   * *Sealed generations:* a copy closes its parent's memory file for writing for good, and each copy writes to a file of its own. Linux
     refuses the seal while a writable mapping is left, so a page that we forgot to protect becomes a refused copy. A test program
     outside of snowglob showed this on Linux 6.18. Open: freed pages of a sealed file, and long chains of copies.
   * *A process for each session's kernel,* apart from HTTP and keys, storage and network, each with only the descriptors it needs.
   * *A small memory keeper,* last: one process that owns all memory files, small enough to be proven whole.
5. **Budget.** A bounty, after the independent review.

**Not decided.** [SECURITY_REVIEW.md](SECURITY_REVIEW.md) rules both out today, and neither starts before that is changed:
* *A virtual machine without devices or a guest kernel around the worker,* as an option on hosts with `/dev/kvm`. It is the only item
  here that could stop a guest that can make any system call, and it adds KVM to what is trusted. Against it: the host kernel is accepted as what
  stands behind both walls. Not tried; its cost is unknown.
* *Less speculation for each worker, and core scheduling for each tenant.* Against it: timing between tenants is out of scope. The cost isn't
  measured, and core scheduling alone doesn't close leaks between two threads of a core.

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
