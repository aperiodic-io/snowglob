# What `postgres:17-alpine` (riscv64) asks of a kernel

PostgreSQL 17.12, Alpine 3.25, musl. Taken with `tools/trace-demand.sh`: the stock entrypoint (initdb, temporary
server, real server), then psql with extensions, GIN/btree indexes, parallel query, savepoints, sorts that spill, VACUUM,
VACUUM FULL, CLUSTER, CREATE/DROP DATABASE, LISTEN/NOTIFY, COPY, statement timeout, tablespace; pgbench `-i` and
4 clients for 8 s; an immediate shutdown, crash recovery, and a fast shutdown. `kill -9` of the postmaster followed by a restart, and `CREATE TABLESPACE`, were checked
separately (native only), so `symlinkat` and `shmctl(IPC_STAT)` are not in the count table.

* **Counts** come from a qemu-user plugin, one event per syscall. They are for one run of that script; use them for
  *which* and *how often relative to each other*, not as constants.
* **Cross-check**: the amd64 image of the same tag, same script, native `strace`. The set is the same except for legacy x86
  names (`open`, `stat`, `poll`, `fork`, ...), which the generic ABI spells `openat`, `newfstatat`, `ppoll`, `clone`.
* Native x86 gets `clock_gettime` from the vDSO, hence absent there; under qemu it is a syscall.

## Checklist

**A. The server does not work without these**

| area | needed |
|---|---|
| processes | `clone(SIGCHLD)` as fork (one per connection and per autovacuum/parallel worker), `clone(CLONE_VM\|CLONE_VFORK)` (musl `posix_spawn`: `popen`, `system`), `execve`, `wait4(-1, WNOHANG)`, `exit_group`, `setsid`, `set_tid_address`, `kill` to a pid, to `-pgid` and signal 0 |
| latches | `signalfd4({URG}, NONBLOCK\|CLOEXEC)` + `epoll_create1` + `epoll_ctl(ADD, MOD)` + `epoll_pwait(timeout or -1)`. **Every inter-process wake-up is `kill(pid, SIGURG)` with SIGURG blocked and read from the signalfd.** The postmaster-death pipe is in the same epoll set |
| signals | handlers with `SA_RESTART`, `SA_NOCLDSTOP`; `rt_sigprocmask`; `EINTR` from `epoll_pwait` even with `SA_RESTART`. Delivered here: `USR1` (procsignal, all roles), `CHLD`, `USR2`, `URG`, `ALRM`, `TERM`, `INT` (query cancel, fast shutdown), `QUIT`, `HUP` |
| death signal | `prctl(PR_SET_PDEATHSIG, SIGPWR)` in every child |
| timers | `setitimer(ITIMER_REAL)`, one-shot, re-armed, 50 ms to 60 s (authentication, statement, deadlock timeouts) |
| locks | `futex` WAIT/WAKE, **shared** (no PRIVATE flag), on `MAP_SHARED\|MAP_ANONYMOUS` memory between processes: these are the unnamed POSIX semaphores behind LWLocks and heavyweight locks |
| shared memory | one `mmap(MAP_SHARED\|MAP_ANONYMOUS)` of ~143 MiB; the preceding `MAP_HUGETLB` attempt must fail with `ENOMEM`. SysV `shmget(56 bytes, IPC_CREAT\|IPC_EXCL\|0600)`, `shmat`, `shmctl(IPC_STAT, IPC_RMID)`, `shmdt`: interlock only. After a killed postmaster the restart does `shmget` -> `EEXIST`, `shmget(key, 56, 0)`, `shmat`, `shmctl(IPC_STAT)` and needs a true `shm_nattch` (0 once all backends are gone), and `kill(old_pid, 0)` -> `ESRCH` |
| `/dev/shm` | `shm_open` files `PostgreSQL.<n>`: `openat(CREAT\|EXCL\|NOFOLLOW)`, `fallocate`, `ftruncate`, `mmap(MAP_SHARED)`, `unlinkat`. Also when no parallel query runs (`pg_stat`, DSM control segment) |
| TCP | `socket`, `setsockopt(SO_REUSEADDR, TCP_NODELAY, SO_KEEPALIVE)`, `bind`, `listen(200)`, `accept` (**not** `accept4`; flags are then set with `fcntl`), `getsockname`, `recvfrom`/`sendto` with flags 0 or `MSG_NOSIGNAL`, `EAGAIN`. An INET6 socket may fail with `EAFNOSUPPORT` |
| Unix sockets | `/run/postgresql/.s.PGSQL.5432` plus a `.lock` file; the entrypoint's own psql and pg_ctl use it |
| files | `openat` with `CREAT EXCL TRUNC APPEND CLOEXEC DIRECTORY NOFOLLOW NONBLOCK`, `readv`, `writev`, `pread64`, `preadv`, `pwrite64`, `pwritev`, `lseek(SET/CUR/END)`, `fallocate(mode 0)`, `ftruncate`, `truncate` (`ENOENT` is normal), `renameat2(flags 0)`, `unlinkat(+REMOVEDIR)`, `symlinkat`/`readlinkat` (tablespaces; `readlinkat` also resolves every path component of the executable at start), `getdents64`, `mkdirat`, `fchmodat`, `faccessat` |
| durability | `fdatasync` (each commit), `fsync` on files **and directories**. `sync_file_range` and `fadvise64` are hints and may return 0 |
| memory | private anonymous `mmap`/`munmap` (very hot), `mremap(MAYMOVE)`, `mprotect`, `brk`, `MAP_FIXED` over `PROT_NONE` (loader) |

