# C: Wasm runtimes, software fault isolation, browser sandboxes, Workers, CPU faults

Read on 2026-12-24. [V] = read in the opened source; [I] = inference. "Our fault" = the check `fp + len <= SIZE` that
wrapped in the release build on a word the guest's process writes.
Wasmtime code is cited at commit `2984ebe33cde` (2026-12-24).

## 1. Wasmtime and Cranelift

### Threat model
* [V] "Anything that undermines the Wasm execution sandbox is a security vulnerability." Wrong results that stay inside the sandbox are
  bugs, not vulnerabilities. Denial of service while *executing* counts (panic, abort, uninterruptible loop, memory exhaustion,
  unbounded recursion); while *compiling* it doesn't. Memory unsafety in the host always counts.
  `docs/security-what-is-considered-a-security-vulnerability.md`, https://docs.wasmtime.dev/security-what-is-considered-a-security-vulnerability.html
* [V] The same page: "Wasmtime embedders should never blindly trust values from the guest — no matter how trusted the guest program is".
* [V] Trust boundaries are written down for automated scanners in `.oss-scanner/threat_model.md`: untrusted = module, run-time behaviour,
  values passed to imports, data through WASI. Trusted = embedder, `Config`, precompiled artifacts and the cache. It has a severity
  table (critical = escape with default or common config; high = escape in rarer config or reading another instance's data; medium = DoS;
  low = unlikely configs) and says "A bug that only shows up with debug assertions has no impact unless a release-mode consequence is shown."

### Practices
1. **A yes/no table of what is a vulnerability**, by kind of bug and phase (same page). Why: a reporter and a maintainer decide alike. [V]
2. **Tiers with an entry price.** Only Tier 1 gets advisories; Tier 1 requires continuous fuzzing of the feature and of the
   architecture, differential where possible (`docs/stability-tiers.md:488-533`). An off-by-default feature starts in Tier 3. [V]
3. **Release train and backports.** Major release on the 20th of each month, branch cut on the 5th (so about 2 weeks between `main` and users); every
   12th is LTS, supported 24 months, others 2 months; security fixes are guaranteed on all supported releases
   (`docs/stability-release.md`). [V]
4. **Runbook for a vulnerability** (`docs/security-vulnerability-runbook.md`): incident manager named; fix in a private fork; CVE; notice to
   a mailing list, disclosure usually within a week; full test suite run locally because CI doesn't run on private forks; one PR per branch; RustSec
   entry afterwards. [V]
