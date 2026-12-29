# Independent walls: what gVisor and its relatives do, what mote has, and the plan

Written 27 December 2026, on `797ff74e`. It builds on the survey of
23–24 December, [security-practices.md](security-practices.md), and its notes in [security-notes/](security-notes/). Every fact about
another project here comes from those notes, which name their sources; nothing was reopened today. Facts about mote were read
in this tree; where something is my inference it says so.

The lesson taken from gVisor is not one mechanism, it is the shape: **assume each wall falls, and put the next one where it
does not depend on the first.** gVisor's own security policy calls itself a "two-layer sandbox": a Sentry exploit "is a notable
bug, but by itself insufficient to escape" ([A-gvisor.md](security-notes/A-gvisor.md) 1.1). So this document asks, for every wall
of mote: what stops the attacker *after* it has fallen?

## 1. The layers side by side

| Layer | gVisor | mote today | Independent of the layer before? |
|---|---|---|---|
| Language of the kernel that reads guest input | Sentry in Go; `unsafe` only in `_unsafe.go` files, a lint list of ~20 accepted files | `linux` crate in Rust; `unsafe` areas listed in [SECURITY_REVIEW.md](../SECURITY_REVIEW.md) §4; `wire` forbids `unsafe` and keeps overflow checks in release | — |
| One door for guest values | `hostarch.Addr.AddLength` returns `(end, ok)`; `sharedContext` getters for the shared pages (a convention) | `wire` crate: guest ranges, call numbers, errnos, varints, places; Kani proofs. `linux` still keeps checks of its own (review 3, 27 Dec) | partly |
| Catching the guest's calls | Systrap: seccomp `RET_TRAP` in a stub process, shared memory between stub and Sentry | the same design: `walls/stub` with seccomp `TRAP`, a `SIGSYS` handler, control pages shared with our kernel, the instruction pointer bound for the stop and return calls (`enter.h`) | — |
| What the guest's process may still call on the host | stub filter by arguments, each call bound to an address range; futex only WAIT/WAKE; mmap limited by range; caps dropped; non-dumpable | stub filter by arguments for mmap, clone, fcntl, prctl, the socket calls on fd 6; no file, no network, no capabilities, `no_new_privs`, non-dumpable; Landlock with no rules, checked to be reached (fixed today, 2df64cb0) | yes: Landlock and caps hold if the filter has a hole, and the reverse |
| The kernel process itself | Sentry under its own seccomp (~80 calls, most with argument rules), in user, pid, mount and net namespaces, `pivot_root` to an empty directory, runs as nobody | each role (server, front, helpers, starter) under an allowlist, Landlock on the data directory, no capabilities; one kernel process per tenant. No namespaces, no root change | partly: no namespace or own user stands behind the filter and Landlock |
| Files of the host | Gofer: a separate process opens files for the Sentry; since 2023 "directfs" lets the Sentry open them itself, by fd | none at run time: the guest's files live in memory (`fs`, "no paths to the host"). Images are unpacked by a separate helper as `nobody` with its own filter; the server writes the store and logs | yes, and stronger than a gofer: there is no path to forward |
| Network | netstack: TCP/IP in the Sentry, the host's stack not exposed | guest sockets in our kernel; no DNS leaves for a guest's lookup; outbound only through a separate broker per tenant (policy, names, host sockets, keys, audit, nftables) | yes: a fallen kernel still meets the broker's policy |
| The host kernel | the whole trust base under Systrap; the KVM platform shrinks it | the whole trust base: native code touches `mmap`, `futex`, `rt_sigreturn` and page faults directly. Accepted by design ([SECURITY_REVIEW.md](../SECURITY_REVIEW.md) §5) | no |
| Between tenants on one host | side channels out of scope, left to the host | one process per tenant; timing between co-tenants out of scope by design | no |
| Checking the posture from outside | `sandboxposture` test: reads `/proc` of a running Sentry (caps, `no_new_privs`, seccomp of every thread, namespaces, root, uid maps, open fds, limits, core tags) and compares with an exact expectation | tests per wall (`a_worker_cannot_reach_the_host_or_another_tenant`, the real-zygote Landlock test) but no single test of the whole posture of a running server | — |
| Process | syzkaller with a public dashboard; differential fuzzing of the filter compiler with full coverage; review gate "revert the production hunk and the test must fail"; a CVE table by attacker and impact; a track record of 112 outside bugs | difffuzz against Linux, planted faults as controls in every wall test, Kani/Verus/TLC at night, cargo-deny in `check.sh`; no `SECURITY.md`, no disclosure policy, no cargo-vet | — |

The short version: **mote already has gVisor's shape** (an application kernel in a memory-safe language, guests caught by seccomp
trap, no host files, no host network stack, a separate network broker), and in two places it is stricter (no file proxy needed at
all, keys never inside the machine). Where it is thinner is **behind** each wall: the kernel process has no namespace, own user or
empty root behind its filter, the stub's filter is narrower than gVisor's but not yet by every argument, and nothing checks the
whole posture of a running server at once.

