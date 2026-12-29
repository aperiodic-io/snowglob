# Credentials of a thread, not of a process: the plan (26 December 2026)

**Fault.** `cred`, `ruid`…`sgid`, `fs_ids`, `caps` and `no_new_privs` are fields of `Proc`. Linux keeps them in an immutable `struct cred` that each thread points to. After one thread's raw `setresuid`, `setfsuid` or `capset`,
mote gives all threads the new rights.

**The type** (`creds.rs`, private fields): `Creds { real, effective, saved and fs ids, groups, the five capability sets' state (permitted, effective, inheritable, bounding, ambient), keep, securebits, no_new_privs, user namespace and map }`.
A task holds `Arc<Creds>`; a change builds a new one, `clone` shares it. The transitions (`setres*`, `setre*`, `set*id`, `setfs*`, `setgroups`, `capset`, the `prctl`s, exec, entering a user namespace) are pure functions
`fn(&Creds, request) -> Result<Creds, Errno>`, the only door. What they do today besides (dumpable, the parent-death signal) stays with the caller, decided from old and new. Dumpability, persona and umask stay where they are.

**Steps.** (1) Type and pure functions, unit tests of each rule against what Linux answered; `Proc` holds one `Arc<Creds>`; no change of behaviour. (2) The field moves to `Task`; new stored format. (3) Who is asked:

| Asked by | Whose credentials |
|---|---|
| the calling thread's own rights: files, mounts, sockets, `kill`, `ptrace`, IPC, `SCM_CREDENTIALS`, `SO_PEERCRED` at `connect`/`listen` | the current task's |
| a process as target: `kill`, `/proc/PID`, `ptrace` of the leader, `SIGCHLD`/`waitid` | the leader's; when the leader thread has left, or the process is a zombie, what it left behind (`Proc.left`, set only when the leader's task goes) |
| a thread as target: `tgkill`, `tkill`, `ptrace` of a thread, `/proc/PID/task/TID/status` | that task's |
| a thread as target of scheduling and limits: `sched_set{affinity,scheduler,param}`, `get/setpriority`, `ioprio_get/set`, `prlimit64` (`may_schedule`, `no_more_rights`, `priority_of`, `sys_ioprio`, `sys_prlimit`) | that task's ids, sets and namespace; comparing rights is task against task |
| `/proc/PID/mem` and `process_vm_*` after an attach | the attaching thread's, at the attach (`Trace.strong`) |
| `RLIMIT_NPROC` | counted by each thread's real id |
| `execve` | the calling thread's, which becomes the process's only thread |

Snapshots: stored with the task; equal ones are shared again after a load, and their group lists are counted once (`count_tables`). Copies share nothing that can change. There is no `io_uring` and no id is answered without a stop, so no shortcut to take back.

**Tests.** The same random sequence of these calls on several threads here and on Linux, each thread printing its ids and sets after every step (with a control: one `Arc` changed in place for all must be found);
glibc's `setuid` with 50 threads; Go's `AllThreadsSyscall`; `sudo`, `su`; Postgres and nginx; a save and load between two steps.

**Step 1 done (26 December):** `creds.rs`; no behaviour changed (`creds_random`, the kernel tests). Stored format `..0013`. Groups and `map` are still `mote_fs::Cred`, which the transitions alone build.

**From first review (26 December):** the two rows above on targets of scheduling, limits and attach. `left` also serves `/proc/PID/status` of a process whose leader thread has gone.

**Steps 2 and 3 done (26 December):** `Task.creds`, `Proc.left`, the table above. Stored format `..0014`. Tests: `threadcreds` (one thread gives up its rights; files, sockets, signals, `/proc`, a thread made
afterwards, glibc's `setuid` with 50 threads) and `threadcreds_random` (the random calls on three threads in turns), both against Linux; `equal_credentials_are_one_again_after_a_load`. With one change
written to all threads again, both comparisons fail. Run once by hand, not in the suite: Go's `AllThreadsSyscall`, `Setgid` and `Setuid` with 20 locked threads.

The first version of step 2 refused a thread the signal to a sibling whose ids were still the old ones, and Go's `setuid` hung. Linux allows signals within one process whoever the threads are; so does
mote now, and `threadcreds` asks it.

Not tested: `sudo` and `su` (no image of the tests has them), a thread's `ptrace` of a thread with other ids.