5. **Fuzzing around the clock on OSS-Fuzz**, 13 targets in `fuzz/fuzz_targets/`. The build line is
   `cargo fuzz build --sanitizer none --strip-dead-code -O --debug-assertions`
   (https://raw.githubusercontent.com/google/oss-fuzz/master/projects/wasmtime/build.sh). So optimised, but with assertions on. [V]
   With assertions on, rustc's overflow checks are on by default too, so a wrapped sum panics under the fuzzer. [I]
   The oracles (`crates/fuzzing/src/oracles/`, `fuzz/README.md`): [V]
   * `differential`: same module and arguments in Wasmtime and one of wasmi, V8, Winch, Pulley or Wasmtime with another config; results, memory and globals compared.
   * `cranelift-fuzzgen`: compiled function against Cranelift's own interpreter.
   * `cranelift-icache`: incremental compile must equal a compile from scratch.
   * `memory.rs` (`check_memory_accesses`): loads of 1, 2, 4, 8 bytes at every offset **around the bound**, before and after `memory.grow`; each must
     be in or out exactly as computed with `checked_sub`. It doesn't wait for a random value to land on the edge.
   * `stacks.rs`: stack traces against a shadow stack kept by the guest; `gc_access.rs`; `coop_threading.rs`.
   * `oom.rs`: fails the n-th allocation for each n, then checks that an error comes back rather than an abort.
   * `spectests` with random configs; `wast_tests`.
   Inputs come from `wasm-smith` (always valid modules from fuzzer bytes) and from `single-inst` modules (one instruction, few operands), which hit edge
   values often. Configs are also random: guard size 0, pooling, MPK, fuel.
6. **Property test of the layout sums.** `crates/wasmtime/src/runtime/vm/instance/allocator/pooling/memory_pool.rs:1122-1230`: `calculate()` uses
   `checked_*` throughout and proptest feeds it any `usize`; the invariants ("faulting region not large enough", "last slot may allow OOB access")
   are written once and also run on hand-picked cases. Page-aligned sizes have their own type `HostAlignedByteCount`. [V]
7. **Guard regions as a second wall.** 4 GiB reserved per 32-bit memory, guard after it, and 2 GiB *before* it although no correct code can reach it:
   it catches sign-extension faults of the compiler (`docs/security.md`, "Defense-in-depth"). [V] It pays: in the string transcoding fault below the
   default layout turned an out-of-bounds write into a fault. [V]
8. **MPK "ColorGuard"**: neighbouring slots get different keys, so guards may shrink (`memory_pool.rs:26-50`, `vm/mpk/`). It's a density feature on top of compiled
   code that can't contain `WRPKRU`; it's no wall against native guest code. [V for the use, I for the last half]
9. **Spectre**: `call_indirect` table checks, `br_table`, and explicit memory bounds checks force the address to null on the wrong path (conditional
   move). Off by default: `csdb` on aarch64, "significant performance penalty" (`docs/security.md`). [V]
10. **Unsafe code rules** (`docs/contributing-coding-guidelines.md`, "Use of `unsafe`"): a public API that never needs `unsafe`; each unsafe function states its
    contract; each unsafe block a comment that can be checked *locally*; prefer the design with less unsafe even at small cost. Example given: the GC heap
    is itself a sandboxed heap "where the data on the heap is never trusted". [V] CI runs Miri on it (`.github/workflows/main.yml:1252`). [V]
11. **cargo-vet**, CI-enforced on `Cargo.lock`. A vet says "not malicious", not "correct". Crates above 10,000 downloads a day may go in `exemptions`
    without review, on the argument that `main` takes 2 weeks to ship and an attack on a popular crate will be noticed by then. Fuzzing-only dependencies are
    exempt. Audits are imported from other organisations (`supply-chain/imports.lock`, 3198 lines). [V]
12. **Verification of the lowering rules (ISLE)** in CI (`cranelift/isle/veri`, job `isle-veri`), since the April 2026 finding. [V]
13. **Scanning by language models as a routine**: `.claude/skills/wasmtime-auditor`, `cranelift-auditor`; a finding needs a runnable test through the public
    API or it doesn't count. The April post says this will be required for new Tier 1 features. [V]
    https://bytecodealliance.org/articles/wasmtime-security-advisories

### What went wrong
OSV lists 91 distinct advisories (by CVE) for the crate `wasmtime` on 2026-12-24; most are from 2026 (query of api.osv.dev). The April release alone had 12, "triple the total number of advisories published in
all of 2025"; 11 were found by the team's own model-driven search in three weeks, after years of continuous fuzzing. [V, same post]

**A. The range check that was only a `debug_assert`** (GHSA-grwg-pjfq-cww7, CVE-2026-147383, 2026-12-04, critical 9.8). [V]
The register allocator packs a spill slot's number into 24 bits; "the range-check for this index is only a `debug_assert`, so very large functions could wrap
around and cause arbitrary value confusion" (commit message of PR 15567, `20b174407e95`). Slot 2^24 aliases slot 0, so a guest value can replace the
memory base pointer. All versions and architectures. Fix: a real `if spillslots > MAX/2 { return Err }`. Class: numeric truncation, check absent in release.
Reported by "oss-scanner". **This is our fault in another coat**: code that is right in debug and wrong in release.
https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-grwg-pjfq-cww7

**B. Bit packing of value numbers** (GHSA-897f-g5gm-fmxm, CVE-2026-115889, 2026-10-19). [V] Value indices packed in 24 bits "can result in silent overflow in
release builds"; a huge function gives type confusion and escape with default settings. `main` had been fixed in February (PR 12613) as a *limit* change with no
thought of security; the LTS branch 36 stayed open for 8 months. Two lessons: the wrap, and a fix not recognised as a security fix isn't backported.
Commit message of the fix: the wider encoding was 3 to 5% *faster* on bz2.
https://osv.dev/vulnerability/GHSA-897f-g5gm-fmxm

**C. Jump offsets** (GHSA-wpp4-fx5c-2pjv, CVE-2026-147386, 2026-12-04; and GHSA-mghf-wjfp-p5xm, CVE-2026-115893, 2026-10-19). [V] PR 15566 (`6976dba5a12d`): the range check
looked at the label distance only, "not the addend already in the buffer", then `wrapping_add`. Fix: sum in `i64`, `i32::try_from`, panic. In the aarch64 case a
±1 MiB branch over a `br_table` of over about 256k entries wrapped, since the port of 2020. Class: **the check covers one part of the sum**.
https://osv.dev/vulnerability/GHSA-mghf-wjfp-p5xm

**D. Two computations of one address** (CVE-2023-26489, 2023-03-08; CVE-2026-34971, 2026-04-09). [V] The bounds check used one form of the address and the load
another: on x86-64 a folded shift gave 35 bits instead of 33 (reach about 34 GiB past the base); on aarch64 a wrongly masked shift amount. The formal model existed but
"had not been updated against the Cranelift sources"; once updated it flagged the same bug (April post). CVE-2021-32629 is a cousin: a spilled value was reloaded
with sign extension where the code relied on zeroed upper bits. CVE-2026-34987 (Winch) again "assumes a 32-bit memory offset stored in a 64-bit register has its upper bits cleared".
https://osv.dev/vulnerability/GHSA-ff4p-7xrq-q5r8 https://osv.dev/vulnerability/GHSA-jhxm-h53p-jm7w https://osv.dev/vulnerability/GHSA-hpqh-2wqx-7qp5

**E. Leaks between tenants through reused slots** (CVE-2022-39393, 2022-11-10; CVE-2026-34988, 2026-04-09; CVE-2022-39392). [V] 2022: a freed slot kept the copy-on-write image
of module A; if the next module had *no* image, the code left A's in place. 2026: "used the wrong predicate to determine if resetting was necessary, where the compilation
process used a different predicate". CVE-2022-39392: `memory_pages = 0` made the layout without the guard that the compiled code relied on.
Class: two places decide the same question; the case "nothing there" (no image, size 0) has no reset.
https://osv.dev/vulnerability/GHSA-wh6w-3828-g9qf https://osv.dev/vulnerability/GHSA-6wgr-89rj-399p https://osv.dev/vulnerability/GHSA-44mr-8vmm-wjhg

**F. A pointer returned by the guest used without a check** (CVE-2026-35195, 2026-04-09). [V] The guest's `realloc` result wasn't validated before the host wrote through it. The post:
the fuzzer only made *valid* strings; "there was no fuzzing to check that invalid strings are handled correctly", and all three string faults "could have" been found with it.
https://osv.dev/vulnerability/GHSA-394w-hwhg-8vgm

**G. Relying on the layer before** (CVE-2026-115384, GHSA-32h6-97mm-8q3c, 2026-10-02, critical 9.3). [V] A typo in `wasmparser` let a callback with any number of results through; Wasmtime sized
the return area for the *expected* number and wrote the *actual* one: up to about 16 KB of guest data on the host stack. No second check at the use.
https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-32h6-97mm-8q3c

**H. Padding bytes** (CVE-2026-115386, 2026-10-02, low). [V] `fd_readdir` copied a host struct with 3 undefined padding bytes to the guest. Fix (`6c7a55134085`): build the bytes field by field in a
zeroed buffer, no `unsafe`. https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-96f6-r43r-8c24

**I. State changed during a pause** (CVE-2026-104855, 2026-07-31). [V] Preemption points were put inside `memory.copy`; on resumption the raw pointers weren't computed again although memory might have moved, and
a cancelled `table.grow` left nulls in a non-null table. Fix: check fuel once before, none in the middle. https://osv.dev/vulnerability/GHSA-2hw9-mc66-jc2q

**J. A safe slice over shared memory** (CVE-2025-64345, 2025-11-11). [V] `Memory` hands out `&[u8]`; two paths (a constructor, the core dump) let it wrap memory that other threads write. Fix: refuse. https://osv.dev/vulnerability/GHSA-hc7m-r6v8-hg9q

**K. A new fast path without the old one's guard** (GHSA-2w65-gj86-pqc2, 2026-12-04, high 7.5). [V] `memory.copy`/`memory.fill` had a plain branch as bounds check, no Spectre guard, while single loads had one.
https://github.com/bytecodealliance/wasmtime/security/advisories/GHSA-2w65-gj86-pqc2

### Questions for a design like mote's
* A: Which `debug_assert!` stands between a guest-written word and memory? List them all; each is either proven elsewhere or becomes a real check.
* B: Is every number that is packed, cast with `as` or shifted into a shared word checked against its field width? Has a fix on the main line been weighed for older releases?
* C: Does the check cover the *final* value used (base + offset + length + addend), or one part of it?
* D: Is the address that is checked the same variable that is dereferenced, or is it computed twice? Does the RISC-V JIT's verifier look at the emitted access and not at the IR?
* E: When a process, frame or template slot is reused, who decides that no reset is needed, and does the code that relies on it ask the same function? What if the previous guest had an image and the next has none? What at size 0?
* F, G: Which reply from the confined process is used as address, length or count because an earlier stage "already checked" it?
* H: Do any structs go to guest memory by copying bytes of a Rust struct? Are padding and the tail of variable-length records zero?
* I: After every point where a call can block or be cancelled, are guest addresses translated and checked again?
* J: Is there any `&[u8]`, `&mut` or `&T` over the memfd that the guest can write?
* K: When a call gets a fast path in the confined process (a gift), which checks of the slow path does it lack?

### Would it have caught our fault?
* Property test on the check function with full-range `usize` and a "`fits` implies `end <= SIZE` in u128" oracle (practice 6): yes, in seconds, if values are drawn near the edges; proptest's `any::<usize>()` alone finds `fp + len` wraps about half the time when both are uniform. Cost: an hour. [I]
* Fuzzing with overflow checks on (practice 5): turns the silent wrap into a panic *if* the input reaches it. It still needs large values. A generator that draws lengths from edge values matters more than rounds. [I]
* `overflow-checks = true` in the release profile: turns the escape into a panic of one tenant's kernel. Wasmtime doesn't do that for its product, and faults A to C are what it paid. [V that `Cargo.toml` sets none for release; I for the rest]
* clippy `arithmetic_side_effects` on the modules that read shared pages: names the line at compile time. Wasmtime doesn't use it (`Cargo.toml:260-278`). [V/I]

Licence: Apache-2.0 with LLVM exception (Wasmtime, Cranelift; `LICENSE`). wasm-smith and `arbitrary`-style generators can be reused. [V for Wasmtime, not checked for wasm-tools]

## 2. VeriWasm

### Threat model
* [V] The compiler isn't trusted; the machine code that comes out is checked. "a static offline verifier for native x86-64 binaries compiled from Wasm" (README, `60a64d279ecb`).
  Paper (NDSS 2021): https://cseweb.ucsd.edu/~dstefan/pubs/johnson:2021:veriwasm.pdf

### Practices
1. [V] Check the output rather than the tool: four properties on the final code (linear memory, stack, global variables/metadata, control flow), by abstract interpretation per function. No cost at run time.
2. [V] Core analyses proven sound in Coq. The authors name what is *not* proven: the disassembler, building the control-flow graph, translation from x86-64, and the runtime itself ("bugs in SFI runtimes have been found in the past").
3. [V] A suite of 11 known faults taken from *other* projects (NaCl, MiSFIT, PittSFIeld, old Lucet) as negative tests; it catches all 11.
4. [V] Fuzzing with over 2 million Csmith and 20 million Binaryen programs found no fault in Lucet, only false alarms of the verifier.
5. [V] Speed (authors' figures): median 1.85 s for a customer's module, up to 183.7 s; used nightly, "not sufficient for just-in-time". Most time goes to resolving indirect jumps.

### What went wrong (faults in its suite) [V, paper section VI-A]
* **Lucet**: an optimisation moved the bounds check of a jump table index *after* the table lookup.
* **MiSFIT**: the stack pointer could be moved out of the stack in repeated steps, each of them small, past the guard. The answer in VeriWasm: growth above 4 KB needs a probe.
* **PittSFIeld's own verifier** (found by Kroll et al.): a register checked as safe for *memory* was accepted for *control flow*. The verifier said "safe" to unsafe code.

### Questions
* Does our verifier for the RISC-V JIT keep one kind of "checked" per use (data access, jump target, table index), or one flag for all?
* Can a guest reach past a guard page in one step bigger than the guard (stack, `alloca`, an offset in an instruction)?
* Which part of the verifier's trusted base has no test of its own: decoder, block boundaries, runtime stubs?

### Our fault
No: VeriWasm checks generated code, not the kernel's Rust. Its idea 3 (a corpus of others' faults as tests) carries over at little cost. [I]
Licence: Apache-2.0 with LLVM exception. [V]

## 3. LFI (lightweight fault isolation)

### Threat model
* [V] Untrusted native programs in 4 GiB slots of one address space; the assembler rewriting isn't trusted, only the verifier and the runtime. ASPLOS 2024: https://zyedidia.github.io/papers/lfi_asplos24.pdf . Verifier read at `8c3c47983572` (2026-11-16), https://github.com/lfi-project/lfi-verifier

### Practices
1. [V] One linear pass over the text, about 300 lines of core in the paper; allow-list of instructions (`src/x64/base.instrs`, `default: return false`). 34 MB/s on a laptop (authors' figure). Run-time cost of the isolation about 7% on SPEC 2017, about 1% if only stores and jumps are confined (authors).
2. [V] Reserved registers can only be written by one named instruction form; the address used is therefore safe by construction, whichever way control came.
3. [V] Two decoders on x86-64: first a decision diagram of permitted encodings (`x86-all.bdd`), then the disassembler; a byte string must pass both (`src/x64/verify.c`, `lfiv_verify_x64`).
4. [V] Tests as pairs `pass.s` / `fail.s`; each fix adds rejected snippets.
5. [V] Spectre: escaping the sandbox by speculation is stopped by construction since the guard is data flow, not a branch. Poisoning other sandboxes or the host isn't; the paper wants a hardware context number for it. A verifier can also ban instructions later found useful to attacks.
6. [V] Frama-C annotations for "no undefined behaviour" were added on 2026-03-26 (`16203b4`) and removed on 2026-08-31 (`166f8af`), without a reason in the commit. A proof that isn't kept up is dropped. [I for the last sentence]

### What went wrong: faults of the verifier fixed in 2026 (commit messages are one line; causes read from the diffs) [V]
* **`02e81bf` (2026-08-31), BT/BTS/BTR/BTC**: with a memory operand and the bit offset in a register, the CPU adds offset/8 to the address, so the access lands far from the operand's address that was checked. Fix: refuse the form. Class: an operand that also moves the address.
* **`7a4aaf3` (2026-09-02), prefix 0x66 on a direct branch**: the prefix changes how the CPU reads the target (length, truncation of the instruction pointer; differs between vendors [I]) while the verifier computed another target. Fix: refuse.
  **The same class as the NaCl contest fault of 2009** (section 4), 17 years later.
* **`d059b40`, `67b439c`**: the helper that says how many operands an instruction *writes* defaulted to 1; XADD, XCHG, MULX, CMPccXADD write two. So a reserved register could be changed as the second operand. Fix: list them. Class: **a default in a classifier that is harmless-looking**.
* **`d059b40`** also: composite patterns (load, `rep movs`, runtime call) didn't check the address-size prefix or an `fs` segment. The plain path had the check (`ok_mem64`), the special patterns didn't. Class: fast path without the check of the slow path.
* **`677cbf1`** (2026-03-06): in the "stores only" mode an exemption for loads also let through the write-back to the base register.

### Questions
* Does our filter of guest instructions (or of what the guest may find in our own pages) have a default for "unknown", and is it "refuse"?
* Is there a table "which operands does this write", and what does it say for an entry nobody thought of?
* Does each special pattern run the *same* checks as the general one, by calling the same function?
* Does our decoder of a stopped guest instruction (SIGSYS, SIGSEGV address, page-fault emulation) read operand and address size prefixes as the CPU does?

### Our fault
No. The lesson "one function for the check, called from every path" would have limited the places to look at. [I]
Licence: MIT. [V]

## 4. Native Client

### Threat model
* [V] "The inner sandbox uses static analysis to detect security defects in untrusted x86 code"; the outer sandbox "mediates system calls at the process boundary". The authors expect the OS to have faults, so they want both. IEEE S&P 2009: https://research.google.com/pubs/archive/34913.pdf ; x86-64 and ARM version (USENIX Security 2010): https://static.usenix.org/event/sec10/tech/full_papers/Sehr.pdf

### Practices
1. [V] Rules that make disassembly certain: read-only text, 32-byte bundles, no instruction across a bundle, indirect jumps only as a masking pair, all reachable instructions found from the start.
2. [V] No `ret`, no memory operand on indirect jumps, because a check on a value in memory is a race with another thread. **The value checked must sit in a register.**
3. [V] Only "known useful" prefixes. They had found a CPU that hung on odd prefixes: strange encodings also hit processor faults.
4. [V] Exhaustive enumeration of valid instructions plus random ones plus mutated executables as tests of the decoder. "Initially these tests exposed critical implementation defects".
5. [V] **Public contest before release** (2009, over 600 participants): https://developers.googleblog.com/en/native-client-security-contest-the-results-are-in/

### What went wrong
* **Contest, team Beached As (Dowd, Hawkes), 12 issues** (slides: https://web.stanford.edu/class/cs240/old/sp2014/readings/hawkes_HAR_2009_exploiting_native_client.pdf ) [V]:
  * *Two-byte jump prefix*: the validator checked prefixes for one-byte branches; "but there exist 2-byte branches" (conditional jumps): "jump anywhere into service runtime".
  * *Direction flag*: the guest sets DF, the trampoline into the runtime doesn't clear it, and a `memcpy` in the trusted runtime runs backwards: memory corruption, then code execution. **State of the CPU that survives a transition.**
  * *munmap/mmap*: runtime calls let the module unmap/replace memory the sandbox relied on.
  * *Integer overflow in shared memory of the browser plugin* (SRPC): information leak and corruption from a web page. Type confusion in SRPC. The trusted glue was weaker than the validator.
* Other team: uninitialised vtable, exception in `new`, double delete. [V, results post]
* **Rowhammer** (CVE-2015-0565, March 2015): validated code flipped bits in its own validated text with CLFLUSH and random pairs of addresses, turning safe instructions into unsafe ones. Fix: ban CLFLUSH, which doesn't stop other ways of hammering. https://projectzero.google/2015/03/exploiting-dram-rowhammer-bug-to-gain.html [V]
* The page with the full issue list of the contest: not reachable (404 on developer.chrome.com and chromium.org).

### Questions
* On each entry from the guest into our code (SIGSYS handler, gift code, restore of registers): which CPU state is taken over? List: DF, AC, TF, NT, MXCSR, x87 control word, PKRU, FS/GS base, `rseq` area, robust list, shadow stack pointer, AVX upper halves, AMX tiles. Is each one set or saved before the first line of Rust?
* Can the guest unmap, remap or change the protection of a page our handler or gift needs, through *any* call (`mremap`, `shmat`, `madvise`, `MAP_FIXED`, `brk`, `userfaultfd`, `remap_file_pages`)?
* Is a value checked in shared memory and then used from shared memory?

### Our fault
* The contest found the same class (integer overflow on a length in shared memory). Attack by outsiders with money finds what the authors' own fuzzer doesn't. Cost: a prize and weeks of handling. [I]
* Exhaustive enumeration on a reduced word size (all pairs `fp`, `len` of 8 or 16 bits) would have found it at once. [I]

## 5. V8 sandbox (the closest model for "the guest's process writes the shared pages")

Read: `src/sandbox/README.md`, `docs/sandbox/architecture.md`, `src/sandbox/{check.h,trap-fuzzer.h,trap-fuzzer.cc,bounded-size-inl.h,testing.cc}`, `knowledge_base/rules/general/avoid-sandbox-toctou.md`
at main of 2026-12-24 (https://chromium.googlesource.com/v8/v8/+/refs/heads/main/ + path) and the commit history (25,000 commits back to 2023-07-21).

### Threat model
* [V] "The sandbox assumes that an attacker can arbitrarily and concurrently modify any memory inside the sandbox address space", and can *read* outside it, e.g. by side channels. Any corrupting write outside is a violation. (README)
* [V] "All code paths crossing from in-sandbox data to out-of-sandbox memory or execution must therefore treat in-sandbox bytes as untrusted user input". (architecture.md)
* [I] Replace "sandbox" by "control pages and frames in the memfd" and "outside" by "our kernel's private memory" and it is mote's model word for word, except that mote must also stop reads.

### Practices
1. **One macro for the boundary: `SBXCHECK`** (`check.h`). A CHECK that stays in release builds and says "required for the sandbox". **During the check, reading sandbox memory is forbidden** (`DisallowSandboxAccess`); with protection keys the CPU enforces it in debug builds. So the value must be copied to a local first: check and use can't see two values. [V]
2. **Written fault classes** (`docs/sandbox/architecture.md`, section 6), four of them [V]: (1) read twice; (2) **signed 32-bit size/index overflow**, "Use ... `size_t` / `uint64_t` for all size and offset calculations"; (3) trusting flags or type words kept inside the sandbox for a decision about outside; (4) trusted objects exposed before they are verified, or handles swapped for one of another kind.
3. **A blocking review rule for automated reviewers** (`avoid-sandbox-toctou.md`, added 2026-12-04, `b167aa4d`): load once; pass the loaded value, not the holder, across calls; or load into a new local and check again; never read inside the check; with bad and good examples, and an explicit list of what *not* to flag, narrowed five days later (`62bc099e`) since it raised false alarms. [V]
4. **Memory corruption API as attacker** (`v8_enable_memory_corruption_api`): tests and fuzzers get a `Sandbox.MemoryView` that writes any byte inside. **No first bug is needed to test the second wall.** [V]
5. **Crash filter as oracle** (`testing.cc:1154-1448`): `--sandbox-testing`/`--sandbox-fuzzing` sort signals: abort, trap, access inside the sandbox, null page, non-canonical address, guard = harmless; everything else = violation. Reads outside are reported too, although out of the model, since the same fault may give a write. In fuzzing mode a harmless crash exits non-zero, so that the fuzzer knows the run ended early. [V]
6. **Trap fuzzer** (`trap-fuzzer.h`, added 2026-04-20, `5df56c21`) [V]: sandbox memory has a protection key. At a random moment (timer up to 50 ms) the thread loses access to the key, so **its next read of attacker memory faults; the handler changes exactly that value** and goes on. Options: change the n-th next access (n < 10); **change it for a single read and put it back** by single-stepping (chance 25%), which finds double fetches; chain several changes (75%). "a very precise and efficient fuzzer as only memory that is actually being used is mutated". Price: runs aren't reproducible, one rebuilds the case from a log. Single-threaded, x86-64 Linux only.
7. **Encodings that can't express an escape** instead of checks: pointer = 40-bit offset shifted left by 24, decoded by shift and add, no branch; size stored shifted by 29, so after decoding it is always below 32 GB, the size of the guard on both sides. Any `base + size` lands inside or in the guard. (architecture.md section 2; `bounded-size-inl.h`) [V]
8. **Handles into a table outside**, with a type tag in the entry: a wrong tag leaves a non-canonical address. Like file descriptors. Generic containers never get a handle, since one could be swapped for another of a different size. [V]
9. **Initialise, verify, then publish**: entries carry an "unpublished" tag until the checks passed (`InitDontPublish`/`Publish`). [V]
10. **Validator for generated code** (2026, `generated-code-validator*.cc`): checks the JIT's machine code for writes to reserved registers; since 2026-10-26 with data flow over a control-flow graph, "a linear scan cannot accurately track register validity across branches" (`f22e9ec2`). Runs on bots. [V]
11. **Money**: in the Chrome reward programme since 2024-04 (https://v8.dev/blog/sandbox); v8CTF pays $20,000 per working exploit, rules https://raw.githubusercontent.com/google/security-research/master/v8ctf/rules.md . [V] (Amounts for sandbox bypasses in the main programme: page not readable without a browser.)
12. Cost: "around 1% or less on typical workloads" (V8 team's figure, blog of 2024-04). [V]

### What went wrong (commit messages) [V]
1008 commits in the window carry the tag `[sandbox]`. The blog says nearly all violations are "trivial (1st order) memory corruption bugs ... due to lack of a bounds check".
* **`20e89259` (2026-12-15) range fill**: relied on a **`DCHECK` before a cast to uint32**; the allocation used the truncated end, the loop the full one: write past the guard. Fix: real check, "and replace multiplication-based SBXCHECKs ... with **overflow-safe division checks**".
* **`a6f88745` (2026-12-15) memory growth**: `maximum_pages` inside the sandbox set below the current size; a debug-only check; `max_pages - old_pages` **underflows**; "enabling out-of-sandbox reads and writes" where there are no guard regions. Fix: read once, check, take the memory type from the trusted side.
* **`133ba8e4` (2026-11-12) string length**: a corrupted length summed to 0xFFFFFFFF, which a library took as -1. Fix: bound the length early, so that every later product fits; load into a local first.
* **`fcf65d3e` (2026-10-27) handle read twice** during table compaction: the entry of a freed object survives. Fix: the function that reads the handle also makes the decision, one read.
* **`1e39d859` (2026-12-16)**: flat/not-flat and the length were read in different calls; in between the string changed kind: null + offset with a huge length.
* **`5267a7f7` (2026-11-23)**: an offset already checked was put back into a mutable in-sandbox number and read again later: **a checked value stored in hostile memory is unchecked again**.
* **`7463f4eb` (2026-11-17)**: the comment said a CHECK defends this case; no check was there. The twin function had it.
* **`3c9db0ff` (2026-11-16)**: an entry was published before its argument count was written; readers saw 0. Fix: write, then publish with release order; empty entries hold an *invalid* count rather than 0.
All at https://chromium.googlesource.com/v8/v8/+/<commit>.

### Questions
* Is there one function through which every word of the shared pages is read, giving an owned copy? Can code get at a shared word any other way (a `&`, a `*const`, an atomic with a public `load`)?
* Which of our checks in the kernel are of the form `a + b <= c`, `a * b <= c`, `c - a >= b`? Is each written so that it can't wrap?
* Do we ever write a checked value back to a shared page and read it later (saved registers, restart blocks, iovec copies, a signal frame)?
* Is a slot of a shared table published (sequence number, valid bit) after all its fields, with release/acquire?
* Does an answer (gift) or a request have a kind, and can the guest swap the index of one for another?
* If the guest's page says "size 0" or "empty", is that a legal value or our mark for "uninitialised"?

### Would it have caught our fault?
* Practice 7 yes, outright: if `fp` and `len` are decoded to fields narrower than 2^32, the sum of two u64 can't wrap. Cost: a mask or shift. [I]
* Practice 2 (written class + review rule + grep) probably yes. Cost: a page of text. [I]
* Practice 6 with *interesting* values (0, 1, max, max-len, value+1, -8) most probably; with uniform random 32-bit values maybe not. It would certainly drive the word that our 5 million rounds may never have reached in the right place. Cost: PKU machine or an `mprotect` variant for tests only; some 500 lines. [I]
Licence: BSD-3-Clause. [V]

## 6. Chromium on Linux

Sources at main of 2026-12-24, https://chromium.googlesource.com/chromium/src/+/refs/heads/main/ + path.

### Threat model
* [V] `docs/security/compromised-renderers.md`: assume that a renderer runs arbitrary native code of the attacker; decisions rest on what the browser process knows itself. The known gaps are listed in the same document.
* [V] "the browser process acts as an operating system kernel for the untrustworthy child processes" (`docs/security/ipc-reviews.md`).
* [V] Speculation (`docs/security/side-channel-threat-model.md`): active content "will be able to read any and all data in the address space of the process that hosts it". The process boundary is left to hardware, microcode and OS: if they fail, "there's nothing an application ... can do". The GPU process is shared by all sites, which the document says openly ("not currently practical to isolate").

### Practices
1. **Two layers** (`sandbox/linux/README.md`): first namespaces (user/setuid, PID, net), chroot to an empty place, no capabilities, undumpable; then seccomp-bpf. Layer one limits resources, layer two the kernel's attack surface. The README wants Landlock; not in use yet. [V]
2. **Zygote**: a process forks itself before anything hostile is loaded; saves relocations (6 MB, 60 ms/GHz each, their figures of old hardware). Price: children share the layout of the parent; it must be single-threaded when it forks [I for the last].
3. **Broker**: a process forked before the sandbox closes opens files by an allow-list. The client also checks, but only to save a round trip; the broker's check counts (`broker_process.h`, `broker_host.cc`). [V]
4. **Policy as code, compiled to BPF** (`bpf_dsl`): the compiler checks that unknown calls are refused (`policy_compiler.cc`), looks after x32 numbers and 64-bit arguments in two halves. [V]
5. **Tests of the filter** [V]: (a) the compiled program runs in a small BPF interpreter in the unit test (`Verifier::EvaluateBPF`, `verifier.cc`), also with large and negative 64-bit arguments (`bpf_dsl_unittest.cc`); (b) the real policy in a real process: `BPF_TEST_C` for what must work, `BPF_DEATH_TEST_C` for what must kill, one line per forbidden call: `TEST_BASELINE_SIGSYS(__NR_ptrace)` (`baseline_policy_unittest.cc:369-398`).
6. **Unexpected arguments kill, expected refusals answer an errno**: `clone` with the exact flags of pthread is allowed, fork gives EPERM, everything else crashes (`syscall_parameters_restrictions.cc`, `RestrictCloneToThreadsAndEPERMFork`). An exact match of flags, not a mask of bad ones. [V]
7. **Rule of 2** (`docs/security/rule-of-2.md`): untrustworthy input, unsafe language, high privilege: at most two. Unsafe Rust counts as unsafe language unless small, encapsulated and documented. [V]
   mote's kernel process handles hostile input with (in part) unsafe Rust; so by this rule it must itself be confined. [I]
8. **IPC rules** (`docs/security/mojo.md`) [V]: never "handle" a message that an honest peer can't send: report it, the peer is killed. Copy out of a shared buffer *before* parsing. The privileged side checks features and rights again. Choose types where the bad value can't be written.
9. **Shared memory by type** [V]: `base/memory/shared_memory_safety_checker.h` refuses at compile time to put types into shared memory that aren't trivially copyable, or hold pointers, or atomics that aren't lock-free. `structured_shared_memory.h`: one writer, others get a read-only handle, warning of padding bytes that leak.
10. Reviews: every change to an IPC definition needs a security reviewer (`docs/security/ipc-reviews.md`). [V]

### What went wrong [V, Project Zero root cause pages]
* **CVE-2023-6345, Skia, November 2023, exploited in the wild** — the nearest relative of our fault. A 32-bit `int` sum of vertex counts (`fVertexCount += that->fVertexCount`) wraps; the buffer is allocated for the small sum; the writer has a bounds check, **but it is an `SkASSERT`, compiled out of release builds**. From a compromised renderer to the GPU process. Found by Google's Threat Analysis Group in an attack. https://googleprojectzero.github.io/0days-in-the-wild/0day-RCAs/2023/CVE-2023-6345.html
  By the CVE texts, CVE-2023-2136 (April 2023) was an integer overflow in the same library with the same effect (sandbox escape): the class wasn't searched for thoroughly after the first one [I].
* **CVE-2022-4135, GPU command decoder, November 2022, in the wild.** A texture made on a side path had 1 level; the check asked the manager for the general maximum. Check and allocation used two sources of the same number; behind them `DCHECK_LT`. https://googleprojectzero.github.io/0days-in-the-wild/0day-RCAs/2022/CVE-2022-4135.html
* **CVE-2022-3075 (insufficient validation in Mojo)**, **CVE-2025-2783 and CVE-2025-4609 (wrong handle in Mojo on Windows)**: sandbox escapes by the message layer itself (CVE records at cveawg.mitre.org). The bug reports need a sign-in: root cause not reachable.

### Questions
* Which allocations of our kernel take their size from a sum or product, and does the later copy take the lengths from the *parts*? Is the sum checked?
* Do two places compute the limit of the same table (slots, frames, descriptors)? Can they differ for an object made on a side path (restored snapshot, forked machine)?
* Is there a test per refused host call that tries it from inside the confined process and expects death, run in the real worker rather than on the filter's text?
* Does an impossible message on a control page kill the tenant, or is it repaired and answered?
* Is our kernel process confined as if it were already taken over?

### Our fault
* Practice 8 (impossible values kill) wouldn't have stopped it: the check passed. Practice 7 and the confinement of the kernel process would have limited it.
* The Skia page gives the search: every sum of untrusted counts in 32 or 64 bits, every check behind a debug-only assert. A day of `grep` and reading. [I]
Licence: BSD-3-Clause; `bpf_dsl` with its verifier is separable, C++. [V]

## 7. Cloudflare Workers

### Threat model
* [V] Many customers' JavaScript/Wasm in one process; V8 isolates as first wall, a process sandbox as second. https://developers.cloudflare.com/workers/reference/security-model/ (version of 2026-10-18). Native code is never accepted; that is called step 0 against Spectre.

### Practices
1. **Second layer**: empty mount namespace and seccomp set after start-up and before any guest is loaded; no files, no network, only Unix sockets to a supervisor; proxies outside decide about addresses; TLS keys never in that process. [V]
2. **Cordons**: tenants grouped by trust; a free account never shares a process with an enterprise customer. A Worker under inspection by the debugger gets a process of its own. [V]
3. **Patch gap under 24 hours**: V8's changes are watched, build and test run on their own, one person signs off. [V]
4. **Spectre**: no timer that moves during computation, no threads, no shared memory; suspicious Workers get their own process by performance counters; everything restarted regularly, so that memory moves. [V]
5. **Dynamic process isolation** (paper, https://arxiv.org/abs/2110.04751 ): the attack got 120 bits per hour across tenants without a local clock; detection by retired branches per iTLB access, false alarms 0.61% on their data, cost of detection 2%. With tenants isolated in their own process where suspected. (authors' figures) [V]
   The authors note classic Spectre from native code with a clock reaches kilobytes per second (table: 4420 B/s for Kocher's variant). **The defence is slowness, and it isn't available to a host of native code.** [V figures, I conclusion]
6. **Memory protection keys** (https://blog.cloudflare.com/safe-in-the-sandbox-security-hardening-for-cloudflare-workers/): about 12 usable keys; a random key per isolate stops 92% of stray reads into another; rotating keys as mutual 32 GiB guards. They state the limit: if the attacker could run any machine code, "they could disable memory protection keys". [V]

### What went wrong
No published incident report of an escape was found in the pages opened. The reports deal with research (Spectre with TU Graz: https://blog.cloudflare.com/spectre-research-with-tu-graz/ ), so no root causes here. [V]

### Questions
* mote's guests have `rdtsc`, threads and `clflush`. Which of our walls against timing rests on anything but the process boundary and the host's mitigations? If none: do we say so to operators?
* How many hours from a host kernel or CPU fix to our users? Do we warn at start-up when the host is not patched?
* Can an operator say "these tenants never share a core/host", and is that tested?

### Our fault
Only the second layer (kernel process confined, one tenant per kernel) would have limited the damage. Licence: `workerd` is open source; nothing to reuse here. [I]

## 8. CPU faults and side channels: what a sandbox in user space can do

Read: `Documentation/admin-guide/hw-vuln/*.rst`, `Documentation/userspace-api/spec_ctrl.rst`, `kernel-parameters.txt`, `arch/x86/kernel/cpu/bugs.c`, Linux master fetched on 2026-12-24
(https://github.com/torvalds/linux/tree/master/ + path; rendered at https://docs.kernel.org/admin-guide/hw-vuln/index.html , not opened).

### Threat model
* [V] mote's case is the kernel's "user process attacking another user process" and "attacking the kernel" (`spectre.rst`). The kernel's advice for exactly our role: "Untrusted programs that could be a source of attacks can be cordoned off by disabling their indirect branch speculation when they are run" (`spectre.rst`, "Sandbox untrusted programs").
* [V] `attack_vector_controls.rst`: since the kernel maps all memory, keeping users apart needs the user-to-kernel mitigations too.
* [I] So a host set up for "only VMs are hostile" (user vectors off, or `mitigations=off`) is unsafe for mote, though fine for a KVM product.

### The default that surprises
* [V] **Seccomp no longer turns the branch mitigations on.** `spectre_v2_user=auto` means `prctl` in `bugs.c` (function around line 1783); only with `spectre_v2_user=seccomp` does `arch_seccomp_spec_mitigate` (line 2674) set it for a filtered thread. The same for store bypass (`ssb_mode`, line 2482).
* [I] A confined worker without its own `prctl` therefore gets **no IBPB** when the CPU switches between it and another tenant's worker or our kernel process, on a default host.

### What we can do ourselves

| Means | Effect | Limits |
|---|---|---|
| `prctl(PR_SET_SPECULATION_CTRL, PR_SPEC_INDIRECT_BRANCH, PR_SPEC_FORCE_DISABLE)` in the worker before the filter, and in the kernel process | IBPB when switching to and from it; STIBP against the sibling thread | per thread, inherited by fork; EPERM where the host has it switched off: read the state back and report it. Cost: indirect branches of the guest slower, a flush per switch: **to be measured, since mote switches often** [I] |
| `PR_SPEC_STORE_BYPASS` | stops variant 4 inside one address space | matters where a secret lies in the same address space; Chromium opts out for speed with `SECCOMP_FILTER_FLAG_SPEC_ALLOW`, *after* force-disabling indirect branches (`sandbox_bpf.cc:248-266`) |
| `prctl(PR_SCHED_CORE, PR_SCHED_CORE_CREATE, ...)`, one cookie per tenant | tenants never run on two threads of a core at once: MDS, L1TF, port contention between tenants | needs CONFIG_SCHED_CORE; cookie 0 = everybody trusts everybody; doesn't protect the host kernel from the sibling; forced idle costs throughput |
| `PR_SPEC_L1D_FLUSH` | L1D flushed when switched out | only with boot option `l1d_flush=on` and on cores without SMT, otherwise SIGBUS |
| CPU sets per tenant, tenants not on siblings | the same without kernel support | wasteful |
| Read `/sys/devices/system/cpu/vulnerabilities/*` at start | refuse or warn on "Vulnerable", "no microcode", "SMT vulnerable" | inside a VM the host's truth is hidden |
| Nothing secret in the worker's address space | removes variant 1 and 4 in the process | the memfd holds all frames of the tenant: only one tenant per memfd [I] |

All [V] from `spec_ctrl.rst`, `core-scheduling.rst`, `l1d_flush.rst`, unless marked.

### The faults, and which cross a process boundary [V, from the pages named]
* **Spectre v2** between processes: same thread after a switch, or sibling. Conditional IBPB/STIBP: as above.
* **Spectre v1**: needs a data path, "such as remote procedure calls". mote's control pages are such a path into the kernel process: an index from the guest, checked by a branch, then used. Linux uses `array_index_nospec`. [I for mote]
* **SRSO** (CVE-2023-20569, Zen 1 to 4): user to user protection "is controlled by how the IBPB aspect in the Spectre v2 mitigation is selected", so again our prctl; needs microcode.
* **ITS** (CVE-2024-28956, Skylake-X to Rocket Lake): **IBPB itself didn't clear everything until microcode IPU 2025.1.** The means in the first line is only as good as the microcode.
* **RSB** (`rsb.rst`): on Zen before 4, IBPB doesn't clear the return buffer; the kernel fills it. On Zen 4+ and Intel it does.
* **GDS/Downfall**: "Users can infer data from other users", vector registers, also across siblings. Microcode; without it only turning AVX off.
* **MDS, TAA, MMIO stale data, RFDS** (Atom/E-cores): buffers cleared with VERW on return to user space; the sibling remains open where SMT exists ("SMT vulnerable") → core scheduling.
* **L1TF**: against user programs closed by an updated kernel (inverted page entries); the open part concerns VMs.
* **TSA** (AMD, July 2025, CVE-2024-36350 previous stores, CVE-2024-36357 L1D; records at cveawg.mitre.org): parameter `tsa=`, default on. AMD's bulletin: not reachable (503).
* **VMSCAPE** (CVE-2025-40300, September 2025; https://comsec.ethz.ch/research/microarch/vmscape-exposing-and-exploiting-incomplete-branch-predictor-isolation-in-cloud-environments/ ): guest poisons the branch predictor of QEMU in user space, all Zen and several Intel. Cause: mitigations fire on a context switch, but from guest to VMM there is none. **mote always has a context switch between guest and kernel process, so ordinary IBPB covers it, but only if switched on by prctl.** A signal handler or gift code *in the guest's own process* has no switch: nothing secret may be there. [I]

### Questions
* Does `PR_GET_SPECULATION_CTRL` in a running worker say force-disabled? Is there a test? What does it cost per stop?
* Does each tenant (all workers plus its kernel process) have a core cookie of its own, and does a restored or reused worker get a new one?
* Which guest-supplied indices in the kernel go through a masked index?
* What does the server do on a host that says "Vulnerable"? Silence is "silently wrong".
* Are workers reused between tenants (pool)? Then the predictor state goes along unless a barrier is issued: `PR_SPEC_DISABLE` by the task itself issues one at once (`ib_prctl_set`, `if (task == current) indirect_branch_prediction_barrier()`). [V code, I use]

### Our fault
None of this. Licence: GPL-2.0 documents and code: quote, don't copy.

## 9. Memory protection keys as a wall

### Sources
* PKU Pitfalls (USENIX Security 2020): https://www.usenix.org/system/files/sec20fall_connor_prepub.pdf [read]
* Garmr (arXiv 2110.04788; EuroSys 2022 under another title): https://arxiv.org/pdf/2110.04788 [read section 4]
* Jenny (USENIX Security 2022): https://usenix.org/system/files/sec22summer_schrammel.pdf [read in part]
* ERIM (USENIX Security 2019): text read in part. Hodor (ATC 2019): https://www.usenix.org/system/files/atc19-hedayati-hodor.pdf [opened, judged through Garmr's section 4]

### Threat model
[V] Code in the same process is hostile; it must not run `wrpkru`/`xrstor` with values of its own. The kernel is trusted, **but works as a "confused deputy"**: it doesn't know the inner wall.

### The faults, all against ERIM and Hodor [V]
1. `process_vm_readv/writev` on oneself: respects page permissions, ignores keys. `ptrace` from another thread, `/proc/self/mem`: ignore both.
2. Two mappings of the same memory, one writable, one executable; or a file mapped executable and written with `write`. "marking a memory mapping as non-writable" doesn't make memory immutable.
3. `mremap` puts two harmless pages side by side; a forbidden instruction appears across the border.
4. `sigreturn` restores PKRU from a frame the attacker writes. Signal delivery also spills trusted registers onto an unprotected stack.
5. A seccomp filter of the attacker makes `pkey_mprotect` "succeed" without doing anything.
6. Races: scan first, then make executable (or the reverse). Right order: neither writable nor executable, scan, then executable.
7. A process-wide flag "this call comes from trusted code", used by another thread in that moment.
8. Hodor's code didn't watch `xrstor` at all; its debug registers can't be updated on all threads at once (Garmr).
9. Jenny adds: `madvise(MADV_DONTNEED)`, `brk`, `userfaultfd` act on pages regardless of the key.
10. Checking by a tracer: it reads a pointer argument, allows the call, **the kernel reads it again**. No inspection by pointer is safe if the host kernel then executes the call.

### Practices
* [V] ERIM: a switch costs 11 to 260 cycles, under 1% for 100,000 switches per second (authors). Safe `wrpkru` only if followed by a check of the value; binary inspection for all others.
* [V] Jenny: comparison of the ways to intercept calls, their own kernel module, 0 to 5% on nginx (authors).
* [I] For mote: **keys are no wall against native guest code**, unless each executable page is scanned and frozen, and that breaks every JIT in a guest. They are good for two things: guarding our own handler data against *accidents*, and the test tool of V8 (section 5, practice 6).

### Questions for mote (valid without keys, since we too keep something in the guest's process)
* Can the guest forge a signal frame and come back through our `rt_sigreturn` with registers, mask or state we didn't write? Who validates the frame: we, on a copy?
* Can the guest map the memfd a second time, or with other rights? (`mmap` of the inherited descriptor, `/proc/self/fd`, `/proc/self/map_files`, `mremap` with old size 0 on a shared mapping)
* Which host calls does the filter let the guest process run by itself, with what pointers? A pointer argument is never checked, so are all of them harmless for *any* memory content?
* What do `madvise`, `MADV_DONTNEED`, `munmap` on our own pages do, and who gets the fault afterwards?
* Is there a flag "the call comes from our code"? Per thread, and out of the guest's reach?

### Our fault
Class 10 and 7 are relatives (state of the attacker used after a check), but not the wrap. ERIM's code: licence not checked.

## 10. Timing through shared pages

### Sources and facts
* **Flush+Reload** (USENIX Security 2014): https://www.usenix.org/system/files/conference/usenixsecurity14/sec14-paper-yarom.pdf . Attacker and victim share a *read-only* page; `clflush`, wait, time the reload: cache line precision, across cores by the shared last level. Recovered on average 96.7% of the bits of an RSA key across VMs (98.7% on the same OS) from one signature or decryption. [V]
  Their advice: not sharing helps; page merging is to be off in public clouds; coarse clocks don't help much, since a counting thread is a clock; crypto must run in constant time. [V]
* **Page Cache Attacks** (https://arxiv.org/abs/1901.01161 , abstract read): whether a page of a file is in the host's page cache tells what others read; 4 KB precision, no special CPU feature, across cores. [V]
* **Remote memory deduplication attacks** (https://arxiv.org/abs/2111.08553 , abstract read): merged pages are copied on write, and the longer write tells that the same content exists elsewhere; up to 34.41 bytes per hour over the internet; "must also be considered a security risk if only applied within a single security domain". [V]

### What it means for mote [I]
* Copies made from one template share frames read-only. Between copies of the **same** tenant that is the product. Between tenants that share a public image, one sees which lines of `libcrypto`, `python` or the kernel tables the other runs. Cheap to do in native code with `clflush` and `rdtsc`.
* The first write to a shared page is slower: a clean/dirty oracle, only within the template.
* The page cache of image files is shared even if the memfd isn't.

### Practices
1. Share frames only within a tenant by default; sharing across tenants is a named option with the risk written beside it. Cost: one copy of the touched image pages per tenant.
2. Before a template is shared, no secret in it: keys, seeds, tokens, `AT_RANDOM`, ASLR offsets (Chromium's zygote has the same layout problem).
3. Never merge pages: no `MADV_MERGEABLE`; check `/sys/kernel/mm/ksm/run` at start and warn if on. For memory shared by other means than KSM the same effect holds.
4. Guest calls that tell cache presence of host files (`mincore`, `preadv2(RWF_NOWAIT)`, `cachestat`) must be answered from our own state.

### Questions
* For any physical frame mapped in processes of two tenants: which code or secret-dependent data can lie in it? Is there a test that lists such frames and finds none?
* Is the store of image layers read through one host page cache by all tenants, and can a guest time it?

## Most valuable for a design like mote's (in order)

The order and the transfer to mote are inference [I]; the facts are cited in the sections.

1. **Every word of a shared page is read once into an owned value, then checked in a release-mode check, and only the copy is used.** One type/function for access, no other way in. Rule and wording: V8 `SBXCHECK` and `avoid-sandbox-toctou.md` (section 5).
2. **Bounds that can't wrap or can't be expressed**: decode offset and length into narrow fields (V8 `BoundedSize`), or `checked_add`/`len <= SIZE - off`; `overflow-checks = true` in release for the crates that read shared pages; clippy's arithmetic lints there. **This stops our fault**; cost: a few cycles per check (to be measured).
3. **Search for the twin of our fault now**: sums/products of guest counts, and checks that exist only as `debug_assert!`. Skia CVE-2023-6345 (wrap + debug-only assert, used in real attacks), V8 `20e89259` and `a6f88745`, Wasmtime (section 1) are the same pair.
4. **A fuzzer that changes exactly the word being read** (V8 trap fuzzer: key or `mprotect` fault, change, step, put back), with border values rather than uniform random ones, a u128 oracle for each check, exhaustive runs on small word sizes, and our fault planted again as control. That 5 million rounds missed it was most likely a matter of the values drawn, not of their number [I].
5. **`prctl(PR_SPEC_INDIRECT_BRANCH, FORCE_DISABLE)` in workers and kernel process, a core-scheduling cookie per tenant, and a report of the host's state.** On a default Linux host, seccomp doesn't switch this on any more; without our prctl there is no IBPB between tenants. Measure the cost per stop.
6. **No frames shared between tenants by default**, no page merging, nothing secret in templates: Flush+Reload took RSA keys through read-only pages.
7. **Reset the CPU state on each entry into our code**, and validate signal frames on a copy: the direction flag broke Native Client, `sigreturn` broke ERIM and Hodor.
8. **Verifier and decoders: refuse the unknown.** Allow-list, a second independent decoder, one check function for all paths, a corpus of others' faults (0x66 on branches: NaCl 2009 and LFI 2026; BT with register offset; instructions that write two operands).
9. **Impossible message = the tenant's machine dies**; our kernel process is itself confined as if taken over (Rule of 2), one per tenant; each forbidden host call has a death test run inside the real worker.
10. **Outsiders and speed of repair**: a prize or contest (NaCl's found the overflow class and 12 faults of one team in weeks), a written list of what counts as a vulnerability, and a target in hours for host, CPU and dependency fixes (Workers: under 24 h).

### Not covered or not reachable
Chromium bug reports behind sign-in (Mojo handle faults), the NaCl contest's issue list, AMD's TSA bulletin, the amounts of Chrome's reward programme. Papers ERIM, Hodor, Jenny and the Workers paper were read in part. No code was run; no figure here was measured by us.
