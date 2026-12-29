# B. How virtual machine monitors and their tools secure themselves

State: 2026-12-24. [V] = I read it in the opened source. [I] = my own inference.
Nothing was built or run; all commits were read in shallow clones.
"The wrap-around" below means our test fault: `fp + len <= SIZE` on a guest-written word, wrapping in the release build.

**How to read sources.** `path:line` refers to the commit in this table. Commits named alone (such as `ecf06ae3`) are in the same repository.
GitHub web pages, the GHSA advisory pages among them, were **not reachable** from here; GHSA numbers come from CVE records, bulletins or commits. Bulletins named in the CVE records for Firecracker 2026: 2026-003-AWS, 2026-015-AWS, 2026-169-AWS. CVE records were opened at `https://cveawg.mitre.org/api/cve/<CVE id>`.

| Project | Repository | Commit read | Licence |
|---|---|---|---|
| Firecracker | github.com/firecracker-microvm/firecracker | 4c4355622379 | Apache-2.0 |
| Cloud Hypervisor | github.com/cloud-hypervisor/cloud-hypervisor | bca5d2d09529 | Apache-2.0, parts BSD-3-Clause |
| crosvm | chromium.googlesource.com/crosvm/crosvm | e300759657bc | BSD-3-Clause |
| minijail | ChromiumOS minijail | c73cf479df97 | BSD (Google) |
| vm-memory | github.com/rust-vmm/vm-memory | 4837300812be | Apache-2.0 OR BSD-3-Clause |
| vm-virtio | github.com/rust-vmm/vm-virtio | 87bf42473654 | per crate: Apache-2.0 / BSD-3-Clause / MIT |
| Hyperlight | github.com/hyperlight-dev/hyperlight | 2539cbd54f9c | Apache-2.0 |
| libkrun | github.com/containers/libkrun | 04d1f05277f7 | Apache-2.0 |
| Kani | github.com/model-checking/kani | 2f2239a06fd4 | MIT OR Apache-2.0 |
| RustSec database | github.com/rustsec/advisory-db | bc59f0e1a3b4 | not checked |

---

## 0. The wrap-around: published twins, and what catches it

This fault is common, and it was found in four of these projects in 2026. [V]

| Where | Fault | Fix |
|---|---|---|
| **Hyperlight 6d5d7637** (2026-02-26) | Macro `bounds_check!` had `if $offset + $size > $mem_size`. The commit says: "The bounds check silently wraps on usize overflow in release builds, bypassing the check entirely". Same fault as ours. Stated as not exploitable at the time. | `if $offset.checked_add($size).is_none_or(\|end\| end > $mem_size)`, `src/hyperlight_host/src/mem/shared_mem.rs:142`, with a test using `usize::MAX` |
| **Firecracker ecf06ae3** (2026-11-02) | An assert `offset + len <= region.size()` "could be bypassed by a wrapping `len`" | `strict_add` (always panics on overflow) |
| **Firecracker b2e86a32** (committed 2026-11-06) | `toc.offset + toc.size`, u64 written by the hypervisor, "could wrap usize and bypass the INFO_PAGE_SIZE bounds guard" | `checked_add` |
| **libkrun aae0d145** (2026-12-03) | `sector * 512`: "a release build wraps: a write to sector 2^55 lands on sector 0 and returns VIRTIO_BLK_S_OK". The read path already had the check. | `checked_mul` in write, discard and write-zeroes |
| **crosvm 48454b2d, ab72ab93, 3d0f624e** (2026) | base + size of the last region; end of a scatter-gather entry; u16 multiplication in the xHCI event ring | checked arithmetic |

Two repairs that look right and are not:
- `saturating_sub`: Firecracker c298cedc (2026-11-02) had to replace it, because it accepted `count == 0` with an offset out of range. [V]
- Subtraction without bounding the length first. minijail 2b1e108 (2026-12-03) does it in the right order: bound `len`, then `comp_len >= SIZE - 1 - len`. [V]

**Why 5 million fuzz rounds miss it** [I]: with a uniformly random u64 word and `len` = 4096, one round hits the wrapping window with probability 4096/2^64. For 5 million rounds together that is about 1 in 10^9. The fuzzer must be given boundary values, or must be guided to them. And without overflow checks the wrapped case is silent unless something notices the bad access.

