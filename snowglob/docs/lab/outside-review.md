# The outside review of 25 December 2026, point by point

An independent review read the main branch at 46e2063 (native engine merged, second train in). This is the list by which its points are worked off.
A point is closed only by a commit with a test that failed first, or by a reason with evidence why it's no fault. The owner writes the state here, in its
own lines; the first or second review looks at what touches a wall. "Read" means: the coordinating session found the reviewer's description
right in the code of train 3 (bfa9611a). That isn't a test. Everything else is the reviewer's statement and still has to be checked.

Order: **A** first (reachable by a stranger or a customer, or loses what was acknowledged), then **B**, then **C**.

A second review followed on the same day: [its list](outside-review-2.md). It reopens K3.

## Two points that are not as described

| Point | What we found |
|---|---|
| `stub/gift.h` writes to any address the guest names, rated high | The missing check is real. But guest code runs in the same process and can write to these pages directly, without `read`; the kernel treats them as hostile, and `tests/native/guest/evil.c` scribbles over them all the time. So it gains an attacker nothing. What's left: Linux answers EFAULT, we write. Rated C (N1) |
| `resume_unwind` leaves `HELD` counted up | `Smp::wreck()`, which runs on that path, sets it to 0. To be shown by a test all the same (N2) |

## Server: owner "rare failures"

| | Point | State |
|---|---|---|
| S1 A | The front believes the tenant name in an unsigned cookie: a stranger learns which tenants exist, starts their processes, reads their counters (`/api/console/stats` is open) and, with `--demo`, gets a demo key of any tenant | repaired in fe44070a, cleared (791b7b5d), on main (8092d712); before: tenants could be counted, no data of a tenant reached |
| S2 A | Demo keys: other visitors' or a customer's `demo-*` sessions, `ephemeral` with private templates, no limit on how often a key is asked for | repaired in 04c3c5ed, cleared (791b7b5d), on main (8092d712) |
| S3 A | Front and server read `Authorization` and `Cookie` differently when they come twice; the login key is searched for in the raw body | repaired in f6470289, cleared (791b7b5d), on main (8092d712) |
| S4 B | The front may write below the whole root by Landlock; the starter writes and executes below `--network` | repaired: the front writes nothing, reads only below `tenants` and reaches no address (from Linux 6.7); the starter runs only our program and the loader of the C library. `the_front_and_the_starter_may_do_only_their_work` failed first in 7 lines. Left: a front that was taken over can read every tenant's directory, since Landlock knows no rule for all `keys.json`; the cure would be to let the starter look up keys. In 70749064, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |
| S5 B | Revoked keys stay in the front's table (the tenant's process still refuses them) | repaired in acc8f8f9, cleared (791b7b5d), on main (8092d712) |
| S6 B | `key.admin` isn't asked for on the console's calls; decide which calls need it, or drop the field | repaired: making and revoking keys takes the admin token, else 403; all else is what a key may do under `/v1` too. A key that was lost could make another that outlived its revocation. `mote keys admin LABEL` makes a token. `a_key_makes_no_keys` failed first. In 52b98305, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |
| S7 B | A wrong login sleeps 300 ms on a thread and is exempt from the limit for crowds | repaired: no sleep. A key has 192 random bits, so a pause protects nothing. Still exempt, so that a person gets in during a rush, but a refusal costs only the look at a hash. `wrong_sign_ins_hold_up_nobody` failed first: 400 clients with wrong keys, and 118 of 128 requests with a good key got no answer or 503. In 591a4b1b, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |
| S8 B | `--socket`: rights by umask, threads without limit, no `guest_thread()` | repaired: the filter by d68a6ff9, taken over here. The socket is for the server's user only (0600, whatever the umask), and it replaces only a socket that is left, no other file. At most 128 clients, 64 requests of one at a time and 8 interrupts more, 1024 of all; more is refused with the reason. A line over 8 MiB ends the connection: its rest was taken for the next request. `the_socket_is_for_its_owner_and_has_limits` failed first (0777; then 1999 threads for one client). Not tested: 1024 of all. In c5b04595, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |
| S9 B | Limits that some ways go around: ports a guest listens on, `/files` through links out of `/work`, build and pull without `tenant_kib` and `max_entries`, `ephemeral()` without `no_room()` | repaired. Ports: 64 of a session, a quarter of the descriptors for all (`one_guest_does_not_take_all_ports`: 150 before). Links out of /work: 400 for reading and writing (`files_do_not_follow_links_out_of_work`: a file outside was readable before). At the limit nothing is made by any way (`a_full_tenant_makes_nothing_more`: `ephemeral`, templates, the playground and uploads went through before); a pull gets what is left of the limit and 500,000 entries. **Worse, found on the way:** what describes files was not counted, 37 MiB more with each command (`what_describes_the_files_of_a_guest_counts_too`: 1005 MiB at a limit of 700); and at the limit the server ended whoever needed a page next, so one guest could end its neighbours (`old_contents_of_files_count_too`: a harmless `cat` got 137). Now the session that holds the most gives back. Not tested: a pull that meets the limit. In 61fd4e17, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |
| S10 C | One address for all behind a proxy (`door.rs`), cookies without `Secure`, `keys.tmp` and its lock, `Input::Network` takes 2 for "no" | the key file is repaired: one door, `Auth::change`, locks it, reads it, changes that and writes it; `nobody_undoes_what_another_did_to_the_keys` failed first (keys gone, `keys.tmp` missing, 507). `mote keys` run by root goes on as the owner of the directory (`keys_made_by_root_belong_to_the_server`). Each of these failed first: `--proxy ADDR,...` says whose `X-Forwarded-For` counts for demo tokens (`visitors_behind_a_proxy_count_one_by_one`: the next visitor got 0 after 85); the cookie is `Secure` when the browser came over https (`the_cookie_is_secure_over_https`); a flag that is neither 0 nor 1 and a number that is too large for its place are damage, in the log and in checkpoints (`an_input_is_right_or_refused`: seven were taken for something else, user 2^32 for root). `door.rs` stays as it is, no fault: it counts connections that have not sent anything yet, so there is no word of a proxy to go by; the proxy limits those itself. HTTP_API.md says so. In 1a1f386b, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |
| S11 B | Landlock of the server stops at ABI 3 | version 4 (addresses) is used for the front now, see S4; a server needs any port for services and images. 5 (devices) would add nothing: no device but `/dev/null` can be opened at all. 6 (signals, sockets without a file) was used already, by `only_our_own`. 7 only changes what is logged. In 70749064, cleared (first review, 233d8bcd); on main since 1c3ddfb0 |

