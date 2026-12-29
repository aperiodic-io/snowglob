# The second outside review of 25 December 2026, point by point

An independent review read the main branch at 0da6699a, without building or running anything. Its text stands unchanged below, except that links into the reviewer's own
folders were taken out. This is the list by which its points are worked off, by the rules of [the first one](outside-review.md): a point is closed only by a commit with a test that failed
first, or by a reason with evidence why it's no fault. "Read" means that the coordinating session found the description right in the code; that isn't a test.
Points without a line here are the reviewer's statements and still have to be checked.

**Order:** the small repairs marked "first" form a batch of their own, on train 4's hash and before install. Train 4 itself isn't opened for them again: it is with the review.

## The twelve rated high

| | Point | What we found | Owner, state |
|---|---|---|---|
| 1 | After a machine crashed, the one thread for timers of the whole tenant can end | Read, right, also in train 4: `alarm()` takes the lock without anything that catches the unwinding. Needs a crash of our kernel first. Breaks rule 5 | engine, **first** |
| 2 | At the memory limit, a page that isn't read is filled with zeros and so costs memory after all | Read, right. The machine is ended for it (`LOST`), which bounds it; how much is to be measured | engine, **first** |
| 3 | A page of an image that can't be read: a panic in the server, and a storage thread that tries again without a pause | The repetition without a pause is read and right; the panic to be shown **Corrected:** the repetition without a pause does not happen. What fails is tried once for each thing the machine does, at most twice when others are in the same batch, and then waits; a deletion needs no page. `what_can_not_be_stored_is_tried_once_for_each_change` shows it, and with the planted fault counts 1.5 million tries a second | install, **first** |
| 4 | Pages of large images are read later without a checksum | Read, right: checked once when loaded. Breaks rule 4 when a disk goes bad | install |
| 5 | A fork that couldn't be stored leaves its ports open | Read, right: ports are bound before the commit, and `forget()` doesn't release them **Repaired:** copies that could not be stored are deleted like any other session | install, **first** |
| 6 | A session that crashed without history can come back after a restart | Read, right: `deleted` is set without a record in the log, and `erase()` then writes none. Breaks rule 3 **Repaired:** a crash without history now ends like a deletion, with its record, its ports, connections and outbound network. With `tree` only the ports were left open | install, **first** |
| 7 | Store `tree` on a full disk: endless repetition while everybody waits for the lock | Read: the lock is held, and the second part isn't checked against the size of the log. Only with the optional store `tree` | state (paused) |
| 8 | A guest can bring the program for outbound network into an endless loop | Read, right, with the source of rustls 0.23.49: after "close" `read_tls` returns 0 and takes nothing, and `guest_sent` goes on asking. **One guest stops outbound network for its whole tenant.** Outbound network is off by default. **Repaired** (on main by 28 December, read by the walls session): `feed()` in `crates/net/src/filter.rs` stops as soon as a round takes nothing, and the Kani proof `feeding_ends` shows that it asks at most once for each byte | host kernels, **first** |
| 9 | A copy with a full disk keeps the old number in `/dev/sysgenid` | Read, right: the error is thrown away. Breaks rule 2 for programs that rely on it | conformance, **first** |
| 10 | Our own marks in the address of a timeout are accepted from any call | Read, right; hits only the caller. Checks of the values are in train 4, the marks aren't | conformance |
| 11 | `mremap` can make a machine that can't be stored | Read, right: no check of the offset | conformance, **first** |
| 12 | `mmap` of a gifted file keeps old contents | **Wrong.** `true` means "take the gift back" (`before()`), so exactly these mappings end it. The line stays; a test for it may come with K3 | closed |

## The two old points it disputes

* **N3** (the watchdog hits a process number given out again): **not possible in the way described.** It needs a second turn with the same end as the first. But the watchdog acts only
  when that end has passed, and a new turn's end lies in the future, so `act()` refuses. Train 4 also replaces the numbers by descriptors (F1). Still right: the test uses one fixed number, and
  native plants a reused one.
* **K3** (old contents of files in a process): **right that our refutation didn't look at the place where gifts lie.** `prctl`, `unshare` and `seccomp` don't wipe them, and neither
  does a change of rights in a process that stays. What can be read is what the same process had opened before. Open again, engine, with a test that reads `GIFT_VA` itself.
  **Closed for good on 26 December:** gifts are removed, so there is no such place any more. `shared rights` in `tests/native` looks for a file in all shared pages after seven changes of rights; its control leaves one there.

## Two remarks on the summary