| Practice | Catches ours? | Cost, and whose figure |
|---|---|---|
| Kani harness over all u64 values of the check | Yes, certainly, if it calls the real function | Firecracker's documented example of an overflow: found in 0.21 s (`docs/formal-verification.md:108-112`). Its whole suite: 27 harnesses, about 15 minutes (Kani blog, 2023) |
| `overflow-checks = true` in release | Turns it into an abort: a guest can stop its own kernel, but not read outside | see section 8.2 |
| Same flag only in fuzz and test builds | Only if the fuzzer reaches the value | none at run time |
| `checked_add` in one shared function | Yes, where the function is used | no published figure found; normally one predictable branch [I] |
| Address type without `+`, range type with a checking constructor | Yes: the wrong line does not compile | none at run time by design [I] |
| clippy `arithmetic_side_effects` | Yes: reports the plain `+` | developer time; the lint is off by default (section 8.3) |
| Unit test with `u64::MAX`, `MAX - len + 1`, 0, SIZE, SIZE + 1 | Yes | minutes |

---

## 1. Firecracker

### 1.1 Threat model
- "all vCPU threads are considered to be running malicious code as soon as they have been started; these malicious threads need to be contained" [V] `docs/design.md:91-93`
- Nested trust zones, from the vCPU threads (least trusted) to the host. "The host, the API client and the snapshot files a microVM is restored from are trusted" [V] `docs/design.md:105`. So a hostile snapshot file is out of scope there.
- One process per microVM; production advice assumes each process serves one tenant. [V] `docs/prod-host-setup.md:376-389`

### 1.2 Practices
1. **Small device model.** virtio net, block, vsock and a few more, a serial port, and a keyboard controller only for reset. Token-bucket limits on block and network. [V] `docs/design.md`
2. **One seccomp filter per kind of thread.** Allow-list with argument conditions, default action trap (SIGSYS). Loaded in the API thread before the HTTP server starts, and in VMM and vCPU threads right before guest code. Written as JSON in `resources/seccomp/`, compiled at build time and embedded. Counted for x86_64: vmm 117 rules / 60 system calls, api 38/33, vcpu 58/29, block worker 40/38. Debug builds install no default filter. [V]
   - 32-bit (`dword`) conditions allow only `eq` and `masked_eq`; others are rejected at compile time. [V]
3. **The filters themselves are tested.** `tests/integration_tests/security/test_seccomp_validate.py` calls every rule with allowed arguments, and again with a changed argument, which must die with exit code 159 = 128 + SIGSYS (line 83-85). `tests/integration_tests/build/test_seccomp_no_redundant_rules.py` compares the rules with the system calls found in the release binary and fails if a rule isn't needed. [V]
4. **Jailer.** Closes all descriptors but 0-2, clears the environment, sets cgroups and limits (`no-file` 2048, `docs/jailer.md:131`), new mount namespace + pivot_root + chroot, optional network and pid namespace, drops uid/gid, then exec. It **copies** the binary into each jail, so that instances don't share its memory. A separate uid/gid per VM is recommended. [V]
   - Their documents disagree about the default: `prod-host-setup.md:158-160` says 4096. [V]
5. **Host advice.** SMT off where tenants are separated (`prod-host-setup.md:404-410`), KSM off, swap off or encrypted (:351-362), memory with Rowhammer protection, current microcode, serial output bounded. [V] Cost given by them: noisy tap logging to the host console raised snapshot restore from 3 ms to 8.5 ms on aarch64 (:69). [V]
6. **Kani on every pull request.** Harnesses for the virtio queue, iovec, rate limiter, ethernet frames and guest memory. `tests/integration_tests/test_kani.py:39`: `-Z stubbing -Z function-contracts`, 40 minutes per harness, 3600 s in total. **Lines 45-55: the test fails if a `kani::cover!` is not satisfied**, since Kani itself doesn't. This is their control against a proof that proves nothing. [V]
   - What it gave them: 5 bugs in the rate limiter (one let a guest exceed its bandwidth by up to 0.01 %), and a guest-triggered crash from a queue placed over the MMIO gap. [V] https://model-checking.github.io/kani-verifier-blog/2023/08/31/using-kani-to-validate-security-boundaries-in-aws-firecracker.html