## The filters of the server: owner "host kernels"

| | Point | State |
|---|---|---|
| F1 A | `pidfd_open`, `pidfd_send_signal` without a look at the target, `tgkill` with SIGURG to anybody: processes of the same user are other tenants' kernels | repaired in f6d61b63, attacked and found sound (security, 25 December, Linux 6.18). The rest is closed in 825bd435: `sched_getaffinity`, `sched_getscheduler` and the clock of another process' CPU time. Joined with main as 76094422. **Cleared after the join** (security), on main since 1c3ddfb0 |
| F2 B | The server's own list: `prctl`, `socket`, `connect`, `prlimit64`, `clone` too wide | repaired in 0341b88b (the front makes no sockets, no server maps executable memory, `membarrier` is gone); joined with main as 76094422. **Cleared** (security), on main since 1c3ddfb0 |
| F3 B | The native engine's zygote starts before the server confines itself, and inherits more than it needs | repaired in 93af41b8 (the parent of the confined processes has a filter of its own; no cost beyond the noise); joined with main as 76094422. **Cleared** (security), on main since 1c3ddfb0 |
| F4 B | Threads that run guests may write to the code memory's descriptor | gone with the JIT (67e191e2) |
| F5 B | The broker: `tgkill` without limits, executable `mmap`, goes on silently without Landlock | repaired in 92274bd4 (no mapped code, no descriptor of its peer, no start without Landlock unless `--allow-no-landlock`); joined with main as 76094422. **Cleared** (security), on main since 1c3ddfb0 |

## Outbound network: owner "install"

| | Point | State |
|---|---|---|
| O1 A | A connection stays open when `Close` was queued before a state that could then not be stored: `cut` no longer finds it | repaired and cleared at 51865792 (security, by reading and running), merged together with the shares of the disk; what that join changed by hand was not |
| O2 A | The queue to the broker grows without limit through `taken()` and `put()` | repaired and cleared at 51865792 (security, by reading and running), merged together with the shares of the disk; what that join changed by hand was not |
| O3 B | One thread waits for the disk on behalf of all of a customer's sessions, `Cut` and `End` included | repaired and cleared at 51865792 (security, by reading and running), merged together with the shares of the disk; what that join changed by hand was not |
| O4 B | The launcher: starts before the server is confined, no filter, no limit on restarts, ends at an unexpected message; after a restart of the broker the new certificate and rules are thrown away | repaired in 7d9e7020; attacked again at 51865792, holds |
| O5 C | `front::recv` closes only the first of several descriptors | repaired and cleared at 51865792 (security, by reading and running), merged together with the shares of the disk; what that join changed by hand was not |
| O6 A | Secrets in answers get past the filter in chunks, compressed or with lower-case percent signs; TLS buffers without limit; `permit_private` also allows the host's own addresses | repaired and cleared at 51865792 (security, by reading and running), merged together with the shares of the disk; what that join changed by hand was not; a server that works with the guest can still pass a key on, see NETWORK.md |
| O7 C | `resolv.conf` and the certificate are written through the guest's links (inside the guest's files) | repaired in 7d9e7020; attacked again at 51865792, holds |

