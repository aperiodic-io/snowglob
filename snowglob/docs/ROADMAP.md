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