7. **Lints** (`Cargo.toml:18-32`): `undocumented_unsafe_blocks`, `cast_possible_truncation`, `cast_possible_wrap`, `cast_sign_loss`, `ptr_as_ptr` and others, as warnings. [V]
8. **No `overflow-checks` in release.** Not in the current Cargo.toml, not in about 3000 commits of history, nor in v0.10.0, v0.25.0, v1.0.0, v1.7.0. The release profile has `panic = "abort"` and LTO. [V] The assumption that Firecracker ships with overflow checks is **wrong**.
9. **Range types with private fields.** `BusRange::new(base, len)` rejects `len == 0`, uses `base.checked_add(len - 1)`, and stores an inclusive end, so a range that ends at 2^64 - 1 can be expressed. `src/vmm/src/vstate/bus.rs:49-67`, from e12171e9 (2026-03-25). [V]
10. **Fuzzing support.** A `fuzzing` feature makes sequence numbers predictable; release + fuzzing is a `compile_error!` (`src/firecracker/src/main.rs:5`). I saw no fuzz targets in the repository. [V]
11. **Snapshots and random numbers.**
    - "we consider resuming execution from the same state more than once insecure" without a mechanism for uniqueness. `docs/snapshotting/snapshot-support.md:637` [V]
    - The CRC in the state file only guards against accidents; authentication is left to the user. [V]
    - VMGenID: a new 16-byte id and a notification at resume let Linux 5.18+ (ACPI) reseed. There is still **a race window** between resuming vCPUs and reseeding. `docs/snapshotting/random-for-clones.md:129` [V]
    - Also to handle: delete `/var/lib/systemd/random-seed`; `boot_id` is the same in all clones (:148-160); tokens and buffered random numbers in user programs stay duplicated. [V]

### 1.3 What went wrong
| Id, date | Root cause and fix | Class |
|---|---|---|
| **CVE-2019-18960**, 2019-12-11 (0.18.0, 0.19.0) | vsock checked that the *end* address of a buffer lies in *some* memory region, not that the whole buffer lies in *one*; and translating an address checked 1 byte. Fix 019e7f69: `checked_range_offset`, a size parameter for the translation. | bounds |
| **CVE-2026-1386**, 2026-01-23 (up to 1.13.1, 1.14.0) | The jailer, as root, copied its binary into a directory somebody else may have prepared, and followed a symlink there: any host file could be overwritten. Fix 39c070a2: `O_NOFOLLOW`, refuse files with more than one hard link, `fchown` on the descriptor, tests for symlinks and hard links. | privileged set-up |
| **CVE-2026-5747**, 2026-04-07 (1.13.0-1.14.3, 1.15.0) | The PCI transport let a guest change queue size and addresses **after activation**, i.e. after they were checked: write outside bounds. **The older MMIO transport had the guard; the new second path did not.** Fix ee7b4641 (fields writable only in one state), 3e385b8a (state machine), tests a1b9ec59, 8b52c8c1. Reported by Anthropic. | value changed after check |
| **CVE-2026-122192**, 2026-11-04 (0.23.0-1.16.1) | Discarding guest memory used `mmap(MAP_FIXED)`. If that fails, the old mapping is already gone. The error was only logged; later something of Firecracker's own could be mapped there, and the guest could read and change it. Fix dcf29cf2: check alignment first, then **panic** on failure, as "the failure is not recoverable". Reported by Coinspect. | ignored error, stale mapping |
| **CVE-2020-27174**, 2020 | The serial console's buffer grew without limit when data was sent to standard input. | resources |

Also useful, without CVE [V]: checked sums of region sizes from snapshots (2167247b); entropy requests capped at 64 KiB (8a00171b).

### 1.4 Questions for a design like ours
1. (18960) Does each check prove that the *whole range* lies in *one* mapping, or only that start or end lies in some mapping?
2. (5747) After a control page or gift was checked, which writes can still change it? Who re-reads it? Does every second path (new engine, new notification mechanism, restored machine) have the guards of the first?
3. (122192) For each `mmap(MAP_FIXED)`, `madvise`, `fallocate(PUNCH_HOLE)`: what is mapped there if it fails? Do we stop the machine? Do we ever hand out a frame whose wipe wasn't confirmed?
4. (1386) Does privileged or host-side code open a path in a directory that a less trusted party can write?
5. (27174) Which buffer grows because one side writes faster than the other reads?
6. (clones) Is fresh randomness in place **before** the first instruction of the clone, not after? We answer `getrandom` ourselves, so we can close the race Firecracker documents. [I]

### 1.5 Would it have caught the wrap-around?
Kani on the check: yes, in seconds. The lints they enable: no, none covers `+`. Their release profile: no. Range type: yes.

### 1.6 Reuse
Apache-2.0: the idea and code of the seccomp rule test, `BusRange`, the `cover!` check.

---

## 2. Cloud Hypervisor

### 2.1 Threat model
`docs/threat-model.md` [V]: guest, disk images, vhost-user, PCI and vDPA devices are untrusted; management interfaces, migration peers and snapshots are trusted. "Any known or potential memory corruption is assumed exploitable until and unless proven otherwise". It must be safe if an attacker chooses when I/O completes, and against check/use races (:183-184). A guest that crashes its own VMM through a Rust panic is not a vulnerability (:78-80).