**B. A fallback exists, but implementing it is a cheap win**

| call | why |
|---|---|
| `pwritev2(..., flags=0x20)` | musl's `pwrite`/`pwritev` always try this first (`RWF_NOAPPEND`). qemu lacks it, so each write below shows as three syscalls: `pwritev2` -> `ENOSYS`, `fcntl(F_GETFL)`, `pwrite64`. **Here 14,298 writes cost 28,600 extra calls** |
| `clock_gettime` in a vDSO | the most frequent call by far (204,000; `EXPLAIN ANALYZE`, timeouts, statistics). `rdtime` is enough: export `__vdso_clock_gettime`, version `LINUX_4.15` |
| `ioctl(TIOCGWINSZ)` -> `ENOTTY` | musl probes each stdio stream; 11,000 calls, nearly all from initdb writing to its bootstrap backend |
| `riscv_hwprobe` | OpenSSL asks at load; `ENOSYS` is accepted |
| `membarrier` | musl, first thread creation; `ENOSYS` is accepted |

**C. Only the entrypoint needs these** (skip them by booting from a sealed template)

* bash: `/dev/fd/63` process substitution (`initdb --pwfile=<(...)`), pipes, `dup3`, `getpgid`, `TIOCGPGRP`, `/dev/tty` (may fail),
  `faccessat2`, `sendfile` from busybox `cat` (`EINVAL` accepted).
* `gosu` is a **Go** program, and so needs what the server never uses: real threads
  (`clone(VM|FS|FILES|SIGHAND|THREAD|SYSVSEM)`), `sigaltstack`, `tgkill(SIGURG)` preemption, private futexes, `sched_getaffinity`,
  `eventfd2`, `nanosleep`, `madvise(NOHUGEPAGE)`, and real-time signal 33 (musl `setuid` across threads) with `setgroups/setgid/setuid`.
* pgbench `-j 2` is the only other user of threads (`clone(... SETTLS|PARENT_SETTID|CHILD_CLEARTID|DETACHED)`).

**D. Never called**: `io_uring_*`, `splice`, `sendmsg`/`recvmsg`, `accept4`, `semget`/`semop`, `flock`, `fcntl` locks, `timerfd_*`,
`timer_create`, `shutdown`, `inotify`, `ptrace`, `copy_file_range`, `statfs`.
PostgreSQL 17 has no `io_method`; that arrives in 18.

## Paths outside PGDATA

