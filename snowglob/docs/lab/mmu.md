# Software MMU study

*A report from before the engines for RISC-V programs were taken out of mote in December 2026 ([removal.md](removal.md)). Its figures for mote, and programs it names that ran on them, belong to commit f9de542c and earlier.*

**Recommendation: keep today's 32-byte entry and check sequence, grow the TLB to 4,096 direct-mapped
entries, give each address space its own TLB (4 per worker), log fills so that a flush costs what was
filled, and move two layout constants.** The JIT and the verifier only see a constant change.

Expected memory cost, relative to the same code with free translation (geometric means of the replays):

| | today, 50 ns fill | today, 100 ns fill | recommended, 50 ns fill | recommended, chained loads |
|---|---|---|---|---|
| Postgres | 1.93x | 2.30x | **1.47x** | 1.82x |
| Python | 2.67x | 3.52x | **1.45x** | 1.86x |

"Chained" makes every address depend on the previous load; real code lies between the two columns. These
are ratios for the memory path plus light filler arithmetic, not for whole programs against native: the
JIT's other overheads come on top, and compute-heavy code sees less.

## Recommended design

**Layout.** A worker owns 4 *slots*. A slot is a `Cpu` as today, with `TLB_BITS = 12`:

```rust
#[repr(C)] struct TlbEntry { read_tag: u64, write_tag: u64, addend: u64, _pad: u64 }  // unchanged
tlb: [TlbEntry; 4096]        // 128 KiB inline, index (va >> 12) & 4095
// not touched by generated code:
log: [u16; 2048], log_len    // indices filled since the last flush; on overflow, flush in full
key: (machine instance, mm id, mm generation)
```

**Sequence** (what `x64.rs` emits now; only the `and` constant changes):

```
chk: lea rax,[base+lo] ; mov edx,eax ; shr edx,7 ; and edx,0x1ffe0
     and rax,~0xfff|(n-1)
     cmp rax,[rbp+rdx+TLB+tag] ; jne miss      ; tag = 0 load, 8 store
     mov rdx,[rbp+rdx+TLB+16] ; lea rdx,[rdx+base]
     mov eax,0 ; cmovne rdx,rax                ; mask the SUM, see "Notes for other owners"
     access [rdx+off]
```

aarch64 (assembled, not timed): `add x16,base,#lo; ubfx x17,x16,#12,#12; and x16,x16,#~0xfff|(n-1);
add x17,slot,x17,lsl #5; ldr x15,[x17,#tag]; ldr x17,[x17,#16]; cmp x16,x15; b.ne miss; add x17,x17,base;
csel x17,x17,xzr,eq; ldr/str [x17,#off]`.

**Safety rule for the checker** (rule (c) of JIT_ABI.md, unchanged). The index register is the result of
`and r32, (4096-1)*32`, so the entry lies in the table. An access of `n` bytes at `rdx+off` is allowed only
where, on every path since the last call, `(va & (~0xfff | n-1)) == tag` was established against the entry
that supplied the addend. Rust-side invariant: an entry whose tag is not `TAG_INVALID` has
`tag < 2^38`, page aligned, and `[addend+tag, +4096)` is one live arena frame, exclusive if it is the write tag.
Equality then puts all `n` bytes inside that frame.

**Layout constants** in `kernel/src/mm.rs`. `MMAP_TOP` is exactly 2^16 pages below the top of the address
space, so the stack and the first library share TLB sets at every size up to 64K entries.
Shift `MMAP_TOP` down by 2,048 pages (8 MiB) and `PIE_BASE` down by 1,024 pages (4 MiB). That is the
relative placement simulated here as "coloured".

**Invalidation**

| event | action | measured |
|---|---|---|
| process switch | point `rbp` at the slot whose key matches; if none, flush the least recently used one | 46 ns with registers |
| fork, exec, `mprotect`/`munmap` of 64+ pages, file change under a mapping | new mm generation, so the slot no longer matches | as above |
| smaller range | clear matching entries in the slot of that mm | per page |
| `Machine::run` | nothing if the key still matches; otherwise as a process switch | 0 |
| snapshot or clone of a machine | the clone gets a fresh instance number; the original must clear the write tags in its slots before it runs again, because its pages became shared too. `Clone` takes `&self`, so leave an atomic mark for the next `run` | clone + clearing 600 write tags: 0.53 us |
| engine starts to hold a frame | clear that frame's write tags in **all** slots, not only the current one | about 1 ns per logged entry |
| first store after a snapshot | `translate(Write)` copies the page | 340 ns median |
| flush | clear the logged entries | 32: 36 ns, 128: 82 ns, 600: 0.4 us, 2,000: 2.3 us (in full: 2.5 us) |

