# D: process sandboxes, host kernel, verified systems, fuzzing, development practice, AI sandbox providers

Read 2026-12-24. [V] = read in the opened source; [I] = my inference. "The wrap-around" = our own fault: `fp + len <= SIZE`, `fp` written by the guest's process, wraps in the release build; 5 million fuzz rounds missed it.
Clones (never built or run): sandboxed-api e019c8d, codex c17c325, sandbox-runtime 47408b1, syzkaller 95f4c39, security-research 92ba6e4.
Not reachable from here: GitHub advisory pages (403; I used osv.dev and cveawg.mitre.org instead), beyondtrust.com, codesandbox.io, tukaani.org.

---

# Part 1. Process sandboxes

## 1.1 seccomp user notification (our stop path)

Sources: [seccomp_unotify(2)](https://man7.org/linux/man-pages/man2/seccomp_unotify.2.html), [kernel seccomp doc](https://docs.kernel.org/userspace-api/seccomp_filter.html), [seccomp(2)](https://man7.org/linux/man-pages/man2/seccomp.2.html).

**Threat model.** [V] The man page: "It should thus be absolutely clear that the seccomp user-space notification mechanism can not be used to implement a security policy! It should only ever be used in scenarios where a more privileged process supervises the system calls of a lesser privileged target to get around kernel-enforced security restrictions".
[I] That sentence is about CONTINUE. A design in which the supervisor *always answers* and never lets the host run the call is not caught by it, as long as no path answers with CONTINUE.

**Practices / rules the pages state**
1. [V] CONTINUE is a race: while the target waits, "an attacker could exploit the interval of time where the target is blocked waiting on the 'continue' response to do things such as rewriting the system call arguments". Only use it where another mechanism would stop the rewritten call.
2. [V] Every read of the target's memory must be followed by `SECCOMP_IOCTL_NOTIF_ID_VALID` *before the bytes are used*, not only after opening /proc/tid/mem: a signal can abort the call, the handler runs, the stack frame is reused, and the supervisor then acts on arbitrary bytes. "every read from the target's memory must be separated from use of the bytes so obtained by a SECCOMP_IOCTL_NOTIF_ID_VALID check".
3. [V] "a write by the supervisor into the target's memory can never be considered safe" (same reason; the call may be gone).
4. [V] The pid in a notification can be reused; ID_VALID after opening /proc/pid/mem is what ties the descriptor to the right process.
5. [V] A target can get rid of the notifier if it may call seccomp(2) or prctl(2): a new filter whose action has higher precedence than USER_NOTIF wins (KILL, TRAP, ERRNO rank above it). So seccomp() and prctl(PR_SET_SECCOMP) must be refused inside.
6. [V] With SA_RESTART the kernel restarts the call and the supervisor gets a second notification for the same call, even for calls that Linux would never restart. The first answer then fails with ENOENT. A supervisor that has already done the side effect does it twice.
7. [V] `SECCOMP_FILTER_FLAG_WAIT_KILLABLE_RECV`: once the notification was received, only fatal signals interrupt. New: `SECCOMP_FILTER_FLAG_RESTART_BEFORE_RECV` covers the time before receipt.
8. [V] `SECCOMP_ADDFD_FLAG_SEND` adds a descriptor and answers in one step, so that no descriptor is left behind in the target.
9. [V] `NOTIF_RECV` blocks for ever if the target died first (listed under BUGS): poll first, and watch for POLLHUP.
10. [V] An emulated blocking call must notice that the target left; the supervisor "must take care to release resources".

**What went wrong**
* **CVE-2026-138996** (published 2026-11-30, [record](https://cveawg.mitre.org/api/cve/CVE-2026-138996)) [V]: `seccomp_notify_addfd()` with FLAG_SEND set the state to REPLIED *before* the descriptor was installed. If the supervisor's wait was interrupted by a signal, the state stayed REPLIED: the target returned 0 from its call with no descriptor installed, and the supervisor's retry failed with EINPROGRESS. Class: state changed before the work was done. Fix: restore the state; a selftest `user_notification_addfd_send_interrupted` was added.
  *Ask:* do we use ADDFD with FLAG_SEND from a thread that can receive signals? What do we do on EINTR and EINPROGRESS: do we assume the descriptor is there? (On an unfixed kernel "0" can mean "descriptor 0" to the target.)
* **CVE-2022-30594** ([record](https://cveawg.mitre.org/api/cve/CVE-2022-30594)) [V]: the PTRACE_SEIZE path did not check the right to set PT_SUSPEND_SECCOMP: a second entrance to the same option without the check. Fixed in 5.17.2.
  *Ask:* is ptrace refused in the worker, and is the worker non-dumpable so that nobody else of the same uid can attach?

## 1.2 seccomp filters

**Rules**
1. [V] Check `arch` first; numbers differ between calling conventions ([kernel doc, "Pitfalls"](https://docs.kernel.org/userspace-api/seccomp_filter.html): "The biggest pitfall to avoid").
2. [V] x32 has the *same* arch value as x86-64, only bit 0x40000000 in the number differs. A deny list by number is bypassed by setting the bit. Before Linux 5.4 numbers 512 to 547 without the bit, and native numbers with it, also reached real calls (521 = ptrace) ([seccomp(2)](https://man7.org/linux/man-pages/man2/seccomp.2.html)).
3. [V] Prefer an allow list; a deny list must be updated with every new system call, and "it is often possible to alter the representation of a value without altering its meaning".
4. [V] The vDSO answers clock_gettime and others without a system call, so the filter never sees them. RDTSC, RDPID etc. neither [I].
5. [V] A filter can't read structs: clone3's flags are invisible. sandbox2 and sandbox-runtime return ENOSYS (not EPERM) so that libc falls back to clone.
6. [V] io_uring makes calls that seccomp doesn't see: `IORING_OP_SOCKET` (5.19+) goes around a `socket()` rule. sandbox-runtime and codex block setup, enter and register.

**How the projects do it** [V]
* codex `codex-rs/linux-sandbox/src/seccomp.rs`: default ALLOW with a deny list, therefore it must add every rule three times: number, number|X32 bit, and the separate x32 numbers (ptrace 521, recvmmsg 537, process_vm_readv 539 ...). The comment says why: "x32 shares AUDIT_ARCH_X86_64, so the architecture check alone does not enforce these restrictions". It also denies `request_key` because it "can invoke host helpers that perform network requests outside the sandbox".
* sandbox-runtime `vendor/seccomp-src/seccomp-unix-block.c:66-72`: "None is ever left out: a call this libseccomp cannot name fails the generator". It uses `seccomp_rule_add_exact()` because the plain function "takes a call the target architecture lacks, adds nothing, and returns success".
* sandbox2 `sandboxed_api/sandbox2/policy.cc:124-335`: on top of the allow list a fixed default policy that the user can't loosen: wrong arch denied, ptrace denied, bpf denied, clone3 ENOSYS, new namespaces denied, `seccomp(NEW_LISTENER)` denied, PROT_EXEC in mmap/mprotect/pkey_mprotect and SHM_EXEC in shmat denied unless asked for. Tests of the filter itself: `bpf_evaluator.cc` runs a filter in user space on given arguments, `bpfdisassembler.cc` prints it.
  Its unotify monitor (`monitor_unotify.cc:211-275`) evaluates the filter again on the copied registers (`req_data->data`), so its own decision uses register values only; a user's trace handler may read more, and an allowed call is answered with CONTINUE, i.e. there it relies on the caller to respect the man page's warning [I].

*Ask of our filter:* what does it answer to (a) int 0x80 / arch i386, (b) nr|0x40000000, (c) nr 512..547, (d) nr = -1, (e) the first number above the newest call we know, (f) io_uring_*? Is there a test that runs all 2^10 low numbers in each of the three conventions and compares with an expected list? Is a tool like bpf_evaluator used so that this can run without a host kernel for each case?

## 1.3 Landlock

Sources: [user doc](https://docs.kernel.org/userspace-api/landlock.html), [design doc](https://docs.kernel.org/security/landlock.html), [landlock(7)](https://man7.org/linux/man-pages/man7/landlock.7.html).

**Threat model** [V]: "create scoped access-control (i.e. sandboxing)" for any process, unprivileged ones included; rules only ever take rights away; "Landlock's interface must therefore expose a minimal attack surface".

**ABI versions** [V] (from the compatibility code and notes in the user doc)
| ABI | adds |
|---|---|
| 1 | file system rights | 
| 2 | REFER (rename/link across directories; before this always denied) |
| 3 | TRUNCATE |
| 4 | TCP bind and connect by port |
| 5 | IOCTL_DEV |
| 6 | scopes: abstract unix sockets, signals |
| 7 | flags for the audit log |
| 8 | RESTRICT_SELF_TSYNC (all threads at once) |
| 9 | RESOLVE_UNIX (connect/sendmsg to path-named unix sockets outside the domain) |
| 10 | UDP bind, connect/send; quiet flags |
| 11 | sets no_new_privs together with the ruleset |
| 12 | permissions: which capabilities and which namespace types may be used |

**Known gaps** [V]
* Files opened before the ruleset are not restricted; rights stick to the descriptor and travel with it over unix sockets.
* "It is currently not possible to restrict" chdir, stat, flock, chmod, chown, setxattr, utime, fcntl, access. So on a kernel with Landlock alone a confined process can still `stat` and probe the whole tree [I].
* TRUNCATE can be sidestepped with fallocate(COLLAPSE_RANGE) on some file systems.
* Everything a ruleset does not list as *handled* is allowed. An old kernel handles less: a program that falls back silently is weaker without anybody noticing [I].
* Errata: `LANDLOCK_CREATE_RULESET_ERRATA` returns a bit mask of fixed faults. The doc advises *against* checking it in most programs, because switching the sandbox off for an unfixed erratum is worse. [I] For a server that promises isolation the right use is different: log it at the start.

**What went wrong**
* **CVE-2024-42318 "Houdini"** ([oss-security](https://seclists.org/oss-sec/2024/q3/215), [record](https://cveawg.mitre.org/api/cve/CVE-2024-42318)) [V]: Landlock had a hook for `cred_prepare` but not `cred_transfer`, which only one call uses (keyctl KEYCTL_SESSION_TO_PARENT). fork + keyctl lost all restrictions. Class: a rare second path copies the state without the protection. Fix: one hook calls the other "so that the two functions are less likely to accidentally diverge".
* **CVE-2026-72183** (2026-08-15, [record](https://cveawg.mitre.org/api/cve/CVE-2026-72183)) [V]: the signal scope was bypassed by asynchronous delivery: F_SETOWN with a process group, F_SETSIG SIGKILL, O_ASYNC: the kernel kills the unsandboxed supervisor for you. The check recorded the domain at arm time and skipped recording if one member of the target was in the caller's own thread group.
* **CVE-2025-68736** (2025-12-24, [record](https://cveawg.mitre.org/api/cve/CVE-2025-68736)) [V]: a directory moved out of a bind mount ("disconnected") made the walk to the root miss the mount's rules; rights could widen by rename. Now erratum 3.

*Ask:* (1) Are all rare paths that create or change a process (keyctl, the clone flags, exec) refused by seccomp, so that a missing Landlock hook doesn't matter? (2) Can the worker reach fcntl F_SETOWN/F_SETSIG/O_ASYNC with a real host descriptor? (3) Which descriptors are open before the ruleset, exactly: is there a list and a test that reads /proc/self/fd in the worker? (4) Is the ABI found at start reported by the API, and is a minimum required?

**Tests** [V]: Landlock's fixes come with kselftests (named in the Houdini mail). Licence: kernel GPL-2.0; the Rust crate `landlock` is MIT/Apache-2.0 [from memory, not opened].

## 1.4 bubblewrap

**Threat model** [V] ([SECURITY.md](https://raw.githubusercontent.com/containers/bubblewrap/main/SECURITY.md)): "bubblewrap is not a complete, ready-made sandbox with a specific security policy"; "the level of protection ... is entirely determined by the arguments passed". New versions "refuse to operate if the binary has been made setuid".

**Faults** (records from [osv.dev](https://osv.dev/list?ecosystem=Debian&q=bubblewrap)) [V]
| id | root cause | class |
|---|---|---|
| CVE-2016-8659 | the helper was made dumpable (PR_SET_DUMPABLE), so local users could attach to it and send commands to its privileged half | set-up process reachable by the caller |
| CVE-2017-5226 | TIOCSTI ioctl pushes characters into the parent's terminal | shared terminal |
| CVE-2019-12439 | predictable directory in /tmp as mount point | shared /tmp |
| CVE-2020-5291 | `--userns2` left the setuid process running as root while traceable | same as 2016 |
| CVE-2026-41163 | ptrace on the *unprivileged part of the set-up phase* (setuid mode) steers the privileged part | same class for the third time in ten years |
| CVE-2026-87766 (fixed in 0.12.0) | while building the new root, creating a file followed a parent symlink through /oldroot onto the host, before the sandboxed process even starts | set-up follows links that untrusted content planted |

*Ask:* (1) From which instruction on is our worker non-dumpable? Before it receives the first descriptor? Can another process of the same uid (another tenant's kernel process!) ptrace it or open /proc/pid/mem during set-up? (2) Does any code that unpacks an image or prepares a directory on the host follow a link that the image contains (openat2 with RESOLVE_IN_ROOT / RESOLVE_NO_SYMLINKS everywhere)? (3) Does any worker have a terminal as a descriptor?

Licence: LGPL-2.0-or-later (repository not opened; from memory).

## 1.5 nsjail

[V] ([README](https://raw.githubusercontent.com/google/nsjail/master/README.md)) namespaces, rlimits, cgroups, seccomp through the Kafel language; written for CTF hosting, network services and fuzzing. No advisories found on osv.dev. Kafel policies are readable text; [I] the useful idea for us is a policy file that people can review and a test that compares it with the compiled filter. Licence Apache-2.0.

## 1.6 sandbox2 and sandboxed-api

**Model** [V] ([explained](https://developers.google.com/code-sandboxing/sandbox2/explained)): executor (trusted), sandboxee (hostile), a policy, and a monitor. All answers of the sandboxee are untrusted.
**Practices** [V]
1. Default policy that a user can't switch off (above, `policy.cc:124-335`).
2. One TLV message has a maximum size that is checked on receipt before the buffer is resized (`comms.cc:317-322`); the length is compared as it is, without adding anything to it. [I] This is the shape our check should have had: `len <= MAX` and then `off <= MAX - len`.
3. Dangerous switches carry it in the name: `sandbox2_danger_danger_permit_all`.
4. Landlock on ABI v10+ replaces a private network namespace; because Landlock doesn't cover all socket families, the filter restricts `socket()` to UNIX/INET/INET6, "so sibling sandboxees cannot communicate through unmediated socket families (such as AF_NETLINK NETLINK_USERSOCK or AF_VSOCK)" (`policy.cc`, block `restrict_socket_for_landlock_`).
Licence Apache-2.0. Reusable idea: `bpf_evaluator.cc`.

## 1.7 OpenBSD pledge and unveil

**Model** [V] ([pledge(2)](https://man.openbsd.org/pledge.2), [unveil(2)](https://man.openbsd.org/unveil.2)): the program itself gives up rights after start-up; a violation kills it with an uncatchable signal (SIGABRT with core), it isn't returned as an error the program may ignore. unveil limits the visible paths; after `unveil(NULL, NULL)` no more changes.

**Holes and what they say**
* 7.8 errata 018 (2026-03-04, [patch](https://ftp.kaist.ac.kr/OpenBSD/patches/7.8/common/018_pledgepaths.patch.sig)) [V]: the kernel let pledged programs open a few fixed paths that libc needs. The fix removes the whole promise "tmppath", drops path normalising, and blocks `..` out of /usr/share/zoneinfo. Class: exceptions for convenience, decided on strings.
* The successor is a private system call `__pledge_open` that only libc's own call site may issue. [A researcher](https://dustri.org/b/a-quick-look-at-__pledge_open2.html) [V] simply jumps to the call instruction inside libc, so the "only from libc" rule falls at once; what holds is that the kernel compares the path with a short fixed list. His result: "For non-root users, this looks pretty solid." [I] Lesson: the place a call comes from is no boundary, because the guest can jump there; the check of the arguments is. Exactly the question for a call site in one of our gift pages.
* 7.8 errata (same list, [errata78](https://www.openbsd.org/errata78.html)) [V]: "unveil(2) traversals could misbehave crossing mountpoints"; a race in pledge's path check could panic the kernel; blocked sysctl requests wrote a diagnostic that raced in the pty code (errata 016: the *reporting of a denial* was the hole).
* 7.6 errata 021 ([patch](https://cloudflare.cdn.openbsd.org/pub/OpenBSD/patches/7.6/common/021_pledge.patch.sig)) [V]: pledge's own ioctl check used `vp->v_rdev` of something that isn't a file: the checker crashed the kernel. Fixed by checking the type first.
* 2026 root exploit ([The Hacker News, 2026-10](https://thehackernews.com/2026/10/researchers-demonstrate-openbsd-root.html?m=0), secondary source) [V]: a roughly 37 years old integer overflow in shmat(4)'s attach function; the fix shipped as a *reliability* fix on September 14, not as a security fix. **The same class as our wrap-around, in the most carefully reviewed C kernel, for 37 years.**

*Ask:* does any answer of ours depend on a path as a string (/proc, /dev, fixed files)? Does the code that logs or counts a refusal touch guest data?

## 1.8 OpenSSH's filter (small, but the best model of a tight worker)

[V] [sandbox-seccomp-filter.c](https://raw.githubusercontent.com/openssh/openssh-portable/master/sandbox-seccomp-filter.c):
* futex is allowed only for WAIT, WAIT_BITSET, WAKE, WAKE_BITSET, REQUEUE, CMP_REQUEUE: **no priority-inheritance operations** (macro `SC_FUTEX`). GhostLock (Part 2) needs futex requeue with PI.
* mmap: only MAP_PRIVATE|ANONYMOUS|FIXED|FIXED_NOREPLACE|NORESERVE, ANONYMOUS required ("prevents mapping of any file descriptor the process holds"), no PROT_EXEC.
* clock ids only 0 to 7: "Negative clock IDs name the CPU-time clock of an arbitrary process, which the kernel lets anyone read."
* Every 64-bit argument is compared in both halves.
Licence ISC/BSD style.

## 1.9 Capsicum
[V] ([capsicum(4)](https://man.freebsd.org/cgi/man.cgi?query=capsicum&sektion=4)) after cap_enter() there are no global names, only descriptors with rights. [I] The model for our kernel process after start-up: no path lookups at all, only descriptors opened before.

## 1.10 Would Part 1's practices have caught the wrap-around?
No filter or Landlock rule catches it; they limit what follows. Two shapes would have: a maximum compared first, alone (sandbox2's Comms), and reading the word once into a private variable before checking (kernel doc: arguments "should be read into the tracer's memory before any policy decisions are made"). Cost: nothing measurable.

---

# Part 2. The host kernel behind the wall

## 2.1 What is exploited: numbers

* [V] Google, June 2023 ([blog](https://security.googleblog.com/2023/06/learnings-from-kctf-vrps-42-linux.html)): of 42 exploits, "60% of the submissions exploited the io_uring component" (about 1 of 1.8 million USD); io_uring was used "in all the submissions which bypassed our mitigations". Google switched it off on ChromeOS and production servers and blocked it for Android apps.
* My own count over all public kernelCTF folders (`pocs/linux/kernelctf/*/metadata.json` + `docs/vulnerability.md`, commit 92ba6e4; script in the scratchpad) [V numbers, I grouping]: 159 folders, **129 different CVEs; 65 need user namespaces; 46 need neither user namespaces nor capabilities.** By part of the kernel (all 129): netfilter 46, net/sched 27, TLS 13, BPF 7, unix sockets 7, io_uring 5, perf 3, others.
* The 46 that any process can reach: TLS 13, BPF 7, **unix sockets 7**, io_uring 5, crypto API 4, perf 3, vsock 2, and one each of igmp, bridge, netfilter, **epoll**, **mm** (mremap/madvise).
* So for a process that has only mmap, munmap, mprotect, futex, memfd, unix sockets, pidfd: of 129 exploited faults **about 7 (unix) + 1 (mm) + 1 if epoll is allowed** remain. Filtering really removes over 90%, and what is left is nearly all AF_UNIX descriptor passing. [I]
* [V] kernelCTF's own hardened target (rules of 2026-09-04, [page](https://google.github.io/security-research/kernelctf/rules.html)) removes: IO_URING, USER_NS, TLS, CRYPTO_USER_API_AEAD, unprivileged BPF, **AF_UNIX_OOB**. That is Google's published list of what to take away first. Reward now 71,337 USD, one exploit per kernel version, 70% success required.

## 2.2 Faults reachable with our small set of calls

| CVE | reachable through | root cause |
|---|---|---|
| CVE-2023-3269 StackRot ([write-up](https://raw.githubusercontent.com/lrh2000/StackRot/master/README.md)) [V] | mmap with MAP_GROWSDOWN + page faults; the exploit also used /proc/self/maps and `membarrier` to wait for RCU | stack growth replaced a maple-tree node while holding only the read lock; readers without RCU use the freed node. 6.1 to 6.4 |
| CVE-2024-50066 [V] | mremap against madvise(MADV_COLLAPSE) of the same tmpfs file from two processes | the kind of page-table entry was read before the lock that protects it (check then use). Needs huge pages on tmpfs |
| CVE-2025-38236 ([Project Zero](https://projectzero.google/2025/08/from-chrome-renderer-code-exec-to-kernel.html)) [V] | send/recv with MSG_OOB on a unix stream socketpair, from inside Chrome's renderer sandbox | code that skips one consumed out-of-band message assumes the next one isn't also consumed |
| CVE-2025-40214 [V] | unix sockets, SCM_RIGHTS cycles | field `scc_index` of a new vertex never initialised; reused memory makes a live socket look dead |
| CVE-2026-23394 [V] | same, MSG_PEEK against the collector | fix of 2021's CVE-2021-0920 was removed as "lock dance"; the bug came back |
| CVE-2026-53361 [V] | same | `gc_in_progress` set by one worker, cleared by another |
| CVE-2026-80521 [V] (fixed 7.1.10 / 7.2) | same: "only needs to create AF_UNIX sockets and pass socket file descriptors with SCM_RIGHTS" | an edge is published before the message it stands for is queued |
| CVE-2026-43074, CVE-2026-46242 "Bad Epoll" [V] | epoll watching epoll | freed with kfree while RCU readers walk it; pointer used after clearing the field that kept it alive. The [press report](https://securityaffairs.com/?p=194795) says it works from Chrome's renderer sandbox |
| **CVE-2026-43499 "GhostLock"** [V] ([record](https://cveawg.mitre.org/api/cve/CVE-2026-43499), [report](https://thehackernews.com/2026/07/15-year-old-ghostlock-flaw-enables-root.html)) | **futex only** (requeue with priority inheritance) | roll-back code used `current` instead of the waiting task; dangling pointer. Since 2.6.39 (2011); exploit 97% reliable, escapes containers |
| CVE-2025-38352 [V] | posix CPU timers | race between timer interrupt and deletion on an exiting task |

[V] Project Zero's lesson from the Chrome case: "core kernel subsystems ... sometimes have flags that trigger esoteric ancillary features that are unintentionally exposed". Its examples: **PI futexes through futex(), MFD_HUGETLB through memfd_create(), O_NOTIFICATION_PIPE through pipe2()**, MSG_OOB. The table of calls used by the exploit contains mprotect (to delay a kernel copy by about 1 s), madvise, munmap, mincore, clone.
[V] On fuzzing: that fault needed 8 calls in the right order and no race; syzkaller had found a 6-call neighbour after two months, not this one.

**Questions for our worker's filter**
1. Which `futex` operations pass? Only WAIT/WAKE (and BITSET) are needed; all *_PI, REQUEUE and futex_waitv/futex_requeue should not.
2. mmap: are MAP_GROWSDOWN, MAP_HUGETLB, MAP_STACK etc. refused by an allowed-flags mask? mremap at all? madvise: which advice values (COLLAPSE, HUGEPAGE)?
3. memfd_create: must the worker have it at all once it was given its memfd? Flags 0 only? Is the memfd sealed against shrinking (F_SEAL_SHRINK), so that a truncated page can't raise SIGBUS in the kernel process?
4. Unix sockets: does the worker still have one after set-up? If so: no socket()/socketpair(), no sendmsg with control data, no MSG_OOB/MSG_PEEK. A pipe, eventfd or futex in shared memory has no garbage collector.
5. Is the worker's allow list checked by argument, both halves of 64 bits?
6. Which kernel versions do we refuse or warn about? From the kernel's own CVE records: GhostLock is fixed from 5.10.261, 5.15.212, 6.1.175, 6.6.140, 6.12.86, 6.18.27, 7.0.4; CVE-2026-80521 (the latest unix one) from 6.1.189, 6.6.158, 6.12.111, 6.18.53, 7.1.10 [V]. A distribution may carry the fix under an older number, so a warning, not a refusal [I].
[I] Speed: these are checks in the BPF program on the few calls that remain; the usual guest call ends in USER_NOTIF and is not affected if the order of the filter keeps it first.

## 2.3 Disclosure in the kernel
* [V] The kernel is its own CVE authority and gives a number to almost any fix ([doc](https://docs.kernel.org/process/cve.html): "overly cautious"); count of CVEs is no measure of danger.
* [V] New in [security-bugs](https://docs.kernel.org/process/security-bugs.html): "If you resorted to AI assistance to identify a bug, you must treat it as public", because others will find the same; send reproducers only on request. Private handling is kept for bugs that are easily exploitable and threaten many users.

---

# Part 3. Verified systems (short)

* **seL4** [V] ([assumptions](https://sel4.systems/Verification/assumptions.html), [proofs](https://sel4.systems/Verification/proofs.html)): about 340 lines of assembly, about 1,200 lines of boot code, hardware, cache and TLB management, DMA and timing channels are assumed, not proved. No functional correctness defects in verified code in more than 15 years. Defects *were* found "in mature unverified configurations of the kernel (e.g. multicore SMP, or x64" virtualisation), "small defects in every class of unverified code". Effort about 11 person-years for 10,000 lines (figure quoted by the [Hyperkernel paper](https://unsat.cs.washington.edu/papers/nelson-hyperkernel.pdf)). December 2026: LLM users reported issues in the proofs; the foundation says none affects validity ([news](https://sel4.systems/news/)).
* **CertiKOS** [V] ([OSDI 16](https://www.usenix.org/system/files/conference/osdi16/osdi16-gu.pdf)): concurrent kernel with fine-grained locks, proved layer by layer; shows that concurrency is possible, at high cost.
* **Hyperkernel** [V] ([SOSP 17](https://unsat.cs.washington.edu/papers/nelson-hyperkernel.pdf)): "push-button" with Z3 over 50 calls. Trick: design the interface so that every call is finite, no unbounded loops. Then integer overflow, bounds and division are found *by the solver*, no invariants written by hand.
* **Atmosphere** [V] ([SOSP 25](https://mars-research.github.io/doc/2025-sosp-atmo.pdf)): Rust + Verus, 6K lines of executable code, less than 2.5 person-years, proof-to-code 3.32:1. About 3,000 lines trusted Rust; one big lock.
* [I] What transfers now: the readers of guest words in our shared pages are finite and loop-free, like Hyperkernel's calls. They can be checked completely by **Kani** today (Part 4), long before a proof of the kernel. And a written list of assumptions in the style of seL4's page costs one day.
* [I] seL4's experience says where to look for our faults: the code that the checks *don't* cover (assembly entry, set-up, multi-CPU).

---

# Part 4. Fuzzing

## 4.1 Why 5 million random rounds missed the wrap-around, and what finds it

The check: `fp + len <= SIZE`, 64 bits, say len 832 and SIZE 4096. It is wrong only for fp in the last `len` values below 2^64.
1. **Uniform random 64-bit values**: chance per round 832 / 2^64 = 4.5e-17. In 5e6 rounds: 2.3e-10. A machine doing 1e9 rounds a second would need about 0.7 years.
2. **Small values ("0 to twice the size")**: chance 0. The author's idea of a bad value was "a bit too large".
3. **Bit flips of a valid value** (AFL style, 1 to 4 bits): 0 hits in 1e6 in my run: all the high ~52 bits must become 1 together. Only an operation such as "negate", "subtract from zero" or "write 0xff.." does this.
4. **Coverage doesn't help** [I]: the wrapped value takes the *same* branch ("accepted") as any good value. No new edge, so nothing for the fuzzer to keep. The program doesn't crash at the check either: without an oracle right there (a panic on overflow, or an assertion about the result) even a hit can pass unseen.
5. **Tracing comparisons doesn't solve it alone** [V facts, I conclusion]: libFuzzer sees the operands *after* the addition, `fp+len` and `SIZE`. Value profile rewards new values of `popcnt(Arg1 ^ Arg2)` ([doc](https://llvm.org/docs/LibFuzzer.html)); it leads to fp+len = SIZE, the right border, where the check is correct. syzkaller's hints (`prog/hints.go`) replace an *input* that equals one operand by the other operand; fp isn't equal to fp+len unless len = 0. Redqueen's input-to-state idea has the same limit, though it also tries simple encodings. They are made for magic numbers and checksums.
   With overflow checks on, the panic is a new edge, but the value must still be produced.
6. **What does find it at once: edge values.** syzkaller `prog/rand.go:82-92` has a list `specialInts`: 0 to 16, powers of two and neighbours, 2^31, 2^32, 2^63, each -1/+1, and 2^64-1; in `randInt` 100 of 182 numbers are below 10, then 50 of 82 of the rest are from that list, and 5 of 107 are negated.
   My simulation of that generator against this check (a simulation of 1e6 rounds each): 

| generator | hits in 1e6 rounds | rounds to the first hit |
|---|---|---|
| uniform u64 | 0 | about 2e16 (calculated) |
| 0 to 2*SIZE | 0 | never |
| valid value with 1 to 4 bits flipped | 0 | - |
| syzkaller's `randInt` | 38,174 | **about 26** |
| border values (0, SIZE-len, SIZE, 2^31, 2^32, 2^63, and 2^64 by wrapping) +/- 8 | 176,695 | **about 6** |
   (For a 32-bit word uniform random would have found it with 62% chance in 5e6 rounds. A fuzzer that works for u32 tells nothing about u64.)
7. **Without any luck**: Kani proves or refutes it for all 2^64 values: "attempt to add with overflow" is one of its standard failed checks ([tutorial](https://model-checking.github.io/kani/tutorial-kinds-of-failure.html)) [V]. Loop-free, so seconds to run [I].
8. **At run time**: `overflow-checks = true` in the release profile turns the silent wrap into a panic.
9. **In the source**: `clippy::arithmetic_side_effects` ("restriction" group, off by default) reports every `+ - *` that may overflow; `cast_possible_truncation` the neighbouring class ([lint list](https://rust-lang.github.io/rust-clippy/master/index.html)) [V]. Switch it on only for the modules that read guest words, otherwise it drowns people [I].

**Who has overflow checks in release** (Cargo.toml / Kconfig read today) [V]
| project | setting |
|---|---|
| Rust in the Linux kernel | `CONFIG_RUST_OVERFLOW_CHECKS`, default **y**, "If unsure, say Y", applies to `core` too ([Kconfig.debug](https://raw.githubusercontent.com/torvalds/linux/master/lib/Kconfig.debug)) |
| crosvm (ChromeOS, Android) | `[profile.release] overflow-checks = true, panic = 'abort'` ([Cargo.toml](https://raw.githubusercontent.com/google/crosvm/main/Cargo.toml)) |
| Firecracker, Cloud Hypervisor, Wasmtime | not set in the release profile, so off |
**Cost, published**: signed overflow checks in C on SPEC CINT 2006: 11.8% overall, from nothing to about 40% (HMMER, lost vectorising), 8.7% after compiler patches; third-party figures quoted on [LWN](https://lwn.net/Articles/960899/). No Rust figure for a kernel-like program found: measure it ourselves with `perf-gate.sh`; it can be set per package (`[profile.release.package.X]`) [I].
**Catch** [I]: a panic must then be harmless: it may stop only that guest, must not leave a lock held, and the guest must not be able to use it to stop others. And `wrapping_*`, `as` casts and `ptr.add` are not covered.

**The same class elsewhere in 2026** [V]: Wasmtime RUSTSEC-2026-0634 "Cranelift spillslot offsets wrap for very large function frames" and -0637 "jump offsets could overflow at extreme ends of ranges" (both 2026-12-04, osv.dev): also Rust, also release build, also in heavily fuzzed code. OpenBSD's shmat, above.

## 4.2 syzkaller
* [V] Descriptions (`docs/syscall_descriptions.md`) give types: flags, lengths of other fields, resources that one call makes and another uses. Structure gets past the first EINVAL.
* [V] KCOV gives coverage per task; `KCOV_TRACE_CMP` gives comparison operands with size and whether one is a constant ([doc](https://docs.kernel.org/dev-tools/kcov.html)).
* [V] Races: `prog/collide.go` runs some calls asynchronously or duplicated, never two directly dependent ones; coverage doesn't count interleavings.
* [V] It has a ready target for **gVisor** (`docs/gvisor/README.md`, VM type `gvisor`): a user-space kernel in a sandbox process is an existing case; the generator, the Linux descriptions and `syz-execprog` can be reused. Licence Apache-2.0.
* [V] SyzOS (`docs/syzos.md`): a small library that runs as the KVM guest and offers high-level commands, "mutates the arguments of the SYZOS commands" instead of raw bytes, with up to 4 CPUs at once. [I] For us: a hostile *worker* as a program with commands such as "write value V to word W of control page P", "answer the stop twice", "change the word between two reads". It attacks the shared pages directly, which a syscall fuzzer never does.
* [V] KFuzzTest (`docs/kfuzztest.md`): fuzz single internal kernel functions with typed inputs. [I] Our function "read frame from shared page" is such a target.
* [V] syz-verifier (`docs/syz_verifier.md`): same program on two kernels, compare results; for semantic faults. [I] That is our rule "Linux is the reference", with a generator.

## 4.3 Races
* **Razzer** [V] ([paper](https://lifeasageek.github.io/papers/jeong-razzer.pdf)): static analysis names pairs of accesses that may race, a changed hypervisor stops at exactly those points. 30 new races; 30 to 398 times faster to a race than its comparison tools.
* **Snowboard** [V] ([SOSP 21](https://www.cs.purdue.edu/homes/pfonseca/papers/sosp21-snowboard.pdf)): records the memory accesses of single tests, pairs a writer with a reader of the same address whose value would change (PMC), and schedules the write just before the read. 14 new faults, 12 confirmed.
* [I] For us this is much cheaper: the shared words are *known*. Every read of a guest word goes through one function; in a test build this function can (a) change the word right after the first read, (b) report if the same word is read twice in one call (a double-fetch detector). No random timing needed.

## 4.4 OSS-Fuzz, ClusterFuzzLite, cargo-fuzz
* [V] OSS-Fuzz: "As of May 2025 ... over 13,000 vulnerabilities and 50,000 bugs across 1,000 projects" ([README](https://raw.githubusercontent.com/google/oss-fuzz/master/README.md)). Acceptance: "significant user base and/or be critical to the global IT infrastructure" ([rules](https://google.github.io/oss-fuzz/getting-started/accepting-new-projects/)). Bugs open after 90 days or when fixed, 14 days grace.
* [V] Its [ideal integration](https://google.github.io/oss-fuzz/advanced-topics/ideal-integration/): target lives in the repository, built with the tests ("no bit rot"), seed corpus, dictionary, corpus replayed as a regression test, fast, no out-of-memory.
* [V] ClusterFuzzLite is the version for one's own CI, for projects that don't qualify ([page](https://google.github.io/clusterfuzzlite/)). [I] We use no hosted CI: the corpus replay belongs in `check.sh fast`, the long run on our own machine.
* [V] Structure-aware fuzzing in Rust through the `Arbitrary` trait ([book](https://rust-fuzz.github.io/book/cargo-fuzz/structure-aware-fuzzing.html)). [I] `Arbitrary` for u64 takes raw bytes, i.e. it is generator 1 of the table unless we write our own newtype `HostileWord` that draws from edge values around every length in play.
* [V] Value profile costs up to 2x speed and a corpus several times larger (libFuzzer doc).

## 4.5 A check of our fuzzers (from all of the above) [I]
**Mutation test of the guard**: plant `fp + len <= SIZE` (and off-by-one, missing check, second read) behind a switch and demand that the fuzzer finds each within a time limit. Our 5-million-round fuzzer would have failed this on its first day. This is the project's own rule "a test of a wall needs a control", applied to fuzzers. Cost: about a day, and seconds per run.

---
# Part 5. How others work: disclosure, audits, dependencies

## 5.1 The nearest relative was broken this month: gVisor's four-fault chain
[V] [Report, 2026-12-09](https://thehackernews.com/2026/12/researchers-chain-four-gvisor-flaws-to.html) (secondary; Xint's own text not opened). Default configuration, malicious image, result: root on the host. Affected 20261019.0 to 20261109.0; systrap fixed in 20261130.0; the researchers reported a way around the DirectFS fix, still under review then. No CVE numbers on that date.

| fault (three are in *systrap*, i.e. the design closest to ours) | class | exact question for us |
|---|---|---|
| writable memory stays in place when the set-up of a helper thread fails | error path of set-up | for every step of worker start-up: if step N fails, what is mapped, open or alive? Is the worker always killed and its memory never handed on? |
| the result that identifies a newly created helper process isn't checked | trusting an answer that the guest can influence | who tells us the pid/tid/address of a new worker or thread? Can guest code write that word or make the call return something else? |
| two owners of the same seccomp notification handle | ownership | can one listener descriptor, or one notification id, be held by two workers, two threads, or an old and a new machine after reuse of a process? |
| host file opened for writing before its type is checked | check after use | do we ever open a guest-named host file before we know its type? |

The affected range starts with a release of October 2026 [V]: [I] so probably regressions of recent work, in a mature, fuzzed, bounty-covered project. Ours needs the *set-up* attacked, not only the syscalls. Fault injection at each step of the start costs one test with a loop.

## 5.2 Disclosure
* **gVisor** [V] ([SECURITY.md](https://raw.githubusercontent.com/google/gvisor/master/SECURITY.md); copy it as a model, Apache-2.0): a table "who attacks" (Remote, SandboxUser, SandboxRoot, SandboxImage, SandboxSpec, RuntimeFlags, HostRoot) against "what is lost" (SelfDoS, PeerDoS, HostDoS, InternalRead, InternalEsc, Lateral, Exfil, HostLeak ...) says which cases get a CVE. Self-DoS doesn't; a container **image** that can stop its neighbours does; faults that need chosen runtime flags or root on the host don't. Policy from 2026-12-21: classified within 7 days, public 21 days after the approved fix, never later than 90 days, fix reviewed by somebody who isn't its author.
* **Project Zero** [V] ([policy](https://projectzero.google/vulnerability-disclosure-policy.html)): 90 days today, **60 from 2027-02-02, 30 from 2028-01-03**, 7 days if exploited. [I] Plan for a fix and release in under 30 days.
* **Linux** [V]: faults found with AI help must be treated as public (Part 2.3).
* **Fly.io** [V]: acknowledges in 3 business days, pays no bounty. **Modal** [V] ([page](https://modal.com/docs/guide/security)): private bounty, outside penetration tests, and "synthetic monitoring": test apps that check isolation continuously in production.
* **Safe harbour**: ready text from [HackerOne](https://docs.hackerone.com/en/articles/8494525-gold-standard-safe-harbor-statement) [V]: good-faith research is "authorized activity that is protected from adversarial legal action by us"; it can't speak for third-party infrastructure. Also [disclose.io](https://disclose.io/).
* **OpenSSF badge** [V] ([criteria](https://www.bestpractices.dev/en/criteria/0)): first answer within 14 days; no publicly known medium or worse fault open for more than 60 days; new functions get tests; at least one static analysis tool before a release; assertions switched on during fuzzing suggested.

**What counts as a break, and its price** [V]
| programme | figures |
|---|---|
| [kvmCTF](https://google.github.io/security-research/kvmctf/rules.html) | full escape 250,000 USD; arbitrary write 100,000; arbitrary read 50,000; relative write 50,000; denial of service 20,000; relative read 10,000 |
| [kernelCTF](https://google.github.io/security-research/kernelctf/rules.html) | 71,337 |
| [Vercel Sandbox challenge, 2026-08](https://vercel.com/blog/one-million-dollar-hacker-challenge-for-vercel-sandbox) | up to 1,000,000 in total for two weeks. Out of scope: container escapes that only reach the guest kernel. In scope: unauthorised destinations, exfiltration, stolen brokered credentials *without* leaving the VM |
[I] The useful idea costs nothing: kvmCTF proves each level with a **flag** (read a secret, write a word, stop the host). A test with a secret in the kernel process and one in a neighbour, and the attack must print it, defines "escape" without argument.

## 5.3 Audits
* **CRI-O**, X41 for OSTIF, 20 person-days, 2025 [V] ([PDF of 2025-12-03](https://www.x41-dsec.de/static/reports/X41-OSTIF-CRI-O-Audit-Public-Report-2025-12-03.pdf)): 0 vulnerabilities, 2 notes. CRIO-CR-25-100: when a sandbox is *restored*, an incomplete configuration isn't noticed. CRIO-CR-25-101: dependencies with known faults. *Ask:* does our restore of a snapshot check every field, and stop at the first bad one?
* **Wasmtime, spring 2026** [V] ([article](https://bytecodealliance.org/articles/wasmtime-security-advisories)): 12 advisories on 2026-04-09, 11 of them from three weeks of its own search with language models; each finding needed a working proof; nothing new after the second week; three times as many as in all of 2025, in spite of constant fuzzing, Miri, cargo-vet and partly verified compiler rules. [I] The cheapest strong method of this year. Its rule "no proof, no report" fits our own rule about controls.
* Linux and gVisor, 2026 [V]: GhostLock, epollution and the gVisor chain were found with the help of AI tools; Bad Epoll, next to epollution, was missed by one.
* runc's audit report: not reachable (bot check).

## 5.4 Dependencies

**What happened** [V]
| date | event | question |
|---|---|---|
| 2026-08-20 | [arrayref](https://blog.rust-lang.org/2026/08/20/supply-chain-attack-on-arrayref/) 0.3.10, internment 0.8.7, append-only-vec 0.1.9: bad releases pulled in a crate `proc-macro1` with a build script; online 86 to 107 minutes | would a build in that window have taken it? Does the build machine hold tokens or have network during `build.rs`? |
| 2025-09-24 | faster_log, async_println: names like a known logger, stole keys from source files at run time; 7,181 and 1,243 downloads | who looks at a *new* name in Cargo.lock? |
| 2024-03-29 | [xz](https://www.openwall.com/lists/oss-security/2024/03/29/4): the trigger was in the release tarball and **not in git**; the payload in binary "test" files; noticed through slow ssh logins and valgrind errors | do we take tarballs or git? Are there binary files in our tests that nobody can regenerate? |
| 2025-11 | runc 1.3.2 in CRI-O (CVE-2025-31133, -52565, -52881), found by the audit, not by a scanner | does a job fail when a known fault is in the lock file? |

**Tools** [V facts]
1. **cargo-deny** ([doc](https://embarkstudios.github.io/cargo-deny/)): four checks, `advisories`, `bans`, `licenses`, `sources`. One file `deny.toml`. Covers cargo-audit's job (RustSec list) plus licences and foreign registries.
2. **cargo-vet** ([how](https://mozilla.github.io/cargo-vet/how-it-works.html)): each version of a crate needs a recorded review; on day one everything existing is *exempted*, only changes need work; reviews are made on the difference; others' reviews can be imported.
3. **cargo-auditable** writes the list of crates into the binary, so that a shipped server can be checked later ([RustSec](https://rustsec.org/)).
4. **cargo-geiger** counts `unsafe`; its own page says it is a statistic, not a verdict on safety.
5. [SLSA 1.2](https://slsa.dev/spec/v1.2/build-track-basics): L1 = provenance exists ("trivial to bypass or forge"), L2 = signed by a hosted build platform, L3 = hardened. sigstore signs without long-lived keys and logs publicly.
6. [Scorecard](https://raw.githubusercontent.com/ossf/scorecard/main/README.md) checks such as Pinned-Dependencies, Binary-Artifacts, Branch-Protection, Fuzzing, each with a risk level.
[I] For a project without hosted CI: cargo-deny + `--locked` + `cargo vet` in `check.sh fast`; a rule "no version younger than 7 days, except security fixes" (arrayref was online for under two hours); fetch first, then build with `--offline` in a sandbox without credentials. SLSA above L1 and a good Scorecard need a hosted builder: say so rather than claim it. A build that two people can repeat bit by bit gives more here.
**Wrap-around:** none of these finds it. Overflow checks as in Part 4 do; an audit by a model with the demand for a proof probably would [I].

---

# Part 6. AI sandboxes

## 6.1 What providers say (their words, not checked by us) [V as statements]

| provider | boundary | network control and stated limits |
|---|---|---|
| E2B ([security](https://e2b.dev/docs/security), [network](https://e2b.dev/docs/sandbox/internet-access)) | Firecracker VM, own kernel | names checked by Host/SNI on ports 80 and 443 only; no QUIC; when names are listed, 8.8.8.8 is opened for **all** traffic unless switched off |
| Modal ([security](https://modal.com/docs/guide/security), [network](https://modal.com/docs/guide/sandbox-networking)) | gVisor or microVM | allow lists; DNS answers only for listed names |
| Daytona ([page](https://www.daytona.io/docs/en/isolation/)) | containers with namespaces, or VMs | allow lists |
| Vercel ([security](https://vercel.com/docs/sandbox/concepts/security), [firewall](https://vercel.com/docs/vercel-sandbox/concepts/firewall)) | Firecracker | the most honest page: names domain fronting (SNI and Host differ), DNS left open with address rules, side channels between neighbours; empty policy = deny all |
| Fly Sprites ([docs](https://docs.sprites.dev/)) | hardware-isolated VM | policy enforced outside the VM |
| Cloudflare ([architecture](https://developers.cloudflare.com/containers/platform-details/architecture/), [security](https://developers.cloudflare.com/sandbox/concepts/security/)) | microVM per container | "The sandbox is therefore the smallest unit of trust"; credentials are added outside, after the request has left |
| Northflank ([page](https://northflank.com/product/sandboxes)) | microVM; gVisor for GPUs | - |
| Runloop ([docs](https://docs.runloop.ai/docs/devboxes/overview)) | "Isolated, ephemeral virtual machines" | - |
| Together ([docs](https://docs.together.ai/docs/together-code-sandbox)) | only "isolated runtime environments" | mechanism not stated |
| Blaxel | "minimal kernel", "fully isolated" | isolation page not reachable |
| GKE Agent Sandbox ([docs](https://docs.cloud.google.com/kubernetes-engine/docs/concepts/machine-learning/agent-sandbox)) | gVisor or microVM, snapshots | Kubernetes policies |
| AWS AgentCore ([sessions](https://docs.aws.amazon.com/bedrock-agentcore/latest/devguide/runtime-sessions.html)) | microVM per session, memory wiped afterwards | see 6.2 |
| Anthropic sandbox-runtime (Apache-2.0) | bubblewrap, no network namespace route, proxies on unix sockets, seccomp against new unix sockets and io_uring | README names domain fronting, docker.sock, weaker nested mode |
| OpenAI Codex (Apache-2.0) | bubblewrap + seccomp list | [article](https://openai.com/index/inside-the-codex-sandbox) |

[I] Nearly all hosted offers use a VM. One without KVM has only gVisor as company; the honest sentence is "a user-space kernel plus seccomp and Landlock; the host kernel is shared and N system calls of it can be reached". A list of limits as Vercel's and sandbox-runtime's builds more trust than "fully isolated".

## 6.2 Break-outs and leaks

| what | root cause | question for us |
|---|---|---|
| CVE-2025-66479, sandbox-runtime < 0.0.16 [V] ([record](https://osv.dev/vulnerability/GHSA-9gqj-5w7c-vx47)) | an **empty** allow list was read as "no restriction" | absent, empty, unknown and wrongly typed policy: four tests, all closed? |
| Claude Code SOCKS proxy, up to 2.1.90 [V] ([report](https://www.securityweek.com/anthropic-silently-patches-claude-code-sandbox-bypass/)) | name `attacker-host.com\x00.google.com`: the check sees the end, the resolver stops at NUL | is a host name parsed once into a strict type and *that value* used for check and connection? |
| CVE-2026-25725 [V] ([record](https://osv.dev/vulnerability/GHSA-ff64-7w26-62rf)) | a settings file was protected only if it existed at the start | do rules cover files that don't exist yet? |
| CVE-2026-39861 [V] ([record](https://osv.dev/vulnerability/GHSA-vp62-r36r-9xqp)), CVE-2026-88968 | symlink made inside, followed by the trusted program outside; directory swapped between check and write | when the *server* reads or writes guest files (upload, download, image, console), does it use openat2 with RESOLVE_BENEATH / NO_SYMLINKS or our own file layer? |
| CVE-2025-59532, Codex < 0.39.0 [V] ([record](https://osv.dev/vulnerability/GHSA-w5fx-fh39-j5rw)) | working directory chosen by the model became the writable root | which boundary parameter comes from the party that is to be confined? |
| Codex "Heapjack", 2026 [V] ([report](https://www.bleepingcomputer.com/news/security/researchers-escape-openai-codex-sandbox-to-run-commands-on-host/)) | the token that proves "this request is trusted" lay in the same V8 heap as the untrusted code | **is there any word in memory shared with the guest that proves something: a generation, a cookie, an "answered by the kernel" mark, a gift's owner?** |
| Codex "Overpatch" [V] (same report) | the patch tool could widen the writable root | can a guest request change its own limits? |
| CVE-2026-54316 [V] ([record](https://osv.dev/vulnerability/GHSA-x5gv-jw7f-j6xj)) | data leaves through an allowed host (download counters) | said in the documents: an allowed destination is a way out |
| AWS AgentCore, Unit 42, 2026-04 [V] ([article](https://unit42.paloaltonetworks.com/bypass-of-aws-sandbox-network-isolation-mode/)) | "complete isolation" mode still resolved DNS: a tunnel; metadata service without session token gave credentials. The documentation now says "limited external network access" | with network "off", does one DNS packet leave? Can the guest reach 169.254.169.254, the host's loopback, our own API? |
| name rebinding [V] (`sandbox-runtime/src/sandbox/resolved-address-guard.ts`) | allowed name points to a private address | is the address that was checked the one that is dialled, with no second lookup? |

[I] Pattern of all these: no kernel exploit. The faults sit in the policy, in names, and in the trusted program outside that acts on things made inside. No fault in this table would be found by a syscall fuzzer.
**Wrap-around:** nothing here applies, except Heapjack's rule: a word the guest can write proves nothing, `fp` included.

---

# Not reachable
GitHub's advisory web pages (read through osv.dev instead), beyondtrust.com, codesandbox.io, tukaani.org, blaxel's security page, bughunters.google.com's gVisor rules (needs JavaScript), runc's audit report, sources.debian.org.
**Not tested:** nothing was built or run except two scripts of mine (count of kernelCTF folders, simulation of value generators). mote's code was not read for this file; all questions are open questions.

# Licences of what could be reused
syzkaller Apache-2.0 (`specialInts`, `randInt`, Linux descriptions); sandboxed-api Apache-2.0; sandbox-runtime and Codex Apache-2.0; gVisor Apache-2.0 (SECURITY.md's table); OpenSSH's filter BSD/ISC style. bubblewrap is LGPL: read, don't copy. Lists of numbers should still be credited.

---

# Most valuable for a design like mote's, in order

1. **Overflow checks in the release build, plus one checked reader for guest words.** `[profile.release] overflow-checks = true` (crosvm and Rust in Linux do; Firecracker, Cloud Hypervisor, Wasmtime don't). Range check only as `len <= MAX && off <= MAX - len`, in one type; `clippy::arithmetic_side_effects` as an error in those modules. *Catches our fault directly.* Cost: measure it; the only published figure found is for C (11.8% on SPEC CINT 2006). A panic must stop only that guest.
2. **Edge values + something that notices + a planted fault.** Draw guest words from syzkaller's `specialInts` and from the border of every length +/- 8: found after about 6 to 26 rounds; uniform u64 has a chance of 2e-10 in 5 million. Assert the result after the check. Plant the wrap-around and demand that every fuzzer finds it. *Catches it in the first second.* About a day.
3. **Kani on each small check of a guest word**: all 2^64 values, loop-free. *Proves it absent.* No run-time cost.
4. **Attack set-up and error paths of the worker.** gVisor's December chain: memory left after a failed helper start, unchecked identity of a new helper, two owners of one notification handle. bubblewrap fell in the set-up phase too. Fail each start step on purpose; destroy, never reuse, a half-made worker.
5. **Filter arguments, not only call numbers.** futex: only WAIT/WAKE (GhostLock needs only futex); mmap: mask of allowed flags, no GROWSDOWN; no mremap, no MADV_COLLAPSE; no unix socket left in the worker, or at least no control data and no flags. 7 of the 46 exploited kernel faults that need no privileges are in unix sockets. Cost: a few BPF instructions.
6. **Discipline for seccomp notifications**: never CONTINUE for a guest's call; copy arguments once, then check id validity, then use; one owner per listener; test the filter over all call numbers, x32 and foreign architectures.
7. **Nothing the guest can write proves anything** (Heapjack): no cookie, generation, owner or "already checked" mark in control pages or gifts is believed. A test build changes every guest word right after its first read and reports second reads.
8. **Network and host side fail closed**: empty, missing or broken policy = nothing passes; with network off not one DNS packet leaves; names parsed once, NUL refused, dialled address = checked address; the server never follows a guest's symlink.
9. **A yearly (better: per release) attack sprint with language models that must deliver a running proof**, as Wasmtime did (11 advisories in three weeks, in spite of fuzzing and Miri), and a SECURITY.md after gVisor's table. Every overflow is treated as a security fault (OpenBSD shipped one as "reliability"). Be able to ship a fix in 30 days.
10. **Dependencies**: `--locked`, cargo-deny and cargo-vet in `check.sh fast`, a waiting time of some days for new versions, builds without network and credentials. arrayref's bad release was online for 86 minutes.
