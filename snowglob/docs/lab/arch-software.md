# Candidate A: how fast can a RISC-V guest get?

*A report from before the engines for RISC-V programs were taken out of mote in December 2026 ([removal.md](removal.md)). Its figures for mote, and programs it names that ran on them, belong to commit f9de542c and earlier.*

Scope, as reduced by the coordinating session: not tuning today's engine, only testing whether the estimated floor of 8x native is real.

**Answer.** The floor comes from the software TLB, not from RISC-V and not from translation as such.

- **With the software TLB, A misses N1 and N2**, even with all code compiled ahead of time by LLVM: 2.2 to 3.7x for `print(1)`, 2.5 to 4.3x for
  pytest, 4.8 to 9x for a Python loop.
- **Without a check per access the same code runs at 1.3 to 1.6x.** With guest memory in a host window (candidate D's memory: a mask and a
  base) it is 1.5 to 1.7x for commands and 2.3x for the loop: close to N1 and N2, but not inside them. Counting instructions for exact replay
  brings that to 1.9 to 2.0x and 3.4x.
- These are upper bounds from an experiment that trusts the guest's calling convention and takes jump targets from the linker. An engine will be slower.

## What was measured

`arch/software/aot/rv2c.py` translates a whole static riscv64 program into C, one C function per guest function; clang 19 compiles that with `-O2`.
Guest: CPython 3.12.3 (1.23M instructions, 10,179 functions) and PostgreSQL 16.2 in single-user mode (1.66M, 15,578).
Native: the same source with gcc 13 for amd64, also static and without PGO. Python's loop, start-up and `pytest` and the Postgres queries give the right results.

Measured on this container (4 vCPUs, 2.1 GHz, noisy host), nothing else running, commands alternating, best of 4 to 9, user + system CPU time.
System calls go straight to the host kernel in every column except "today", which includes our kernel. Ratios are against native; between sessions they moved by up to 0.2.

| | native | A0 no checks | A1 window | A2 window + count | A3 TLB, stack free | A4 TLB | A5 TLB + mask + count | A6 strict registers |
|---|---|---|---|---|---|---|---|---|
| `python -c 'print(1)'` | 11 ms | 1.3x | 1.5x | 1.9x | 2.2x | 2.9x | 3.7x | 2.0x |
| pytest, 30 small tests | 189 ms | 1.35x | 1.7x | 2.0x | 2.5x | 3.6x | 4.3x | 2.2x |
| Python loop, 12 rounds | 186 ms | 1.6x | 2.3x | 3.4x | 4.8x | 7.0x | 8.9x | 4.1x |
| Postgres start and stop | 7.7 ms | 1.2x | - | 1.6x | - | - | 2.7x | - |
| 20,000 `SELECT 1` | 337 ms | 1.3x | - | 1.7x | - | - | 2.9x | - |
| join + `generate_series`, 10 times | 151 ms | 1.6x | - | 3.1x | - | - | 8.7x | - |

