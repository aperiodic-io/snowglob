# snowglob: prior art, numbers, and an honest novelty check

*Read this as a report of its day. The engines for RISC-V programs (JIT and interpreter), exact replay and ARM hosts were taken out in December 2026 ([removal.md](lab/removal.md)); where it compares snowglob with others, it compares that older snowglob.*

Compiled 2026-12-24 from primary sources (papers, project READMEs, vendor pages, live endpoints).

**Evidence tags**

- **[V]** I opened the primary source and read the number there.
- **[V-self]** As [V], but it is a vendor's or author's claim about their own system, without independent reproduction.
- **[U]** Not verified at source: I saw it only in a search summary, a secondary write-up, or recall. Do not quote it externally.
- **[I]** My inference or arithmetic, not a published number.

No numbers here come from snowglob itself. Hardware differs in almost every row, so ratios between rows are indicative only.

## 0. What matters most

1. **The product thesis is taken; the mechanism is partly open.** *PicoVMs / Picobox* (arXiv 2612.16603, Dec 2026) already runs unmodified OCI images on a tiny Rust kernel as *deterministic, branchable* machines, persisting by journalling external events and replaying. It cold-starts in 1.58 ms at about 1 MB per idle environment. It needs KVM and x86-64. That is the main gap left for snowglob.
2. **The mechanism also has a close relative.** *Risky* (Rust, v0.10) runs RV64IMAFDC Linux binaries in-process with no KVM. It creates an instance in 17.7 µs, makes a copy-on-write clone in 4.3 µs, and checks JIT output block by block with Z3 (offline). It has no threads, child processes, networking or OCI support, and its docs say to add OS isolation around hostile code.
3. **"A machine is a value" is DartEMU's published slogan**, almost word for word. Do not present it as ours.
4. **50x over Vers is reachable on machine creation, not end to end.** 261 µs / 50 = 5.2 µs, which Risky (4.3 µs) and libriscv (about 1 µs) already reach for small guests. End to end is 3.34 ms and mostly network and durability, which no VMM design makes 50x faster.
5. **CPU speed is the bill.** Best published RV64->x86-64 on SPEC CPU2017: 1.76x native (INT) with LLVM-quality translation; QEMU-user is 3.02x (INT) and 13.7x (FP). A software TLB comes on top.
6. **Removing timers does not solve Spectre.** Cloudflare froze timers and banned threads, and was still attacked with a remote timer: 120 bit/h in 2021, and up to 12 bit/s in production in later work.
7. **Verifying Cranelift's output is well motivated.** Two CVSS 9.9 Cranelift sandbox escapes were published in October 2026, one present on aarch64 since 2020. Formal verification of lowering rules missed an April 2026 critical because the model was stale.
8. **"Unmodified riscv64 OCI images" has holes.** Docker's official `node` image has no riscv64 build, and Ubuntu 25.10+ requires RVA23 (includes the vector extension), which an RV64GC guest cannot run.

## 1. The target: burst.vers.sh