| path | reader |
|---|---|
| `/proc/meminfo` | `postgres` at start, for the `Hugepagesize:` line (may be absent). No other `/proc` or `/sys` file is read by the riscv64 image; amd64 also reads `/sys/kernel/mm/transparent_hugepage/hpage_pmd_size` (gosu) |
| `/dev/null`, `/dev/tty`, `/dev/fd/N`, `/dev/shm/PostgreSQL.N` | bash, postmaster |
| `/etc/passwd`, `/etc/group`, `/etc/ld-musl-riscv64.path` (absent), `/etc/ssl/openssl.cnf`, `/etc/krb5.conf` (absent) | loader, gosu, libpq |
| `/usr/share/zoneinfo/**` | initdb walks and reads the whole tree to guess the time zone. Set `TZ` to skip it |

## Counts per process role

`backend` = client backends; `entrypoint` = bash, busybox, gosu; `initdb` includes its bootstrap and single-user backends.
In the flags, `0x2` in `SETFL` is `O_RDWR`.

| syscall | total | entrypoint | initdb | postmaster | startup | backend | checkpointer | bgwriter | walwriter | av launcher | av worker | lr launcher | parallel worker | psql | pgbench | errors seen |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|---|
| `clock_gettime` | 203766 | 443 | 3166 | 594 | 22 | 155523 | 2128 | 1200 | 808 | 722 | 568 | 28 | 36968 | 37 | 1559 |  |
| `mmap` | 36983 | 380 | 19957 | 484 | 32 | 8986 | 64 | 15 | 14 | 47 | 4164 | 45 | 2562 | 134 | 99 | ENOMEM 6 (hugetlb) |
| `munmap` | 35985 | 140 | 19302 | 219 | 109 | 8954 | 96 | 54 | 54 | 57 | 4320 | 57 | 2560 | 31 | 32 |  |
| `recvfrom` | 33096 |  |  |  |  | 15089 |  |  |  |  |  |  |  | 356 | 17651 | EAGAIN 13951, ECONNRESET 1 |
| `lseek` | 21982 | 22 | 4586 | 6 |  | 16816 |  |  |  | 49 | 393 | 6 | 104 |  |  |  |
| `writev` | 21584 | 29 | 19210 | 3 |  | 340 | 53 |  |  |  | 170 |  |  | 1764 | 15 |  |
| `fcntl` | 19736 | 151 | 5815 | 121 | 16 | 8299 | 4184 | 2 | 213 | 7 | 402 | 7 | 439 | 44 | 36 | EBADF 5 |
| `sendto` | 19142 |  |  |  |  | 9543 |  |  |  |  |  |  |  | 167 | 9432 | ERESTARTSYS 1 |
| `pwritev2` | 14298 |  | 2753 | 12 |  | 7102 | 3909 |  | 205 |  | 87 |  | 230 |  |  | ENOSYS 14298 |
| `openat` | 14147 | 121 | 8003 | 335 | 28 | 4110 | 414 | 3 | 9 | 12 | 515 | 12 | 352 | 134 | 99 | ENOENT 4249, ENXIO 4 |
| `pwrite64` | 14115 |  | 2645 | 12 |  | 7092 | 3909 |  | 205 |  | 22 |  | 230 |  |  |  |
| `readv` | 12604 |  | 170 | 43 | 101 | 1220 | 7 | 7 | 7 | 7 | 7595 | 7 | 3440 |  |  |  |
| `close` | 11998 | 195 | 6961 | 2176 | 33 | 1125 | 393 | 10 | 17 | 17 | 557 | 17 | 406 | 50 | 41 |  |
| `ioctl` | 11139 | 60 | 11025 | 3 |  | 4 | 1 |  |  |  | 2 |  |  | 38 | 6 | ENOTTY 11139 |
| `epoll_pwait` | 9482 | 8 |  | 302 |  | 6944 | 743 | 593 | 579 | 233 |  | 6 | 74 |  |  | EINTR 287, ERESTARTSYS 1 |
| `ppoll` | 8594 |  |  |  |  |  |  |  |  |  |  |  |  | 308 | 8286 |  |
| `read` | 7830 | 86 | 3610 | 458 | 6 | 1548 | 36 | 30 | 30 | 122 | 142 | 32 | 772 | 910 | 48 | EAGAIN 5 |
| `newfstatat` | 4245 | 1330 | 2165 | 22 | 14 | 558 | 8 |  |  |  | 23 |  | 73 | 13 | 39 | ENOENT 1485 |
| `rt_sigprocmask` | 3256 | 899 | 97 | 578 | 40 | 239 | 26 | 26 | 26 | 26 | 855 | 26 | 380 | 31 | 7 |  |
| `pread64` | 3015 |  | 486 |  | 8 | 2236 |  |  |  | 2 | 126 |  | 157 |  |  |  |
| `kill` | 2086 | 4 | 1 | 212 |  | 1554 | 13 | 3 | 6 | 138 | 92 | 4 | 59 |  |  |  |
| `dup` | 2000 |  |  | 2000 |  |  |  |  |  |  |  |  |  |  |  |  |
| `rt_sigaction` | 1882 | 771 | 72 | 36 | 20 | 126 | 20 | 20 | 20 | 22 | 495 | 26 | 240 | 12 | 2 |  |
| `fdatasync` | 1583 |  |  |  |  | 1347 | 17 |  | 205 |  | 14 |  |  |  |  |  |
| `futex` | 1377 | 130 |  |  |  | 716 | 7 |  | 9 |  | 20 |  | 2 |  | 493 | EAGAIN 245, ERESTARTSYS 20, EINTR 1 |
| `sync_file_range` | 1344 |  | 996 |  |  |  | 348 |  |  |  |  |  |  |  |  |  |
| `fsync` | 1330 |  | 996 | 16 | 2 | 5 | 307 |  |  |  | 4 |  |  |  |  |  |
| `getpid` | 1121 | 160 | 47 | 253 | 10 | 166 | 19 | 12 | 12 | 103 | 226 | 12 | 100 |  | 1 |  |
| `unlinkat` | 1007 |  | 546 | 18 | 12 | 365 | 39 |  |  |  | 3 |  | 24 |  |  | ENOENT 586 |
| `write` | 712 | 5 | 625 | 19 | 4 | 6 | 50 |  |  |  | 3 |  |  |  |  |  |
| `getdents64` | 532 | 76 | 276 | 45 | 24 | 31 | 68 |  |  |  |  |  | 12 |  |  |  |
| `rt_sigreturn` | 522 | 139 | 2 | 148 |  | 119 | 10 | 3 | 3 | 94 |  | 3 |  |  | 1 | sigreturn 522 |
| `fstat` | 481 | 21 | 145 | 84 |  | 11 | 1 |  |  | 2 | 47 | 2 | 100 | 44 | 24 |  |
| `mprotect` | 479 | 110 | 158 | 92 |  | 2 |  |  |  |  | 2 |  | 38 | 48 | 29 |  |
| `nanosleep` | 339 | 183 |  |  |  | 3 | 4 |  |  |  | 149 |  |  |  |  | EINTR 2 |
| `faccessat` | 328 | 8 | 182 | 14 |  | 53 |  |  |  |  | 45 |  | 20 | 6 |  | ENOENT 199 |
| `wait4` | 266 | 90 | 6 | 170 |  |  |  |  |  |  |  |  |  |  |  | ECHILD 42 |
| `brk` | 253 | 110 | 39 | 19 |  | 9 |  |  |  |  | 45 |  | 20 | 6 | 5 |  |
| `sched_yield` | 234 | 234 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `epoll_ctl` | 225 | 6 | 4 | 7 | 4 | 54 | 4 | 4 | 4 | 4 | 90 | 4 | 40 |  |  | EPERM 4 |
| `set_tid_address` | 195 | 93 | 7 | 4 | 2 | 9 | 2 | 2 | 2 | 2 | 45 | 2 | 20 | 3 | 2 |  |
| `pwritev` | 183 |  | 108 |  |  | 10 |  |  |  |  | 65 |  |  |  |  |  |
| `getrandom` | 179 |  | 4 | 3 | 4 | 18 | 4 | 4 | 4 | 4 | 90 | 4 | 40 |  |  |  |
| `clone` | 148 | 55 | 6 | 86 |  |  |  |  |  |  |  |  |  |  | 1 |  |
| `exit_group` | 139 | 39 | 7 | 3 | 2 | 9 | 2 | 2 | 2 | 2 | 45 | 2 | 20 | 3 | 1 |  |
| `truncate` | 138 |  |  |  |  | 138 |  |  |  |  |  |  |  |  |  | ENOENT 108 |
| `epoll_create1` | 105 | 2 | 4 | 4 | 2 | 18 | 2 | 2 | 2 | 2 | 45 | 2 | 20 |  |  |  |
| `readlinkat` | 101 | 12 | 49 | 28 |  |  |  |  |  |  |  |  |  | 12 |  | EINVAL 100, ENOENT 1 |
| `tgkill` | 99 | 99 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `signalfd4` | 93 |  | 4 | 3 | 2 | 9 | 2 | 2 | 2 | 2 | 45 | 2 | 20 |  |  |  |
| `setsid` | 87 | 1 |  |  | 2 | 9 | 2 | 2 | 2 | 2 | 45 | 2 | 20 |  |  |  |
| `prctl` | 86 |  |  |  | 2 | 9 | 2 | 2 | 2 | 2 | 45 | 2 | 20 |  |  |  |
| `getuid` | 84 | 55 | 8 | 7 |  |  |  |  |  |  |  |  |  | 2 | 12 |  |
| `setitimer` | 83 |  | 2 |  |  | 80 |  |  |  |  |  |  |  |  | 1 |  |
| `execve` | 83 | 77 | 6 |  |  |  |  |  |  |  |  |  |  |  |  | ENOENT 20 |
| `mkdirat` | 75 | 32 | 26 |  |  | 14 |  |  |  |  |  |  | 3 |  |  | EEXIST 32 |
| `faccessat2` | 72 | 72 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `fallocate` | 68 |  | 6 | 2 | 2 | 58 |  |  |  |  |  |  |  |  |  |  |
| `geteuid` | 56 | 11 | 19 | 12 |  |  |  |  |  |  |  |  |  | 2 | 12 |  |
| `getgid` | 45 | 37 | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |
| `dup3` | 41 | 37 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `setuid` | 40 | 40 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `setgid` | 40 | 40 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `getrusage` | 38 |  |  |  |  | 20 |  |  |  |  | 18 |  |  |  |  |  |
| `renameat2` | 33 |  | 11 |  |  | 5 | 14 |  |  |  | 3 |  |  |  |  |  |
| `pipe2` | 30 | 18 | 10 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |
| `setsockopt` | 29 |  |  | 1 |  | 14 |  |  |  |  |  |  |  | 2 | 12 |  |
| `getppid` | 29 | 21 | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |
| `sigaltstack` | 28 | 28 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `riscv_hwprobe` | 27 |  | 14 | 8 |  |  |  |  |  |  |  |  |  | 3 | 2 |  |
| `gettid` | 26 | 26 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `mremap` | 22 |  | 2 |  |  | 18 |  |  |  |  |  |  | 2 |  |  |  |
| `umask` | 22 | 12 | 5 | 5 |  |  |  |  |  |  |  |  |  |  |  |  |
| `prlimit64` | 21 | 11 | 4 | 5 |  |  |  |  |  |  |  |  |  |  | 1 |  |
| `getsockname` | 19 |  |  | 1 |  | 9 |  |  |  |  |  |  |  | 3 | 6 |  |
| `preadv` | 17 |  |  |  |  | 13 |  |  |  |  |  |  | 4 |  |  |  |
| `getegid` | 17 | 9 | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |
| `fchmodat` | 16 | 8 | 5 | 2 |  | 1 |  |  |  |  |  |  |  |  |  |  |
| `socket` | 15 |  |  | 6 |  |  |  |  |  |  |  |  |  | 3 | 6 | EAFNOSUPPORT 2 |
| `uname` | 12 | 12 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `connect` | 10 |  |  | 1 |  |  |  |  |  |  |  |  |  | 3 | 6 | EINPROGRESS 7 |
| `accept` | 9 |  |  | 9 |  |  |  |  |  |  |  |  |  |  |  |  |
| `getsockopt` | 9 |  |  |  |  |  |  |  |  |  |  |  |  | 3 | 6 |  |
| `shmctl` | 6 |  | 4 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |
| `shmget` | 6 |  | 4 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |
| `chdir` | 6 |  | 4 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |
| `shmat` | 6 |  | 4 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |
| `shmdt` | 6 |  | 4 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |
| `madvise` | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `getpgid` | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `getresuid` | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `getresgid` | 4 | 4 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `getcwd` | 3 | 3 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `bind` | 3 |  |  | 3 |  |  |  |  |  |  |  |  |  |  |  |  |
| `listen` | 3 |  |  | 3 |  |  |  |  |  |  |  |  |  |  |  |  |
| `sched_getaffinity` | 2 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `eventfd2` | 2 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `ftruncate` | 2 |  |  |  |  | 1 |  |  |  |  | 1 |  |  |  |  |  |
| `setgroups` | 2 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |  |  |
| `sendfile` | 2 | 2 |  |  |  |  |  |  |  |  |  |  |  |  |  | EINVAL 2 |
| `membarrier` | 1 |  |  |  |  |  |  |  |  |  |  |  |  |  | 1 |  |
| `fadvise64` | 1 |  |  |  |  |  |  |  |  |  | 1 |  |  |  |  |  |
| `exit` | 1 |  |  |  |  |  |  |  |  |  |  |  |  |  | 1 |  |