### 2.2 Practices
1. **Written threat model that names the exceptions**, added 2026-07-23 (20d13cee) and already refined. Short form in `CONTRIBUTING.md`. [V]
2. **Seccomp per thread, on by default**; the forbidden call number and thread name are printed. `--seccomp false|log|errno` for debugging. [V]
3. **Landlock, opt-in** (`--landlock`), applied at `vm_create`. `vmm/src/landlock.rs:53,88`: ABI V3 with `CompatLevel::HardRequirement`: it **fails** on a kernel that lacks a feature, instead of the crate's default of silently doing less. [V]
4. **27 fuzz targets**, among them qcow2, vhdx, vsock, iommu, instruction emulator. [V]
5. **Size of shared memory sealed** (69f2e59a, 2026-09-07): `F_SEAL_SHRINK | F_SEAL_GROW | F_SEAL_SEAL` on the memfd of guest RAM. Reason given: a process holding the descriptor could `ftruncate` it, and the VMM then dies of SIGBUS at its next access. [V] **Applies directly to our single memfd.** [I]
6. **CheckedDescriptor** (2026-12, `vm-virtio/src/checked_descriptor.rs:31`): a separate type for descriptors that passed the check. [V] I read only that it exists and how it is named, not all its rules.
7. Clippy groups denied, `panic = "deny"`, `undocumented_unsafe_blocks = "deny"`; no `overflow-checks` in the release profile. [V]

### 2.3 What went wrong
CVE records opened for all three.
- **CVE-2026-45782**, 2026-06-09 (21.0 to before 51.2). The guest offers the same descriptor head twice while the first request still runs. Requests were found by that number, so completion of one freed the bounce buffer that the host kernel was still writing for the other: use after free. Fix 73067773: reject a head that is in flight, and stop the device. [V]
- **CVE-2026-27211**, 2026-02-21 (34.0 to before 50.1/51.0). The guest writes a QCOW2 header with a host path as backing file into its raw disk; at the next start the format was guessed and the host file served. Workaround in the advisory: Landlock. Fixes b3e8e2ab and a63315df refuse writes to sector 0 of guessed raw images. [V]
- **CVE-2026-149223**, 2026-12-17 (fixed 54.2/55.0, 6223afe4). A crafted table entry with cluster offset 0 was accepted, so the guest could write the qcow2 header itself and name a host file as backing file. Needs `backing_files=on`, off by default since 50.0. [V]

### 2.4 Questions
1. When the guest reuses an identifier (thread number, request slot, notification id) while the first use is running, whose buffer do we free? Do late answers go to a new owner?
2. Which stored data can a guest write that we later *interpret* (layer, image, snapshot, header)? Do we ever guess its format?
3. Is 0 (or another special value) of a table index a place that is ours?
4. Can a confined process change the size of the shared memfd? Is it sealed?

### 2.5 The wrap-around
No practice here catches it surely; fuzzing only with boundary values.

---

## 3. crosvm and minijail

### 3.1 Threat model
Untrusted guests. `ARCHITECTURE.md:5-6`: one process per virtual device, each in its own minijail. [V] So a fallen device process is planned for. [I]

### 3.2 Practices
1. **One process per device.** Forked without exec, with only the descriptors it needs. New pid, user, mount and network namespace, no_new_privs, seccomp, descriptor limit. Control sockets are split, so that a fallen device can't send another device's requests. [V]
2. **Policy files as data**: about 45 per architecture in `jail/seccomp/<arch>/`, sharing `common_device.policy`, compiled and embedded. minijail offers tools: generate from strace or audit logs, a policy linter, and ordering by frequency so that common calls are decided first. [V]
3. **`overflow-checks = true` and `panic = 'abort'` in release**, `Cargo.toml:16-19`. [V] The only VMM here that ships so.
4. **Rules for reviewers and assistants**, `.agents/rules/security/` (2026-12-02), severity "blocking" [V]:
   - lengths, counts and offsets from the guest: checked arithmetic, explicit upper bound, never size an allocation with the result of `saturating_*`, never narrow with `as u32`/`as u16`;
   - no panic a guest can cause, *because* overflow checks turn overflows into an abort;
   - never form `&`, `&mut` or `&[T]` into guest memory.
   - Their skill file also flags "Kani proofs that re-implement logic instead of calling production code".