## Images (`oci`): owner "sweep"

| | Point | State |
|---|---|---|
| I1 A | `ExposedPorts` with many ranges fills the memory | repaired and cleared (sweep 55e3d3e9, review 8a6840fb), on main (8092d712) |
| I2 A | A 401 after a redirect: the password goes to whoever the other host names | repaired and cleared, as I1 |
| I3 A | Addresses not refused: 168.63.129.16, the host's own; a name the proxy can't look up isn't checked | repaired and cleared, as I1; behind a proxy that looks names up itself, a name we can't look up is refused unless `MOTE_PROXY_GUARDS=1` says that the proxy refuses private addresses |
| I4 B | No time limit for unpacking | repaired and cleared (5d6e05b2, review d04be342); names are counted too (55e28cab, cleared, item 41); on main with 67e191e2 |

## Storage: owner "state"

| | Point | State |
|---|---|---|
| D1 A | The list of lost states forgets the oldest after 100,000: then `commit()` can say yes to one that was never stored | shown on the real API and repaired on its work branch: stretches of positions, and beyond the limit the two oldest become one, so an old position may count as not stored though it is, never the other way round (`a_state_that_was_never_stored_is_not_forgotten`, `a_lost_position_is_never_forgotten`). Attacked by the second review (item 46): holds, but a position added twice would have cut its stretch short, which nobody does; now that is a union all the same. Who can be told so wrongly: requests of the same tenant that wait just then, 1% at a limit of one stretch and none of 2,400 from two on (`neighbours_of_lost_states_lose_nothing`) |
| D2 A | `MOTE_STATE_ID` doesn't cover `outbound.rs` and `dns.rs`: a changed format would be misread instead of refused | shown and repaired on its work branch: also `tmpl.rs`, the heads of files and the records of the log were missing; now every writer counts without a list (`tests/layout.rs`). With names stored another way in `dns.rs` a server of before started on the old directory, one with the repair refuses it and changes no file, in both stores; attacked by the second review (item 46), which found the store's own files left out: `tree.rs` counts now too, for the others `crates/store/tests/format.rs` watches the version numbers. Two gaps of our own found with it: a writer with an array in its signature and constants that are texts were cut short in the list |
| D3 B | `Tree::insist()` tries for ever; unused modules in `crates/store` | open |

## Our kernel: owner "conformance"