**Boot.** Seal a template together with the list of `(page, frame)` its first request touches, and enter those
as read-only entries. Flush by log + clone + prefill: 0.13 us for 40 pages, 0.38 us for 130 (`SELECT 1` touches
129), 1.8 us for 600; the budget is 5 us. Without prefill the same 130 pages are 130 misses, 6.5 us at 50 ns each.

### Why each part is there (misses per 1,000 accesses)
"coloured" = the layout constants, "slots" = one TLB per address space, "eager" = read fills of pages
already owned are writable at once.

| design | pg_connect | pg_select1 | pg_tpcb | pg_ro | pg_join | pg_index | pg_initdb | py_start | py_loop | py_json | py_sqlite | lua |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| DM 4096 | 0.70 | 10.36 | 6.64 | 6.51 | 2.64 | 0.72 | 7.20 | 3.25 | 0.78 | 0.90 | 0.90 | 0.18 |
| DM 4096, 4 slots, eager | 0.64 | 0.43 | 1.01 | 1.23 | 0.20 | 0.15 | 6.31 | 2.69 | 0.65 | 0.76 | 0.76 | 0.12 |
| DM 4096 coloured, 4 slots, eager | 0.75 | 0.05 | 0.20 | 0.25 | 0.17 | 0.17 | 0.30 | 0.49 | 0.10 | 0.19 | 0.18 | 0.04 |
| DM 4096 coloured | 0.85 | 10.24 | 5.91 | 5.65 | 2.60 | 0.74 | 0.40 | 0.56 | 0.11 | 0.21 | 0.19 | 0.05 |
| DM 4096 coloured, 4 slots | 0.81 | 0.05 | 0.22 | 0.26 | 0.19 | 0.18 | 0.32 | 0.54 | 0.11 | 0.21 | 0.19 | 0.04 |
| DM 4096 coloured, 2 slots, eager | 0.78 | 0.05 | 4.05 | 4.43 | 0.24 | 0.19 | 0.30 | 0.49 | 0.10 | 0.19 | 0.18 | 0.04 |
| DM 4096 coloured, 8 slots, eager | 0.75 | 0.05 | 0.19 | 0.24 | 0.17 | 0.17 | 0.30 | 0.49 | 0.10 | 0.19 | 0.18 | 0.04 |

* 4 slots, not 2: pgbench with two clients needs them. 8 add nothing.
* "Eager" is **not** worth doing once translations are kept (0.22 to 0.20 on tpcb). The first version of this
  file suggested it; that held only for a TLB that is flushed all the time.

## Measured slowdown per trace
Total replay time relative to a raw pointer. Fill time includes the page-map lookup and is padded to 50 or 100 ns.

| trace | raw ns | today, 50 ns fill | today, 100 ns fill | recommended, 50 ns fill | rec. chained | rec. without mask | rec. without groups |
|---|---|---|---|---|---|---|---|
| pg_select1 | 1.57 | 2.05x | 2.38x | 1.50x | 1.58x | 1.41x | 1.71x |
| pg_tpcb | 2.00 | 2.08x | 2.32x | 1.63x | 1.85x | 1.47x | 1.76x |
| pg_ro | 1.92 | 1.74x | 2.09x | 1.55x | 1.75x | 1.47x | 1.92x |
| pg_join | 1.05 | 2.15x | 2.55x | 1.48x | 1.94x | 1.49x | 1.70x |
| pg_index | 0.78 | 1.70x | 2.20x | 1.23x | 2.04x | 1.35x | 1.28x |
| py_start | 1.61 | 2.42x | 3.07x | 1.37x | 1.72x | 1.27x | 1.60x |
| py_loop | 0.93 | 4.31x | 6.72x | 1.34x | 1.91x | 1.43x | 1.73x |
| py_json | 1.64 | 2.50x | 3.10x | 1.60x | 1.94x | 1.46x | 1.68x |
| py_sqlite | 1.60 | 1.96x | 2.41x | 1.47x | 1.89x | 1.34x | 1.64x |
| **pg mean** | | 1.93x | 2.30x | 1.47x | 1.82x | 1.43x | 1.66x |
| **py mean** | | 2.67x | 3.52x | 1.45x | 1.86x | 1.37x | 1.66x |

* **Spectre mask:** 0.13-0.16 ns per access when loads are independent, 0.3 ns when chained; 1.47x against 1.43x on
  Postgres, 1.45x against 1.37x on Python. Keep it.