5. **Volatile copies of guest memory** (4438143f, 2026-12-03). Ordinary copies allowed the compiler to drop the local copy and load again, especially with LTO: a double fetch that isn't visible in the source. [V]
   Cost, their figures (ea66c27f, Xeon 2.6 GHz, median of 5 rounds):

   | Bytes | simple volatile loop | `rep movsb` in asm | memcpy |
   |---|---|---|---|
   | 512 | 19.9 ns | 16.4 ns | 7.9 ns |
   | 4096 | 155.4 ns | 84.6 ns | 67.2 ns |
   | 65536 | 3329 ns | 1573 ns | 1515 ns |
6. **Kani since autumn 2026.** `base/src/volatile_memory.rs:1700` `proof_volatile_slice_sub_slice_and_offset` proves for all usize values that a sub-slice is granted exactly when `offset.checked_add(count) <= total_len`. **A ready model for our check.** It found real faults: a read outside bounds (00e9bbd8), the xHCI ring overflow (3d0f624e), sound device panics (1ca58998). [V]

### 3.3 What went wrong
- **CVE-2022-4452** (Android bulletin entry ASB-A-251802307, 2023-03-01, High). Queue validity checked only that the end address is valid, not the whole range. **Same root cause as Firecracker's CVE-2019-18960, three years later.** Fix: `is_valid_range`; `vm_memory/src/guest_memory.rs:505-518` now warns about the difference. [V]
- **CVE-2025-2509**, 2025-05-06. Read outside bounds in the graphics library virglrenderer: a guest gets arbitrary address access within the sandboxed crosvm process, "potentially leading to VM escape". [V] The jail is the next wall here. [I]
- **faa77b68** (2026-12). An end address was treated as a size. [V]
- **minijail ba57a2d** (2026-11-30). Only the last path component was checked for symlinks, so earlier ones led out of the chroot. Fix: resolve component by component, `fchown` on descriptors. [V]

### 3.4 Questions
1. Are "end" and "size" different types? Is an end inclusive or exclusive, everywhere?
2. Is each guest word read exactly once, by a volatile or atomic read, into kernel-owned memory? Is there any Rust reference into a shared frame?
3. If the part that parses the most guest data falls, what else does it hold: descriptors, other parts' memory?
4. Are all components of a path resolved safely, or only the last?

### 3.5 The wrap-around
The release setting stops it as an abort; the rule file forbids it; the Kani harness proves its absence. This is the most complete answer of all projects read.

---

## 4. rust-vmm

### 4.1 Threat model
No single text found. In `vm-memory` guest memory is defined as memory that may change at any time. `src/volatile_memory.rs`: "No references or slices to volatile memory". [V]

### 4.2 Practices
1. **Address types without operators.** `src/address.rs:60`: no `+` or `-`, "it forces clients to explicitly invoke corresponding methods". `GuestAddress` and `MemoryRegionAddress` are different types. **Trap:** `unchecked_add` is a plain `+` that will "silently wrap in release builds" (:139-143). [V]
2. **One function for offsets**: `compute_offset` returns `Error::Overflow { base, offset }`, `src/volatile_memory.rs:100-105`. [V]
3. **Unsafe code doesn't trust safe traits.** A returned slice length "MUST NOT be relied on for the correctness of unsafe code". [V]
4. **Queue counters are `Wrapping<u16>`**, so intended wrap-around is visible; chains have a maximum length. [V]
5. **Coverage may not fall**: x86_64 thresholds 90.56 % (vm-memory) and 95.87 % (vm-virtio) in `coverage_config_x86_64.json`. [V]
6. Fuzz targets for block, queue, serialised queue and vsock; two active Kani harnesses in `virtio-queue/src/queue/verification.rs`. [V]

### 4.3 What went wrong
- **CVE-2023-41051** / RUSTSEC-2023-0056, 2023-09-01 (0.1.0 to before 0.12.2). Default methods of a trait used the pointer from `get_slice` for `count` bytes without looking at the returned length. Built-in implementations were not affected. Fix aff1dd4: compare the length. https://rustsec.org/advisories/RUSTSEC-2023-0056.html [V]
- **CVE-2020-13759** / RUSTSEC-2020-0157, 2020-06-02. Reads and writes of objects weren't done in whole words on some targets, racing with the guest. Consequence named: network lost. [V]
- **CVE-2023-50711** / RUSTSEC-2024-0002, 2024-01-02. Restoring a structure with a trailing array didn't compare the length in the header with the array. The same fault in the crate versionize: CVE-2023-28448 / RUSTSEC-2023-0030. [V]
- **27740a5** (found by fuzzing): a descriptor chain that refers to itself adds up to more than 2^32 bytes. [V]

