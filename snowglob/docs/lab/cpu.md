# Interpreter experiments

*A report from before the engines for RISC-V programs were taken out of mote in December 2026 ([removal.md](removal.md)). Its figures for mote, and programs it names that ran on them, belong to commit f9de542c and earlier.*

All numbers are guest MIPS (million retired RISC-V instructions per second), measured as thread CPU
time, best of several interleaved runs, on one core of a 4-core Xeon at 2.1 GHz. **The machine was
shared with other builds (load average 5 to 20) throughout**, so compare numbers only within one
table, and read differences under about 5% as noise. No hardware counters were available.

Workloads (`crates/cpu/tests/c`, `riscv64-linux-gnu-gcc -O2 -static`, rv64gc):

| name | what it does |
|---|---|
| `cpu` | SHA-256-like mixing, recursive `fib`, a small bytecode VM |
| `mem` | 4 MiB random pointer chase, chained hash table, `qsort`, `memcpy` |
| `fp` | matrix multiply with `fmadd`, libm, number formatting |
| `code` | 8,192 distinct functions called at random, half of the calls to 512 hot ones |

Reproduce with `cargo run --release -p mote-cpu --example bench -- interp <elf>` (`RUNS=n` for best
of n) and `--example dispatch -- <switch|calls|closures|chain> <elf>`.

## Dispatch design

The first four use the same basic blocks, jump cache and inline TLB check. TLB: 256 entries.

| design | cpu | mem | verdict |
|---|---|---|---|
| one big `match` per instruction | 180 | 144 | rejected |
| table of specialised functions, called in a loop | 185 | 136 | rejected |
| one boxed closure per instruction | 186 | 134 | rejected |
| closures that call the next closure | 102 | 140 | rejected |
| **threaded code: handlers end by calling the next one in tail position** | 818 | 355 | **kept** |

The last row includes `acc` forwarding and superblocks but not fusion; without `acc` it is still
about four times faster than the others. The reference `step`, which decodes every time, does 10.

## Features of the threaded design

Before fusion (256-entry TLB, one session):

| variant | cpu | mem | fp | code | verdict |
|---|---|---|---|---|---|
| baseline | 801 | 375 | 569 | 142 | |
| no `acc`: every operand read from `Regs` | 709 | 317 | 536 | 126 | `acc` kept: +13%, +18% |
| basic blocks: end the trace at each conditional branch | 771 | 316 | 569 | 128 | superblocks kept: +4%, +19% |
| do not follow forward `jal` | 793 | 354 | 572 | 144 | following kept, small gain |
| traces of at most 32 instructions, not 96 | 794 | 325 | 562 | 139 | 96 kept |

After fusion (256-entry TLB, another session):

| variant | cpu | mem | fp | code | verdict |
|---|---|---|---|---|---|
| without fusion | 814 | 417 | 578 | 143 | |
| with fusion | 980 | 423 | 602 | 159 | kept: +20% on `cpu` |
| baseline for the rows below | 976 | 415 | 597 | 167 | |
| multiplicative hash instead of SipHash | 992 | 407 | 595 | 166 | no gain; SipHash resists crafted collisions |
| huge pages for the micro-op arena | 982 | 397 | 601 | 171 | no gain |
| 16K-entry jump cache (was 4K), + the two above | 995 | 399 | 604 | 202 | 16K entries kept, the others not |
| 64K-entry jump cache, + the two above | 999 | 404 | 613 | 194 | no better than 16K |
| no `acc` | 784 | 371 | 573 | 152 | `acc` now worth 24% on `cpu` |
| compiled for x86-64-v3 (separate session: 988, 384, 673, 169 against 998, 399, 596, 173) | | | | | only `fp` gains (13%, inline FMA); not done |
| 1,024-entry TLB (same session as v3) | 978 | 572 | 595 | 177 | +43% on `mem`; partly the test MMU, whose misses are slow. Adopted, see mmu.md |

Fusion pairs come from dynamic pair counts. Any of 29 register-only forms can absorb the micro-op
after it (ALU, load, store, branch), and equal loads or stores next to each other share one dispatch.
The second micro-op keeps its own handler, so a fused handler that misses the TLB in its first half
simply falls back, and fault addresses need no special cases. Building the pairs took 215 CPU-seconds
when each one contained the full 60-operation `match`; choosing the operation from the const parameter
brought the crate to 14.

## Bounding host stack

Rust does not guarantee that a call in tail position becomes a jump. One handler kept a local whose
address escaped, and a guest loop through it used 8.3 MB of host stack. Handlers now return to the
trampoline at least every 1,024 instructions, plus up to a page of forward-only code (256, and
counting forward transfers, in debug builds). `tests/stack.rs` measures 1,159 instruction forms.

| interval | cpu | mem | fp | code |
|---|---|---|---|---|
| 1,024 | 988 | 584 | 609 | 185 |
| 4,096 | 985 | 582 | 615 | 183 |
| 65,536 (old, unsafe) | 997 | 578 | 608 | 183 |

At most 1%, which is within noise (1,024-entry TLB with the fill log, load average 6).
Worst stack use: 7 KB in dev, `opt-level=s` and fat
LTO, 545 KB at `opt-level=0`, where no call is a jump.

## TLB size with the fill log

| entries | cpu | mem | fp | code |
|---|---|---|---|---|
| 1,024 | 988 | 584 | 609 | 185 |
| 4,096 | 987 | 582 | 623 | 182 |

These programs do not need more than 1,024 entries, and lose nothing with 4,096.

## As built, against qemu and native

1,024-entry TLB with the fill log. `native` is the same C source compiled with `gcc -O2` for x86-64.
CPU seconds, best of 9 (interpreter), 4 (qemu 8.2.2 TCG) and 7 (native) runs in one session, load
average about 20. qemu's time includes start-up and translation; the interpreter's covers only the
guest program. Ratios moved by up to a quarter between sessions.

| workload | interpreter | MIPS | qemu-user | native | vs qemu | vs native |
|---|---|---|---|---|---|---|
| `cpu 3` | 0.419 | 991 | 0.166 | 0.031 | 2.5x slower | 13.5x slower |
| `mem 2` | 0.356 | 523 | 0.269 | 0.110 | 1.3x slower | 3.2x slower |
| `fp 10` | 0.113 | 657 | 0.165 | 0.010 | 1.5x faster | 11x slower |
| `code 2` | 0.577 | 168 | 0.895 | 0.083 | 1.6x faster | 7x slower |

Translation costs about 1.7 us per trace including the first lookup (256-entry TLB build, code from
`code`). `Interpreter::new` takes about 0.1 ms, mostly clearing the jump cache.

## Not done

* Inline FMA on hosts that have it (worth 13% on `fp`).
* Loads that feed a register-only operation are not fused, nor are chains of three.
* `code` is limited by cache misses on 16-byte micro-ops and by indirect branches, not by dispatch.
  This is inferred from the jump cache experiments, not measured with counters.