- **A0** guest addresses are host addresses; the calling convention is trusted, so callee-saved registers stay in host registers across calls.
- **A1** every address masked and accessed relative to `gs`. **A2** also counts instructions and tests a deadline on entry and at backward jumps.
- **A3** TLB check on all but stack accesses; an optimistic stand-in for sharing checks. **A4** a check on every access, none shared (today's JIT does share, so A4 is pessimistic).
  **A5** adds the Spectre mask and counting.
- **A6** no checks, but all guest registers go through memory at calls and return addresses are verified, so it does not rely on the calling convention.

Today's JIT on the same Python, compiled code warm, without verification:

| | default, 1 page per region | 2 pages, 512 instructions | 4 pages, 1,024 |
|---|---|---|---|
| `print(1)`, 8th run (first run) | 72 ms (175) | 59 ms (170) | 65 ms (185) |
| pytest, 4th run (first run) | 1,236 ms (1,719) | 1,129 ms (1,832) | 1,193 ms (2,125) |
| loop, 3rd run | 2,695 ms, **14x** | 1,387 ms, **7.4x** | 1,458 ms, 7.8x (6.5x without the Spectre mask, earlier run) |

qemu-riscv64: 274 ms, not run, 3,003 ms (16x). 89% of the samples of the loop are in generated code.

## Experiments

| # | Hypothesis | Result | Verdict |
|---|---|---|---|
| 1 | The riscv64 build executes far more instructions | `print(1)` 40.8M against 39.8M (1.03x), `import pytest` 1.12x, loop about 1.14x | wrong: no floor there |
| 2 | Translated code cannot get below 8x | 1.2 to 1.6x (A0) | **the 8x floor is not general** |
| 3 | Even without any memory check it stays at 6 to 7x (the earlier estimate) | loop 1.6x without checks, 7.0x with | wrong: checks are most of the cost once the compiler is good |
| 4 | Sharing checks rescues the TLB | stack accesses free: 7.0 to 4.8x | helps, not enough |
| 5 | A host window is nearly free | 1.6 to 2.3x on the loop, 1.3 to 1.5x on start-up | cheap, not free |
| 6 | Counting for replay is cheap | adds 0.3 to 0.4x on commands, 1.1x on the loop | an option that costs speed, as N9 allows |
| 7 | Trusting the calling convention hardly matters | loop 1.6x with, 4.1x without | it matters as much as the window |
| 8 | Larger regions fix today's JIT | 14 to 7.4x with 2 pages and 512 instructions, no gain with 4 pages | worth taking if the engine stays |
| 9 | Host `memcpy`, `strlen` and hashes give a lot | 5% of native pytest instructions, 4% of `SELECT 1` | small for these cases; SHA-256 itself is only 1.4x slower in A0 |
| 10 | Code compiled ahead removes cold start | first `print(1)`: 170 to 185 ms today, 15 to 21 ms for A0 to A2 | right, the largest win for short commands |
| 11 | Compiling a template is cheap | 57 to 213 s on 4 cores for CPython, 99 s and more for Postgres; code 29 to 39 MB | only per template, in the background |

Not tried: traces and return prediction (experiment 2 already bounds them); two host threads per machine (does not shorten one Python process).

## What is missing in the experiment

Each of these makes a real engine slower or harder than A0 to A2.

1. **Jump targets** came from relocations (`-Wl,-q`). Ordinary images have none; an engine needs run-time discovery and a fallback.
2. **Calling convention.** `longjmp` out of a call, hand-written assembly and guest JITs break the trust. Seen: `SELECT 1/0` in the translated Postgres (A0) never
   returns, where the native one reports the error and goes on, because Postgres uses `longjmp` for every SQL error.
3. **Faults and signals** need exact registers; the optimiser reorders and drops accesses.
4. **Forking with a host window** needs protecting and remapping pages. No fork, no copy-on-write fault and no kernel of ours is in these numbers.
5. **Checking.** LLVM's output for A1 would have to pass `mote-verify`, which knows our emitter's shapes. Not tried.
6. Atomics are plain loads and stores, `fcsr` is ignored, one thread only.

## Targets

| | Best believed for A (software TLB) | A's compiler + D's memory | Basis | Work (rough guess) |
|---|---|---|---|---|
| N1, 1.5x | **no**: 2.5 to 4x | 1.5 to 2x: borderline | measured bounds | months: ahead-of-time compiler, discovery, fallback, checker |
| N2, 2x | **no**: 5 to 9x | 2.3x measured as a bound, 2.5 to 4x believed | bounds measured, belief not | the same |
| N3, 1 ms | yes, as today | depends on remapping, see arch-first.md #4 | not measured here | - |
| N4, 1 ms | patched server yes (0.7 ms today); stock 3.8 ms to about 1.3 to 2 ms | stock about 1.1 to 1.3 ms | calculated from the speed-up of `print(1)` | the same |
| N5, 1 MB | unchanged by the engine; code is one shared read-only file | private page tables are extra | not measured | - |

N6, N7 and N9 stay as they are for A. **N8 is not met**: the guest is still riscv64, so popular images without such a build remain out of reach.

## What I would build

Do not replace the software TLB engine by a better software TLB engine. Keep today's core for exact replay and foreign architectures, and take
two pages and 512 instructions per region now (7.4x instead of 14x on the loop; `pytest` 9% faster warm but 7% slower on its first run, so check the threshold too).

If the main engine must translate, use the host MMU for memory (D). Then prefer amd64 guests (candidates B or C) over RISC-V: experiment 1 says RISC-V costs
nothing in instructions, but amd64 needs no optimising compiler to be fast and meets N8. RISC-V ahead of time plus a window is the fallback if
containing amd64 code fails.

**Largest risk** of that fallback: the speed comes from trusting the calling convention. Without that trust the loop drops from 1.6x to 4.1x before any
memory check, and finding cheap guards that keep it safe for `longjmp`, signals and guest JITs is unsolved.

## Reproduce

`aot/build.sh GUEST.elf OUT NAME abi|sound "FLAGS"` with `-DWIN`, `-DCOUNT`, `-DTLB=1`, `-DTLB=2`, `-DMASK`; the guest must be static, non-PIE and linked with
`-Wl,-q -Wl,-Ttext-segment=0x10000000`. `bench.py` compares commands. Workloads are in `arch/software/work/`.