* **Group checks** (already in the JIT): save 0.2-0.3 ns per access, 1.66x against 1.47x / 1.45x.

## Every variant
Added ns per access over a raw pointer, mean of 6 traces (`SELECT 1`, tpcb, join, Python startup, loop, sqlite),
natural fill cost, today's layout, mask and groups on unless noted. "slots" here means 4 slots + log + eager.

| design | parallel | chained | verdict |
|---|---|---|---|
| DM 256 (today) | 1.72 | 2.36 | reject: conflicts, 6-36 misses per 1,000 on Postgres and Python |
| DM 256, no mask / no mask, no groups | 1.58 / 1.81 | 2.08 / 2.27 | shows what each costs |
| DM 1024 | 1.08 | 1.63 | good stopgap, one constant |
| DM 4096, full flush | 1.03 | 1.59 | flushes cost 2.5 us each; needs log or slots |
| DM 64K, full flush | 4.10 | 4.73 | reject: 40-60 us per flush |
| DM 1024, index `p ^ p>>9` | 1.09 | 1.88 | reject: extra latency; moving the layout does more for free |
| 2-way 1024, second way out of line | 1.37 | 1.90 | reject: fewer misses, but extra branches cost more |
| split read/write, 16-byte entries | 1.09 | 1.66 | reject: no faster than 32-byte entries |
| DM 1024, address-space id in the tag | 1.07 | 1.70 | reject: slots do the same with no hit cost |
| DM 256 + 4-way 4096 second level | 1.37 | 2.02 | reject: the first level misses too often |
| DM 1024 + 4-way 4096 second level, slots | 0.90 | 1.40 | works, not better than plain 4096 |
| DM 1024, slots | 0.85 | 1.50 | fine if 512 KiB per worker is too much |
| **DM 4096, slots** | **0.81** | **1.45** | **recommended**, with the layout shift |
| DM 16K / 64K / 1M, slots | 0.81 / 0.74 / 0.74 | 1.40 / 1.41 / 1.42 | equal within noise; only useful if the layout cannot move |
| DM 64K, slots, huge page | 0.81 | 1.39 | no gain |
| DM 64K, slots, no mask / no groups | 0.58 / 1.08 | 1.13 / 1.58 | - |
| flat table, 8-byte entries | 0.90 | 1.80 | reject: no conflicts at all, but masking needs two steps |
| flat table, 8-byte entries, no mask | 0.57 | 1.09 | equals the unmasked TLB; only of interest if the mask goes |
| flat table, 4-byte entries | 0.92 | 2.01 | reject: longest dependency chain but one |
| two-level table | 1.22 | 2.63 | reject: one more dependent load |
| 16K units | - | - | reject: perfect contiguity would cut misses 2-3x on most traces at 256 entries, but as allocated it gains nothing (simulated only) |
| 64K units | - | - | reject: conflicts more even with perfect contiguity (simulated only) |
| fill neighbours on a miss | - | - | reject: halves the misses of `SELECT 1`, where flushes dominate, but evicts live entries and makes Python worse; use the recorded prefill (simulated only) |

Differences below about 0.1 ns are noise.

### Safety rule per design
* **All direct-mapped sizes, hash, split:** as above, with that design's mask constant and entry size.
* **2-way:** same, and the entry offset may only be the masked offset or that plus 32.
* **Id in tag:** the id must be combined by `xor`, never `or`: with `or`, a wild address whose high bits are a subset
  of the id hits. The verify mode here caught exactly that.
* **Second level:** probed inside the miss helper, so generated code follows the plain rule.
* **Flat table:** `rorx idx,(va & (~0xfff|n-1)),12; cmp idx,2^26; sbb m,m; and idx,m`, so `idx < 2^26` always; misaligned and
  out-of-range addresses go to entry 0, which stays 0. Access only after the entry tested non-zero, and with the mask, `cmov` on that test.
* **Two-level:** as flat, and each root entry is the offset of a leaf inside the slot, with an all-zero leaf for absent ones.