## Arguments a kernel must dispatch on

| call | variants seen (count) |
|---|---|
| `clock_gettime` | MONOTONIC (164818), REALTIME (38948) |
| `mmap` | prot=R|W (36556), prot=R|X (333), prot=0 (82), prot=R (12) |
| `lseek` | END (21870), CUR (108), SET (4) |
| `fcntl` | GETFL (14325), SETFD (5361), GETFD (17), DUPFD_CLOEXEC (9), SETFL NONBLOCK|LARGEFILE|0x2 (9), SETFL NONBLOCK|LARGEFILE (6), SETFL LARGEFILE (4), GETPIPE_SZ (3), DUPFD (2) |
| `openat` | RDWR CLOEXEC|LARGEFILE (7217), RDONLY LARGEFILE (2975), RDWR LARGEFILE (1091), RDONLY CLOEXEC|LARGEFILE (1018), RDWR CREAT|EXCL|CLOEXEC|LARGEFILE (710), RDWR CREAT|EXCL|LARGEFILE (607), RDONLY CLOEXEC|DIRECTORY|LARGEFILE (247), RDWR NONBLOCK|CLOEXEC|NOFOLLOW|LARGEFILE (121), RDWR CREAT|TRUNC|CLOEXEC|LARGEFILE (49), RDWR NONBLOCK|CREAT|EXCL|CLOEXEC|NOFOLLOW|LARGEFILE (31), WRONLY CREAT|TRUNC|LARGEFILE (28), RDWR CREAT|LARGEFILE (25), WRONLY CREAT|EXCL|LARGEFILE (16), RDWR NONBLOCK|LARGEFILE (4), RDONLY CLOEXEC (4), RDONLY 0 (2), RDONLY NONBLOCK|CLOEXEC|LARGEFILE (1), WRONLY APPEND|CREAT|LARGEFILE (1) |
| `ioctl` | TIOCGWINSZ (11130), TIOCGPGRP (9) |
| `epoll_pwait` | max=1 (9172), max=3 (285), max=2 (17), max=128 (8) |
| `rt_sigprocmask` | SETMASK (2010), BLOCK (1222), UNBLOCK (24) |
| `kill` | SIGURG (1802), SIGUSR1 (153), SIGUSR2 (91), SIGINT (9), SIGHUP (7), SIGTERM (5), SIGTERM to group (5), SIGQUIT (5), SIGQUIT to group (5), SIG0 (3), SIGINT to group (1) |
| `rt_sigaction` | SIGINT (295), SIGCHLD (196), SIGQUIT (195), SIGTERM (130), SIGALRM (106), SIGHUP (101), SIGPIPE (98), SIGUSR1 (93), SIGUSR2 (92), SIGPWR (88), SIGFPE (82), SIGTTIN (52), SIGTTOU (52), SIGTSTP (49), query SIGTERM (15), query SIGINT (13), query SIGQUIT (13), query SIGHUP (7), SIGXFSZ (5), query SIGFPE (3), query SIGUSR1 (3), query SIGALRM (3), SIGSYS (3), query SIGILL (2), SIGILL (2), query SIGTRAP (2), SIGTRAP (2), query SIGABRT (2), SIGABRT (2), query SIGBUS (2), SIGBUS (2), query SIGSEGV (2), SIGSEGV (2), query SIGUSR2 (2), query SIGPIPE (2), query SIGSTKFLT (2), SIGSTKFLT (2), query SIGCHLD (2), query SIGURG (2), SIGURG (2) |
| `futex` | WAIT shared (379), WAKE shared (375), WAKE PRIVATE (345), WAIT PRIVATE (278) |
| `sync_file_range` | sync_file_range (1344) |
| `mprotect` | R (478), R|W (1) |
| `wait4` | NOHANG (230), 0 (36) |
| `epoll_ctl` | ADD (216), MOD (9) |
| `getrandom` | flags=0 (179) |
| `clone` | 0 exit=SIGCHLD (128), VM|FS|FILES|SIGHAND|THREAD|SYSVSEM exit=SIG0 (12), VM|VFORK exit=SIGCHLD (7), VM|FS|FILES|SIGHAND|THREAD|SYSVSEM|SETTLS|PARENT_SETTID|CHILD_CLEARTID|DETACHED exit=SIG0 (1) |
| `epoll_create1` | CLOEXEC (105) |
| `tgkill` | SIGURG (75), SIG33 (24) |
| `signalfd4` | create (93) |
| `prctl` | SET_PDEATHSIG (86) |
| `setitimer` | REAL (83) |
| `setsockopt` | TCP_NODELAY (14), SOL_SOCKET SO_KEEPALIVE (14), SOL_SOCKET SO_REUSEADDR (1) |
| `prlimit64` | NOFILE (10), STACK (7), NPROC (4) |
| `socket` | INET STREAM CLOEXEC NONBLOCK (7), UNIX STREAM (2), UNIX STREAM CLOEXEC NONBLOCK (2), INET DGRAM CLOEXEC (1), INET6 DGRAM CLOEXEC (1), INET STREAM (1), INET6 STREAM (1) |
| `getsockopt` | SOL_SOCKET SO_ERROR (9) |
| `shmctl` | IPC_RMID (6) |
| `shmget` | flags=0o3600 (6) |
| `madvise` | NOHUGEPAGE (4) |