* That many repairs aren't on main is right, and the first list says so ("train 4"). Nothing of them counts as done before train 4 is on main.
* The checks for overflowing sums in release builds were taken back on purpose (66ea2877: every guest could end its tenant's kernel with one harmless sum). They come back when two rounds of random
  calls find nothing new.

## The rest

| Points | Owner |
|---|---|
| 13 to 17, E3, E4 | engine, after its part of "first" |
| 18, 19, 20, 22, 23, 921c4c9, 5dd1387, 48037f0 | install; what concerns storage goes to state when it works again |
| 10, 21, M1, K5, bbf5486, f16c7e3, the open kernel points of part C, uncounted memory (one list with K2) | conformance |
| S11, O7, I3 | host kernels, between two proofs |
| S1, S2, S3, S5 (what is left of them) | rare failures (paused); before anybody else than ourselves gets a public address |
| Low | whoever changes the file next |

# The report

### 1. Executive Summary & Architectural Delta (`46e2063` → `0da6699`)

- **Removed:** `crates/jit`, `crates/verify`, RISC-V decoder/interpreter/kernel (`cpu/src/{decode,exec,fp,interp,riscv}.rs`, `kernel/src/{riscv,run,slots}.rs`), and `--durability replay` (`9b19d98`, `2bbef81`). `mote` is now **amd64 Linux native-engine-only**.
- **Major additions:** Large on-disk images up to 32 GiB (`8f6e282`..`a3cc232`, 4 GiB default with `--multi`/`--demo`), `mote image load` (`oci/src/local.rs`, `88364ae`), `mem/src/raw.rs` (`43a1e3a`, `rep movsb`/`rep stosb` single-instruction copies for guest-writable `MAP_SHARED` memory), per-page cold loading (`539d484`..`3db49b9`), copy-secret reseeding via `kernel/src/openssl.rs` + `/dev/sysgenid` (`7e05872`..`32d47ca`), safe `/etc/mote` install (`b3460ee`), `mote check` (`7250a12`), whole-tree `rustfmt` (`96567b6`) + clippy (`b4ab5bd`).
- **Regression:** `431a27e` enabled release `overflow-checks` for `cpu`/`kernel`, and **`66ea287` reverted it** — arithmetic overflows wrap silently in release builds again.
- **Critical `outside-review.md` drift:** Most items marked "repaired and cleared; train 4" in outside-review.md (`S4`, `S6`–`S11`, `F1`–`F3`, `F5`, `O1`–`O6`, `D1`–`D2`, `N1`, `N3`, `E1`–`E4`, `K2`, `K4`, `K7` part 2) are **NOT merged onto `0da6699` yet**. Two of those statuses are also wrong on the merits:
  - **`N3`** (`Turn::act` watchdog PID race) is **still live** even with the `8636333c` design (native.rs).
  - **`K3`** (gift page wipe) was **wrongly refuted** (outside-review.md:78): the test checked CoW memory maps, not `GIFT_VA`.

---

### 2. Status of Prior Findings (`outside-review.md` & `46e2063..0da6699` Repairs)

#### A. Truly Fixed on `0da6699`
- **JIT / `verify` / RISC-V (`F4`):** Gone (`9b19d98`, `2bbef81`).
- **`I1` (`ExposedPorts`):** Merged ranges + `MAX_PORTS = 65536` (`oci/src/config.rs:118-142`). *(Low nit: `u16::from_str` accepts `+`/`00`; raw keys collected before dedup from up to 8 MiB JSON.)*
- **`I2` (redirected `401` Basic auth):** Strips auth & sets `left = true` across cross-origin redirects (`oci/src/http.rs:126-155, 214-217`, `registry.rs:198-209, 220-259`). *(Low nit: `parse_challenge` at `registry.rs:280-308` picks first scheme only.)*
- **`I4` (unpack time/work/name limits):** Added (`oci/src/unpack.rs:47, 101, 113-123, 139-142, 159, 316, 375`). *(Low nits: `pax` `path`/`linkpath` cap 1 MiB vs `MAX_NAME` 64 KiB at `tar.rs:351-352`; single `fill_buf()` at `decompress.rs:14` can misclassify gzip/zstd on short pipe read; 3 parallel zstd decoders × 128 MiB window = 384 MiB peak at `decompress.rs:7, 71`.)*
- **`K1` (`net.rs:1457` cmsg panic & datagram `EFAULT`):** Fixed (`net.rs:1369-1372, 1457`). *(`sendto` len `-1` still clamps via `Iov::one` to `MAX_RW` at `net.rs:1406`/`io.rs:80`.)*
- **`K6` (partial):** `shadow.sync()` failure releases child (`proc.rs:340-343`); `CLONE_PARENT` `exit_sig` masked (`proc.rs:255, 388`); `new_pid` bounded at 32768 (`kern.rs:486-506`) & `nspace::number` capped at 32000 (`nspace.rs:189`). *(Single-pidns `new_pid` still doesn't skip held pidfds.)*
- **`K7` part 1 (`MADV_*` calling `claim()`):** Fixed (`memsys.rs:403-404` covers `4 | 8..=11`); `pool_call` (`pool.h:14-38`) & `SeqCst` closing prevent double-alloc.
- **`N2` (`HELD` cleared on unwind):** `Smp::wreck` sets `HELD.set(0)`.
- **Syscall/zygote/misc:** Syscall nr truncation (`c96e8ef`/`fb99729`), zygote `wall()` + `calls.h` carry-checked BPF + `ancillary()` + `159afc1` + `867b8fe`, root caps drop (`0f3f9e8`, minor nit: checks `data[0]` effective `SETPCAP` instead of `data[1]` permitted), `/etc/mote` safe install (`b3460ee`), WAL segment deletion (`c0469e6`/`f9de542`), panic-while-storing (`b001ec2`), fork unreadable cold page (`fb751f9`), 1 timer/kind/cell (`13142fd`), ceiling/TTL/poisoned RwLocks (`75edd34`, missed `+ 1` at `tree.rs:583-584, 1017` and `net/src/audit.rs:84`), crashed-CPU limbo retention (`d2e9a0d`), chunked `Moved` (`1feec56`), `ahead.rs` skipping `seems_cold` (`22dda96`), `mem/src/raw.rs` (`43a1e3a`), `setgid` clear on `write` / `pdeath_sig` / `AT_SECURE` (`4c221d2`/`78d01bb`), `inotify` unlinked close (`kern.rs:406-418`), `net/src/sandbox.rs:139, 157-168` (`tgkill` self-only, `become_user`), `server/src/check.rs` (`7250a12`), deleted sessions `"template is missing"` (`keep.rs:494`).

#### B. Partial / Bypassable Fixes (Claimed Fixed, Gaps Remain)
| ID | Sev | Location | Gap |
|---|---|---|---|
| **N3** | **High** | native.rs:343-355, 389-394 | `look()` loads `p = r.pid.load(Acquire)` **outside** `r.act()`. If watchdog stalls between `:343` and `:346`, Turn 1 ends (`P1` recycled) and Turn 2 starts with equal `end`, `act()` CAS succeeds and `:350` calls `tgkill(P1 /*stale*/, T2 /*Turn 2*/, SIGURG)`. Test `the_watchdog_acts_only_while_the_turn_lasts` missed it (constant `pid: 1`, strictly increasing `end = i`). Fix: re-read/validate `pid`, `tid`, `fd` (or use `pidfd` + generation counter) **inside** `act()`. |
| **K3** | **Med** | gift.rs:175-186, native.rs:1848-1880 | outside-review.md:78 tested CoW maps, **not `GIFT_VA`**. `K::before()` wipes gifts only on `143..=152 \| 159 \| 91`, omitting `167` (`prctl`), `97` (`unshare`), `277` (`seccomp`); `Shadow::run_as` wipes gifts only when reusing an idle stub (`:1880`), not when `self.who` changes on an attached stub. Old gift bytes (≤64 KiB + `stat`) stay readable at `GIFT_VA + lane*GIFT_SIZE`. |
| **S1** | Med | front.rs:196-201 | `Front::tenant` checks only `HMAC(seal, t)` and `tenant_dir.is_dir()`, never active keys/session validity — revoked/logged-out cookie keeps routing until front restart (restarts worker, reads `/healthz`, mints `--demo` tokens). Also `api.rs:898` `comparison` exposes host `hostname()`. |
| **S2** | Med | `api.rs:621-623, 885-886, 979`, `hub.rs:441-458` | `/demo-token` has no rate limit (1 IP holds 85/256 keys = 1360 sessions; 3 IPs exhaust all). `hub.create()` clones template VM *before* checking `g.get(&name)` (CPU/RAM DoS bypassing 16-session cap). `ephemeral: true` and `playground()` skip `crowded()` (`playground` also skips `writable()`). |
| **S3** | Med | front.rs:207, `http.rs:196-197`, `api.rs:217-218` | `http::whole()` returns `true` for all `Framing::Chunked` and `Expect: 100-continue`, causing false `411 Length Required` on split-packet logins (and logins > 33 KiB `PEEK`). `Origin` check ignores scheme (`http://` vs `https://`). |
| **S5** | Med | `auth.rs:96-106, 119-123`, `serve.rs:303`, `hub.rs:630`, `front.rs:65, 149-158` | `Auth::reload()` checks `mtime` only (not `ino`); `auth.save()` runs without reloading/locking (can **un-revoke** CLI-revoked keys); `Keys::read()` doesn't verify `tenant` field (copied hash steals routing by `read_dir` order); 100 ms global scan throttle races under garbage-key floods; `Auth::load()` doesn't refresh `admin`/`hash`/`label`; deleted tenants linger until queried. |
| **S11** | Med | sandbox.rs:524-563 | `only_our_own` uses ABI 6 scopes, but `landlock` caps `all` at ABI 3 `(1<<15)-1` (omits ABI 4 net and ABI 5 `IOCTL_DEV`). On Linux `< 6.12`, `only_our_own()` returns `false` silently. |
| **O7** | Med | `outbound.rs:91-103`, `tmpl.rs:1022` | `/etc/mote/*` uses `vm::install()`, but `Access::furnish()` still uses `Input::Put`/`vm::put()` (follows symlinks/hardlinks, keeps owner/mode) for `/etc/resolv.conf` & `/etc/ssl/certs/mote.pem`, follows symlinks reading `ca-certificates.crt`, and ignores errors. `tune_postgres` also uses `vm::put()`. |
| **I3** | Med | `oci/src/http.rs:118, 177-197, 256-272`, `registry.rs:148`, `template/src/builder.rs:94` | `is_own()` binds `ip` directly without unwrapping `64:ff9b::/96`, `2002::/16`, ISATAP. `known` sets `unseen = true` for the *entire* `Http` client (redirects & `Bearer realm` bypass DNS-failure refusal without `MOTE_PROXY_GUARDS=1`). `builder.rs:94` doesn't wire `proxy_guards`. |
| **M1** | Med | `fs/src/codec.rs:388-402, 489-550`, `codec.rs`, `util.rs:58` | Decoder still misses sortedness on `m.seals` (`seal.rs:26, 83` binary search → silent seal bypass) and `inotify.watches` (`inotify.rs:52`); unvalidated `m.epolls` (`EpItem::file`/cycles), `m.shms` (`ino`/`ns`/`vma.shm`), `m.runq`/dup `p.threads`, `FileKind::Pidfd`/`IdMap`/`fs.refs`, `m.mntns` root membership; varint allows trailing bits `b > 1` on 10th byte; `stat.pages` vs `PageMap` count omitted (`fs.limits.bytes` bypass); no total cap on `meta`/`pages.0`. |
| **K5** | Med | `inotify.rs:153-154, 220, 229-230, 243-247` | `n.last += 1` wraps `u32`; `read_notes()` pops before `scatter()` (drops events on `EFAULT`); `note_gone()`/`sys_inotify_rm()` bump `ev.gen` even when `push()` drops on full queue. |
| **921c4c9** | Med | `keep.rs:159-165, 209`, `stored.rs:274`, `serve.rs:310-311` | Panic in `log_image()` aborts `Files::finish()` before saving remaining cells; `stored.rs:274` checks `icount` only (not `core.unmarked()`); `serve.rs` doesn't drain HTTP pool before `hub.shutdown()`. |
| **5dd1387` / `32d47ca`** | Med | `session.rs:155-157`, `tmpl.rs:973-976` | `Carried::postgres(by_image)` probes *every* listening TCP port when `PG_MAJOR` is in `env` (false 503 on sidecars; 100 ports hold a `sched` slot 100 s), misses Postgres on non-5432 without `PG_MAJOR`. `NODE_OPTIONS`/`BUN_OPTIONS` split on `' '` only. |
| **48037f0** | Med | `wal.rs:54-61, 322-329, 369-383, 444, 493-497` | Corrupt `wal-id` length silently replaced with random ID (disables hole detection); failed `sync_all`/`rename` of `wal-reserve` loses 4 MiB reserve (`:369` deletes `new-wal`); `append()` blocks indefinitely when `buf > 64 MiB`. |
| **E4** | Low-Med | `ahead.rs:90` | `write_ahead()` calls `mm.add_page(*i, f)` (unconditional `self.present += 1`) on CoW-shared pages and dup indices, skewing `PREPARE_MAX` (`smp.rs:1635`). |
| **bbf5486** | Low-Med | `io.rs:1082-1091`, `kern.rs:392-396` | `poll_file` returns `rgen=0, wgen=0` for `FileKind::Epoll` (breaks `EPOLLET` on outer epoll after first event); `drop_file` doesn't wake `EP_CHAN \| e`. |
| **f16c7e3** | Low-Med | `memsys.rs:757-789` | `sys_shmat` skips `self.may_map(len, false)` (bypasses `RLIMIT_AS`). |

#### C. Still Open on `0da6699` (Not Yet Merged from Train 4 or Still Unfixed)
- **Server (`S4`, `S6`–`S10`):** `front.rs:316-317, 330` grants `writable = &[&root]` to both `Role::Front` and `Role::Starter` (plus `exec=true` on `network` for `Starter`); `key.admin` unchecked on `/api/console/*` (`api.rs:903-966`); 300 ms login sleep (`api.rs:840`) + method-agnostic `CROWDED` exemption (`http.rs:570`); `--socket` umask, `/tmp` writable in Landlock (`serve.rs:229-230`), unbounded threads (`api.rs:1213, 1241`), no `guest_thread()`; no guest `listen()` cap, `/files` symlink escape out of `/work` (`vm.rs:192-215, 307-309`), `tmpl.rs:749-775` & `ephemeral()` skipping limits; `door.rs:71-78`, no `Secure` cookie, `keys.tmp` race (`wal.rs:105-118`), `Input::Network` (`vm.rs:263-266`).
- **Seccomp (`F1`, `F2`, `F3`, `F5`):** `SYS_prctl` unrestricted (`sandbox.rs:110`, can undo `PR_SET_DUMPABLE=0`), `SYS_tgkill(..., SIGURG)` unrestricted PID (`:243-247`), `pidfd_open`/`pidfd_send_signal` unrestricted on Linux `< 6.12` (`:183`), `socket`/`connect`/`bind`/`listen` unrestricted in `Front`/`Server` (`:96-99, 260-262`), `Maps::Files` `mmap(PROT_READ|PROT_EXEC)` from writable `cfg.data` (`:234-237`), `sched_getparam`/`sched_getscheduler` (`:120-121`), `shut_strays()` skips non-`S_IFREG`, zygote spawned before `serve::prepare()` (`main.rs:240, 273, 348`); broker falls back silently without Landlock incl. `EPERM`/`EACCES` (`net/src/process.rs:91-94`, `sandbox.rs:210-213`), file-backed `PROT_READ|PROT_EXEC` in writable `state` (`sandbox.rs:131-136`), `ca.key` mode unchecked (`ca.rs:46-47`), no `sessions` cap (`broker.rs:320-335`), `Rewind` bypasses audit rate limit (`broker.rs:313-317`), `dns.rs:95-102` packet checks (dead in prod).
- **Outbound / Net (`O1`–`O6`):** `O1` `Cut` lost when `Close` precedes failed gate + partial `Data` (`outbound.rs:303-309, 355-368, 510-515`); `O2` unbounded `Inner::queue` (`:277, 306, 311-314, 511`); `O3` global HOL blocking in `write()` (`:348-371`); `O4` unconfined/root launcher, no restart rate limit, non-1-byte trigger, stale `(cert, operator)` discarded on restart, `u.parse().unwrap_or(0)`, spawned before `shut_strays()` (`outbound.rs:164-200, 408-415`); `O5` `front::recv()` leaks extra `SCM_RIGHTS` fds & reads uninit bytes on 0-len `SCM_RIGHTS` (`front.rs:262-284`); `O6` chunked/compressed/base64/JSON/lowercase-`%xx` secret bypass (`net/src/http.rs:207, 257-269`, `secret.rs:117-156`), `set_buffer_limit(None)` + premature `Sent` during TLS handshake (`filter.rs:55, 61, 204`, `broker.rs:480-484, 537-543`), `permit_private` short-circuiting `own_addresses()` + missing IPv6 unwrap (`addr.rs:44-51, 101-108`), `X-HTTP-Method-Override`/`X-Original-URL`/`X-Rewrite-URL` forwarded (`http.rs:150-184`).
- **Storage (`D1`–`D3`):** `D1` `stored.rs:374-380` `BTreeSet` drops >100k → false `commit()==true`; `D2` `server/layout.rs:7-64, 83-102, 135, 164-173` omits `net/src/dns.rs` and `server/src/{outbound,tmpl,keep,stored,image,wal}.rs` (plus `;` bug, comments/raw strings/`b'"'`); `D3` `tree.rs:763-788` `insist()` infinite retry + unused `store` modules; `tree` stale read (`tree.rs:519-614, 642-714, 911-917`); `"ignoring checkpoint"` empty machine, missing WALs ignored, failed `newest()` silent rollback (`keep.rs:436, 466-469, 517-520`).
- **Engine / `mem` (`N1`, `N4`, `E3`, `K7` part 2):** `N1` `gift.h:29, 36, 38, 41` missing `VA_LIMIT` + `lseek` overflow (fairly C, though overwriting `k->in_pool` delivers `SIGSEGV` instead of `EFAULT`); `N4` `fd 3` `arena_fd` RW in workers (mitigated by `lock_guest()`); `E3` `slots_native.rs:31-42, 284, 300, 390, 397` `&mut Vec<Box<Cpu>>` aliasing UB + TLS `DEAD` leak; `K7` part 2 `follow.rs:88, 117` compares `f.index()` only, ignoring `W`/`X`.
- **Kernel (`K2`, `K4`, `K8`, `K9`, `amd64.rs`):**
  - `amd64.rs:491-499` `arch_prctl` lacks `< 1 << 47` check → non-canonical `#GP` in stub `wrfsbase`/`wrgsbase`.
  - `filter.rs:237` `TSYNC` returns internal `o`; `:240` uncounted BPF; `filter.rs:100-101` wrapping shifts (`LSH_X`/`RSH_X`).
  - `memsys.rs:438-454` `MADV_REMOVE` missing `drop_suid`/`code_changed`/`note(MODIFY)`; `memsys.rs:614, 659, 670, 672` `futex` `.max(1)` & `WAKE_OP` ordering; `net.rs:629-639` `bind < 1024`; `lib.rs:498-509` `boot_id` reused across clones; `amd64.rs:514-529` `utimes` missing `us` range / unchecked ptr math; `mount.rs:653-663, 694-713, 780` (`/proc/1`, `MS_REMOUNT|MS_BIND` ignoring closed-fd writable `mmap`, `dev` wrap); `tty.rs:522-527` (`TIOCGPTPEER` ignores `tty.dir`); `drop_suid` ordering (`io.rs:480, 787, 867`, `vfs.rs:1029, 1134`); `io.rs:704-714` `RLIMIT_FSIZE` bypass in `splice`/`sendfile`/`copy_file_range`; `dispatch.rs:55-56, 226-227, 332-333` (`ioprio`, `setfsuid`/`setfsgid`, `mlockall`).
  - **Uncounted `K2` memory still on `0da6699`:** `/proc` `FileKind::Text` (~32–96 GB), `AF_NETLINK` `rq_bytes` (~16 GiB), `AF_UNIX` DGRAM (~3.5 GB), `Proc::sem_undo` unpruned on `IPC_RMID`, `inotify` (~770 MB), `setgroups` (≤4 GB), `fds` (≤8 GB), `filters` (≤4 GB), timers/signals (≤768 MB each).

---

### 3. New Findings Introduced in `46e2063..0da6699`

*(None of these appear in `SECURITY_FINDINGS.md`, `KNOWN_ISSUES.md`, or `outside-review.md` unless noted.)*

#### High (12)
1. **Tenant-wide alarm thread death after one crashed VM** — `smp.rs:319-337`, `688-694`, `956-960` (`ring_alarms`, `Smp::wreck`, `Smp::alarm`).
   `wreck()` wakes waiters but leaves `self.lock` non-zero forever. Global `ring_alarms()` calls `s.alarm()` → `self.lock()` (not `host_lock()`) without `catch_unwind`; `lock_slow()` checks `wrecked` and unwinds right out of the tenant's sole alarm thread, killing alarms/rest timers for **every other machine in the tenant**.
   *Fix:* Check `self.wrecked` (or use a non-unwinding `try_alarm()`) and skip wrecked VMs in `ring_alarms()`, plus wrap `s.alarm()` in `catch_unwind`. *Test+control:* Crash one VM with a pending alarm, assert a sibling VM's timer still fires (control: remove `wrecked` check).

2. **Failed cold-page warm allocates real host RAM past `MOST`** — `cold.rs:97-115` (`warm`).
   When `full == true` (`resident() >= MOST`), line 113 still executes `to.fill(0)` on `frames().ptr(i)`, faulting in a real 4 KiB physical page in `memfd` while leaving `COLD` un-decremented. Every failed warm leaks real RAM past `MOST` and skews `resident()` downward.
   *Fix:* Do not fault/write `to` when `full == true` (leave the page sparse/cold, or return an explicit `Err` before dereferencing `frames().ptr(i)`). *Test+control:* Hit `MOST`, trigger N `warm()` calls, assert RSS stays bounded (control: keep `to.fill(0)`).

3. **Cold-page failure panics `Vm::apply` + 100% CPU spin across store threads** — `hub.rs:238`, `vm.rs:359-361`, `stored.rs:368-391`, `421-423`.
   `cold::MOST` sets `LOST` → `all_read()` panics in `Vm::apply`/`read_file`/`seal_template` (deletes session or 500s `hub.create()`). Meanwhile `Stored::write` requeues `without_room` cold-page failures directly into `g.ready.push_back(s)` with zero backoff, pinning all 4 store threads at 100% CPU forever.
   *Fix:* Return typed `Error` instead of panicking on `take_lost()`, and park/backoff unready jobs in `Stored::write` instead of tight-requeueing. *Test+control:* Inject unreadable cold page + verify store threads stay idle/fail cleanly with backoff.

4. **Large on-disk images skip CRC32C on every post-load cold read** — `image.rs:185-194` (`disk::Pages::read`), `240-274`.
   CRC32C is verified once at load time; subsequent cold faults do raw `read_exact_at(to, at)` with zero integrity check. Post-load bitrot or disk corruption is silently served as guest memory/code.
   *Fix:* Store per-page (or per-block) checksums at unpack/load and verify inside `Pages::read()`. *Test+control:* Flip 1 byte in a cold page after load, assert read returns `false` / fails loudly (control: raw `read_exact_at`).

5. **Failed `Hub::fork` commit leaves live host TCP ports bound** — `hub.rs:518-534`, `api.rs:594-595`.
   `start()` calls `core.sync_services()` (binding host TCP ports) and `c.tick()` *before* `commit(lsn)`. When `commit` fails, `hub.forget()` removes the cell from `cells` without unbinding `Net::listeners` or setting `core.deleted = true`.
   *Fix:* Bind listeners / tick only after `commit(lsn)` succeeds (or tear down `sync_services` + set `deleted = true` on rollback). *Test+control:* Fail `commit` on fork with exposed port, verify port is released (control: skip teardown).

6. **Crashed empty-history session resurrects on restart** — `session.rs:1791-1804` (`Core::crashed`), `keep.rs:124-129`.
   With empty `self.history`, `crashed()` sets `self.deleted = true` and calls `hub.forget(cell)` **without** logging `rec::DELETE`. `Files::erase()` then skips logging because `core.deleted` is already true — if unlink/crash intervenes (e.g. `chattr +i`), the deleted session comes back on restart.
   *Fix:* Emit `rec::DELETE` before setting `self.deleted = true` (or remove the `core.deleted` skip in `Files::erase()`). *Test+control:* Crash fresh session, prevent unlink, restart server, assert session stays gone.

7. **Full-disk deadlock inside `Tree::compact`** — `tree.rs:1054-1084`.
   Only the initial `rewrite` batch is checked against `self.log_size` (`:1054`); `pos + tee.len()` (`:1069-1075`) is unchecked, and `self.insist()` runs **while holding `self.lock()`** (`:1063, 1074, 1076`), deadlocking the entire `Tree` when disk fills.
   *Fix:* Check `pos + b.len() <= self.log_size` (or release lock / return `Err` instead of looping inside `self.lock()`). *Test+control:* Fill disk mid-compaction with concurrent `tee` writes; assert bounded failure and no deadlock.

8. **TLS `read_tls` `Ok(0)` infinite loop hangs tenant broker** — `net/src/filter.rs:186-194`, `218-224` (`Http::guest_sent`/`server_sent`).
   `while !data.is_empty()` ignores `Ok(0)` from `read_tls(&mut data)`. If `rustls` returns `Ok(0)` with remaining slice bytes, the single-threaded broker loop spins forever, halting all sessions of the tenant.
   *Fix:* Treat `Ok(0)` as EOF/break or `Err(Cut(...))`. *Test+control:* Feed input causing `read_tls` `Ok(0)` before slice exhaustion (e.g. close-notify/buffer cap) and assert prompt termination.

9. **`/dev/sysgenid` copy reseeding silently fails on `ENOSPC`** — `kernel/src/lib.rs:513-521` (`tell_of_copy`), `vfs.rs:141-144`, `fs/src/lib.rs:759-762`.
   `freeze_except()` deduplicates the zeroed `/dev/sysgenid` page into a hole; on `reseed()`, `tell_of_copy()` discards `let _ = self.fs.write_at(...)`. Under `ENOSPC`, the page stays `[0,0,0,0]` across copies, silently defeating AWS-LC/s2n clone reseeding.
   *Fix:* Propagate write failure from `reseed()`/`tell_of_copy()` (or pre-allocate/reserve the `/dev/sysgenid` page so it is never turned into a hole). *Test+control:* Fill guest fs, fork/reseed, assert copy fails loudly or updates `/dev/sysgenid`.

10. **In-band pointer tags accepted by all `rel_timeout` callers** — `time.rs:36-52` (`rel_timeout`).
    Checks `arch::MS` (`1<<63`) and `arch::TIMEVAL` (`1<<62`) for *every* caller (`futex`, `nanosleep`, `ppoll`, `epoll_pwait2`, etc.), not just amd64 `poll`/`select` — bogus high pointers behave as valid timeouts instead of `EFAULT`. `TIMEVAL` also skips `tv_sec < 0` / `tv_usec >= 1_000_000` validation.
    *Fix:* Split `ms_timeout`/`timeval_timeout` helpers for `poll`/`select` only; validate `tv_sec`/`tv_usec` per Linux. *Test+control:* Pass `1<<63` / `1<<62` to `nanosleep`/`futex`, compare errno with Linux (`EFAULT`).

11. **`sys_mremap` creates undecodable snapshots** — `memsys.rs:349, 367`.
    Computes `v.off + (oend - v.start)` / `v.off + (old - v.start)` without checking `off + nsz <= i64::MAX`, letting a guest create a VMA whose legitimate snapshot `mm.rs:500` permanently refuses to decode.
    *Fix:* Enforce `checked_add` and `<= i64::MAX as u64` (returning `EINVAL`/`EOVERFLOW`/`ENOMEM` matching Linux). *Test+control:* `mremap` a high-offset mapping, snapshot and decode it; assert rejection or valid round-trip.

12. **Inverted `mmap` predicate keeps stale gift on writable `MAP_SHARED` file** — `gift.rs:161` (`changes`).
    `222 => a[3] & 3 != 2 && a[3] & 0x20 == 0` returns `false` (retains the active gift) for `MAP_SHARED` (`a[3] & 3 == 1`) and `ty == 3` file mappings, letting a guest map a gifted file writable and keep reading stale gifted bytes.
    *Fix:* Return `true` (revoke gift) when `a[3] & 3 != 2 && a[3] & 0x20 == 0 && (a[2] & PROT_WRITE != 0)` (or unconditionally for any non-anonymous `MAP_SHARED` mapping — check `a[3] & 0x20 == 0 && a[3] & 3 != 2` inverted!). *Test+control:* Map gifted file `MAP_SHARED|PROT_WRITE`, write via mapping, read fd, assert new bytes match Linux (control: keep inverted arm).

#### Medium (11)
13. **`Host::start` fd-6 pid clobbering** (`cpu/src/native.rs:1066, 1128, 1130`): Overwrites `pid = who` per message without checking `pid == 0 || pid == who` (two senders sharing fd 6 can mix fds and recycle a live place).
14. **`MACHINES` counter wrap** (`cpu/src/native.rs:678-685`, `weigh.rs:50`): Concurrent `0→1`/`1→0` in `Used::count` can wrap `MACHINES` to `u64::MAX`, collapsing `weigh::part()` to `LITTLE` (1 MiB).
15. **`cold.rs` TOCTOU & `bits.rs` `live` spike** (`cold.rs:97, 110`, `bits.rs:244, 298`): Concurrent `warm()` calls race on `resident() >= MOST`; `trim()`/`shred()` temporarily inflate `b.live` by up to 4032 free frames (~16 MiB), causing spurious `MOST` kills; `ON_ITS_WAY` lacks a `Drop` guard.
16. **Non-`raw::copy` on guest-writable `ctl` pages** (`cpu/src/place.rs:55-62`, `native.rs:2059-2060, 2115`): `Pages::read`/`write` still uses `copy_nonoverlapping` instead of `mem::raw::copy`.
17. **`leave_pool()` partial-close on `ENOMEM`** (`kernel/src/pool.rs:40-48`): Clears `mm.pool = 0` and `offer_pool(0)` *before* `self.page(p, Access::Write)?`; `ENOMEM` leaves pool half-closed, breaking `munmap`/`prlimit`/`seccomp`.
18. **`same_state()` OOM & truncation of foreign files** (`hub.rs:238`, `image.rs:300-310, 336, 352`, `keep.rs:567`): Calls `ImageFile::load()` (OOMs on foreign >1–4 GiB files, opens RW and truncates trailing bytes despite `"Nothing was changed"`); `load_session` & `ImageFile::append` (`unsure`) load large checkpoints wholly in RAM.
19. **Failed template still served** (`tmpl.rs:315, 335-339, 413`): `save_catalog` failure stores `t: Some(t)` with `status: "failed"`, yet `Hub::template()` still serves it; `load_templates()` turns `Template::load` panics into `Ok(None)`.
20. **`mote image load` & cache safety** (`oci/src/local.rs:281-293, 352-363, 393-442, 469-488`, `cache.rs:109`): `stdin` skips `spill.begin()` (files pass `compressed=0`), `tar.header_bytes` unchecked; `open()` vs `remove()`/`load()` TOCTOU unlinks live blobs; `read_dir()` lacks symlink checks on `blobs/`/`blobs/{algo}` and opens without `O_NOFOLLOW`; `cache.rs:109` `tidy()` deletes live `.tmp-*` >600 s during 120-min 32 GiB pulls and uses predictable PID name without `create_new`/`0o600`.
21. **`CLONE_PIDFD` rollback leak** (`kernel/src/proc.rs:351-365`): If `number()` fails after `CLONE_PIDFD`, the new `Pidfd(tid)` leaks (later targeting an unrelated proc in single-pidns); `close_unborn()` runs even without `CLONE_NEWPID`.
22. **`template` unchecked `take_lost()` & headers** (`template/src/files.rs:245`, `store.rs:95, 220, 236`, `watch.rs:15`, `builder.rs:94`): Unchecked `take_lost()` hashes/stores zeroed pages; unchecked `Header` math at `store.rs:236` & `watch.rs:15`; unbounded recursion/count in `Files::add`/`walk`; `builder.rs:fetch` doesn't wire `proxy_guards`. **The unread pages are repaired, the rest is not:** step 2c of [simplify.md](simplify.md): a page that can't be read is a `Result`, and `take_lost` is gone.
23. **`fs` raw helpers ignore `cold::take_lost()`** (`fs/src/lib.rs:403-562, 912-927`): `read_raw`/`write_raw`/`clear()` don't check `cold::take_lost()`. **Repaired** with step 2c of [simplify.md](simplify.md): a page that can't be read is a `Result`, and `take_lost` is gone.

#### Low (selected concrete items)
- `cpu/stub/calls.h:37` checks `ARG(4,0)==3` without `ARG(4,1)==0`; `stub.c` `.data`/`.bss` RW above `VA_LIMIT` (safe today); `mem/src/bits.rs:182` unchecked `(w + n.div_ceil(512)*8)*64`, `search()` drops `some` at `free <= total/8`, `trim()` clears `bare` before `madvise`; `cpu/src/enter.rs:153, 163, 181` treats `EINTR` as fatal/dead; `weigh.rs:94-95` unchecked `+`; `native.rs:161` non-atomic `add`; `limbo.rs:25` bool (not refcounted); `smp.rs:1259` `_leaving` skips `unlock`/`wreck` on `resume_unwind`; `ahead.rs:177` assumes power-of-2 `n`; `place.rs:232` ignores second `wipe()` return; `native.rs:237` unchecked `cmsg_len - CMSG_LEN(0)`; `native.rs:2046-2047` no canonical check on `FS`/`GS`.
- `kernel/src/openssl.rs:23-41, 95` (`MOST=8` thrash on 9+ binaries calling `getpid()`, skips `DT_HASH`, substring `libcrypto`, exec-only text pages); `kernel/src/proc.rs:61-92` (`spawn_proc` error path leaks `mm`/files); `template/src/vm.rs:43` (`Log::contains` misses seam); `oci/src/config.rs:163` (`RTMIN+2147483647` `i32` overflow); `oci/src/local.rs:231-235, 352-363` (silent `local:<name>` overwrite, orphan blobs on `MAX_NAMES`, missing `blobs/` fsync); `server/src/check.rs:218-219` (`mmap == MAP_FAILED` unchecked); `server/src/net.rs:28-29, 287` (global `UNSENT` lets 1 slow client shrink others' `HIGH`); `server/src/outbound.rs:166` (`unwrap_or(0)` on direct `net-broker launch`); `server/src/api.rs:1232` (>8 MiB Unix socket line split); `net/src/broker.rs:277` (`End`+`Session` resets per-session byte counter).

---

### 4. Recommended Train Ordering

1. **Immediate hotfixes on `main`:** `smp.rs` `ring_alarms()`/`wrecked` check (#1), `cold.rs:113` skip `to.fill(0)` on `full` (#2), `gift.rs:161` inverted `mmap` predicate (#12), `lib.rs:518` `/dev/sysgenid` write error (#9), `time.rs:40-49` pointer-tag scoping (#10), `memsys.rs:349, 367` `i64::MAX` check (#11), `hub.rs:527` + `session.rs:1802` durability/port leaks (#5, #6), `net/src/filter.rs:186, 218` `Ok(0)` break (#8), `tree.rs:1063-1076` lock/size bound (#7), `image.rs:187` per-page CRC (#4), `stored.rs:388` backoff + `take_lost()` checks (#3, #22, #23), and re-enabling release `overflow-checks` (revert `66ea287` or document the measured perf reason).
2. **Land Train 4 + fix the two discrepancies before closing `outside-review.md`:** Reconcile outside-review.md with what is actually on `main`; fix **`N3`** (`pid`/`tid`/`fd` read inside `Turn::act()` or `pidfd`) and **`K3`** (`wipe_gifts()` on `prctl`/`unshare`/`seccomp` + `Shadow::run_as()` when `self.who` changes) with real `GIFT_VA` and PID-reuse controls.
3. **Close partial multi-tenant/auth/egress gaps alongside Train 4:** `S1` (check active key/login validity or session revocation table), `S2` (`/demo-token` rate limit, check `g.get(&name)` before cloning, enforce `crowded()`), `S3` (`http::whole()` chunked/`100-continue` + `Origin` scheme), `S5` (atomic reload/lock + `tenant` field check), `S11` (Landlock ABI 4–5 + explicit refusal or check on `< 6.12`), `O7` (`vm::install()` for `resolv.conf`/`mote.pem`/`tune_postgres`), `I3` (IPv6-embedded unwrap + per-URL `unseen`), `M1` (`m.seals`/`inotify.watches` sortedness, `stat.pages`, cross-table refs), `D1`–`D3`, `S4`/`S6`–`S10`, `F1`–`F5`, `O1`–`O6`.
4. **Remaining resource & kernel hardening:** `K2` uncounted `/proc`/`AF_NETLINK`/`AF_UNIX`/timers/signals/filters/`fds`, `arch_prctl` canonical check, `E3` aliasing UB, `K7` part 2 (`follow.rs`), `K4`/`K5`/`K8`/`K9`, and `oci/src/local.rs` symlink/`O_NOFOLLOW` hardening (#20).

---

### 5. Not Tested / Out of Scope
- Static read-only source review only: **no builds, tests, benchmarks, or fuzzers were run**.
- Out of scope: `crates/lab`, `bench/`, `sdk/`, `python/`, `mcp/`, `console/`.
- Re-verification of line ranges outside the directly inspected files (`smp.rs`, `cold.rs`, `native.rs`, `gift.rs`, `lib.rs`, `time.rs`, `memsys.rs`, `hub.rs`, `session.rs`, `image.rs`, `tree.rs`, `net/src/filter.rs`, `stored.rs`, `amd64.rs`, `front.rs`, `sandbox.rs`, `outbound.rs`, `kernel/src/filter.rs`, `outside-review.md`) came from the 4 parallel read-only audit passes in this session.
## State on main, from 28 December 2026

Rechecked on main 48dd3615 against the code; each line names the commit that closes a point and its test.

* **48037f0, `wal-id`:** a number of the wrong length was replaced by a new random one, so a damaged file was overwritten and holes went
  unnoticed from then on. Now it is refused at start and left as it is (`read_id` in `crates/storage/src/wal.rs`).
  `a_damaged_number_of_the_log_is_refused_and_left_alone` (server_store.rs, fakeserve) failed first: with 0 bytes the server started.
  A missing `wal-id` beside a log with marks or a second witness is refused the same way (`read`; found by review 3, its test
  `review3_a_missing_number_beside_a_log_is_refused`). The reserve that a segment took is set aside again when the segment can't be
  made (`new_segment`; `a_segment_that_fails_gives_the_reserve_back` failed first: it was gone). `append` above 64 MiB waits for the
  log, as it should: nothing may be acknowledged that isn't stored, and a stop ends the wait (`ending`).
* **921c4c9, the rest:** a request answered during a stop is covered by `commands_during_the_stop_are_kept_or_refused` and
  `what_is_said_during_the_stop_is_kept_too`, which pass. For `stored.rs`, which looks at the icount alone where the log looks at
  `unmarked()`, no input was found that loses something; not shown that there is none.
* **921c4c9, a save that fails at a stop:** `finish` saved the machines one after the other without a guard, and `log_image` panics
  when the disk fails, so the first failure cost every machine after it its last state, what their clients were told included. Now
  each machine's save is on its own (`alone` in `crates/base-server/src/keep.rs`, for both stores), and the machines go in the order
  they were made. `a_save_that_fails_at_the_stop_costs_nobody_else` (server_stops.rs, fakeserve, feature hostile: check.sh step
  controls) failed first: `b` lost what its client was told. Control: MOTE_SAVE_FAILS=a! without the guard. Still open from the same
  point: stored.rs compares only the icount, and the stop doesn't drain the HTTP pool.
* **N3, the watchdog's bell:** it was read before `act`, so after a turn with the same end it could ring the bell of the turn
  before, whose number may be another lane's by then (one process is one tenant, so at most a lane of the same tenant). Now it is
  read while the turn is held (`kick` in `crates/flurry/src/watchdog.rs`). `the_watchdog_rings_the_bell_of_the_turn_it_holds`
  (native.rs): no stale ring in 8 runs; its control, the bell read before as until now, rings stale ones.
* **Decided without a change** (28 December, walls session): the `Origin` of S3 compares no scheme without `--public-url`, but the
  cookie is `SameSite=Strict`, which browsers apply across schemes; the 411 for logins that come in chunks or with
  `100-continue` is a refusal, not a wrong answer; `builder.rs` of I3 is used by examples only, not by the product.
* **S5, the tenant field:** the front counted every good key in a tenant's file for that tenant, also one that names another, which
  the tenant's process skips (`Keys::load`): its owner's connections went to a process that could only say 401, by the order of
  the files. Now the front counts only the tenant's own (`Keys::look` in `crates/base-edge/src/front.rs`).
  `a_key_of_another_tenant_in_a_file_does_not_count` failed first. A process that lies about its name in its own file still wins
  by order; it would need the hash of another's key, which no tenant can read. The rest of S5 is repaired in the code: `Auth::reload`
  compares time, inode and length (`mark_of`), and `save` takes the lock and reads the file again (`Auth::change`).
  `a_revocation_beside_the_server_stays` (auth.rs) now shows it, with the old way of saving as its control. Still open: the
  throttle of the sweep.