## Sharing checks within a basic block
| trace | accesses | per instr. | stores | 1/2/4/8 B % | misaligned | cross page | atomics | acc./block | same page as previous | same page as last use of base reg | checks: base group, adjacent | ditto, 2 live | ditto, 4 live | ditto, 4 live, across not-taken branches | groups (adjacent) spanning pages |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| pg_connect | 5.7M | 0.36 | 39% | 11/6/23/61 | 0.0030% | 0.00000% | 0.472% | 3.22 | 60% | 79% | 0.589 | 0.556 | 0.546 | 0.507 | 0.225% |
| pg_select1 | 3.1M | 0.37 | 47% | 9/2/16/73 | 0.0000% | 0.00000% | 0.102% | 3.15 | 60% | 79% | 0.598 | 0.566 | 0.556 | 0.505 | 0.064% |
| pg_tpcb | 121.6M | 0.34 | 40% | 12/3/18/67 | 0.0001% | 0.00000% | 0.177% | 2.91 | 58% | 80% | 0.625 | 0.595 | 0.585 | 0.530 | 0.112% |
| pg_ro | 103.1M | 0.34 | 41% | 12/2/17/68 | 0.0001% | 0.00000% | 0.163% | 2.92 | 59% | 79% | 0.618 | 0.590 | 0.580 | 0.524 | 0.130% |
| pg_join | 148.2M | 0.47 | 36% | 8/7/12/73 | 0.0000% | 0.00000% | 0.320% | 3.82 | 57% | 79% | 0.590 | 0.552 | 0.530 | 0.488 | 0.069% |
| pg_index | 148.5M | 0.37 | 29% | 34/5/12/48 | 0.0000% | 0.00000% | 0.425% | 2.86 | 47% | 86% | 0.680 | 0.661 | 0.652 | 0.617 | 0.005% |
| pg_initdb | 148.0M | 0.25 | 29% | 27/5/20/48 | 0.0002% | 0.00000% | 0.072% | 2.19 | 58% | 84% | 0.714 | 0.702 | 0.694 | 0.645 | 0.073% |
| py_json | 147.9M | 0.40 | 35% | 8/0/21/71 | 0.0000% | 0.00000% | 0.017% | 2.85 | 53% | 81% | 0.633 | 0.600 | 0.596 | 0.535 | 0.069% |
| py_loop | 144.8M | 0.43 | 33% | 10/0/9/80 | 0.0000% | 0.00000% | 0.009% | 3.17 | 48% | 73% | 0.652 | 0.606 | 0.598 | 0.557 | 0.008% |
| py_sqlite | 147.3M | 0.40 | 35% | 9/1/19/72 | 0.0000% | 0.00000% | 0.267% | 2.80 | 52% | 80% | 0.640 | 0.606 | 0.602 | 0.547 | 0.074% |
| py_start | 35.4M | 0.40 | 33% | 8/0/11/81 | 0.0000% | 0.00000% | 0.039% | 2.81 | 55% | 79% | 0.624 | 0.592 | 0.589 | 0.546 | 0.032% |
| lua | 149.8M | 0.37 | 34% | 13/1/4/82 | 0.0000% | 0.00000% | 0.000% | 2.76 | 57% | 84% | 0.652 | 0.607 | 0.603 | 0.546 | 0.031% |

* One check covers 1.4-1.7 accesses today ("adjacent": 0.59-0.71 checks per access).
* Keeping 2 translated bases alive saves another 2-7% of checks, 4 bases across fall-through edges 9-17%. That is a few
  hundredths of a ns per access: worth doing only where registers are free.
* At most 0.23% of groups span a page, so leaving to the interpreter for those is fine.
* Misaligned accesses are at most 0.003%, and fewer than 1 in 10 million cross a page. The slow path is the right place for them.

## Notes for other owners
* **JIT_ABI.md, "TLB check":** it still shows the mask applied to the addend, before the base is added. After a mispredicted hit that
  leaves a host address the guest chooses. `x64.rs` and `emit.rs` already mask the sum; only the document is wrong.
* **Interim:** `TLB_BITS = 10` alone removes about a third of the added cost on these traces and flushes in 0.45 us.
  Do not go to 12 without the log or the slots.

## Miss rates of all simulated designs
Misses per 1,000 accesses that reach `translate`; `+n` is served by the second level. "asid" keeps entries across process
switches, "gen" also across `Machine::run`, "ideal" assumes contiguous frames, "table" has no capacity limit.