### 4.4 Questions
1. Is a word shared with the guest read and written atomically in its full width, on every architecture?
2. When a machine is restored, do we compare every count with the data it counts?
3. Does unsafe code rely on a length that safe code returned?
4. Can a list in guest memory point to itself?

### 4.5 The wrap-around
The address type prevents it at compile time, if `unchecked_add` is forbidden by a lint.

### 4.6 Reuse
vm-memory's `Address` trait and volatile module are small and permissively licensed. Using the crate as it is only pays if our frames fit its region model [I].

---

## 5. Hyperlight

### 5.1 Threat model
`docs/threat-model.md` [V]: the whole guest, its binary included, is untrusted (:9). The guest must not cause "memory unsafety or an uncaught panic in Hyperlight's host code" (:24), nor excessive use of resources. Snapshot files are trusted as to their source, but "Guest-controlled data in a snapshot remains untrusted" (:14-15). **The last point fits forks and restores better than Firecracker's view.** [I]

### 5.2 Practices
1. **Fuzzing with a budget.** All host functions that take guest data "MUST be continuously fuzzed", at least **500 million iterations without a crash** (`docs/security-guidance-for-developers.md:10-19`); CI fuzzes 8 targets for 5 hours each, every Sunday (`.github/workflows/Fuzzing.yml:5,24,30`). [V]
2. **Copy, then check, then use** messages from the guest. [V]
3. **A fuzzer that changes shared memory between the steps** of the host: `fuzz/fuzz_targets/virtq_malformed.rs`. [V] This is what looks for double fetches; Kani doesn't. [I]
4. Guard pages around shared memory. [V]
5. Take the snapshot before secrets get in. [V]
6. No `overflow-checks` in release. [V]

### 5.3 What went wrong
No CVE or OSV entry found; its advisory page is not reachable. From commits [V]:
- **6d5d7637**: the wrap-around itself, see section 0.
- **513b08e5** (2026-02-26): a back pointer and a size prefix written by the guest were used unchecked; result: host allocation of about 4 GB.
- **7588f1f4** (2026-08-27): unchecked arithmetic on ELF program headers aborts the host process.
- **bacb2228** (2026-09-10): checked arithmetic in `push_buffer`.

### 5.4 Questions
1. Can a guest word size an allocation in our kernel, before it is compared with what is really there?
2. Does the program loader use checked arithmetic for every header field?
3. Do we fuzz with a second thread, or a hook, that changes the page between two reads?

### 5.5 The wrap-around
Notable: their large fuzz budget is documented policy, yet the fault stood in a central macro. The commit doesn't say how it was found. [V/I] A budget doesn't replace a proof here.

---

## 6. libkrun and krunvm

**Threat model** [V] `docs/security-model.md:3-5`: "The VM boundary alone does not restrict the host resources exposed through those devices"; "the VMM acts as a proxy for the guest within the host". So: run the VMM itself in namespaces, under an unprivileged user. krunvm's README lists no security model; it is a command line tool on top of libkrun and buildah. [V]

**Practices** [V]: extra warnings for virtio-fs and for vsock with socket forwarding; after connecting to a Unix socket it asks the kernel who the peer is, which catches a path swapped by symlink. No `overflow-checks`.

**What went wrong** [V]
- **aae0d145** (2026-12-03): `sector * 512`, see section 0. Data silently overwritten and success reported. The read path was right, the write path not.
- **81d8477e** (2026-12-17): `O_PATH` descriptors leaked while listing directories: a guest can use up descriptors [last clause I].
- CVE-2026-135101 is listed by Debian for libkrun without a description, so I say nothing about it.
- Boxlite, another sandbox on small VMs, in the RustSec database: RUSTSEC-2026-0147 (CVE-2026-46695), a guest remounts a read-only share writable; RUSTSEC-2026-0148 (CVE-2026-46703), a symlink in an OCI layer writes to the host.

**Questions**
1. Are read, write, discard and zero paths given the same check by the same function?
2. Is "read-only" enforced on the host side, or only by a flag the guest can change?
3. Can an image layer place a symlink that a later layer writes through?
4. Which descriptors stay open per guest call that fails or is interrupted?

---

## 7. Kani and fuzzing tools

