# JIT experiments

*A report from before the engines for RISC-V programs were taken out of mote in December 2026 ([removal.md](removal.md)). Its figures for mote, and programs it names that ran on them, belong to commit f9de542c and earlier.*

Every variant tried, with its number and verdict. Host: 4 vCPUs (Sapphire Rapids), shared with other
builds: load was 6 to 24 while measuring. Times are CPU time, best of 1 to 4 runs, and small
differences (under 10%) mean nothing. Rows marked * come from one run.

Tools: `examples/bench.rs` (static RISC-V programs), `examples/real.rs` (container images and
Postgres). Both take `-k key=value` for every option in `JitConfig`.

## Backends

| | Cranelift 0.138 | own x86-64 emitter |
|---|---|---|
| compile, per region | 2.4 to 10 ms | 20 to 50 us, more under load |
| verdict | removed | the only tier |

Cranelift was the first tier and later the fallback for x86-64 processors without AVX, FMA or BMI. It
passed the lockstep tests of its last version in release builds, though with a tenth of the random
programs and with the verifier off; only a recorded set of its regions was tested against the verifier. It
was removed on 2026-12-24: a region took about 50 to 200 times as long to compile; only x86-64 output can
be verified, so it never served another architecture; and the processors it did serve can interpret.
Removing it takes Cranelift and about 1500 of our own lines out of what has to be trusted. A debug build
of its last version hit a Cranelift assertion in our block handling, which was not investigated.

Compute programs, ms of CPU. The emitter column is the first run on a fairly idle box with a
256-entry TLB; the last column is a later run after the changes to code size.

| program | native | qemu-riscv64 | emitter | later |
|---|---|---|---|---|
| int   | 665  | 1523  | 681  | 676 |
| fib   | 514  | 4509  | 1230 | 1130 |
| vm    | 757  | 3572  | 1229 | 1172 |
| fp    | 52   | 1455  | 261  | - |
| mix   | 553  | 3398  | 1729 | 1762 |
| cm    | 5875 | 10736 | 6630 | 6576* |
| lua   | 396  | 6104  | 1962 | 1793 |
| chase | 1414 | 1359  | 3850 (busy box) | not repeated since the TLB has 1024 entries |

Misses the goals: `lua` (4.5x native), `mix` (3.2x), `fp` (5x), and `chase`, which was slower than
QEMU when last measured.

## Switching between interpreter and generated code

`python3 -c 'print("hi")'`, 89.25M instructions, first run. Interpreter alone: 250 to 280 ms.

| longest interpreter run | worker CPU, ms* | restarts | verdict |
|---|---|---|---|
| to the next backward or indirect jump | 389 | 3.56M | 40% too slow |
| 64 instructions | 348 | | |
| doubling up to 1024 | 305 | 77k | kept |
| doubling up to 8192 | 287 | | finds hot code late: 144 regions, not 958 |

## When to compile

Python start-up, first run, ms: worker thread / with the compiler thread. Interpreter: 286 / 286.

| threshold | max_hop 256 | 1024 | 4096 |
|---|---|---|---|
| 5   | 326 / 486 | 296 / 550 | 299 / 566 |
| 30  | 300 / 550 | 304 / 549 | 284 / 367 |
| 100 | 282 / 517 | 296 / 387 | 292 / 318 |
| 400 | 305 / 376 | 294 / 315 | 300 / 305 |

A high threshold avoids the loss but warms up slowly: over about 150 Postgres connections, the last
ones took 3.1 ms with 30, 3.5 with 100 and 4.9 with 400 (interpreter: 6.4).

Kept instead: threshold 30, a queue that compiles the hottest address first, and a budget. The
background compiler may use `compile_share` percent of the time spent interpreting.

| compile_share | Python, first run | Postgres connect + SELECT 1, late clones |
|---|---|---|
| no limit | 339 / 639 | 3.8 ms |
| 5  | 321 / 337 | 6.7 ms |
| 10 | 317 / 345 | 5.7 ms |
| 20 | 308 / 358 | 5.5 ms |

So the budget bounds the loss, and the price is a slower warm-up. Verification was 80 to 90% of what
a region cost then; the one-pass verifier has since cut it from about 316 to 35 us per region.

**The default is 0, no limit, since 2026-12-24.** Measured on a quiet machine in
3 interleaved rounds:

| | before the budget | 5 | 0 |
|---|---|---|---|
| warm SELECT 1, us | 49 | 160 | 50 |
| `python3 -c`, ms | 96 | 210 | 106 |
| Postgres boot, s | 4.5 | 8.0 | 4.3 |
| first shell command, ms | | 2.4 | 2.7 |