| design | pg_connect | pg_select1 | pg_tpcb | pg_ro | pg_join | pg_index | pg_initdb | py_start | py_loop | py_json | py_sqlite | lua |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| DM 64 | 24.45 | 26.23 | 29.06 | 26.43 | 27.78 | 19.96 | 25.32 | 41.96 | 67.79 | 35.31 | 38.35 | 12.39 |
| DM 128 | 13.78 | 18.20 | 17.29 | 17.55 | 15.18 | 12.83 | 16.99 | 26.18 | 43.45 | 21.56 | 21.42 | 3.89 |
| DM 256 (today) | 5.83 | 12.08 | 10.03 | 9.81 | 10.13 | 6.06 | 12.52 | 21.08 | 35.80 | 14.24 | 15.60 | 1.66 |
| DM 512 | 2.02 | 11.07 | 7.45 | 7.03 | 3.86 | 2.18 | 8.17 | 7.26 | 13.82 | 3.76 | 3.33 | 0.50 |
| DM 1024 | 1.37 | 10.49 | 6.79 | 6.63 | 2.91 | 1.21 | 7.55 | 4.48 | 9.42 | 1.86 | 1.93 | 0.24 |
| DM 2048 | 1.19 | 10.36 | 6.71 | 6.55 | 2.73 | 0.91 | 7.28 | 4.36 | 9.39 | 1.58 | 1.72 | 0.18 |
| DM 4096 | 0.70 | 10.36 | 6.64 | 6.51 | 2.64 | 0.72 | 7.20 | 3.25 | 0.78 | 0.90 | 0.90 | 0.18 |
| DM 8192 | 0.65 | 10.24 | 6.56 | 6.44 | 2.54 | 0.69 | 7.17 | 3.25 | 0.78 | 0.88 | 0.90 | 0.18 |
| 2-way 256 (128x2) | 2.22 | 10.56 | 6.69 | 6.54 | 3.23 | 0.96 | 1.22 | 2.60 | 5.11 | 2.09 | 1.81 | 0.38 |
| 2-way 1024 (512x2) | 0.65 | 10.24 | 5.88 | 5.62 | 2.54 | 0.65 | 0.36 | 0.41 | 0.09 | 0.22 | 0.23 | 0.04 |
| 4-way 256 (64x4) | 1.19 | 10.24 | 6.01 | 5.74 | 2.57 | 0.65 | 0.45 | 0.98 | 0.16 | 0.47 | 0.57 | 0.34 |
| 4-way 1024 (256x4) | 0.62 | 10.24 | 5.86 | 5.61 | 2.53 | 0.64 | 0.33 | 0.36 | 0.08 | 0.18 | 0.19 | 0.04 |
| split R/W 2x256 | 4.81 | 12.13 | 9.79 | 9.56 | 8.95 | 4.64 | 10.98 | 17.73 | 31.30 | 12.50 | 13.62 | 1.35 |
| split R/W 2x1024 | 1.45 | 10.98 | 7.04 | 6.90 | 2.90 | 1.10 | 6.65 | 3.67 | 7.37 | 1.56 | 1.62 | 0.20 |
| DM 256 + L2 1024 | 1.37 +3.58 | 10.49 +1.08 | 6.79 +2.48 | 6.63 +2.47 | 2.91 +5.97 | 1.21 +3.78 | 7.55 +4.41 | 4.48 +14.39 | 9.42 +23.95 | 1.86 +11.11 | 1.93 +12.06 | 0.24 +1.15 |
| DM 256 + L2 4096 | 0.70 +4.05 | 10.36 +1.15 | 6.64 +2.61 | 6.51 +2.57 | 2.64 +6.19 | 0.72 +4.21 | 7.20 +4.71 | 3.25 +15.38 | 0.78 +30.67 | 0.90 +11.89 | 0.90 +12.92 | 0.18 +1.19 |
| DM 256 + L2 8192 | 0.65 +4.08 | 10.24 +1.27 | 6.56 +2.67 | 6.44 +2.62 | 2.54 +6.26 | 0.69 +4.23 | 7.17 +4.74 | 3.25 +15.38 | 0.78 +30.67 | 0.88 +11.91 | 0.90 +12.92 | 0.18 +1.19 |
| DM 256 eager-write | 4.71 | 9.36 | 7.92 | 7.81 | 8.05 | 4.80 | 11.08 | 17.99 | 31.30 | 12.63 | 13.65 | 1.30 |
| DM 1024 eager-write | 1.13 | 8.27 | 5.43 | 5.34 | 2.08 | 1.02 | 6.67 | 3.67 | 7.37 | 1.53 | 1.61 | 0.16 |
| DM 4096 eager-write | 0.67 | 8.21 | 5.31 | 5.24 | 1.86 | 0.59 | 6.37 | 2.70 | 0.65 | 0.76 | 0.76 | 0.12 |
| DM 256 asid | 5.83 | 12.08 | 9.43 | 9.69 | 9.63 | 5.85 | 12.46 | 21.08 | 35.80 | 14.24 | 15.60 | 1.66 |
| DM 1024 asid | 1.37 | 10.49 | 5.80 | 6.30 | 1.39 | 0.93 | 7.48 | 4.48 | 9.42 | 1.86 | 1.93 | 0.24 |
| DM 4096 asid | 0.70 | 10.36 | 5.51 | 6.07 | 0.87 | 0.42 | 7.13 | 3.25 | 0.78 | 0.90 | 0.90 | 0.18 |
| DM 1024 asid+gen | 1.37 | 0.62 | 5.28 | 6.30 | 1.38 | 0.93 | 7.48 | 4.46 | 9.42 | 1.86 | 1.93 | 0.24 |
| DM 1024 asid+gen eager | 1.13 | 0.56 | 4.22 | 5.08 | 1.09 | 0.80 | 6.63 | 3.66 | 7.37 | 1.53 | 1.61 | 0.16 |
| DM 4096 asid+gen eager | 0.66 | 0.43 | 3.92 | 4.88 | 0.69 | 0.36 | 6.32 | 2.69 | 0.65 | 0.76 | 0.76 | 0.12 |
| DM 256 + L2 4096 asid+gen eager | 0.66 +4.05 | 0.43 +2.79 | 3.92 +3.36 | 4.88 +2.84 | 0.69 +7.05 | 0.36 +4.28 | 6.32 +4.73 | 2.69 +15.40 | 0.65 +30.67 | 0.76 +11.89 | 0.76 +12.92 | 0.12 +1.19 |
| table, flushed | 0.60 | 10.24 | 5.86 | 5.61 | 2.53 | 0.64 | 0.33 | 0.35 | 0.07 | 0.16 | 0.17 | 0.04 |
| table per mm | 0.60 | 10.24 | 2.40 | 0.20 | 0.13 | 0.08 | 0.25 | 0.35 | 0.07 | 0.16 | 0.17 | 0.04 |
| table per mm, gen, eager | 0.56 | 0.05 | 0.11 | 0.18 | 0.09 | 0.08 | 0.24 | 0.32 | 0.07 | 0.15 | 0.16 | 0.03 |
| DM 256 hash>>8 | 6.14 | 12.40 | 9.63 | 10.14 | 6.84 | 3.93 | 36.92 | 25.25 | 23.44 | 14.96 | 19.54 | 1.35 |
| DM 256 hash>>10 | 4.76 | 19.85 | 9.44 | 9.90 | 8.38 | 3.35 | 6.44 | 16.11 | 22.60 | 14.96 | 17.45 | 1.88 |
| DM 256 hash>>12 | 8.91 | 15.02 | 12.80 | 10.52 | 11.73 | 4.70 | 4.38 | 19.20 | 30.99 | 14.60 | 16.65 | 1.77 |
| DM 1024 hash>>7 | 1.71 | 10.62 | 9.50 | 9.37 | 2.96 | 2.53 | 1.36 | 2.54 | 4.46 | 2.68 | 2.75 | 0.19 |
| DM 1024 hash>>8 | 1.62 | 10.49 | 6.18 | 5.94 | 2.91 | 1.41 | 0.85 | 5.52 | 1.26 | 2.36 | 2.49 | 0.27 |
| DM 1024 hash>>9 | 1.39 | 10.24 | 6.08 | 5.80 | 2.89 | 1.72 | 1.15 | 1.58 | 4.44 | 1.09 | 1.47 | 0.34 |
| DM 1024 hash>>10 | 1.60 | 11.83 | 7.55 | 7.23 | 4.29 | 1.15 | 3.83 | 1.77 | 1.89 | 1.66 | 2.62 | 0.34 |
| DM 1024 hash>>11 | 3.04 | 10.43 | 6.22 | 5.88 | 5.62 | 5.15 | 0.76 | 2.43 | 1.95 | 1.63 | 1.62 | 0.31 |
| DM 1024 hash>>12 | 1.36 | 11.38 | 7.42 | 5.96 | 4.14 | 1.14 | 0.88 | 2.54 | 8.90 | 2.12 | 1.81 | 0.44 |
| DM 4096 hash>>10 | 0.66 | 10.24 | 6.68 | 6.59 | 2.58 | 0.76 | 3.00 | 0.92 | 0.16 | 0.29 | 0.32 | 0.32 |
| DM 256 coloured | 6.74 | 15.65 | 13.14 | 12.87 | 4.87 | 3.92 | 5.93 | 16.70 | 30.56 | 13.53 | 15.29 | 1.84 |
| DM 1024 coloured | 2.47 | 10.24 | 6.29 | 6.16 | 3.46 | 2.30 | 0.75 | 2.82 | 8.96 | 1.59 | 1.25 | 0.31 |
| DM 16K | 0.65 | 10.24 | 6.56 | 6.44 | 2.54 | 0.66 | 7.17 | 3.25 | 0.78 | 0.88 | 0.90 | 0.18 |
| DM 64K | 0.61 | 10.24 | 6.56 | 6.44 | 2.53 | 0.64 | 7.17 | 3.25 | 0.78 | 0.88 | 0.90 | 0.18 |
| DM 256K | 0.60 | 10.24 | 5.86 | 5.61 | 2.53 | 0.64 | 0.33 | 0.35 | 0.07 | 0.16 | 0.17 | 0.04 |
| DM 4096, 4 slots, eager | 0.64 | 0.43 | 1.01 | 1.23 | 0.20 | 0.15 | 6.31 | 2.69 | 0.65 | 0.76 | 0.76 | 0.12 |
| DM 16K, 4 slots, eager | 0.61 | 0.05 | 0.78 | 1.00 | 0.11 | 0.10 | 6.29 | 2.69 | 0.65 | 0.74 | 0.76 | 0.12 |
| DM 64K, 4 slots, eager | 0.57 | 0.05 | 0.76 | 0.95 | 0.10 | 0.08 | 6.29 | 2.69 | 0.65 | 0.74 | 0.76 | 0.12 |
| DM 256K, 4 slots, eager | 0.56 | 0.05 | 0.11 | 0.18 | 0.10 | 0.08 | 0.24 | 0.32 | 0.07 | 0.15 | 0.16 | 0.03 |
| DM 256 + L2 256x4, 4 slots, eager | 0.58 +4.12 | 0.05 +3.18 | 0.12 +4.93 | 0.20 +4.73 | 0.16 +6.89 | 0.09 +4.34 | 0.25 +10.79 | 0.33 +17.76 | 0.07 +31.25 | 0.16 +12.49 | 0.17 +13.50 | 0.03 +1.28 |
| DM 1024 + L2 256x4, 4 slots, eager | 0.57 +0.54 | 0.05 +0.51 | 0.11 +1.20 | 0.20 +1.21 | 0.13 +0.42 | 0.09 +0.51 | 0.25 +6.37 | 0.32 +3.36 | 0.07 +7.30 | 0.16 +1.38 | 0.17 +1.45 | 0.03 +0.13 |
| DM 1024 + L2 1024x4, 4 slots, eager | 0.57 +0.54 | 0.05 +0.51 | 0.11 +1.20 | 0.18 +1.23 | 0.10 +0.46 | 0.08 +0.51 | 0.24 +6.38 | 0.32 +3.37 | 0.07 +7.31 | 0.15 +1.39 | 0.16 +1.46 | 0.03 +0.13 |
| 4-way 1024, 4 slots, eager | 0.58 | 0.05 | 0.12 | 0.20 | 0.16 | 0.09 | 0.25 | 0.33 | 0.07 | 0.16 | 0.17 | 0.03 |
| 2-way 1024, 4 slots, eager | 0.61 | 0.05 | 0.22 | 0.24 | 0.18 | 0.09 | 0.27 | 0.36 | 0.08 | 0.19 | 0.20 | 0.03 |
| DM 1024, 4 slots, eager | 1.11 | 0.56 | 1.31 | 1.42 | 0.55 | 0.59 | 6.62 | 3.66 | 7.37 | 1.53 | 1.61 | 0.16 |
| DM 256 hash>>10, 4 slots, eager | 3.96 | 8.84 | 4.65 | 5.22 | 5.03 | 2.57 | 6.01 | 14.13 | 20.43 | 13.40 | 15.35 | 1.46 |
| DM 1024 hash>>10, 4 slots, eager | 1.37 | 1.58 | 1.86 | 1.85 | 1.60 | 0.53 | 3.50 | 1.42 | 1.31 | 1.40 | 2.27 | 0.25 |
| DM 1024 hash>>10, 8 slots, eager | 1.37 | 1.58 | 1.85 | 1.84 | 1.60 | 0.53 | 3.50 | 1.42 | 1.31 | 1.40 | 2.27 | 0.25 |
| DM 256 16K ideal | 1.83 | 7.33 | 5.08 | 4.85 | 3.85 | 2.88 | 9.35 | 6.14 | 13.07 | 4.13 | 5.29 | 0.71 |
| DM 256 64K ideal | 54.29 | 52.62 | 52.36 | 53.56 | 56.67 | 36.30 | 48.43 | 65.32 | 46.57 | 64.51 | 62.60 | 2.44 |
| DM 256 16K as allocated | 5.83 | 12.08 | 10.55 | 10.28 | 10.13 | 6.06 | 12.56 | 21.08 | 35.80 | 14.18 | 15.59 | 1.68 |
| DM 256 64K as allocated | 5.83 | 12.08 | 10.03 | 9.81 | 10.13 | 6.06 | 12.70 | 21.08 | 35.80 | 14.24 | 15.60 | 1.66 |
| DM 256 eager, fill 4 | 6.69 | 6.08 | 8.31 | 8.19 | 12.58 | 9.84 | 13.73 | 34.13 | 43.17 | 23.38 | 24.18 | 2.89 |
| DM 1024 eager, fill 8 | 1.38 | 4.11 | 3.33 | 3.31 | 1.86 | 2.28 | 8.25 | 6.01 | 12.11 | 3.90 | 5.93 | 0.25 |