1. **What Kani does.** Checks, for all inputs within the harness, overflow, bounds, valid pointers, panics and own asserts. `cargo kani --harness NAME`. It can print a unit test for a counterexample. [V] `docs/src`
2. **Harness for our fault** [I, not run]:
   ```rust
   #[cfg(kani)]
   #[kani::proof]
   fn range_check_is_exact() {
       let (fp, len): (u64, u64) = (kani::any(), kani::any());
       let ok = GuestRange::new(fp, len).is_ok();       // the production function
       let want = (fp as u128) + (len as u128) <= SIZE as u128;
       assert_eq!(ok, want);                            // u128 can't wrap here
       kani::cover!(ok && len > 0);
       kani::cover!(!ok && fp.wrapping_add(len) <= SIZE as u64);   // our fault
   }
   ```
   The last `cover!` proves that the dangerous case is part of the proof. The control: put the old line back, the proof must fail.
3. **Limits.** [V] `docs/src/rust-feature-support.md`, `.../intrinsics.md:245-251`
   - No concurrency: concurrent code is treated as sequential. "Verification on code containing atomic intrinsics should not be trusted".
   - Aliasing rules and producing invalid values aren't checked; loops need bounds; multiplication, division and many free values make it slow.
   - So it **doesn't find double fetches** unless each read of a shared word is modelled as a new `kani::any()`. [I] Firecracker used that trick in its first example: a mock guest memory returns arbitrary values per read, result in "a few seconds". https://model-checking.github.io/kani-verifier-blog/2022/07/13/using-the-kani-rust-verifier-on-a-firecracker-example.html [V]
4. **Cost.** 0.21 s for the documented overflow; 27 harnesses in about 15 min (2023); today an upper limit of an hour in Firecracker's CI, run only there because of memory. [V]
5. **Bolero** is a front end for fuzzing and property tests in Rust; its book lists running on stable, shrinking inputs, replaying a corpus and Miri. https://camshaft.github.io/bolero/introduction.html [V]
6. **cargo-fuzz with structured input.** The Rust Fuzz Book says that own mutators (`fuzz_mutator!`) gave better coverage over time than `Arbitrary` in an experiment. https://rust-fuzz.github.io/book/cargo-fuzz/structure-aware-fuzzing.html [V] For us: a mutator that puts in 0, SIZE, SIZE ± 1, MAX, MAX - len + 1. [I]

---

## 8. Types and lints for untrusted data

### 8.1 Marking untrusted values
- **`Untrusted<T>` for Rust in Linux** (Benno Lossin). The value can't be read; the only way is `.validate()`, which runs a `Validate` implementation. Checking code sees the type `Unvalidated<T>`, so one can grep for it. Copying onward without reading is allowed. Resent on 2026-05-07 as patch 1 of 18 of another series: https://lkml.iu.edu/2605.0/11105.html [V]. `rust/kernel/validate.rs` is **not** in Linus Torvalds' master today (404). [V]
  - LWN: same memory layout, no run-time cost; it doesn't stop wrong checks but forces them into one place. Greg Kroah-Hartman raised the case where data is checked while user space can still change it. https://lwn.net/SubscriberLink/1034603/ed15f65157dd9165/ [V]. So the type must wrap a **private copy**, never a reference into shared memory. [I]
- **`UserSlice`**, in the kernel today: a reader moves forward with each read, so the same place isn't read twice by accident; reading twice needs an explicit `clone_reader`. https://raw.githubusercontent.com/torvalds/linux/master/rust/kernel/uaccess.rs (from line 91) [V]
- **C helpers**: `check_add_overflow`, `size_add`, `size_mul`, `struct_size` (saturate at SIZE_MAX, so the allocation fails), and `range_end_overflows(start, size, max)`, exactly our check. https://raw.githubusercontent.com/torvalds/linux/master/include/linux/overflow.h . Open-coded arithmetic in allocation sizes is listed as deprecated: https://docs.kernel.org/process/deprecated.html [V]
- **zerocopy**: `TryFromBytes`, `FromBytes`, `KnownLayout` for turning bytes into structures without own unsafe code. https://docs.rs/zerocopy/latest/zerocopy/ [V]. Use it on the private copy: a reference into a shared page would be unsound. [I]

### 8.2 `overflow-checks` in release: who, and what it costs
Cargo's release default is **off**: https://doc.rust-lang.org/cargo/reference/profiles.html [V]

| Ships with it | Source |
|---|---|
| Android platform Rust | `"-C overflow-checks=on"` in Soong, https://android.googlesource.com/platform/build/soong/+/refs/heads/main/rust/config/global.go (line 52) [V] |
| Rust in the Linux kernel | `RUST_OVERFLOW_CHECKS`, `default y`, "If unsure, say Y", https://raw.githubusercontent.com/torvalds/linux/master/lib/Kconfig.debug [V] |
| rustc itself | "we ship rustc with overflow checks" (below) [V] |
| crosvm | `Cargo.toml:19` [V] |
| **Not:** Firecracker, Cloud Hypervisor, Hyperlight, libkrun | release profiles read [V] |