## Cross-check against native strace

Program images (execs and forks):  postgres 97, bash 45, busybox 44, initdb 6, pg_ctl 4, psql 3, gosu 2, pgbench 2, getent 1

Only in the native x86-64 trace: {'open': 16524, 'stat': 3233, 'lstat': 1048, 'unlink': 1019, 'access': 304, 'poll': 261, 'readlink': 151, 'fork': 96, 'arch_prctl': 84, 'mkdir': 75, 'dup2': 41, 'rename': 40, 'pipe': 19, 'chmod': 17, 'rmdir': 16, 'set_robust_list': 7, 'rseq': 7, 'chroot': 7}

Only in the riscv64 trace: {'clock_gettime': 203766, 'pwrite64': 14115, 'unlinkat': 1007, 'faccessat': 328, 'pwritev': 183, 'readlinkat': 101, 'mkdirat': 75, 'dup3': 41, 'renameat2': 33, 'riscv_hwprobe': 27, 'fchmodat': 16}

## Additional needs of the patched server (`patches/`, `spare_backends > 0`)

The stock image needs none of these. All are cheap, and common in other programs.

| need | where |
|---|---|
| `socketpair(AF_UNIX, SOCK_STREAM)` | channel between postmaster and spare backend |
| `sendmsg` / `recvmsg` with one descriptor as `SCM_RIGHTS`, `MSG_DONTWAIT`, `MSG_NOSIGNAL`, `MSG_CMSG_CLOEXEC` | postmaster hands over the accepted TCP socket |
| end of file on the socketpair once the last copy of the other end is closed, reported by `epoll` | dismissal of a spare |
| `recv(MSG_PEEK \| MSG_DONTWAIT)` on TCP | the spare reads the startup packet without consuming it |
| `getrandom(buf, n <= 256, 0)` | every secret; must differ after a clone |
| `epoll_wait` without a timeout as the only thing all processes do | an idle server has no timer except the checkpointer's (1 day) |