## Method and limits
* **Traces.** An `Engine` that decodes and executes with mote's reference semantics logs every load, store and atomic, and a small patch
  to a scratch copy of the kernel reports every flush, switch, fork, range invalidation and fill. Images: `postgres:17-alpine`,
  `python:3.12-alpine`, Lua 5.4.7. Phases are cut to their first 150M records, which matters most for initdb (1.0G) and the index build (0.7G).
* **qemu.** Ubuntu's qemu-user has no plugins, so 8.2.2 was built with them. It was used for Python startup and Lua only, not Postgres:
  35.5M accesses there against 35.4M here. With qemu's address layout, 4,096 entries miss 0.05 per 1,000, so mote's remaining
  conflicts come from its layout.
* **Replay.** Each distinct basic-block shape becomes real x86-64 code using `rax rcx rdx` as scratch; blocks are chained by indirect
  jumps from a stream, and arithmetic is filler. 3M accesses per trace and the minimum of 13 runs for the per-trace table, 1.5M and 11 for the variant table, designs interleaved (medians in `mmu/results`).
  A verify mode compared the host address of every access with the page map, for 25 designs on 8 traces.
* **Copy-on-write.** Replays use `mote_mem` frames already owned by the machine; the copy after a snapshot is timed separately.
* **Machine:** 4-core cloud VM, 2.3 GHz Sapphire Rapids class. It was idle apart from this work, but medians run up to 40% above minima
  on some traces, so trust the ordering more than the second digit.