| | Point | State |
|---|---|---|
| K1 A | A control message shorter than 4 bytes ends all machines of the customer | repaired in 53798add, on main |
| K2 A | Memory not counted: inotify (about 570 MiB), filter programs, `/proc/self/smaps`; `mremap` skips the machine's limit | repaired in ef602fe7 on its work branch (main d7abbcfe and images' df052f0d joined): signals, timers, filters, watches of files, and the text of `/proc` files held open are counted (up to 20 GB by calculation before). Found on the way: filters shared by threads came back once per thread when a stored machine was loaded. Left uncounted on purpose: open files, locks and semaphores (about 2 MB at most), processes and threads (57 and 12 KB each, bounded by their number). **Cleared** (security): nothing crosses to another machine, copy or tenant; on main since 1c3ddfb0. What stays, for train 5: a machine can cost its limit plus a quarter (four shares of 1/16), and the tables of processes and open files are in neither the machine's limit nor `--tenant-mib`, only bounded by number |
| K3 B | Gifts aren't taken back at `prctl` (capabilities, no_new_privs) and `unshare`, nor when a process changes its user | **open again**: the run looked at mappings, not at the place where gifts lie ([second review](outside-review-2.md)). Earlier: refuted by running on f9de542c: 0 of 200 maps kept a write (142 of 200 with the protection taken out) |
| K4 B | seccomp: `TSYNC` answers with an inner thread number, shifts by 32 and more, strict mode knows only amd64 numbers | confirmed: in a nested pid namespace the number is the internal one (4, Linux 2); patch k4-tsync-tid, not reviewed; shifts and strict mode: see its write-up, not settled here |
| K5 B | inotify: number overflows, events lost at EFAULT | confirmed: closing an unlinked open file is not reported to a watch on its directory; no repair yet; overflow and EFAULT: see the write-up, not settled here |
| K6 A | `clone`: failed `sync()` leaks memory, failed `CLONE_PIDFD` leaves the child running; `new_pid` without end; `alarm` overflows | `clone` repaired and cleared (f0df06e, review 553ce6cf), it could also hang all machines of the customer; on main (8092d712); `alarm` is the same as on Linux (conformance, 48eaa98c) |
| K7 B | `MADV_DONTNEED`, `FREE`, `REMOVE` without `claim()`; protection bits not compared in `follow.rs` | the first is real, shown by the proofs: the page of books of small areas is wiped and memory given out twice (138 of 200), inside of one program, see KNOWN_ISSUES.md; repaired in fd5c4a0b, cleared (item 39), on main with 67e191e2; protection in `follow.rs` is open (ef8fd071, not attacked) |
| K8 C | `futex` wake 0, ports below 1024, `boot_id` in copies, `ioprio`, `mlockall`, `utimes` with too many microseconds | `mlockall(0)` confirmed (0, Linux EINVAL), patch not reviewed (48eaa98c); `ioprio` and `boot_id` in copies not run; ports and `setfsuid` are decisions, see architecture.md |
| K9 C | Set-id bits dropped by refused calls; mounts on `/proc/1`; read-only remount with mappings left; `dev` after 2^32 mounts; `TIOCGPTPEER` with a private devpts | open |

## Damaged stored machines: owner "parallel"

| | Point | State |
|---|---|---|
| M1 A | The decoder: `PidFile` and `TaskFile` past the end, `off + len`, pages above the limit, `mm.pool`, `next_pid` 0, references between tables | repaired in d1b3b03 and 8a26a99, cleared (review 2d40e00a), on main with 67e191e2 |

## Native engine and memory: owners "engine" (N) and "faults" (E)

| | Point | State |
|---|---|---|
| N1 C | `gift.h`: EFAULT above the guest's addresses; `lseek` overflow | repaired: EFAULT and EINVAL as on Linux. **Cleared** (4f50cb88, item 42, second review); again after the join with main, 1a352a13 (item 47). On main since 1c3ddfb0 |
| N2 C | `HELD` after `resume_unwind` | the clearing was there already; a test guards it now and fails without it. **Cleared** (1907b01b, item 43, second review); again after the join with main, 1a352a13 (item 47). On main since 1c3ddfb0 |
| N3 A | The watchdog holds process numbers without knowing whether they still mean the same process: a signal could go to another | repaired on its work branch with test and control. **Cleared** (8636333c, item 44, second review); again after the join with main, 1a352a13 (item 47). In train 4 F1 takes its place: the watchdog names no process any more; the review of train 4 plants the reused number again |
| N4 B | The memory's descriptor stays open for writing in the workers (their filter allows no call that uses it?) | refuted by running (item 35): no call of a guest reaches the descriptor. **Cleared** (4f50cb88, item 42, second review); again after the join with main, 1a352a13 (item 47). On main since 1c3ddfb0 |
| N5 C | `arch_prctl` with an address that isn't one ends the guest's process instead of EPERM; checks at the zygote's start (parent death, same sender) | repaired: EPERM as on Linux, both checks at the start. **Cleared** (4f50cb88, item 42, second review); again after the join with main, 1a352a13 (item 47). On main since 1c3ddfb0 |
| E1 A | `Slab::alloc_extent` hands out frames 0 and 1 of an empty arena and counts twice | repaired in f675053e..8fee6883 (a full arena also ended the customer's other machines), cleared (second review, item 36), on main since 1c3ddfb0 |
| E2 B | Frames in limbo are lost when a machine crashes; a crashed reader of cold pages blocks a part of all | repaired in the same line, cleared; a read that hangs still holds a 64th of all frames |
| E3 B | References to memory that others write at the same time (undefined for the compiler), slots across threads | repaired in the same line, cleared; the engine's control pages not looked at |
| E4 C | `ahead.rs`: underflow, pages counted twice | only from a damaged stored machine; repaired in the same line, cleared |

## JIT, its checker and the interpreter

All points about `crates/verify`, `crates/jit` and `cpu/src/{interp,exec,regs}.rs` fall with their removal ([removal](removal.md)).
They are gone from the main branch since 67e191e2 (25 December 2026).
"parallel" checks that nothing on the list lives on in code that stays.