Part of the loss was a bug: compilation asked for by `quiesce` or `warm` ignores the budget, but was
charged to it. The interpreter earns 0.15 ns per instruction at 5%, so a warm-up of 200 ms left a debt of
1.3 billion instructions, and code that got hot meanwhile stayed queued. That is fixed, with a test; the
option at 5 was not measured again afterwards.

## Region size

Python, warm: best of runs 7 to 12 with a shared cache, waiting for the compiler in between.

| max_insns | ms* | regions | code | verify |
|---|---|---|---|---|
| 32  | 134 | 9930 | 14 MB | 1.1 s |
| 64  | 115 | 7724 | 19 MB | 1.6 s |
| 128 | 109 | 6239 | 24 MB | 2.4 s |
| 256 | 100 | 5439 | 30 MB | 2.9 s |
| 512 | 105 | 5171 | 37 MB | 4.5 s |

256 kept. 64 to 128 gives most of the speed for much less verification, so this is worth another look
together with the budget.

## Code size

Host bytes per guest instruction, Python, 603 regions.

| | bytes | verdict |
|---|---|---|
| before | 51.6 | |
| shared exits per region, short jumps | 45.4 | kept |
| without bundled TLB checks (`span=0`) | 58.6 | `fib` 1130 -> 1730 ms, bundling stays |

Still 10-byte immediates for stub addresses and pcs. Loading the former from `Ctx` needs the verifier.

## Spectre mask

The host address, base included, is forced to 0 by `cmov` when the TLB check fails.

| | int | fib | vm | mix | lua |
|---|---|---|---|---|---|
| with | 676 | 1130 | 1172 | 1762 | 1793 |
| without | 677 | 1071 | 1061 | 1610 | 1520 |
| cost | 0% | 6% | 10% | 9% | 18% |

Best of 2 runs each, on a busy box. The mask stays on.

## Bugs found by the tests and the verifier

- Two accesses with the same lowest offset but different widths: only the narrower was proven to stay
  in its page. Found by the verifier. A real memory-safety bug.
- A callee that changes the rounding mode returned into code translated for the old one.
- After `fence.i`, code of the same run could still come from the old page.
- Rejections, safe but slow: `bt`-type instructions; misaligned accesses at constant addresses,
  first within a block, then across blocks (case 1110 of `random_programs`).

## Memory held for a guest that rewrites its code

A guest that writes, `fence.i`s and runs a page for ever made the engine keep every version: 57,713 live
pages after 24M instructions. The worker and the cache generation each held a reference, so a page never
looked dead to either. Now a worker lets go of its own references first, once it holds 2048 pages or
twice what was live the last time, at the start of a run or after a `fence.i`; and a generation that is mostly dead is
replaced. Peak in `tests/memory.rs`: 3195 pages, also within one long run.

## Where warm code spends its time

A pure-Python loop (objects, method calls, dict, string formatting, sort, integer arithmetic; 1.09G guest
instructions per round), CPU ms per round after ten rounds. Load was 7 to 12, so differences under 15% mean
nothing. The native figure is the host's Python 3.13, the guest runs 3.12 from its image: another version
and build, so the factors are rough.

| | ms | against native |
|---|---|---|
| native | 58 to 70 | 1 |
| JIT, default | 900 to 1200 | about 17 |
| JIT, max_pages 2 | 707 to 785 | about 12 |
| JIT, max_pages 2, no Spectre mask, no verifier | 652 to 899 | about 11 |
| qemu-riscv64, same binary | 1830 to 2430 | about 34 |
| interpreter | 5300 to 5600 | about 88 |

With one-page regions, a 4-byte instruction that crosses a page boundary can never be compiled. Two such
instructions in hot loops cause 647,000 of 652,000 returns to the interpreter per round, and 5% of all
instructions run there. That costs about 20%. Not fixed; `max_pages` 2 was not tested for its other costs.

Samples of the program counter, by the kind of host instruction (scratch tool; a sample lands on the
instruction after the slow one, so neighbouring classes blur):

| | default (1881 samples) | max_pages 2 (1065) |
|---|---|---|
| outside generated code | 34% | 17% |
| TLB checks | 27% | 35% |
| Spectre masks | 6% | 10% |
| guest registers kept in memory | 5% | 6% |
| indirect jumps and calls | 5% | 5% |
| instruction count and deadline | 1% | 2% |
| the guest's own work | 21% | 26% |

A new Postgres connection with SELECT 1 on a clone, late clones (one run, 138 samples): 62% in generated
code. The rest is spread over the engine (`drive` 7%, `fill` 3%), page tables, file system and kernel.