Published costs (none of them from a program like ours):
- **rustc**: "perf neutral in almost all of the compiler", with a few hot places taken out by hand. https://doc.rust-lang.org/nightly/nightly-rustc/src/rustc_serialize/int_overflow.rs.html [V]
- **ASE 2022, Zhang et al.**: over small algorithm benchmarks, Rust took 1.96x the time of C; with overflow checks off 1.77x. That is about 10 % less time [division mine]. Bounds checks cost far more. https://par.nsf.gov/servlets/purl/10429295 [V]
- **Dan Luu** (C, clang, old): "a few percent on typical integer-heavy workloads"; simple loops up to 6x, mostly due to error messages and lost vector code. https://danluu.com/integer-overflow/ [V]

It also applies to dependencies, but not to `wrapping_*`, `as` casts or pointer arithmetic. [I] The price besides time: an overflow becomes an abort. With one kernel process per tenant, only that tenant is hit. [I]

Google's own case that Rust alone isn't enough: CVE-2025-48530, a linear buffer overflow in unsafe Rust (CrabbyAVIF), caught before release; guard pages of the allocator made it not exploitable. https://blog.google/security/rust-in-android-move-fast-fix-things/ [V]

### 8.3 Lints
- clippy **`arithmetic_side_effects`**: group *restriction*, off by default. Reports operators that can overflow or panic; ignores `Wrapping` and `Saturating`; types can be exempted. https://rust-lang.github.io/rust-clippy/master/index.html [V]
- Sensible use [I]: `deny` only in the modules that read guest words, not in the whole workspace. Together with `cast_possible_truncation` and `undocumented_unsafe_blocks` there.

---

## 9. Most valuable for a design like mote's

In this order. All are inferences [I] from the evidence named.

1. **One range type, one check.** `GuestRange::new(start, len)` with private fields, `checked_add`, whole range in one mapping, "end" and "size" as different types. All paths use it. *Evidence: Hyperlight 6d5d7637, CVE-2019-18960, CVE-2022-4452, faa77b68.*
2. **Prove that check with Kani over all values**, on the production function, with `cover!` for the wrapping case, and let CI fail on an unsatisfied `cover!`. Expected seconds to minutes. *Evidence: Firecracker test_kani.py, crosvm's sub-slice proof.*
3. **`overflow-checks = true` with `panic = "abort"` in the shipped kernel**, and in every fuzz build. Measure with our own benchmark; exempt hot places by `wrapping_*`. An escape becomes the stop of one tenant. *Evidence: crosvm, Android, Linux, rustc.*
4. **Read each shared word once**, volatile or atomic, into an `Untrusted<T>` that offers no arithmetic; no Rust reference into shared frames. *Evidence: crosvm 4438143f, Linux UserSlice.*
5. **What was checked can't change afterwards.** Give control pages and gifts states with allowed writers. List every second path and test that it has the same guards. *Evidence: CVE-2026-5747; libkrun, where read was right and write wrong.*
6. **A failed unmap, remap or wipe stops the machine**; no frame is reused before its wipe is confirmed. **Seal the memfd's size.** *Evidence: CVE-2026-122192, Cloud Hypervisor 69f2e59a.*
7. **Test each seccomp rule twice** (allowed passes, changed argument dies), fail on unneeded rules, and treat a missing Landlock feature as an error. *Evidence: Firecracker tests, Cloud Hypervisor landlock.rs.*
8. **Refuse identifiers that are still in use**, and drop late answers. Matters for notification ids, thread numbers and asynchronous work. *Evidence: CVE-2026-45782.*
9. **Fuzz what random bytes don't reach**: boundary values by a mutator, and a page changed between two reads, with a stated budget per release. This covers what Kani can't: concurrency. *Evidence: Hyperlight virtq_malformed and its 500 million rounds.*
10. **Copies and restores**: new randomness before the clone's first instruction, not after; counts in a restored state are compared with their data; host paths are opened component by component without following links. *Evidence: Firecracker's documented race, CVE-2023-50711, CVE-2026-1386, minijail ba57a2d.*

## 10. Not covered or not certain
- GHSA pages and GitHub web pages: not reachable. No search of issues or pull request discussions.
- Counts of harnesses, rules and policies are my own greps, not figures of the projects.
- crosvm's Tube protocol and Cloud Hypervisor's CheckedDescriptor were seen, not studied.
- No published run-time cost was found for: per-thread seccomp filters, process per device, Landlock, `checked_add`.
- The Kani harness in section 7 was not run.