* Not done: Postgres under qemu, aarch64 timing, and the recommended design inside the real JIT.

| trace | accesses | instructions | page runs | switch | run | fork | other flush | page inval | drop_writable |
|---|---|---|---|---|---|---|---|---|---|
| pg_connect | 5.7M | 15.6M | 2.7M | 7 | 2 | 1 | 0 | 3332 | 0 |
| pg_select1 | 3.1M | 8.6M | 1.5M | 200 | 200 | 0 | 0 | 0 | 0 |
| pg_tpcb | 121.6M | 361.3M | 60.3M | 4434 | 402 | 3 | 5 | 9038 | 0 |
| pg_ro | 103.1M | 304.5M | 50.2M | 3149 | 3 | 3 | 4 | 16752 | 0 |
| pg_join | 148.2M | 316.6M | 74.6M | 1591 | 3 | 1 | 2 | 1360 | 15 |
| pg_index | 148.5M | 397.8M | 85.4M | 1988 | 2 | 1 | 10 | 935 | 0 |
| pg_initdb | 148.0M | 598.5M | 71.4M | 225 | 7 | 20 | 80 | 14630 | 743 |
| py_start | 35.4M | 89.2M | 18.5M | 1 | 2 | 0 | 2 | 848 | 437 |
| py_loop | 144.8M | 336.2M | 88.8M | 1 | 1 | 0 | 2 | 709 | 428 |
| py_json | 147.9M | 365.8M | 80.2M | 1 | 1 | 0 | 16 | 5624 | 438 |
| py_sqlite | 147.3M | 370.7M | 81.3M | 1 | 1 | 0 | 11 | 5685 | 611 |
| lua | 149.8M | 399.9M | 74.6M | 1 | 2 | 0 | 4 | 134 | 73 |

## Reproduce
```
cd mote/mmu
./fetch.sh library/postgres 17-alpine W/pg ; ./fetch.sh library/python 3.12-alpine W/py
./record.sh W/build ; W/build/mote/target/release/mmu-trace W/pg W/tr 150000000 pg      # or py, lua
cargo build --release ; target/release/sim W/tr kern.rs:857                 # line of the flush in use_mm, see sites.txt
target/release/replay W/tr/pg_tpcb.trace kern.rs:857 3e6 13                 # VERIFY=1 checks, COLOUR=1 moves the layout
target/release/events ; target/release/stats W/tr/*.trace
```
`samples/` holds 60,000 records each of tpcb and Python json; full outputs are in `results/`.