Read on 2026-12-24 from the site bundle and its public JSON endpoints ([stats](https://burst.vers.sh/api/console/stats), [fighters](https://burst.vers.sh/rally/fighters)).

| Metric | Value | Notes |
|---|---|---|
| Boot p50 / p95 / max | 255 / 325 / 476 µs [V-self] | 120 live samples over 298 s; matches the 261/337 µs we were given |
| "Warm" p50 | 286 µs [V-self] | Not faster than cold |
| Probe round trip | about 3.0-3.8 ms in the samples I saw [V-self] | Consistent with the quoted 3.34 ms e2e |
| Fleet capacity | 5,000 boots/s, 2 hosts [V-self] | Benchmark figure; the live rate was 102.8/s |
| Snapshot (`/work` + shell state) | "~1-3 microseconds" [V-self] | Not whole-machine RAM |
| Shape | 1 vCPU, 512 MiB RAM, 1 GiB disk [V-self] | "Custom hypervisor and KVM kernel layer", bare metal |
| Isolation | KVM + chroot + seccomp + no core sharing between tenants [V-self] | |
| Durability | Replicated across hosts before the call returns [V-self] | |
| Same-page probe of E2B | cold p50 1,148 ms [V-self] | Vers probes a competitor from its own host; its own boot figure excludes network, as the page admits |

CPU model is not published. **Consequences [I]:** Vers already markets checkpoint, undo, branching and OCI images, so those are not differentiators by themselves. Its weaknesses are the bare-metal/KVM requirement, a custom KVM layer in the TCB, and no published determinism or replay. Its strength is native CPU speed, where snowglob loses.

## 2. KVM microVMs, unikernels, VM fork

| System | Result | Hardware | Source |
|---|---|---|---|
| Firecracker | <=125 ms InstanceStart to `/sbin/init`; <=5 MiB VMM overhead (1 vCPU/128 MiB); compute >95% of bare metal (that test is marked "pending") [V-self] | m5d.metal, m6g.metal | [SPECIFICATION.md](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md) |
| Firecracker paper | 125 ms, <5 MB, 150 microVMs/s/host [V] | EC2 m5d.metal | [NSDI'20](https://www.usenix.org/system/files/nsdi20-paper-agache.pdf) |
| Firecracker, third party | 134 ms boot-to-exit, 46.8 MiB RSS; 9.41 ms snapshot restore, 3.0 MiB [V] | Ryzen 5 3600 | [Risky BENCHMARKS](https://github.com/AminRezaei0x443/risky/blob/main/BENCHMARKS.md) |
| Firecracker, third party | 156 ms cold `true` (15 ms device setup, 118 ms Linux boot) [V] | 2x Xeon Silver 4314 | [PicoVMs](https://arxiv.org/abs/2612.16603) |
| Cloud Hypervisor | "Marginally faster" than pre-configured Firecracker [V]; no current number found | m5d.metal | NSDI'20 |
| Unikraft | Guest boot under 1 ms; total 3 ms (Solo5/Firecracker) to 40 ms (QEMU) [V] | i7-9700K | [EuroSys'21](https://arxiv.org/abs/2104.12721) |
| Unikraft Cloud | Cold start <10 ms; one million *mostly sleeping* VMs on a server, about 12 TB of snapshots [V-self] | "Commodity server" | [InfoQ](https://infoq.com/news/2026/03/qcon-million-sandboxes-server/) |
| LightVM | 2.3 ms unikernel boot; 8,000 guests; 3.6 MB running footprint [V] | Xeon E5-1630 v3; density on 4x Opteron 6376 | [SOSP'17](https://www.cs.utexas.edu/~witchel/S25-380L/papers/manco17sosp-lightvm.pdf) |
| Hyperlight | New VM in 1-2 ms (2024); 0.9 ms per call on a **pre-warmed** VM (2025) [V-self] | Not stated | [2024](https://opensource.microsoft.com/blog/2024/11/07/introducing-hyperlight-virtual-machine-based-security-for-functions-at-scale/), [2025](https://opensource.microsoft.com/blog/2025/02/11/hyperlight-creating-a-0-0009-second-micro-vm-execution-time/) |
| hyperlight-unikraft | Unmodified Linux programs; Python hello from snapshot 22 ms vs 17 ms native; numpy/pandas/sklearn script 45 ms vs 1,119 ms [V-self] | Not stated in the part I read | [CNCF, Nov 2026](https://www.cncf.io/blog/2026/11/09/run-linux-applications-in-hypervisor-isolated-micro-vms-with-hyperlight/) |
| **Picobox** | Cold start 1.58 ms (0.65 VMM + 0.55 kernel and `true`); 0.99 MB per idle Python env; 0.78 MB per branch; 25.6k launched in 30 s [V-self] | 2x Xeon Silver 4314, 256 GB | PicoVMs |
| Picobox branch | Paper: 2.3-3.4 ms for 64 MB-2 GB of state. Current README: 0.73 ms (1.3 ms at 2 GB) [V-self] | Same; README hardware not stated | [README](https://github.com/picovm/picobox) |
| Zeroboot | Fork p50 0.79 ms, p99 1.74 ms, ~265 KB each; fork + Python exec ~8 ms; prototype, serial I/O only [V-self] | Not in the README section I read | [repo](https://github.com/zerobootdev/zeroboot) |
| forkd | "100 microVMs in 101 ms", live branch 56 ms [U]. The repo has since become "Sandstorm" and that text is gone; it now reports about 84-100 ms warm-template starts [V-self] | | [repo](https://github.com/deeplethe/forkd) |
| SnowFlock | VM clone in 600-800 ms regardless of VM size, across hosts; clones needed about 40 MB for a 1 GB footprint [V] | 32 hosts, 4x Xeon 3.2 GHz cores, gigabit | [EuroSys'09](https://www.cs.cmu.edu/~satya/docdir/lagar-cavilla-eurosys-snowflock-2009.pdf) |
| Potemkin | Flash clone 521 ms, mostly control plane; projected well under 30 ms [V] | 2.8 GHz Xeon, 2 GB | [SOSP'05](https://cseweb.ucsd.edu/~savage/papers/Sosp05.pdf) |
| KylinX | Unikernel fork about 1.3 ms vs about 1 ms Linux process fork [V] | Xeon E5-2640 | [ATC'18](https://www.usenix.org/system/files/conference/atc18/atc18-zhang-yiming.pdf) |
| SEUSS | Cold 7.5 / warm 3.5 / hot 0.8 ms (NOP JS); 54,000 cached contexts vs 3,000 containers in 88 GB; 2 MB snapshot captured in ~400 µs [V] | 2x Xeon E5-2660 | [EuroSys'20](https://www.cs.bu.edu/~jappavoo/Resources/Papers/seuss.pdf) |
| Catalyzer | Best case under 1 ms, using `sfork` on gVisor. Abstract only; the often quoted 0.97 ms is [U] (PDF unreachable) | | [ASPLOS'20](https://asplos.hosting2.acm.org/wp/wp-content/uploads/2020/abstracts/paper_5_0.html) |
| REAP | Prefetching the recorded working set cuts cold start 3.7x on average [V] | 2x E5-2680 v3, SATA SSD | [ASPLOS'21](https://arxiv.org/abs/2101.09355) |
| FaaSnap | 2.0x faster than Firecracker snapshots, 1.4x than REAP; 3.5% slower than fully cached [V] | c5d.metal, NVMe | [EuroSys'22](https://www.sysnet.ucsd.edu/~voelker/pubs/faasnap-eurosys22.pdf) |
| Lambda containers | On average 6.4% of image data is needed at startup [V] | AWS production | [arXiv](https://arxiv.org/abs/2305.13162) |

**Lessons.**

- Below about 2 ms, KVM fd/vCPU creation, page-table population and control plane dominate, not guest boot. snowglob skips the first two.
- Restore latency is not usable latency. Working-set faults follow. After a Picobox branch, overwriting 64 MB took 99 ms instead of 10 ms, about 5.4 µs per 4 KiB page [V]. O(1) clone defers cost, it does not remove it. **Report clone + first useful work.**
- Clones share secrets and RNG state ([AWS paper](https://arxiv.org/abs/2102.12892)). A deterministic design makes this certain unless clones are reseeded through a logged event.
- "Needs KVM" is weakening as an objection. Firecracker can now also run on [Nitro Sandboxes](https://firecracker-microvm.github.io/) without bare metal or nested virtualisation [V-self]. It remains true for laptops, CI containers and this sandbox, where `/dev/kvm` is absent.

## 3. SFI, Wasm and isolates

| System | Result | Hardware | Source |
|---|---|---|---|
| NaCl | Validator <600 C statements, about 6 KB of code [V] | Core 2 era | [S&P'09](https://research.google.com/pubs/archive/34913.pdf) |
| NaCl 64-bit | <7% average on x86-64, <5% on ARM (stores and control flow) [V] | Core 2 Quad 2.4 GHz; Cortex-A9 | [Security'10](https://www.usenix.org/legacy/event/sec10/tech/full_papers/Sehr.pdf) |
| **NaCl for JITs** | V8 and Mono *inside* the sandbox; the runtime validates dynamically generated code **before installing it**. One configuration averages 51-60% slowdown, 196% worst [V] | | [PLDI'11](https://research.google.com/pubs/archive/37204.pdf) |
| LFI | 6.4% (M1) / 7.3% (T2A) geomean on compatible SPEC 2017; verifier core 300 lines of Rust, about 34 MB/s; tens of thousands of 4 GiB sandboxes per address space [V] | M1, GCP T2A | [ASPLOS'24](https://zyedidia.github.io/papers/lfi_asplos24.pdf) |
| LFI switching | Syscall 26 ns vs Linux 160 ns vs gVisor systrap 12,019 ns; pipe 48 / 2,494 / 22,899 ns [V] | T2A | same |
| LFI x86-64 | 7.1% full, 5.5% stores only, 4.4% jumps only [V-self] | Not on slide | [LLVM'25 slides](https://llvm.org/devmtg/2025-10/slides/technical_talks/garkinfel_yedidia.pdf) |
| **DeCl** | *Determinism* enforced by a machine-code verifier. Metering overhead: timer-based ~19%, branch-based 20-40%. Load, run and exit an empty program: 2 µs (7950X), 15 µs (M2) [V] | Ryzen 9 7950X, M2 | [OSDI'25](https://www.usenix.org/system/files/osdi25-yedidia.pdf) |
| Wasmtime 24 (Cranelift) vs native | +56.3% (x64) / +82.2% (A64); with fuel metering +76.5% / +109%, on the Wasm-compatible SPECint 2017 subset [V] | same | same, Table 4 |
| Wasmtime | SpiderMonkey.wasm instantiation 2 ms -> 5 µs with CoW images, lazy tables and pooling [V-self] | Not stated | [blog](https://bytecodealliance.org/articles/wasmtime-10-performance) |
| Lucet | Instantiate <50 µs [V-self]; discontinued | Not stated | [Fastly](https://www.fastly.com/blog/announcing-lucet-fastly-native-webassembly-compiler-runtime) |
| Segue / ColorGuard | Segue removes 44.7% of Wasm's overhead on SPEC 2006; MPK colouring packs up to 15x more instances (218,716 allocated) [V] | i9-13900KS fixed at 2.2 GHz | [ASPLOS'25](https://cseweb.ucsd.edu/~dstefan/pubs/narayan:2025:segue.pdf) |
| Faaslets | 5.2 ms cold, 0.5 ms from a Proto-Faaslet; 90 KB each; >100K per host [V] | Xeon E3-1220, 16 GB; a single E5-2660 for some tests | [ATC'20](https://www.usenix.org/system/files/atc20-shillaker.pdf) |
| Browser Wasm | 45% (Firefox) / 55% (Chrome) slower than native on SPEC [V] | Xeon E5-1650 v3 | [ATC'19](https://www.usenix.org/system/files/atc19-jangda.pdf) |
| Cloudflare isolates | About 5 ms start is the figure Bytecode Alliance quotes for JS isolates; about 3 MB vs 35 MB for a Node Lambda (2018) [V-self] | Not stated | [2018 post](https://blog.cloudflare.com/cloud-computing-without-containers/) |

**Lesson.** For CPU speed plus software isolation, LFI-style native execution beats emulation by an order of magnitude in *overhead* (7% versus at least 76%). snowglob must justify emulation with things LFI lacks: a real MMU per process, `fork`, unmodified binaries, page-level value semantics and host-ISA independence. If the workload can be recompiled, a reviewer will ask why not LFI/DeCl.

## 4. Software ISA machines

| System | What it is | Numbers |
|---|---|---|
| **[Risky](https://github.com/AminRezaei0x443/risky)** | RV64IMAFDC in-process, Rust; Linux syscall subset; interpreters + JIT; CoW instances; capability checks; experimental Cranelift tier | Instance 17.7 µs; clone of 256 pages 4.3 µs; first write to a shared page 1.7 µs; restore from serialised snapshot 38.65 ms; hello as a process 1.46 ms / 2.4 MiB. Ryzen 5 3600 [V-self] |
| ditto, speed | Its interpreter is 4.3-5.9x slower than libriscv's; QEMU-user beats its cold JIT by 1.2-2.5x on longer runs. **Sparse/CoW memory makes its JIT 1.7-22x slower** than flat memory (fib 24.9 -> 546 ms, SHA-256 35 -> 616 ms) because accesses go through helper calls [V-self, ratios I] | |
| **[libriscv](https://github.com/libriscv/libriscv)** | Embeddable RISC-V sandbox, CoW forks, shared execute segments | 3 ns VM call; ephemeral VM per request about 1 µs; <40 KB for a small program; CoreMark 38,223 translated vs 41,382 native (92%) on a 7950X [V-self]. Its [SECURITY.md](https://github.com/libriscv/libriscv/blob/master/SECURITY.md) says **do not use binary translation, or Linux filesystem/socket syscalls, in production** [V] |
| [evanphx/riscv-emu](https://github.com/evanphx/riscv-emu) | Rust full-system RV64 Linux, Cranelift + direct JIT, inline TLB, deterministic mode, CoW snapshots, HTTP "continuations" | Restore 3.0 ms; warm continuation 2-5 ms; ~65 ms per command end to end; Linux boot 61 MIPS overall [V-self] |
| [DartEMU](https://github.com/LeeMatthewHiggins/DartEMU) | TinyEMU port, "A machine is a value", agent sandbox API | Restore 29 ms vs 1.1 s boot; ~90-160 MIPS [V-self] |
| [unkernel](https://github.com/pithings/unkernel) | Real Linux 7.x compiled to Wasm; aarch64 user code emulated | Prompt in 0.3 s; getppid 172 ns (native 110, qemu-user 320); fork+exit+wait 57 µs (native 73); interpreter 250-300 MIPS; JIT 1.6-2.3x that [V-self] |
| [Cartesi Machine](https://github.com/cartesi/machine-emulator) | **Deterministic RV64GC Linux machine** with forking, snapshots, Merkle-hashed state | Determinism, forking and serialisation confirmed [V]; I found no speed number |
| rv8 | RV64->x86-64 JIT, static register map | See section 9 |
| R2VM | Rust RV64 DBT simulator | >400 MIPS without timing models [V] ([paper](https://arxiv.org/abs/2005.11357)) |
| [RVVM](https://github.com/LekKit/RVVM) | Tracing RISC-V JIT | Claims "faster than QEMU TCG", no number [V-self] |
| [rv32emu](https://github.com/sysprog21/rv32emu) | RV32 tiered JIT | No current figure retrieved |
| [Blink](https://github.com/jart/blink) | Tiny x86-64-linux emulator | Claims wins over qemu-x86_64 on some workloads [V-self] |
| [container2wasm](https://github.com/container2wasm/container2wasm) | OCI image -> Wasm via emulator + Linux; recommends x86_64/riscv64 images | No timing in README |
| WebVM / CheerpX | x86->Wasm JIT, Linux syscall emulation, block-streamed disk | [Posts](https://labs.leaningtech.com/blog/webvm-20) I read give no slowdown figure |
| ckb-vm, PolkaVM, SP1, RISC Zero | Deterministic RISC-V in blockchains/zkVMs | Proving is orders of magnitude slower than native [V] ([arXiv](https://arxiv.org/abs/2508.17518)). ZisK "1.5 GHz" AOT emulation is [U] |

### Software TLB literature

- **[Embra](https://www.cs.utexas.edu/~witchel/pubs/SIGMetrics96-embra.pdf) (SIGMETRICS'96)** is the direct ancestor. A complete MIPS machine run by DBT with a software-MMU relocation array: 8 instructions, 8 cycles per access, so "at least a factor of 3 or 4" slowdown; 7-20x with cache modelling [V]. 3-9x without caches comes from course notes [U].
- QEMU system mode spends **38.1%** of emulation time on memory emulation, even with its software TLB ([IBM, TOPLAS](https://research.ibm.com/publications/optimizing-memory-translation-emulation-in-full-system-emulators)) [V].
- [Captive](https://www.usenix.org/system/files/atc19-spink.pdf) (ATC'19) uses the *host* MMU through virtualisation and beats QEMU 2.21x on SPEC 2006 INT [V]. Not available without KVM.
- [Gamozo's vectorised emulator](https://gamozolabs.github.io/fuzzing/2018/11/19/vectorized_emulation_mmu.html) is the best practitioner account: six soft-MMU generations; differential restore; 256-byte pages to reduce reset work; page tables shaped for the JIT; a flat mapping gave good JIT speed but terrible VM start time, so he returned to soft page tables [V].
- riscv-emu's logs are current negative results: 256- or 1,024-entry split TLBs lost badly on conflicts (0.554 s / 0.297 s vs 0.128 s for the original), and pinning the TLB base in a register was mixed [V].

## 5. Library OS and user-space kernels

- **[gVisor](https://gvisor.dev/blog/2023/04/28/systrap-release/)** is the reference for a memory-safe reimplementation of Linux. The systrap platform needs no KVM. Null syscall measured by LFI: about 12 µs vs 160 ns native on T2A [V]. It has mature checkpoint/restore; Modal reports restore about 2.5x faster than a normal start [V-self] ([post](https://modal.com/blog/mem-snapshots)). The Sentry still issues a filtered set of host syscalls, and guest instructions run natively.
- **[TimeTravelContainer](https://arxiv.org/abs/2611.32255)** (NVIDIA, Nov 2026) extends gVisor to live-fork a whole container (processes, memory, files, network) CoW, rootless, on Linux, macOS and WSL2. 86.5 s -> 1.03 s (84.1x) on a 2x Xeon Platinum 8270 EDA workload [V]. So "fork anything, on any host, no KVM" is published already, at far higher latency than we target.
- **[Drawbridge](https://web.eecs.umich.edu/~ryanph/jhu/cs718/spring18/readings/drawbridge.pdf)** (ASPLOS'11): Windows library OS over a narrow ABI; <16 MB working set, 64 MB disk; Excel snapshot <4 MB vs ~150 MB for a VM [V]. The 45-call ABI figure is [U].
- **[WALI](https://arxiv.org/abs/2312.03858)**: a thin Linux syscall interface for Wasm; typically under 1% of execution time is spent in the interface [V]. Programs need recompilation.
- **[Hermit](https://developers.facebook.com/blog/post/2022/11/22/hermit-deterministic-linux-testing/)**: deterministic Linux by syscall interposition in Rust. Futexes had to be reimplemented rather than passed through [V].
- **[Sandlock](https://arxiv.org/abs/2605.26298)**: Landlock + seccomp; about 5 ms startup, about 530 µs per CoW fork, Ryzen 5 5500U [V]. Shares the host kernel.
- **[Virtines](https://arxiv.org/abs/2104.11324)** and **[Dandelion](https://arxiv.org/abs/2505.01603)**: function-granularity isolation. Dandelion reports sandboxes in 100s of µs, or under 90 µs with CHERI [V].

**Lesson.** Compatibility is the long pole. Picobox's agent tasks together use 217 distinct Linux syscalls. It implements 165 and passes 98.7% of 1,067 tasks [V]. That is a concrete syscall budget and an acceptance test to copy.

## 6. Persistent, deterministic and replayable machines

| System | Idea it already had | Number |
|---|---|---|
| KeyKOS / [EROS](https://sites.cs.ucsb.edu/~chris/teaching/cs290/doc/eros-sosp99.pdf) | The whole OS state is persistent; periodic consistent checkpoint; consistency check before commit | Snapshot <50 ms at 256 MB RAM; CoW projected to about 1 ms; process creation 0.664 ms [V] |
| Phantom OS | Orthogonal persistence: applications do not notice restart | [Docs](https://phantomdox.readthedocs.io/en/latest/), no number |
| [Aurora](https://rcs.uwaterloo.ca/pubs/sosp21-aurora.pdf) (SOSP'21) | Single-level store on FreeBSD | Checkpoints every 10 ms [V] |
| [Determinator](https://www.usenix.org/legacy/event/osdi10/tech/full_papers/Aviram.pdf) (OSDI'10) | Kernel that enforces determinism; private workspaces, snapshot and merge | About 35% cost for deterministic pthreads on one benchmark at a 10M-instruction quantum [V] |
| [dOS](https://www.usenix.org/legacy/event/osdi10/tech/full_papers/Bergan.pdf) (OSDI'10) | Deterministic process groups; log only external input | Mixed, workload dependent |
| [ReVirt](https://www.usenix.org/legacy/event/osdi02/tech/full_papers/dunlap/dunlap.pdf) (OSDI'02) | **Log inputs, replay the VM** | Logging adds 0-8%; 0.04-1.4 GB/day [V] |
| [rr](https://arxiv.org/abs/1705.05937) | Record/replay on stock CPUs, one core at a time | Record 1.49x-7.85x; <2x excluding `make` [V] |
| [Antithesis](https://antithesis.com/blog/deterministic_hypervisor/) | Deterministic hypervisor (bhyve fork), instruction-count clock, one core per VM, state-tree exploration | Hardware retired-instruction counters miscount "about one in a trillion"; threshold interrupts arrive late [V-self] |
| [Urbit](https://media.urbit.org/whitepaper.pdf) | State is a pure function of its event log, plus snapshots | |
| [Nyx](https://www.usenix.org/system/files/sec21summer_schumilo.pdf) / [Nyx-Net](https://arxiv.org/abs/2111.03013) | Whole-VM reset through a *stack* of dirty pages, not a bitmap scan | "Thousands" of resets/s; Nyx-Net about 10x faster than Agamotto [V] |
| [On-demand-fork](https://www.cs.purdue.edu/homes/pfonseca/papers/eurosys21-odf.pdf) | Share page *tables* as well as pages | 0.10 ms at 1 GB (65x), 0.94 ms at 50 GB (270x); EPYC 7302P [V] |
| [µFork](https://arxiv.org/abs/2509.09439) | CHERI single-address-space fork | 54 µs, 3.7x faster than a traditional fork [V] |
| Picobox | Lamport-style clock, 1 vCPU cooperative scheduling, event journal | Every passing task replayed identically; median journal 119 MB CLI, 282 KB OSWorld apps, 6.4 KB AppWorld; replaying 9.5 MB took 2.2 s vs 169 ms from a checkpoint [V-self] |

**Lessons.**

- "Durability = log + replay" dates from 2002. Its known flaw is recovery time proportional to work done; snowglob replays at *emulated* speed, so it is worse. **Checkpoints are required, not optional.**
- Emulation has a real advantage over Antithesis here. Counting instructions in software is exact and needs no PMU. That is one of the best arguments for our design.
- Downloads dominate journals. Content-address large network inputs instead of logging their bytes.
- Single-vCPU is defensible: Picobox measured a median speedup of only 2.2% from a second core on its agent tasks [V].

## 7. Verification of generated code

- **Validate before running:** NaCl (2009) and its JIT extension (2011) established it. We are not first.
- **[RockSalt](http://www.cse.psu.edu/~gxt29/papers/rocksalt.pdf)** (PLDI'12): NaCl checker proven in Coq, about 1M instructions/s, as fast as Google's [V].
- **[VeriWasm](https://www.ndss-symposium.org/wp-content/uploads/ndss2021_5B-3_24078_paper.pdf)** (NDSS'21): static verifier for *Lucet/Cranelift output*, using abstract interpretation; run on Firefox and 103 Fastly client binaries; caught 11 seeded or historical SFI bugs [V]. This is the nearest template for "check Cranelift's machine code independently".
- **[LFI verifier proof](https://arxiv.org/abs/2508.15898)** (2025): the whitelist verifier was co-designed for SMT. Earlier LFI versions had soundness bugs from innocent-looking whitelisted instructions [V]. A small verifier can still be wrong.
- **[Crocus](https://www.cs.cornell.edu/~avh/veri-isle-preprint.pdf)** (ASPLOS'24) found 2 new bugs and reproduced 3, but verified only 19.8% of the lowering rules invoked by the Wasm reference tests. **[Arrival](https://cs.wellesley.edu/~avh/scaling-isa-preprint.pdf)** (OOPSLA'25) verifies 97.8% of in-scope AArch64 rules within 11 minutes [V]. Both cover instruction selection only, not register allocation or the mid-end.
- **Risky** proves each JIT block equivalent to the guest block with Z3. That is stronger than safety checking, but it is an offline tool; it excludes fault paths, the AArch64 backend and its direct emitters [V].
- **[SafeJIT](https://arxiv.org/abs/2611.28436)** (Nov 2026): a small speculating JS JIT with a Lean 4 proof down to the binary [V, abstract].

### Cranelift security history

| Advisory | Date | Bug |
|---|---|---|
| [CVE-2021-32629](https://nvd.nist.gov/vuln/detail/CVE-2021-32629) | 2021 | x86-64 codegen bug with sandbox-escape potential (details [U]) |
| A 2023 x86-64 lowering CVE, 9.9 | 2023 | Address-mode lowering escape; reproduced by Crocus in <1 s [V] |
| [CVE-2026-34971](https://bytecodealliance.org/articles/wasmtime-security-advisories) | Apr 2026 | aarch64 heap-access miscompile. One of 12 advisories, 11 found with LLM tools; the formal model had not been updated for the changed rules [V] |
| CVE-2026-34944 | Apr 2026 | x86-64 `f64x2.splat` load outside the sandbox (moderate) [V] |
| [CVE-2026-115889](https://api.osv.dev/v1/vulns/GHSA-897f-g5gm-fmxm) | Oct 2026 | SSA index bit-packing overflow -> arbitrary miscompile, **all architectures**, before v43 [V] |
| [CVE-2026-115893](https://api.osv.dev/v1/vulns/GHSA-mghf-wjfp-p5xm) | Oct 2026 | Huge `br_table` jumps to arbitrary code on aarch64; present since 2020 [V] |

Two of these are size-triggered. **Cap guest block, CLIF function and jump-table sizes** well below any encoding limit, whatever the verifier does.

### What the snowglob verifier must prove [I]

SFI verifiers are simple because the policy is "address = base + 32-bit offset". Ours is harder: a host pointer loaded *from the TLB* is dereferenced after a tag compare. The verifier must establish that (a) every host memory operand is a whitelisted context/TLB slot or a page pointer from entry *i* used only on the path dominated by a match on entry *i*, with a masked offset whose access width cannot cross the page; (b) loads use read tags and stores use write tags; (c) neither the pointer nor the compare result is spilled and reloaded through guest-influenced memory; (d) all branches land on verified instruction starts; and (e) calls go only to whitelisted helpers with the stack intact. Cranelift may split, hoist or reorder these pieces. Either emit the access as one opaque fixed-shape sequence or write a VeriWasm-style dataflow verifier. The first gives a checker in the hundreds of lines. **The safe-Rust code that fills the TLB is then also in the TCB.**

The verifier proves *containment*, not *correctness*. A miscompile that stays inside the snowglob breaks determinism and guest behaviour, and only differential testing against the interpreter catches it.

## 8. Spectre and side channels

**Claim to test:** no guest-visible timer means no Spectre. **Verdict: false as stated. True only as a rate limiter, and only while the guest's I/O timing is unobservable to the attacker.**

1. **In-process isolation is the worst case.** Google's V8 team concluded that untrusted code can build a universal read gadget for its own address space, with no known comprehensive software fix, and moved Chrome to process isolation ([paper](https://arxiv.org/abs/1902.05178)) [V].
2. **Timerless platforms have been attacked.** Cloudflare freezes `Date.now()` during execution and bans threads and shared memory. A remote timer plus amplification still leaked **120 bit/h** ([2021](https://arxiv.org/abs/2110.04751)), then **up to 12 bit/s at 99% accuracy in production** in [later work](https://blog.cloudflare.com/revisiting-spectre-attacks-on-workers/), using PLRU amplification and a WebSocket timer [V]. Its behaviour-based detector (DyPrIs) missed the attack because long-lived connections postponed isolation.
3. **NetSpectre** leaked 15 bit/h over a LAN and about 3 bit/h between Google Cloud VMs with no attacker code on the victim ([paper](https://arxiv.org/abs/1807.10535)) [V].
4. **Cloudflare's own position** is that nobody has fixed Spectre, VMs included. Timer removal is "step 1", followed by dynamic process isolation and periodic memory shuffling, now with V8 sandboxing and memory protection keys [V].
5. **Compiler defences cost real CPU.** Swivel's cheap modes are at most 10.3% / 6.1% on SPEC but probabilistic. Its deterministic modes are **47.3% / 96.3% geomean** ([paper](https://www.usenix.org/system/files/sec21fall-narayan.pdf)) [V].

**Specific to snowglob [I].**

- *Better than Workers:* a virtual clock driven by retired instructions carries no microarchitectural signal. Guest threads are serialised, so counter threads do not work. Fork is not a timer either.
- *Same exposure:* any snowglob with network access can timestamp its own packets remotely. Request/response latency is a timer even without guest-initiated networking. Many cheap clones help an attacker average out noise.
- *Worse:* **the TLB tag check is a textbook Spectre-v1 gadget.** On a mispredicted hit the JIT speculatively dereferences a stale page pointer. Make the address *data-dependent* on the comparison (cmov/mask to a poison page) rather than only control-dependent. Interpreter dispatch and indirect jumps are v2 targets.
- *Also shared:* page cache, deduplicated pages and a cross-tenant code cache are sharing channels. The code cache must be keyed on content, and hit/miss must not show up in virtual time.
- **Deployable stance:** one OS process per tenant (not per snowglob), seccomp to a handful of syscalls, no SMT sharing across tenants, no secrets in the worker address space, masked TLB hits, output released in batches at quantised times for no-network motes. State plainly that networked motes from different tenants must not share a process.

"Guest syscalls never become host syscalls" is a strong claim about *architectural* attack surface. It says nothing about side channels.

## 9. What emulation costs

| System, direction | Overhead or slowdown vs native | Workload, host | Source |
|---|---|---|---|
| **Instrew, RV64->x86-64** | +76% INT, +40% FP (1.76x / 1.40x) [V] | SPEC CPU2017 ref, Xeon | [VEE'21](https://home.cit.tum.de/~engelke/pubs/2104-vee.pdf) |
| **QEMU-user 5.2, RV64->x86-64** | +202% INT, +1,267% FP (3.02x / 13.7x) [V] | same | same |
| HQEMU, x86->x86 | +124% [V] | same | same |
| rv8, RV64->x86-64 | 2.62x at -O3; QEMU 4.57x [V] | 7-program suite, geomean | [CARRV'17](https://carrv.github.io/2017/papers/clark-rv8-carrv2017.pdf) |
| libriscv translated | about 1.08x (CoreMark only) [V-self, I] | 7950X | README |
| Static RV->x86 (LLVM thesis) | 1.2x / 1.3x on x86/ARM [U] | MiBench | [thesis](https://core.ac.uk/download/296901253.pdf) |
| Full system with software MMU | At least 3-4x in 1996; 38% of QEMU time today | sections 4 | |

**Expectation for snowglob [I]:** 2-3x on integer code with a good Cranelift tier and inline TLB, 1.5-2x with hoisted translations and an LLVM-quality AOT tier, 10-50x in the interpreter. FP is fast only if mapped to host SSE/NEON with RISC-V NaN canonicalisation and exact flags; softfloat is what costs QEMU 13.7x. Vector code from an RVA23 userland needs host SIMD mapping or it will be painful. Against KVM's near-native speed, **snowglob loses every CPU-bound benchmark**. It wins where machines are short-lived, idle, or branched often.

**Techniques, best evidence first**

- *Static register mapping.* RV64 has 31 GPRs and x86-64 about 13 usable. rv8 pins the hottest and keeps the rest in memory operands. AArch64 hosts can map nearly all. riscv-emu gained from caching six rather than four guest registers.
- *Whole-function/superblock translation.* Instrew's calling-convention and call/return changes together cut overhead by 43 percentage points, while translation time rose 140% [V].
- *AOT and persistent caches.* Image layers are content-addressed, so translations can be keyed by code-page hash. riscv-emu loads 30,000 cached blocks in about 25 ms [V-self]. A persisted cache must be **re-verified on load**; libriscv and Risky both trust theirs.
- *Fast tiering.* [TPDE](https://arxiv.org/abs/2505.22610) compiles 4.27x faster than Cranelift, with code 1.64x slower [V]. [Copy-and-patch](https://arxiv.org/abs/2011.13127) compiles 4.9-6.5x faster than V8's Liftoff [V]. Most snowglob programs are short, so compile latency matters more than peak speed.
- *Fastmem vs soft MMU.* Mapping guest memory onto host pages removes the check but brings back `mmap`, VMAs, TLB shootdowns and signal handlers, and ruins µs cloning. Use it, if ever, only for long-running motes promoted to a dedicated process.

## 10. Conclusions

### (a) Best known number per axis

| Axis | Best KVM-class | Best without KVM | Bar for snowglob |
|---|---|---|---|
| Cold start (machine exists) | Vers 255-261 µs p50 [V-self]; Zeroboot 0.79 ms | libriscv ~1 µs per request VM; DeCl 2 µs; Risky 4.3 µs clone; Wasmtime 5 µs (all smaller guests) | <=5 µs clone, and publish clone + `python -c` |
| Cold start (Linux program done) | Picobox 1.58 ms; Vers ~3.3 ms including network and durability | Risky 1.46 ms per process, 0.83 ms in-process for hello | <200 µs for static hello |
| Memory per idle machine | Zeroboot ~265 KB; Picobox 0.99 MB (Python); SEUSS 54k in 88 GB | libriscv <40 KB; Faaslet 90 KB | <100 KB private for an idle Python clone |
| Fork a live machine | Picobox 0.73 ms (README) / 2.3-3.4 ms (paper) | Risky 4.3 µs (256 pages, single process); TTC 1.03 s (whole container) | <=5 µs, independent of RAM size, **multi-process** |
| Snapshot | Vers 1-3 µs (`/work` + shell); SEUSS ~400 µs (2 MB) | riscv-emu 21 ms to disk; EROS <50 ms | O(1) in RAM; durability reported separately |
| First write after fork | Picobox +5.4 µs/page | Risky 1.7 µs/page | <1 µs/page |
| CPU slowdown | ~1.0x | LFI 1.07x (recompiled); Instrew 1.76x INT (unmodified RV64) | <=2.5x INT, stated openly |
| Null syscall | Kata/Firecracker Linux guest 0.09 µs (Xeon 4314, the labelled baseline in PicoVMs Fig. 11); Picobox is plotted relative to it | LFI 26 ns; unkernel 172 ns; gVisor 12 µs | <100 ns |
| Isolation TCB | Picobox 0.8 kLoC VMM + 7.7 kLoC kernel, **plus KVM and the CPU** | NaCl validator <600 statements; LFI 300-line core (plus disassembler) | Verifier + TLB fill + trampoline, counted honestly |

### (b) Novelty, honestly

**Already exists**

| snowglob idea | Prior art |
|---|---|
| Machine by software MMU + DBT | Embra 1996, QEMU |
| RV64 user-mode sandbox with µs CoW clones, no KVM | libriscv, Risky |
| "Machine is a value" as API and slogan | DartEMU; in spirit Cartesi, Urbit |
| Deterministic RV64GC Linux machine with fork and snapshot | Cartesi Machine |
| Unmodified OCI + determinism + journal + branching + small Rust kernel | Picobox |
| Log inputs and replay for durability | ReVirt, dOS, Urbit, Picobox |
| Whole-OS state as a persistent object | KeyKOS/EROS, Phantom, Aurora |
| Sharing page-table structure to make fork O(1)-ish | On-demand-fork |
| Verify JIT output before it may run | NaCl-JIT 2011; VeriWasm for Cranelift; Risky offline |
| Verifier-enforced determinism | DeCl |
| Memory-safe Linux personality, no host passthrough | gVisor (partly), DartEMU, riscv-emu |

**No individual idea is new.** What I did not find in any single system, after targeted searches (absence of evidence, not proof):

1. **The whole multi-process Linux machine** (address spaces, page tables, fd tables, VFS, processes, scheduler) held as *one persistent immutable value*, so fork/undo/branch is a pointer copy instead of a host `fork`, `mmap` or serialisation. Risky and libriscv do this only for the memory of one process; Picobox delegates to host fork.
2. **Online, mandatory verification of an emulator's JIT output where the policy is the software-TLB discipline**, so that compiler and code cache leave the *containment* TCB.
3. **Those two together with exact software instruction counting and unmodified OCI images, unprivileged on any host.**

A defensible one-line claim: *"snowglob is, to our knowledge, the first system to represent a complete multi-process Linux machine as a persistent value, with every generated memory access checked by an independent verifier, on hosts without virtualisation."* Avoid "new microVM paradigm" and avoid "50x better than anything" without naming the axis.

**Strongest objections a sceptical reviewer will raise**

1. *It is not a microVM.* There is no hardware boundary. A host-process bug is a full escape. Risky's own docs advise wrapping hostile guests in another sandbox.
2. *You compare clone against boot.* Vers's 261 µs is a hardware VM; ours is copying a pointer. The fair comparisons are Risky/libriscv for clone cost, and time to first useful output for everything.
3. *You moved the cost.* 2-3x slower CPU for all of the machine's life pays for saving 250 µs once. Break-even [I]: at 2.5x slowdown, a 256 µs start-up saving is gone after about **170 µs of native CPU work** (256 / 1.5). Since a native Python hello takes about 17 ms (hyperlight-unikraft's figure), start-up latency for Python is lost unless the clone is taken *after* interpreter start. **The defensible wins are density, branching, portability and replay, not latency.**
4. *Persistent structures slow the hot path.* Radix-tree walks on TLB misses, refcount traffic, cache misses, path copying. Risky's sparse mode shows JIT slowdowns up to 22x when CoW memory is not in the fast path. Dropping a machine is O(unique nodes), not O(1).
5. *Spectre:* section 8. In-process multi-tenancy with networking is not defensible today.
6. *Compatibility.* Linux is hundreds of syscalls plus `/proc`, futex, epoll, signals, ptrace. riscv64 images are missing or RVA23-only. Notably, unkernel **started with riscv64 userland and moved to aarch64** for package coverage [V].
7. *"Safe Rust" is not the whole story.* Entering JIT code needs `unsafe`; the TCB includes rustc, std, the disassembler, the TLB-fill path and the host kernel.
8. *Replay is recovery at emulated speed*, and any change to JIT, kernel or scheduler that alters a count invalidates old logs. Logs need a version, and old versions must stay runnable.
9. *Determinism is brittle:* NaN payloads, FMA contraction, `HashMap` order, host OOM, JIT vs interpreter instruction counts at faults, budget checks at block boundaries.
10. *Picobox does this at native speed.* The answer must be hosts without KVM, µs rather than ms branching, and multi-ISA hosts, each shown with a measurement on the same machine.

### (c) What to steal, ranked by expected impact

1. **Fork after warm-up, not at boot** (SEUSS, Catalyzer, Zeroboot, hyperlight-unikraft). Template machines parked with Python/Node initialised. Hides the emulation penalty where it hurts most. SEUSS: 42 -> 7.5 ms by pre-executing paths.
2. **Inline software-TLB hit path over CoW pages, with separate read/write tags and at least 4,096 entries** (Embra, QEMU, riscv-emu). Clearing write tags on clone makes CoW cost nothing on reads. Risky's 22x penalty shows the price of helper calls.
3. **Content-addressed, shared, persistent translation cache per image layer, re-verified on load** (riscv-emu, libriscv's shared execute segments). N clones pay for one compile; verification is cheap at tens of MB/s (LFI: 34 MB/s).
4. **One fixed-shape, verifier-friendly memory-access sequence**, designed together with the verifier as LFI did, instead of a verifier that chases arbitrary Cranelift output. Add poison-masking for Spectre v1 in the same sequence.
5. **Checkpoint + journal, never journal alone** (Picobox 2.2 s -> 169 ms; EROS). Content-address downloads out of the log. Consistency-check before committing.
6. **Static register mapping + superblocks + block chaining** (rv8, Instrew). The largest steady-state CPU gain; use a hot-loop AOT tier later.
7. **Native host FP with RISC-V canonicalisation** instead of softfloat. The gap is 1.4x vs 13.7x.
8. **Hoist and coalesce TLB checks per base register and page inside a block** (as LFI does for guards). Only after 4, since it complicates verification.
9. **Syscalls as direct calls into the personality kernel** (LFI 26 ns, unkernel 172 ns vs gVisor 12 µs). Syscall- and fork-heavy workloads can beat *native*; unkernel shows 57 µs vs 73 µs for fork+exit+wait. Our best benchmark story.
10. **Fast baseline tier** (copy-and-patch or TPDE style) below Cranelift. Short programs never reach peak speed.
11. **Working-set recording for on-disk restores** (REAP 3.7x, FaaSnap) and lazy image loading (6.4% of data needed at start).
12. **Dirty-page stack for undo/reset** (Nyx), and smaller-than-4-KiB leaf granules for write-heavy branches (Gamozo). Measure before adopting.
13. **Epoch-batched refcounts or arena-owned templates** so thousands of clones do not contend on shared atomics [I].
14. **Exact instruction-count clock, reseed-on-branch as a logged event, 1 vCPU cooperative scheduling** (Picobox, Antithesis).
15. **Hard size caps** on blocks, functions and jump tables before Cranelift (October 2026 CVEs).
16. **Acceptance tests from others:** Picobox's six agent suites and 217-syscall union; riscv-arch-test against Sail; interpreter/JIT differential fuzzing.
17. **ISA profile:** implement RVA23 (at least V, Zba/Zbb/Zbs, Zicond) for Ubuntu 25.10+, and consider an aarch64 guest later for image coverage.

### Image availability check [V, 2026-12-24, [docker-library/official-images](https://github.com/docker-library/official-images)]

`python` (Debian trixie tags), `alpine` and `ubuntu` 22.04-26.10 list riscv64. `debian` lists it for the newer suites. **`node` lists none.** Canonical made [RVA23 the baseline from 25.10](https://ubuntu.com/blog/canonical-and-ubuntu-risc-v-a-2025-retro-and-looking-forward-to-2026), so the default `ubuntu:latest` (26.04) should not run on RV64GC. Use `ubuntu:24.04`, `debian`, `alpine` or `python` for early tests.

## 11. Not verified, or not found

- Catalyzer 0.97 ms; forkd 101 ms / 56 ms; ZisK 1.5 GHz; the thesis's 1.2x/1.3x; Drawbridge's 45 calls; Embra 3-9x; details of CVE-2021-32629.
- No number found for Cloud Hypervisor (current), WebVM/CheerpX, container2wasm, Cartesi or rv32emu speed.
- KeyKOS, Phantom and Urbit were not read in depth; Nova was not separately researched, and no claim here depends on it.
- All vendor numbers, including Vers, Picobox, Risky and libriscv, are self-reported. **Risky, libriscv and QEMU-user should be run on our own hardware beside snowglob before any comparison is published.** Picobox and Firecracker need a KVM host.
- Repository creation dates and commit history were not checked (GitHub API unavailable), so priority between the 2026 projects is unknown.