## 2. What went wrong at gVisor, and where mote stands on it

gVisor's escape published 8 December 2026 chained four faults, three in Systrap, in the default configuration, from an image
alone ([A-gvisor.md](security-notes/A-gvisor.md) 1.3). Each is a class mote has in the same place:

1. **A mapping outlived its frames** on an error path while a helper thread was being made. *mote:* the same risk in making a
   confined process (`walls`, `engine::native`). Not attacked as a class. Plan item 5.
2. **The answer of a call injected into the hostile process was believed** (clone's pid taken from `rax`). *mote:* the Landlock
   level the zygote reports is a word from a process we start, read before any guest runs. Today's fix (2df64cb0) made the
   check stand where a guest gets its process. Any other value read back from a confined process needs the same audit. Plan item 5.
3. **Two owners of one descriptor**, closed twice. *mote:* descriptors of the stub's sockets and pipes. Plan item 5.
4. **Open first, check later** for host files. *mote:* no host files at run time; the server's data directory and `/files` are the
   place to look (finding S9, `/files` through links out of `/work`: repaired, see the state under 3A). Plan item 3.

## 3. The plan

Order: the open faults first, because AGENTS.md puts a security fix before everything else once the modularization is on main;
then the walls behind walls; then the process. Each step is one pull request, written test first, with a **control**: a switch or
a planted fault that takes the protection away, with which the same test must find the hole. Every step that could cost speed is
measured with the instruction-count check (`counts.yml`) and, at night, `perf-gate.sh`. The crates named are owners after the
modularization.

### A. Close what is open (owners: walls, server, net)

**State of 28 December** (main 43aeb77a, read against the code by the walls session; a correction, not a rewrite). Items 1, 2, 3
and most of 4 were closed already when this plan was written: they came from the list of 25 December in SECURITY_REVIEW.md, and
outside-review.md has each repaired and cleared, on main since 1c3ddfb0. Item 1: `sandbox.rs` filters `prctl`, `prlimit64`,
`clone` and `socket` by argument, and the front has no `connect`. Item 2: the zygote has a filter of its own, and `native.rs`
tests its `Seccomp` and `NoNewPrivs`. Item 3: `broker.rs` and `--allow-no-landlock`. Item 4: ABI 3 and 6 for the server, 4 for
the front; the server and the front say at the start what their rules handle (07c387aa; the first line, 6c0e5b46, claimed
ports for the server, which a server needs and its rules leave alone: review 3). ABI 5 adds nothing to the server, the front
and the broker, whose filters allow no `ioctl` on devices. **It would add to the starter of image helpers, whose filter
allows any `ioctl` (`verify/filters/table.txt`): open, for B.** Item 5 is split. `/files` reads the guest's own files in memory, which have no path to the host's, and links out of
`/work` are refused (S9). The data directory by descriptor is not done: only the server and the operator write there, so no
guest input reaches it. It moves to B.

1. **Narrow the server's own filter (F2)**: `prctl`, `socket`, `connect`, `prlimit64` and `clone` by argument, like the stub's.
   Test: each forbidden argument is refused with `EPERM`/`SIGSYS`; control: the old list lets it through.
2. **Confine before the zygote starts (F3)**, so no confined process is ever made by an unconfined parent. Test: the zygote's
   parent shows seccomp mode 2 and Landlock when the first worker is made; control: the old order.
3. **The broker (F5)**: no `tgkill`, no executable `mmap`, refuse to run without Landlock unless the operator allows it, aloud.
4. **Landlock past ABI 3 (S11)**: use truncation rights (ABI 3), TCP rules (ABI 4), ioctl on devices (ABI 5), scopes (ABI 6) in
   the server roles too, each where the host has it, and say which level was reached at start.
5. **`/files` and the data directory by descriptor (S9)**: open with `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS |
   RESOLVE_NO_MAGICLINKS)` from one directory fd opened before confinement. Test: a link out of `/work` is refused; control:
   plain `openat`.

### B. A wall behind each wall (owners: walls, engine)

6. **Every argument of every call the stub keeps.** futex only WAIT/WAKE on addresses outside guest memory; `mmap` never with
   `MAP_GROWSDOWN`, never executable in the stub's own range; no `mremap`, no `madvise(MADV_COLLAPSE)`; unused arguments zero
   and demanded zero; every call bound to the stub's own code range, as gVisor's `stubfilter` does. Filter hits are loud. gVisor
   measured +1.5 % on map/unmap and +80 µs per start for theirs; ours is measured, not assumed.
7. **Seal the stub's mappings** (`mseal`, Linux 6.10+) so a guest can't unmap or remap the control and command pages.
   Where the host lacks it, say so at start. Test: `munmap` of a control page from a guest fails; control: unsealed.
8. **Namespaces and an own user behind the filter, where the host allows them without root**: the tenant's kernel process and its
   confined processes in a new user namespace mapped to one unprivileged uid of their own, a new mount namespace with
   `pivot_root` to an empty directory, and new pid and network namespaces (the broker keeps the host network). This is the wall
   that holds if both seccomp and Landlock have a hole: a process that escapes them meets an empty root, no other pids and no
   network. Where unprivileged user namespaces are off (some distributions), the server says so and runs as today. Test: a planted
   probe in a confined process with the filter and Landlock switched off still sees no host file, pid or interface; control:
   without the namespaces it sees them. Cost: once per tenant process, not per guest call [I].
9. **Answers from a confined process are never believed** (gVisor bug 2): list every value our kernel reads back from a confined
   process or a control page, and make each come from the host kernel (a pidfd, a wait status, an event) or go through one
   `wire` type that checks it. Test: a stub build that lies in each answer; the kernel must end that process and nothing else.
10. **Make, fail and unmake confined processes under injected faults** (gVisor bug 1 and 3): a fault at each step of making a
    worker; half-made workers are destroyed, their frames and numbers are never reused while a mapping *may* exist, and every
    descriptor has one owner. Test: after a fault at step N nothing is left mapped, open or alive; control: the old error path.
11. **One posture test of a running server**, after gVisor's `sandboxposture`: start the real server with `--multi`, read
    `/proc` of every process and thread (capabilities, `no_new_privs`, seccomp mode of each thread, Landlock domain, namespaces,
    root, uid maps, open descriptors, limits) and compare with one exact table per role. Any change to startup that weakens one
    entry fails it. Control: a build that skips one step of `walls::process` must fail the test.
12. **One door for every guest value**: move `linux`'s own range checks into `wire`, so that a check exists once and is proven
    once (review 3's follow-up of today); turn on `overflow-checks` in release for `linux` and `engine` too, measured.
13. **Between tenants**: no frame shared between tenants (templates are per tenant or hold no secret); `PR_SPEC_INDIRECT_BRANCH`
    forced off for confined processes and a core-scheduling cookie per tenant, both measured; the host's
    `/sys/devices/system/cpu/vulnerabilities` reported at start.

### C. The process (owners: all)

14. **`SECURITY.md`**: an attacker-by-impact table like gVisor's (who: stranger over HTTP, guest code, image author, operator;
    what: escape, read another tenant, read a key, deny service to a neighbour, crash one's own machine), what counts as a
    vulnerability, how to report it, and a fix within 30 days.
15. **Fuzz the filters differentially**: the BPF programs we build, against a plain table of what each role may call, with full
    instruction coverage demanded of the corpus (as gVisor's `secfuzz`); and the proofs' filter work against the same table.
16. **A fuzzer that must find planted faults**: edge values (±8 around every power of two and the guest-address limit) and a
    switch that plants the `frame` wrap, an off-by-one and a missing check; the fuzzer fails if it misses one in its time limit.
17. **Counters start just below the wrap** in test builds and, where it costs nothing, in production (gVisor starts its queue
    indices there so that every run crosses the wrap).
18. **An attack sprint per release** by a session that did not write the code, which must bring a running proof for each
    finding; and a crash of `Machine::run` that is caught counts as a security finding until shown otherwise.
19. **Dependencies**: cargo-vet beside cargo-deny, a waiting period for new versions, builds without network.

### D. For strangers' code, beyond what mote can do alone

20. The host kernel stays the trust base of the process wall (by design). For guests from strangers, the documented deployment
    is mote **inside** a VM per group of tenants (Firecracker, Cloud Hypervisor or Kata), so that a host-kernel bug reached from a
    guest stays in that VM. mote needs no KVM itself; the operator's outer VM does. This is advice in `OPERATING.md`, not code.

## 4. What this costs, and in which order

- A (5 items) is the fix of known faults and comes first; each is small (one session, a day or less) [I].
- B 6–11 are the new walls; 8 (namespaces) and 11 (posture) are the two worth most, because they are the only ones that do not
  share a failure with seccomp or Landlock [I]. About a week of one walls session, plus one attacker who did not write them.
- B 12–13 and C are slower and can run beside the work on faster checks.
- None is done when it is written: each walls item is attacked by somebody else before main, as AGENTS.md demands.

## 5. What was not checked

- Nothing about gVisor was reopened today; the facts are from the notes of 23–24 December.
- Whether unprivileged user namespaces are allowed on the hosts mote is meant for (Ubuntu 24.04 restricts them through AppArmor
  by default [I]) was not tried; item 8 must start by measuring that on each supported host.
- The cost of items 6, 8 and 13 is unmeasured.
- The open findings F2, F3, F5, S9 and S11 are as [SECURITY_REVIEW.md](../SECURITY_REVIEW.md) §5 states them; they were not rechecked
  on this tip.
