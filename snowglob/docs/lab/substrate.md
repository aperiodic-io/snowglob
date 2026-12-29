# Substrate lab

What is the fastest and densest way to create, fork, snapshot and destroy an isolated machine without
KVM? Each POC is a hypothesis with a predicted bound against a control in the same group. Data:
`substrate.csv`. Code: `crates/lab`, kept in the private archive (`mote-lab <axis>`, `mote-lab again <axis>` to add a
pass).

## How far to trust the numbers

The campaign was stopped early because the box (4 vCPUs, Sapphire Rapids class, Linux 6.18, itself a VM) was
shared with other builds. Members of a group run round-robin and verdicts compare minima, so ratios within
a group hold up better than absolute times. Byte counts do not depend on load.

* **Quiet (load 1-2.5):** `create`; the `pagemap` rows marked "quiet pass".
* **Loaded, marked noisy:** `arena`, `copy` (6-7); `tlb`, `iso`, `delta` (6-17); `threads`, `wal`, `density` timings (11-20).
* **Rerun first:** `threads` (wall time under load 11-17; useless as scaling evidence, harness now uses
  CPU time), `wal` (all), `tlb/access`, `delta` encode and decode times, `arena/predirty`, `pagemap` extent, chunk16
  and B-tree rows.
* **Invalid:** `wal/tenants` timed file creation. Fixed in the code, not rerun.
* **Written but never run:** the wasmtime comparison (`crates/lab/wasmtime`), the tagless page-window variant
  in `tlb.rs`, zstd context reuse in `delta.rs`. `memcrate.rs` is an empty stub: the proposal below was never
  built, so its gains are those of the map-only prototypes, not end-to-end results.
* `/` is ext4 mounted `nobarrier`, so WAL latencies exclude a device cache flush and are optimistic.
* Mistakes found and fixed: a shared random seed let the first copy method warm the cache for the others and made glibc
  `memcpy` look 4x slow when cold; RSS hid the frames that later rounds recycled.
* PKU is hidden by the hypervisor, soft-dirty is not compiled in, no hugetlb pool: recorded as unavailable.

## Findings

**Creation** (32 MiB template, ns per create + dirty + destroy)

| dirty pages | fork | pooled mapping + DONTNEED | uffd WP_ASYNC + PAGEMAP_SCAN | mote-mem | contiguous slot + software dirty log |
|--:|--:|--:|--:|--:|--:|
| 0 | 1 100 000 | 231 | 8 540 | 18 | 3 |
| 1 | 1 110 000 | 5 990 | 10 100 | 639 | 39 |
| 64 | 1 890 000 | 258 000 | 70 500 | 18 800 | 8 100 |
| 1024 | 6 040 000 | 3 540 000 | 2 160 000 | 804 000 | 536 000 |
| 4096 | 16 100 000 | 11 500 000 | 7 350 000 | 3 980 000 | 3 650 000 |

The software map wins by 100x over fork at 64 dirty pages, but only by 4x at 4096, where copying dominates. The
advantage belongs to small write sets. A contiguous slot reset from a software dirty log is faster still (2.3x at 64), but it is a reset, not a value: it cannot fork or
snapshot. PAGEMAP_SCAN is the best kernel mechanism from 16 pages up. A handler-thread userfaultfd loses to fork from 64 pages.

**Page map** (map only, no page copies; address-space layout)

| structure | boot + 1 | + 64 | + 512 | fork with 512 dirty, + 16 | template lookup | bytes, 1 dirty | bytes, 16 dirty |
|---|--:|--:|--:|--:|--:|--:|--:|
| today: SipHash base, Arc radix64 delta | 469 | 5 542 | 40 300 | 4 354 | 30.6 | 4 526 | 8 558 |
| table base, slab-indexed radix64 | 254 | 2 154 | 13 100 | 3 016 | 12.4 | 1 316 | 2 876 |
| table base, owner-stamped radix64 | 169 | 1 593 | 9 820 | 1 027 | 11.6 | 2 758 | 5 990 |
| table base, sorted chunk64 array | 103 | 2 130 | 19 000 | 2 685 | 12.4 | 387 | 1 251 |
| table base, hash delta | 66 | 1 716 | 12 000 | 10 460 | 11.0 | 134 | 596 |
| plain persistent radix64, no base | 2 425 | 20 500 | 117 000 | 8 974 | 13.3 | 4 518 | 8 550 |

Base + delta is confirmed: plain persistence is 4-5x slower because copying a leaf bumps 64 frame counts. Owner stamps are fastest
but keep every page of a sealed ancestor alive until its last descendant dies, which rules them out for a lineage that is snapshotted
continuously. Hash and flat arrays are smallest but copy the whole delta on fork (32-41 us at 2048 dirty). Radix fanout 16 halves the bytes and is slower from 16 dirty pages up.

**Copying.** `memcpy` is within about 25% of the best method for a 4 KiB copy into a recycled frame; non-temporal stores lose 2-3x when
the copy is then read. LIFO recycling matters more: a FIFO free list costs 5.9x.
**Page size.** For database-like updates 1 KiB CoW copies 3.3x fewer bytes and runs 2.9x faster than 4 KiB; for stack and heap
runs it gains nothing. 16 KiB loses 1.3-5.7x.
**Huge pages** speed random loads 1.8x but not page copies, and first touch only 1.4x (5x was predicted).
**Pre-dirtying** a correctly predicted write set removes 70-75% of request latency, not the 90% predicted. Pooling
machines without pre-dirtying is *slower* (1.1-1.8x): the pool's frames are colder than freshly recycled ones.
**Teardown.** Parking a dead machine for later costs 4-124 ns against 0.5-69 us for dropping it; handing it to a reaper thread loses for small machines.

**TLB.** In ideal loops the 256-entry TLB costs 3.6x a raw pointer on sequential L1 loads (1.70 against 0.47 ns), 2.1x on random pairs
and 1.7x on dependent loads. Size matters less than conflicts: copying between buffers that alias
takes 4.9 ns per access direct-mapped and 1.7 ns with 128x2 or separate load and store arrays, though the split arrays are 1.4x slower on
random 16 MiB access. A machine id in the tag saves a 100 ns flush but slows hits. Indexing a complete page table with no TLB took 1.1 ns sequentially
and beat every TLB except on dependent loads of 1 MiB and more; that variant checks no permissions, so it is a lead, not a result.

**Density.** Sleeping forked process 428 KB; `PageMap` value 32 B (a million held); one dirty page 8.6 KB, over half of it map nodes (500 000 held,
RSS agrees within 1%); hibernated as xor + lz4 against the template 80 B (a million held). The dirty pages here differ by 16 bytes, which flatters
hibernation; real pages are in the next paragraph. `PageMap` excludes registers, kernel and filesystem state.

**Checkpoints.** Pages captured from live processes. SQLite transactions change 111 of 4096 bytes per dirtied page: zstd-1 alone gives 349 B/page, xor + lz4 98,
xor + zstd-1 67, changed 8-byte words + zstd-1 59. Python JSON work: 791, 651, 370 and 278. Changed words + zstd-1 is smallest among the fast codecs and about 1.6 us/page on SQLite.

**WAL.** Overwriting a zero-filled file with O_DIRECT + O_DSYNC takes 34 us against 103 us for append + fdatasync. `fallocate` alone is not enough (84 us with the same flags). io_uring gains nothing for one
write. 256 records per flush cost 0.27 us each. Log flushes also stay 3x cheaper beside a checkpointing neighbour (minimum; medians were 1114 against 67-102 us).

**Isolation.** seccomp adds about 9 ns per system call at any filter length, 36+ ns if it reads arguments; Landlock adds 20% to `open`. Per worker both are cheap. A process per tenant costs at least 4 us per crossing and 428 KB.

## Recommended changes to `crates/mem`

Not implemented or measured end to end. Gains are from the prototypes above.

1. **Move map nodes into a slab like the frame arena.** Node = `[u32; 64]`, inner words are node indices, leaf words are frames, counts in a side table, thread-cached free list. Keep the algorithm. Map cost falls
   1.8x (1 page) to 3.1x (512), metadata 3.4x (4526 to 1316 B). At 64 pages that is about 3.4 of the 18.8 us total boot. Costs stay O(depth), unlike the smaller array and hash deltas, which a sparse hostile guest could make O(n). Reserve node 0 as all zeroes.
2. **Replace the SipHash base.** Minimal: a multiplicative hasher, 30.6 to 20.8 ns per lookup. Better: use a frozen radix tree of the same nodes, read without touching counts (13-15 ns measured for that lookup). `Base` and its `HashMap` go away and a first `freeze` becomes O(1). Avoid the 4 KiB-node table for file maps: thousands of small files would each pay for three nodes.
3. **Do not clone the base `Arc` in `get_mut`.** It is two atomic operations per call on a line shared by every core using the template. Take the fields apart instead:
   `let PageMap { base, root, own } = self; let s = slot_mut(root, idx);` with `slot_mut` as a free function. One clone + drop is 17 ns uncontended; the contended cost needs the `threads` rerun.
4. **Shard the `live` counter** in `arena.rs` (one padded counter per thread, summed in `arena_stats`): two shared atomics per frame today. Same caveat.
5. **Prune `for_each`.** It walks the whole delta even for a one-page range. Found by reading, not measured.
6. **Give trees a height** so that a small file's map is one node, not five. Not measured.
7. Leave alone: `memcpy`, LIFO free lists, 64-way fanout, 4 KiB pages.

<!-- generated ranking: do not edit below -->

## Ranking

1841 experiments executed: 135 controls, 971 confirmed, 729 refuted, 6 invalid (kept, marked). 12 more could not run here.

### create/process

**Create and destroy an empty isolation container** (no memory), ns

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | software machine value | 17.9 | 21.1 | 0.00x | ≤0.001 | confirmed |
| 2 | clone(VM|VFORK) | 37182 | 46755 | 0.29x | ≤0.5 | confirmed |
| 3 | std::thread spawn + join | 49844 | 73949 | 0.39x | ≤0.5 | confirmed |
| 4 | clone(NEWUSER) | 122401 | 203785 | 0.95x | ≤2 | confirmed: noisy: median > 1.5x min |
| 5 | fork | 128589 | 182900 | 1.00x |  | control |
| 6 | clone(NEWPID) | 160587 | 220249 | 1.25x | ≤1.5 | confirmed |
| 7 | clone(NEWUTS|NEWIPC) | 169369 | 198850 | 1.32x | ≤1.5 | confirmed |
| 8 | clone(NEWNS) | 257854 | 381155 | 2.01x | ≤2 | refuted |
| 9 | clone(NEWNET) | 442710 | 635256 | 3.44x | ≤20 | confirmed |
| 10 | clone(all namespaces) | 632994 | 798324 | 4.92x | ≤20 | confirmed |
| 11 | posix_spawn /bin/true | 959219 | 1099874 | 7.46x | ≤10 | confirmed |

### create/cycle

**Create + dirty + destroy one machine** (template 32 MiB; 0 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 2.576 | 2.783 | 0.00x | ≤0.01 | confirmed |
| 2 | software PageMap (mote-mem) | 18.4 | 19.5 | 0.00x | ≤0.01 | confirmed |
| 3 | slot + SIGSEGV dirty log + memcpy | 192.7 | 200.4 | 0.00x | ≤0.1 | confirmed |
| 4 | pooled slot + MADV_DONTNEED | 231.1 | 243.9 | 0.00x | ≤0.1 | confirmed |
| 5 | userfaultfd MISSING; handler thread | 285.6 | 291.1 | 0.00x | ≤1 | confirmed |
| 6 | userfaultfd MISSING; SIGBUS in-thread | 291.3 | 306.7 | 0.00x | ≤0.33 | confirmed |
| 7 | mmap MAP_PRIVATE of memfd | 1437 | 1646 | 0.00x | ≤0.2 | confirmed |
| 8 | mmap + mremap into fixed slot | 2770 | 3339 | 0.00x | ≤0.25 | confirmed |
| 9 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 8542 | 9170 | 0.01x | ≤0.2 | confirmed |
| 10 | fork + exit + wait | 1103803 | 1231207 | 1.00x |  | control |
| 11 | full memcpy of the template | 5804158 | 6566495 | 5.26x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 32 MiB; 1 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 38.9 | 39.9 | 0.00x | ≤0.01 | confirmed |
| 2 | software PageMap (mote-mem) | 638.7 | 670.8 | 0.00x | ≤0.01 | confirmed |
| 3 | userfaultfd MISSING; SIGBUS in-thread | 4645 | 4897 | 0.00x | ≤0.33 | confirmed |
| 4 | slot + SIGSEGV dirty log + memcpy | 5322 | 5956 | 0.00x | ≤0.1 | confirmed |
| 5 | pooled slot + MADV_DONTNEED | 5985 | 6446 | 0.01x | ≤0.1 | confirmed |
| 6 | mmap MAP_PRIVATE of memfd | 7457 | 9052 | 0.01x | ≤0.2 | confirmed |
| 7 | mmap + mremap into fixed slot | 9219 | 9744 | 0.01x | ≤0.25 | confirmed |
| 8 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 10129 | 10791 | 0.01x | ≤0.2 | confirmed |
| 9 | userfaultfd MISSING; handler thread | 42549 | 56530 | 0.04x | ≤1 | confirmed |
| 10 | fork + exit + wait | 1106045 | 1929948 | 1.00x |  | control: noisy: median > 1.5x min |
| 11 | full memcpy of the template | 5685198 | 6429824 | 5.14x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 32 MiB; 16 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 1998 | 2016 | 0.00x | ≤0.01 | confirmed |
| 2 | software PageMap (mote-mem) | 4954 | 5141 | 0.00x | ≤0.01 | confirmed |
| 3 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 27757 | 28167 | 0.02x | ≤0.2 | confirmed |
| 4 | userfaultfd MISSING; SIGBUS in-thread | 53460 | 58788 | 0.04x | ≤0.33 | confirmed |
| 5 | pooled slot + MADV_DONTNEED | 75095 | 81559 | 0.06x | ≤0.1 | confirmed |
| 6 | mmap MAP_PRIVATE of memfd | 76862 | 81797 | 0.06x | ≤0.2 | confirmed |
| 7 | mmap + mremap into fixed slot | 77497 | 79668 | 0.06x | ≤0.25 | confirmed |
| 8 | slot + SIGSEGV dirty log + memcpy | 83345 | 89259 | 0.07x | ≤0.1 | confirmed |
| 9 | userfaultfd MISSING; handler thread | 453726 | 560585 | 0.36x | ≤1 | confirmed |
| 10 | fork + exit + wait | 1255333 | 1303987 | 1.00x |  | control |
| 11 | full memcpy of the template | 6032333 | 6383216 | 4.81x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 32 MiB; 64 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 8143 | 8354 | 0.00x | ≤0.01 | confirmed |
| 2 | software PageMap (mote-mem) | 18794 | 20813 | 0.01x | ≤0.01 | confirmed |
| 3 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 70505 | 71997 | 0.04x | ≤0.2 | confirmed |
| 4 | userfaultfd MISSING; SIGBUS in-thread | 171323 | 175882 | 0.09x | ≤0.33 | confirmed |
| 5 | pooled slot + MADV_DONTNEED | 258458 | 277688 | 0.14x | ≤0.1 | refuted |
| 6 | mmap + mremap into fixed slot | 264019 | 278973 | 0.14x | ≤0.25 | confirmed |
| 7 | mmap MAP_PRIVATE of memfd | 274584 | 302298 | 0.15x | ≤0.2 | confirmed |
| 8 | slot + SIGSEGV dirty log + memcpy | 384807 | 397372 | 0.20x | ≤0.1 | refuted |
| 9 | fork + exit + wait | 1885761 | 2002167 | 1.00x |  | control |
| 10 | userfaultfd MISSING; handler thread | 1945578 | 2078604 | 1.03x | ≤1 | refuted |
| 11 | full memcpy of the template | 5578791 | 5923546 | 2.96x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 32 MiB; 256 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 55151 | 58180 | 0.02x | ≤0.01 | refuted |
| 2 | software PageMap (mote-mem) | 87279 | 103296 | 0.03x | ≤0.01 | refuted |
| 3 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 392917 | 398442 | 0.15x | ≤0.2 | confirmed |
| 4 | userfaultfd MISSING; SIGBUS in-thread | 732472 | 772584 | 0.28x | ≤0.33 | confirmed |
| 5 | pooled slot + MADV_DONTNEED | 928006 | 1055349 | 0.36x | ≤0.1 | refuted |
| 6 | mmap + mremap into fixed slot | 971699 | 1105843 | 0.38x | ≤0.25 | refuted |
| 7 | mmap MAP_PRIVATE of memfd | 1024287 | 1137661 | 0.40x | ≤0.2 | refuted |
| 8 | slot + SIGSEGV dirty log + memcpy | 2041299 | 2333362 | 0.79x | ≤0.1 | refuted |
| 9 | fork + exit + wait | 2575700 | 3040824 | 1.00x |  | control |
| 10 | full memcpy of the template | 5312051 | 5835844 | 2.06x | ≤1 | refuted |
| 11 | userfaultfd MISSING; handler thread | 6242098 | 7283246 | 2.42x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 32 MiB; 1024 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 536361 | 564066 | 0.09x | ≤0.01 | refuted |
| 2 | software PageMap (mote-mem) | 803837 | 859429 | 0.13x | ≤0.01 | refuted |
| 3 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 2159830 | 2245848 | 0.36x | ≤0.2 | refuted |
| 4 | userfaultfd MISSING; SIGBUS in-thread | 3391665 | 3477866 | 0.56x | ≤0.33 | refuted |
| 5 | mmap + mremap into fixed slot | 3510727 | 3643411 | 0.58x | ≤0.25 | refuted |
| 6 | pooled slot + MADV_DONTNEED | 3536562 | 3619181 | 0.59x | ≤0.1 | refuted |
| 7 | mmap MAP_PRIVATE of memfd | 3857732 | 4088627 | 0.64x | ≤0.2 | refuted |
| 8 | full memcpy of the template | 5584671 | 5836942 | 0.93x | ≤1 | confirmed |
| 9 | fork + exit + wait | 6035901 | 6188043 | 1.00x |  | control |
| 10 | slot + SIGSEGV dirty log + memcpy | 7888082 | 8107847 | 1.31x | ≤0.1 | refuted |
| 11 | userfaultfd MISSING; handler thread | 26160435 | 28459813 | 4.33x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 32 MiB; 4096 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 3652448 | 3992528 | 0.23x | ≤0.01 | refuted |
| 2 | software PageMap (mote-mem) | 3980907 | 4519402 | 0.25x | ≤0.01 | refuted |
| 3 | full memcpy of the template | 5561257 | 6214107 | 0.34x | ≤1 | confirmed |
| 4 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 7351863 | 7619298 | 0.46x | ≤0.2 | refuted |
| 5 | mmap + mremap into fixed slot | 11496438 | 12182696 | 0.71x | ≤0.25 | refuted |
| 6 | pooled slot + MADV_DONTNEED | 11512590 | 11911033 | 0.71x | ≤0.1 | refuted |
| 7 | mmap MAP_PRIVATE of memfd | 12174187 | 12794835 | 0.75x | ≤0.2 | refuted |
| 8 | userfaultfd MISSING; SIGBUS in-thread | 13618919 | 14001438 | 0.84x | ≤0.33 | refuted |
| 9 | fork + exit + wait | 16130156 | 17287289 | 1.00x |  | control |
| 10 | slot + SIGSEGV dirty log + memcpy | 28317850 | 29217545 | 1.76x | ≤0.1 | refuted |
| 11 | userfaultfd MISSING; handler thread | 102510691 | 107327703 | 6.36x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 1 MiB; 64 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 8021 | 8085 | 0.01x | ≤0.01 | refuted |
| 2 | software PageMap (mote-mem) | 13593 | 13754 | 0.02x | ≤0.01 | refuted |
| 3 | full memcpy of the template | 41500 | 42827 | 0.07x | ≤1 | confirmed |
| 4 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 50108 | 52189 | 0.09x | ≤0.2 | confirmed |
| 5 | pooled slot + MADV_DONTNEED | 126291 | 132842 | 0.22x | ≤0.1 | refuted |
| 6 | mmap + mremap into fixed slot | 134917 | 137769 | 0.24x | ≤0.25 | confirmed |
| 7 | mmap MAP_PRIVATE of memfd | 138979 | 146908 | 0.25x | ≤0.2 | refuted |
| 8 | userfaultfd MISSING; SIGBUS in-thread | 152612 | 154109 | 0.27x | ≤0.33 | confirmed |
| 9 | slot + SIGSEGV dirty log + memcpy | 333364 | 340550 | 0.59x | ≤0.1 | refuted |
| 10 | fork + exit + wait | 563805 | 623900 | 1.00x |  | control |
| 11 | userfaultfd MISSING; handler thread | 1780943 | 2096684 | 3.16x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 256 MiB; 64 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 7915 | 8314 | 0.00x | ≤0.01 | confirmed |
| 2 | software PageMap (mote-mem) | 22631 | 24449 | 0.00x | ≤0.01 | confirmed |
| 3 | userfaultfd WP_ASYNC + PAGEMAP_SCAN | 149324 | 212948 | 0.03x | ≤0.2 | confirmed |
| 4 | userfaultfd MISSING; SIGBUS in-thread | 250595 | 261583 | 0.05x | ≤0.33 | confirmed |
| 5 | pooled slot + MADV_DONTNEED | 309541 | 324872 | 0.06x | ≤0.1 | confirmed |
| 6 | mmap + mremap into fixed slot | 330161 | 415850 | 0.06x | ≤0.25 | confirmed |
| 7 | mmap MAP_PRIVATE of memfd | 337254 | 427098 | 0.07x | ≤0.2 | confirmed |
| 8 | slot + SIGSEGV dirty log + memcpy | 398935 | 425301 | 0.08x | ≤0.1 | confirmed |
| 9 | userfaultfd MISSING; handler thread | 2430796 | 2687029 | 0.48x | ≤1 | confirmed |
| 10 | fork + exit + wait | 5110101 | 5549993 | 1.00x |  | control |
| 11 | full memcpy of the template | 36172785 | 36885066 | 7.08x | ≤1 | refuted |
| 12 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

**Create + dirty + destroy one machine** (template 1024 MiB; 64 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous slot + software dirty log | 8564 | 9540 | 0.00x | ≤0.01 | confirmed |
| 2 | software PageMap (mote-mem) | 27026 | 49581 | 0.00x | ≤0.01 | confirmed: noisy: median > 1.5x min |
| 3 | userfaultfd MISSING; SIGBUS in-thread | 260660 | 294820 | 0.02x | ≤0.33 | confirmed |
| 4 | pooled slot + MADV_DONTNEED | 325585 | 484022 | 0.02x | ≤0.1 | confirmed |
| 5 | mmap MAP_PRIVATE of memfd | 348102 | 379611 | 0.02x | ≤0.2 | confirmed |
| 6 | mmap + mremap into fixed slot | 354094 | 403605 | 0.02x | ≤0.25 | confirmed |
| 7 | slot + SIGSEGV dirty log + memcpy | 409964 | 588090 | 0.03x | ≤0.1 | confirmed |
| 8 | userfaultfd MISSING; handler thread | 2151572 | 2609156 | 0.14x | ≤1 | confirmed |
| 9 | fork + exit + wait | 15457512 | 17994703 | 1.00x |  | control |
| 10 | clear_refs soft-dirty | - | - | - | ≤1 | unavailable: CONFIG_MEM_SOFT_DIRTY is off |

### pagemap/boot

**Boot from template and dirty 0 pages** (vmas; 8188 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain persistent radix16 | 17.3 | 19.6 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 2 | plain radix64; immortal template frames | 17.4 | 20.8 | 1.00x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 3 | fast-hash base + radix64 delta | 17.4 | 20.8 | 1.00x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 4 | plain persistent radix128 | 17.4 | 19.7 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 5 | plain persistent radix8 | 17.4 | 21.3 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 6 | sip-hash base + radix64 delta (today) | 17.4 | 22.0 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 7 | table base + radix16 delta | 17.4 | 22.3 | 1.00x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 8 | plain persistent radix32 | 17.4 | 19.9 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 9 | plain HAMT (imbl) | 17.4 | 19.6 | 1.00x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 10 | table base + HAMT delta | 17.4 | 22.0 | 1.00x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 11 | plain persistent radix512 | 17.4 | 21.3 | 1.00x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 12 | plain persistent radix64 | 17.4 | 18.0 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 13 | plain owner-stamped radix64 | 17.4 | 18.8 | 1.00x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 14 | 3-level table base + radix64 delta | 17.5 | 22.4 | 1.01x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 15 | table base + slab-indexed radix64 delta | 17.7 | 21.9 | 1.02x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 16 | plain persistent B-tree (imbl) | 17.9 | 18.7 | 1.03x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 17 | sorted-chunk base + radix64 delta | 18.0 | 20.5 | 1.04x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 18 | plain slab-indexed radix64 | 19.8 | 21.7 | 1.14x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 19 | extent base + shared chunk64 array | 20.7 | 22.0 | 1.19x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 20 | table base + B-tree of chunk64 | 20.8 | 22.7 | 1.20x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 21 | extent base + radix64 delta | 20.8 | 22.0 | 1.20x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 22 | extent base + shared chunk16 array | 21.0 | 21.9 | 1.21x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 23 | table base + sorted-vec delta | 24.4 | 31.1 | 1.40x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 24 | table base + bitmap-packed chunk delta | 24.9 | 29.3 | 1.43x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 25 | table base + hash delta | 25.9 | 31.6 | 1.49x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 26 | table base + sorted chunk64 delta | 28.8 | 34.4 | 1.66x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 27 | table base + owner-stamped radix64 delta | 30.3 | 35.0 | 1.74x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 28 | table base + sorted chunk16 delta | 34.1 | 34.7 | 1.96x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 29 | sorted vec; copied | 122931 | 131459 | 7074.37x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 1 pages** (vmas; 8188 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 41.1 | 44.2 | 0.09x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + bitmap-packed chunk delta | 57.4 | 85.9 | 0.12x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + hash delta | 66.0 | 82.7 | 0.14x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + HAMT delta | 74.4 | 95.9 | 0.16x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk16 delta | 91.2 | 111.6 | 0.19x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | table base + sorted chunk64 delta | 102.7 | 111.7 | 0.22x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 7 | extent base + shared chunk16 array | 116.4 | 156.2 | 0.25x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 8 | extent base + shared chunk64 array | 132.9 | 200.8 | 0.28x | ≤0.7 | confirmed: noisy: median > 1.5x min; noisy: box at load 17-20 on 4 cores |
| 9 | table base + B-tree of chunk64 | 143.5 | 198.2 | 0.31x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | plain owner-stamped radix64 | 154.2 | 216.3 | 0.33x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 11 | table base + owner-stamped radix64 delta | 169.0 | 287.8 | 0.36x | ≤0.8 | confirmed: noisy: median > 1.5x min; best of a quiet pass and a loaded pass |
| 12 | table base + slab-indexed radix64 delta | 254.3 | 357.2 | 0.54x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 13 | table base + radix16 delta | 420.8 | 445.6 | 0.90x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 14 | fast-hash base + radix64 delta | 462.6 | 502.6 | 0.99x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 15 | sorted-chunk base + radix64 delta | 463.1 | 480.5 | 0.99x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 16 | sip-hash base + radix64 delta (today) | 469.0 | 540.0 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 17 | 3-level table base + radix64 delta | 472.9 | 510.7 | 1.01x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 18 | extent base + radix64 delta | 640.3 | 1016 | 1.37x | ≤0.9 | refuted: noisy: median > 1.5x min; noisy: box at load 17-20 on 4 cores |
| 19 | plain persistent B-tree (imbl) | 879.0 | 1044 | 1.87x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 20 | plain persistent radix8 | 999.9 | 1240 | 2.13x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix16 | 1208 | 1444 | 2.58x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain radix64; immortal template frames | 1530 | 1635 | 3.26x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain HAMT (imbl) | 1572 | 1974 | 3.35x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix32 | 1650 | 1973 | 3.52x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain persistent radix64 | 2425 | 3263 | 5.17x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain slab-indexed radix64 | 2634 | 2881 | 5.62x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain persistent radix128 | 3184 | 3793 | 6.79x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 9915 | 12402 | 21.14x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | sorted vec; copied | 124365 | 131971 | 265.18x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 16 pages** (vmas; 8188 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + bitmap-packed chunk delta | 251.7 | 310.0 | 0.15x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + sorted-vec delta | 327.6 | 336.4 | 0.19x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + sorted chunk16 delta | 411.1 | 427.7 | 0.24x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 4 | table base + HAMT delta | 420.4 | 427.8 | 0.24x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk64 delta | 499.3 | 529.8 | 0.29x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 6 | plain owner-stamped radix64 | 518.0 | 569.5 | 0.30x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + hash delta | 540.4 | 562.9 | 0.31x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + owner-stamped radix64 delta | 564.0 | 615.7 | 0.33x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 9 | extent base + shared chunk16 array | 597.1 | 626.6 | 0.35x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | extent base + shared chunk64 array | 671.5 | 689.5 | 0.39x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | table base + slab-indexed radix64 delta | 729.2 | 761.2 | 0.42x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 12 | table base + B-tree of chunk64 | 762.3 | 840.2 | 0.44x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | sorted-chunk base + radix64 delta | 1696 | 1747 | 0.98x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 14 | 3-level table base + radix64 delta | 1714 | 1751 | 0.99x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 15 | fast-hash base + radix64 delta | 1714 | 1791 | 0.99x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 16 | sip-hash base + radix64 delta (today) | 1730 | 1782 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 17 | extent base + radix64 delta | 1750 | 1801 | 1.01x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | table base + radix16 delta | 2094 | 2305 | 1.21x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 19 | plain radix64; immortal template frames | 3413 | 3557 | 1.97x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain persistent B-tree (imbl) | 3550 | 3755 | 2.05x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix8 | 4134 | 4365 | 2.39x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent radix16 | 4270 | 4441 | 2.47x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 4781 | 4907 | 2.76x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix64 | 7024 | 7501 | 4.06x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain slab-indexed radix64 | 7283 | 7395 | 4.21x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix128 | 10324 | 10956 | 5.97x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 15042 | 17971 | 8.70x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 26765 | 27310 | 15.47x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | sorted vec; copied | 123112 | 126773 | 71.17x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 64 pages** (vmas; 8188 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + bitmap-packed chunk delta | 1251 | 1528 | 0.23x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | plain owner-stamped radix64 | 1489 | 1595 | 0.27x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + owner-stamped radix64 delta | 1593 | 1680 | 0.29x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + hash delta | 1716 | 1792 | 0.31x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk16 delta | 1873 | 2592 | 0.34x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | table base + sorted-vec delta | 1901 | 2005 | 0.34x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + sorted chunk64 delta | 2130 | 2192 | 0.38x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + slab-indexed radix64 delta | 2154 | 2197 | 0.39x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 9 | table base + HAMT delta | 2246 | 2339 | 0.41x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 10 | extent base + shared chunk16 array | 2536 | 2577 | 0.46x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | extent base + shared chunk64 array | 2786 | 3015 | 0.50x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 12 | table base + B-tree of chunk64 | 3149 | 3188 | 0.57x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | sorted-chunk base + radix64 delta | 5366 | 5839 | 0.97x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 14 | sip-hash base + radix64 delta (today) | 5542 | 5994 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 15 | fast-hash base + radix64 delta | 5631 | 5835 | 1.02x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 16 | 3-level table base + radix64 delta | 5636 | 5725 | 1.02x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 17 | extent base + radix64 delta | 5733 | 6334 | 1.03x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | table base + radix16 delta | 7618 | 8172 | 1.37x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 19 | plain radix64; immortal template frames | 8278 | 8513 | 1.49x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain persistent B-tree (imbl) | 13976 | 14383 | 2.52x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix16 | 14980 | 16236 | 2.70x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent radix8 | 15048 | 15449 | 2.72x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 16730 | 17624 | 3.02x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix64 | 20514 | 21824 | 3.70x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain slab-indexed radix64 | 22118 | 22815 | 3.99x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix128 | 30766 | 33128 | 5.55x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 42301 | 44716 | 7.63x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 78319 | 84070 | 14.13x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | sorted vec; copied | 117877 | 126793 | 21.27x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 512 pages** (vmas; 8188 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 8793 | 9368 | 0.22x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + owner-stamped radix64 delta | 9821 | 10127 | 0.24x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + hash delta | 12018 | 12486 | 0.30x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + slab-indexed radix64 delta | 13075 | 13740 | 0.32x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + bitmap-packed chunk delta | 17317 | 18820 | 0.43x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + sorted chunk16 delta | 18815 | 19692 | 0.47x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 7 | table base + sorted chunk64 delta | 18987 | 20511 | 0.47x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 8 | extent base + shared chunk64 array | 22773 | 23932 | 0.57x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | extent base + shared chunk16 array | 22963 | 24853 | 0.57x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | table base + HAMT delta | 24704 | 25668 | 0.61x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 11 | table base + sorted-vec delta | 27437 | 28581 | 0.68x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 12 | table base + B-tree of chunk64 | 36442 | 36946 | 0.91x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 13 | 3-level table base + radix64 delta | 37016 | 38627 | 0.92x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 14 | fast-hash base + radix64 delta | 37100 | 39124 | 0.92x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 15 | sorted-chunk base + radix64 delta | 38140 | 39813 | 0.95x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 16 | sip-hash base + radix64 delta (today) | 40266 | 41430 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 17 | extent base + radix64 delta | 41018 | 41494 | 1.02x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | plain radix64; immortal template frames | 47190 | 48436 | 1.17x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 19 | table base + radix16 delta | 51793 | 55690 | 1.29x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain persistent radix16 | 89092 | 96216 | 2.21x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix32 | 93531 | 100284 | 2.32x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent B-tree (imbl) | 99420 | 109642 | 2.47x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix8 | 100971 | 104548 | 2.51x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix64 | 116737 | 125761 | 2.90x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain slab-indexed radix64 | 118393 | 120009 | 2.94x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix128 | 133830 | 146216 | 3.32x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | sorted vec; copied | 134533 | 136386 | 3.34x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 144363 | 160403 | 3.59x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | plain HAMT (imbl) | 162693 | 174887 | 4.04x | ≤2 | refuted: best of a quiet pass and a loaded pass |

### pagemap/lookup

**Random lookup of template pages; 64 dirty** (vmas; 8188 pages), ns/lookup

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain persistent radix512 | 11.0 | 11.5 | 0.36x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + hash delta | 11.0 | 11.8 | 0.36x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + owner-stamped radix64 delta | 11.6 | 12.1 | 0.38x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + sorted-vec delta | 11.7 | 12.2 | 0.38x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk16 delta | 12.2 | 15.5 | 0.40x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | table base + sorted chunk64 delta | 12.4 | 13.1 | 0.40x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + slab-indexed radix64 delta | 12.4 | 12.8 | 0.41x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | plain radix64; immortal template frames | 13.1 | 13.7 | 0.43x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 9 | plain owner-stamped radix64 | 13.2 | 13.7 | 0.43x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 10 | table base + bitmap-packed chunk delta | 13.2 | 14.3 | 0.43x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 11 | plain persistent radix64 | 13.3 | 13.7 | 0.43x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 12 | plain persistent radix128 | 13.3 | 14.0 | 0.43x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 13 | 3-level table base + radix64 delta | 14.2 | 14.8 | 0.46x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 14 | plain slab-indexed radix64 | 14.5 | 15.5 | 0.48x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 15 | table base + HAMT delta | 15.2 | 17.7 | 0.50x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 16 | plain persistent radix32 | 15.8 | 16.9 | 0.52x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 17 | fast-hash base + radix64 delta | 20.8 | 22.4 | 0.68x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 18 | plain persistent radix16 | 21.3 | 22.4 | 0.70x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 19 | table base + radix16 delta | 22.0 | 24.4 | 0.72x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 20 | extent base + shared chunk16 array | 25.7 | 26.6 | 0.84x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 21 | table base + B-tree of chunk64 | 26.6 | 30.0 | 0.87x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 22 | extent base + shared chunk64 array | 27.0 | 28.4 | 0.88x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 23 | extent base + radix64 delta | 29.8 | 30.1 | 0.98x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 24 | plain persistent radix8 | 30.4 | 31.3 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 25 | sip-hash base + radix64 delta (today) | 30.6 | 33.4 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 26 | sorted-chunk base + radix64 delta | 35.0 | 36.5 | 1.14x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 38.1 | 72.1 | 1.25x | ≤2 | confirmed: noisy: median > 1.5x min; best of a quiet pass and a loaded pass |
| 28 | sorted vec; copied | 68.4 | 77.0 | 2.24x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 29 | plain persistent B-tree (imbl) | 97.5 | 117.3 | 3.19x | ≤2 | refuted: best of a quiet pass and a loaded pass |

**Lookup of the machine's own 64 dirty pages** (vmas; 8188 pages), ns/lookup

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + B-tree of chunk64 | 6.755 | 6.951 | 0.57x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 2 | plain owner-stamped radix64 | 9.604 | 9.906 | 0.81x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + owner-stamped radix64 delta | 9.605 | 9.662 | 0.81x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 4 | plain persistent radix512 | 9.668 | 10.2 | 0.81x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + hash delta | 10.7 | 10.8 | 0.90x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 6 | plain radix64; immortal template frames | 11.8 | 11.9 | 0.99x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 7 | plain persistent radix128 | 11.9 | 12.0 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 8 | plain persistent radix64 | 11.9 | 12.0 | 1.00x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 9 | fast-hash base + radix64 delta | 11.9 | 12.3 | 1.00x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 10 | sip-hash base + radix64 delta (today) | 11.9 | 12.1 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 11 | sorted-chunk base + radix64 delta | 12.1 | 12.3 | 1.02x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 12 | 3-level table base + radix64 delta | 12.2 | 12.3 | 1.02x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 13 | extent base + radix64 delta | 12.2 | 12.4 | 1.03x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 14 | table base + HAMT delta | 12.7 | 13.0 | 1.07x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 15 | table base + slab-indexed radix64 delta | 13.1 | 13.7 | 1.11x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 16 | plain slab-indexed radix64 | 13.3 | 13.8 | 1.12x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 17 | plain persistent radix32 | 14.1 | 14.5 | 1.18x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 18 | extent base + shared chunk64 array | 16.3 | 16.6 | 1.37x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 19 | table base + sorted chunk64 delta | 16.6 | 17.2 | 1.40x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain HAMT (imbl) | 16.6 | 17.0 | 1.40x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix16 | 18.3 | 18.4 | 1.54x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | table base + radix16 delta | 18.9 | 19.4 | 1.59x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 23 | extent base + shared chunk16 array | 19.8 | 20.0 | 1.66x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 24 | table base + sorted chunk16 delta | 20.1 | 20.4 | 1.69x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 25 | table base + sorted-vec delta | 21.4 | 22.1 | 1.80x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix8 | 22.6 | 23.4 | 1.90x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | table base + bitmap-packed chunk delta | 23.1 | 24.2 | 1.95x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 28 | sorted vec; copied | 46.8 | 47.9 | 3.93x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 29 | plain persistent B-tree (imbl) | 60.6 | 63.5 | 5.10x | ≤2 | refuted: best of a quiet pass and a loaded pass |

### pagemap/refork

**Fork a running machine (2048 scattered dirty) and dirty 1 more** (vmas; 8188 pages), ns/fork

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 168.8 | 176.8 | 0.10x | ≤1 | confirmed: noisy: box at load 17-20 on 4 cores |
| 2 | table base + owner-stamped radix64 delta | 201.6 | 205.9 | 0.12x | ≤0.8 | confirmed: noisy: box at load 17-20 on 4 cores |
| 3 | table base + B-tree of chunk64 | 761.5 | 808.2 | 0.46x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 4 | plain persistent B-tree (imbl) | 947.3 | 961.8 | 0.57x | ≤2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 5 | table base + radix16 delta | 1018 | 1062 | 0.62x | ≤0.8 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | plain persistent radix8 | 1036 | 1077 | 0.63x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 7 | plain persistent radix16 | 1165 | 1214 | 0.70x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 8 | table base + HAMT delta | 1287 | 1466 | 0.78x | ≤1 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | plain persistent radix32 | 1373 | 1471 | 0.83x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | plain HAMT (imbl) | 1411 | 1528 | 0.85x | ≤2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | 3-level table base + radix64 delta | 1637 | 1741 | 0.99x | ≤0.8 | refuted: noisy: box at load 17-20 on 4 cores |
| 12 | sorted-chunk base + radix64 delta | 1641 | 1794 | 0.99x | ≤1 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | sip-hash base + radix64 delta (today) | 1655 | 1757 | 1.00x |  | control: noisy: box at load 17-20 on 4 cores |
| 14 | table base + slab-indexed radix64 delta | 1676 | 1769 | 1.01x | ≤0.8 | refuted: noisy: box at load 17-20 on 4 cores |
| 15 | plain radix64; immortal template frames | 1685 | 1799 | 1.02x | ≤1.2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 16 | extent base + radix64 delta | 1691 | 1768 | 1.02x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 17 | fast-hash base + radix64 delta | 1732 | 1792 | 1.05x | ≤0.95 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | extent base + shared chunk64 array | 2084 | 2165 | 1.26x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 19 | table base + sorted chunk64 delta | 2129 | 2162 | 1.29x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 20 | plain persistent radix64 | 2399 | 2491 | 1.45x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 21 | plain slab-indexed radix64 | 2512 | 2708 | 1.52x | ≤1.2 | refuted: noisy: box at load 17-20 on 4 cores |
| 22 | plain persistent radix128 | 3207 | 3376 | 1.94x | ≤1.5 | refuted: noisy: box at load 17-20 on 4 cores |
| 23 | table base + sorted chunk16 delta | 7250 | 7524 | 4.38x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 24 | extent base + shared chunk16 array | 7308 | 7558 | 4.42x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 25 | plain persistent radix512 | 9623 | 10175 | 5.82x | ≤2 | refuted: noisy: box at load 17-20 on 4 cores |
| 26 | table base + sorted-vec delta | 28175 | 30971 | 17.03x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 27 | table base + hash delta | 32422 | 34261 | 19.60x | ≤0.8 | refuted: noisy: box at load 17-20 on 4 cores |
| 28 | table base + bitmap-packed chunk delta | 35955 | 39443 | 21.73x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 29 | sorted vec; copied | 124999 | 130945 | 75.55x | ≤1 | refuted: noisy: box at load 17-20 on 4 cores |

### pagemap/bytes

**Metadata per live machine with 1 dirty pages** (vmas; 8188 pages), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 112.4 | 112.6 | 0.02x | ≤0.7 | confirmed |
| 2 | table base + hash delta | 133.5 | 133.6 | 0.03x | ≤0.8 | confirmed |
| 3 | table base + sorted chunk16 delta | 203.2 | 203.5 | 0.04x | ≤0.7 | confirmed |
| 4 | table base + bitmap-packed chunk delta | 233.5 | 233.6 | 0.05x | ≤0.7 | confirmed |
| 5 | extent base + shared chunk16 array | 235.6 | 236.2 | 0.05x | ≤0.7 | confirmed |
| 6 | table base + sorted chunk64 delta | 387.4 | 387.5 | 0.09x | ≤0.7 | confirmed |
| 7 | extent base + shared chunk64 array | 418.2 | 419.0 | 0.09x | ≤0.7 | confirmed |
| 8 | table base + B-tree of chunk64 | 603.3 | 603.3 | 0.13x | ≤0.7 | confirmed |
| 9 | table base + HAMT delta | 804.0 | 804.0 | 0.18x | ≤1 | confirmed |
| 10 | plain slab-indexed radix64 | 1304 | 1304 | 0.29x | ≤1.2 | confirmed |
| 11 | plain persistent B-tree (imbl) | 1314 | 1314 | 0.29x | ≤2 | confirmed |
| 12 | table base + slab-indexed radix64 delta | 1316 | 1316 | 0.29x | ≤0.8 | confirmed |
| 13 | plain persistent radix8 | 1513 | 1513 | 0.33x | ≤1.5 | confirmed |
| 14 | plain HAMT (imbl) | 2028 | 2028 | 0.45x | ≤2 | confirmed |
| 15 | plain persistent radix16 | 2115 | 2115 | 0.47x | ≤1.5 | confirmed |
| 16 | table base + radix16 delta | 2123 | 2123 | 0.47x | ≤0.8 | confirmed |
| 17 | plain owner-stamped radix64 | 2750 | 2750 | 0.61x | ≤1 | confirmed |
| 18 | table base + owner-stamped radix64 delta | 2758 | 2758 | 0.61x | ≤0.8 | confirmed |
| 19 | plain persistent radix32 | 2871 | 2871 | 0.63x | ≤1.5 | confirmed |
| 20 | plain persistent radix64 | 4518 | 4518 | 1.00x | ≤1.5 | confirmed |
| 21 | plain radix64; immortal template frames | 4518 | 4518 | 1.00x | ≤1.2 | confirmed |
| 22 | extent base + radix64 delta | 4526 | 4526 | 1.00x | ≤0.9 | refuted |
| 23 | sip-hash base + radix64 delta (today) | 4526 | 4526 | 1.00x |  | control |
| 24 | fast-hash base + radix64 delta | 4526 | 4526 | 1.00x | ≤0.95 | refuted |
| 25 | sorted-chunk base + radix64 delta | 4526 | 4526 | 1.00x | ≤1 | confirmed |
| 26 | 3-level table base + radix64 delta | 4526 | 4526 | 1.00x | ≤0.8 | refuted |
| 27 | plain persistent radix128 | 8861 | 8861 | 1.96x | ≤1.5 | refuted |
| 28 | plain persistent radix512 | 26768 | 26768 | 5.91x | ≤2 | refuted |
| 29 | sorted vec; copied | 131048 | 131048 | 28.95x | ≤1 | refuted |

**Metadata per live machine with 16 dirty pages** (vmas; 8188 pages), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 304.4 | 304.5 | 0.04x | ≤0.7 | confirmed |
| 2 | table base + bitmap-packed chunk delta | 333.4 | 334.3 | 0.04x | ≤0.7 | confirmed |
| 3 | table base + sorted chunk16 delta | 490.9 | 491.2 | 0.06x | ≤0.7 | confirmed |
| 4 | extent base + shared chunk16 array | 521.6 | 522.1 | 0.06x | ≤0.7 | confirmed |
| 5 | table base + hash delta | 595.8 | 595.8 | 0.07x | ≤0.8 | confirmed |
| 6 | table base + sorted chunk64 delta | 1251 | 1251 | 0.15x | ≤0.7 | confirmed |
| 7 | extent base + shared chunk64 array | 1281 | 1282 | 0.15x | ≤0.7 | confirmed |
| 8 | table base + B-tree of chunk64 | 1467 | 1467 | 0.17x | ≤0.7 | confirmed |
| 9 | table base + HAMT delta | 1684 | 1684 | 0.20x | ≤1 | confirmed |
| 10 | plain slab-indexed radix64 | 2864 | 2864 | 0.33x | ≤1.2 | confirmed |
| 11 | table base + slab-indexed radix64 delta | 2876 | 2876 | 0.34x | ≤0.8 | confirmed |
| 12 | plain persistent radix8 | 3305 | 3306 | 0.39x | ≤1.5 | confirmed |
| 13 | plain persistent B-tree (imbl) | 3906 | 3906 | 0.46x | ≤2 | confirmed |
| 14 | plain persistent radix16 | 4132 | 4132 | 0.48x | ≤1.5 | confirmed |
| 15 | table base + radix16 delta | 4140 | 4140 | 0.48x | ≤0.8 | confirmed |
| 16 | plain persistent radix32 | 5528 | 5528 | 0.65x | ≤1.5 | confirmed |
| 17 | plain owner-stamped radix64 | 5982 | 5983 | 0.70x | ≤1 | confirmed |
| 18 | table base + owner-stamped radix64 delta | 5990 | 5991 | 0.70x | ≤0.8 | confirmed |
| 19 | plain persistent radix64 | 8550 | 8550 | 1.00x | ≤1.5 | confirmed |
| 20 | plain radix64; immortal template frames | 8550 | 8550 | 1.00x | ≤1.2 | confirmed |
| 21 | sip-hash base + radix64 delta (today) | 8558 | 8558 | 1.00x |  | control |
| 22 | fast-hash base + radix64 delta | 8558 | 8558 | 1.00x | ≤0.95 | refuted |
| 23 | sorted-chunk base + radix64 delta | 8558 | 8558 | 1.00x | ≤1 | confirmed |
| 24 | 3-level table base + radix64 delta | 8558 | 8558 | 1.00x | ≤0.8 | refuted |
| 25 | extent base + radix64 delta | 8558 | 8558 | 1.00x | ≤0.9 | refuted |
| 26 | plain persistent radix128 | 14653 | 14653 | 1.71x | ≤1.5 | refuted |
| 27 | plain HAMT (imbl) | 19148 | 19148 | 2.24x | ≤2 | refuted |
| 28 | plain persistent radix512 | 39152 | 39152 | 4.57x | ≤2 | refuted |
| 29 | sorted vec; copied | 131048 | 131048 | 15.31x | ≤1 | refuted |

**Metadata per live machine with 64 dirty pages** (vmas; 8188 pages), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 1072 | 1072 | 0.07x | ≤0.7 | confirmed |
| 2 | table base + bitmap-packed chunk delta | 1200 | 1202 | 0.08x | ≤0.7 | confirmed |
| 3 | table base + hash delta | 2248 | 2248 | 0.14x | ≤0.8 | confirmed |
| 4 | table base + sorted chunk16 delta | 2383 | 2383 | 0.15x | ≤0.7 | confirmed |
| 5 | extent base + shared chunk16 array | 2415 | 2415 | 0.15x | ≤0.7 | confirmed |
| 6 | table base + sorted chunk64 delta | 4614 | 4614 | 0.29x | ≤0.7 | confirmed |
| 7 | table base + B-tree of chunk64 | 4635 | 4635 | 0.29x | ≤0.7 | confirmed |
| 8 | extent base + shared chunk64 array | 4646 | 4647 | 0.29x | ≤0.7 | confirmed |
| 9 | plain slab-indexed radix64 | 6764 | 6764 | 0.42x | ≤1.2 | confirmed |
| 10 | table base + slab-indexed radix64 delta | 6776 | 6776 | 0.42x | ≤0.8 | confirmed |
| 11 | table base + HAMT delta | 8404 | 8404 | 0.53x | ≤1 | confirmed |
| 12 | plain persistent radix8 | 8555 | 8555 | 0.54x | ≤1.5 | confirmed |
| 13 | plain persistent radix16 | 10180 | 10181 | 0.64x | ≤1.5 | confirmed |
| 14 | table base + radix16 delta | 10188 | 10189 | 0.64x | ≤0.8 | confirmed |
| 15 | plain persistent radix32 | 12344 | 12344 | 0.77x | ≤1.5 | confirmed |
| 16 | plain persistent B-tree (imbl) | 12594 | 12594 | 0.79x | ≤2 | confirmed |
| 17 | plain owner-stamped radix64 | 14029 | 14030 | 0.88x | ≤1 | confirmed |
| 18 | table base + owner-stamped radix64 delta | 14037 | 14038 | 0.88x | ≤0.8 | refuted |
| 19 | plain radix64; immortal template frames | 15942 | 15942 | 1.00x | ≤1.2 | confirmed |
| 20 | plain persistent radix64 | 15942 | 15942 | 1.00x | ≤1.5 | confirmed |
| 21 | extent base + radix64 delta | 15950 | 15950 | 1.00x | ≤0.9 | refuted |
| 22 | sip-hash base + radix64 delta (today) | 15950 | 15950 | 1.00x |  | control |
| 23 | fast-hash base + radix64 delta | 15950 | 15950 | 1.00x | ≤0.95 | refuted |
| 24 | sorted-chunk base + radix64 delta | 15950 | 15950 | 1.00x | ≤1 | confirmed |
| 25 | 3-level table base + radix64 delta | 15950 | 15950 | 1.00x | ≤0.8 | refuted |
| 26 | plain persistent radix128 | 26333 | 26333 | 1.65x | ≤1.5 | refuted |
| 27 | plain HAMT (imbl) | 51423 | 51423 | 3.22x | ≤2 | refuted |
| 28 | plain persistent radix512 | 64016 | 64016 | 4.01x | ≤2 | refuted |
| 29 | sorted vec; copied | 131048 | 131048 | 8.22x | ≤1 | refuted |

### pagemap/refork

**Fork a running machine (512 dirty) and dirty 16 more** (vmas; 8188 pages), ns/fork

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 898.7 | 1002 | 0.21x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + owner-stamped radix64 delta | 1027 | 1109 | 0.24x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + sorted chunk64 delta | 2685 | 2734 | 0.62x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + B-tree of chunk64 | 2751 | 2842 | 0.63x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 5 | extent base + shared chunk64 array | 2854 | 3017 | 0.66x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | table base + sorted chunk16 delta | 2914 | 3001 | 0.67x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 7 | table base + slab-indexed radix64 delta | 3016 | 3155 | 0.69x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | extent base + shared chunk16 array | 3087 | 3277 | 0.71x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 9 | table base + radix16 delta | 3453 | 3483 | 0.79x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 10 | fast-hash base + radix64 delta | 4296 | 4475 | 0.99x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 11 | 3-level table base + radix64 delta | 4309 | 4413 | 0.99x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 12 | extent base + radix64 delta | 4330 | 4571 | 0.99x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 13 | sorted-chunk base + radix64 delta | 4340 | 4413 | 1.00x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 14 | sip-hash base + radix64 delta (today) | 4354 | 4576 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 15 | plain radix64; immortal template frames | 4769 | 5046 | 1.10x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 16 | plain persistent B-tree (imbl) | 4793 | 4864 | 1.10x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 17 | plain persistent radix8 | 5019 | 5141 | 1.15x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 18 | plain persistent radix16 | 5102 | 5342 | 1.17x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 19 | plain persistent radix32 | 5848 | 6178 | 1.34x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 20 | table base + HAMT delta | 8167 | 8443 | 1.88x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix64 | 8974 | 9136 | 2.06x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain slab-indexed radix64 | 9407 | 10075 | 2.16x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 23 | table base + hash delta | 10460 | 10737 | 2.40x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 24 | table base + sorted-vec delta | 11163 | 11358 | 2.56x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain persistent radix128 | 12605 | 14177 | 2.90x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 26 | table base + bitmap-packed chunk delta | 14134 | 14884 | 3.25x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 19822 | 20372 | 4.55x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 31995 | 36109 | 7.35x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | sorted vec; copied | 147098 | 148850 | 33.79x | ≤1 | refuted: best of a quiet pass and a loaded pass |

### pagemap/boot

**Boot and dirty 64 isolated pages** (vmas; 8188 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + hash delta | 2299 | 2426 | 0.16x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + sorted-vec delta | 2379 | 2435 | 0.17x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + HAMT delta | 3475 | 3597 | 0.25x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + bitmap-packed chunk delta | 5442 | 5659 | 0.39x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 5 | plain owner-stamped radix64 | 5925 | 6510 | 0.42x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + slab-indexed radix64 delta | 6247 | 6740 | 0.45x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + owner-stamped radix64 delta | 6406 | 6440 | 0.46x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + sorted chunk16 delta | 6429 | 6679 | 0.46x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | extent base + shared chunk16 array | 6833 | 7304 | 0.49x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | table base + sorted chunk64 delta | 10018 | 10477 | 0.72x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 11 | extent base + shared chunk64 array | 10367 | 10915 | 0.74x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 12 | table base + B-tree of chunk64 | 12214 | 15042 | 0.87x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 13 | sorted-chunk base + radix64 delta | 13051 | 13474 | 0.93x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 14 | 3-level table base + radix64 delta | 13135 | 13912 | 0.94x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 15 | fast-hash base + radix64 delta | 13522 | 14446 | 0.97x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 16 | table base + radix16 delta | 13804 | 14583 | 0.99x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 17 | sip-hash base + radix64 delta (today) | 13969 | 14905 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 18 | extent base + radix64 delta | 14024 | 14656 | 1.00x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 19 | plain radix64; immortal template frames | 19767 | 21482 | 1.42x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain persistent radix8 | 41461 | 44038 | 2.97x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix16 | 43285 | 44500 | 3.10x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent B-tree (imbl) | 49549 | 51693 | 3.55x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 50958 | 53705 | 3.65x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain HAMT (imbl) | 58359 | 61952 | 4.18x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain persistent radix64 | 79011 | 82686 | 5.66x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain slab-indexed radix64 | 89672 | 90259 | 6.42x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain persistent radix128 | 119373 | 124372 | 8.55x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 28 | sorted vec; copied | 145461 | 162902 | 10.41x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 29 | plain persistent radix512 | 168779 | 173587 | 12.08x | ≤2 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 0 pages** (dense; 8192 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain persistent radix16 | 20.1 | 20.5 | 0.98x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 2 | plain persistent radix8 | 20.1 | 20.4 | 0.98x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 3 | plain persistent radix512 | 20.2 | 20.9 | 0.98x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 4 | plain persistent radix128 | 20.2 | 20.7 | 0.99x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 5 | extent base + shared chunk16 array | 20.2 | 20.7 | 0.99x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 6 | plain persistent radix32 | 20.2 | 20.5 | 0.99x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 7 | plain persistent radix64 | 20.3 | 21.4 | 0.99x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 8 | plain HAMT (imbl) | 20.3 | 21.3 | 0.99x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 9 | sorted-chunk base + radix64 delta | 20.5 | 20.8 | 1.00x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 10 | plain radix64; immortal template frames | 20.5 | 20.9 | 1.00x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 11 | 3-level table base + radix64 delta | 20.5 | 21.0 | 1.00x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 12 | sip-hash base + radix64 delta (today) | 20.5 | 21.1 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 13 | fast-hash base + radix64 delta | 20.5 | 21.0 | 1.00x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 14 | extent base + radix64 delta | 20.5 | 21.0 | 1.00x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 15 | table base + radix16 delta | 20.5 | 21.0 | 1.00x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 16 | plain persistent B-tree (imbl) | 20.6 | 20.8 | 1.00x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 17 | extent base + shared chunk64 array | 20.7 | 21.5 | 1.01x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | table base + B-tree of chunk64 | 20.8 | 21.0 | 1.01x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 19 | table base + slab-indexed radix64 delta | 21.0 | 21.6 | 1.02x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 20 | table base + HAMT delta | 21.3 | 23.3 | 1.04x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain owner-stamped radix64 | 21.5 | 22.0 | 1.05x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain slab-indexed radix64 | 23.5 | 25.0 | 1.15x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 23 | table base + bitmap-packed chunk delta | 29.8 | 30.8 | 1.45x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 24 | table base + sorted-vec delta | 29.9 | 31.8 | 1.46x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 25 | table base + hash delta | 30.4 | 31.1 | 1.48x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 26 | table base + sorted chunk64 delta | 33.2 | 34.6 | 1.62x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 27 | table base + sorted chunk16 delta | 33.2 | 33.3 | 1.62x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 28 | table base + owner-stamped radix64 delta | 36.1 | 36.8 | 1.76x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 29 | two-level 512; counted frames | 284.7 | 301.4 | 13.88x | ≤10 | refuted: best of a quiet pass and a loaded pass |
| 30 | two-level 512; immortal frames | 290.1 | 296.0 | 14.15x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 31 | flat array; immortal frames (memcpy) | 13849 | 15029 | 675.27x | ≤100 | refuted: best of a quiet pass and a loaded pass |
| 32 | flat array; counted frames | 145076 | 151897 | 7073.57x | ≤1000 | refuted: best of a quiet pass and a loaded pass |
| 33 | sorted vec; copied | 151497 | 158015 | 7386.62x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 1 pages** (dense; 8192 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 56.4 | 57.1 | 0.07x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + hash delta | 80.1 | 83.7 | 0.09x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + bitmap-packed chunk delta | 90.3 | 93.5 | 0.11x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + HAMT delta | 98.5 | 102.1 | 0.12x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk16 delta | 107.9 | 111.5 | 0.13x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | extent base + shared chunk16 array | 145.0 | 150.7 | 0.17x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 7 | table base + sorted chunk64 delta | 147.2 | 150.6 | 0.17x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 8 | extent base + shared chunk64 array | 183.0 | 191.9 | 0.21x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | table base + B-tree of chunk64 | 189.9 | 195.5 | 0.22x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | plain owner-stamped radix64 | 256.8 | 263.1 | 0.30x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 11 | table base + owner-stamped radix64 delta | 279.9 | 293.3 | 0.33x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 12 | table base + slab-indexed radix64 delta | 377.7 | 394.7 | 0.44x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 13 | table base + radix16 delta | 541.0 | 573.6 | 0.63x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 14 | 3-level table base + radix64 delta | 850.8 | 899.2 | 0.99x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 15 | fast-hash base + radix64 delta | 852.1 | 881.9 | 1.00x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 16 | sip-hash base + radix64 delta (today) | 855.7 | 890.5 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 17 | sorted-chunk base + radix64 delta | 860.6 | 892.1 | 1.01x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 18 | extent base + radix64 delta | 861.0 | 874.1 | 1.01x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 19 | two-level 512; immortal frames | 1078 | 1112 | 1.26x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 20 | plain persistent B-tree (imbl) | 1109 | 1166 | 1.30x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix8 | 1276 | 1314 | 1.49x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 22 | plain persistent radix16 | 1433 | 1539 | 1.67x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain HAMT (imbl) | 1723 | 1920 | 2.01x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix32 | 1885 | 1988 | 2.20x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain radix64; immortal template frames | 1999 | 2209 | 2.34x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix64 | 3102 | 3432 | 3.63x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain slab-indexed radix64 | 3195 | 3498 | 3.73x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix128 | 4792 | 5005 | 5.60x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 29 | two-level 512; counted frames | 8775 | 9660 | 10.26x | ≤10 | refuted: best of a quiet pass and a loaded pass |
| 30 | plain persistent radix512 | 12965 | 13717 | 15.15x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 31 | flat array; immortal frames (memcpy) | 14084 | 14663 | 16.46x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 32 | flat array; counted frames | 132626 | 149235 | 155.00x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 33 | sorted vec; copied | 143133 | 158799 | 167.28x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 16 pages** (dense; 8192 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + bitmap-packed chunk delta | 455.8 | 476.3 | 0.21x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + sorted-vec delta | 508.7 | 536.1 | 0.23x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 3 | plain owner-stamped radix64 | 563.2 | 595.1 | 0.26x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + sorted chunk16 delta | 568.4 | 608.5 | 0.26x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 5 | table base + owner-stamped radix64 delta | 581.7 | 703.8 | 0.27x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + HAMT delta | 593.4 | 633.7 | 0.27x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + hash delta | 639.3 | 664.9 | 0.29x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + sorted chunk64 delta | 724.0 | 780.0 | 0.33x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 9 | extent base + shared chunk16 array | 771.2 | 781.3 | 0.35x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | extent base + shared chunk64 array | 933.2 | 999.6 | 0.43x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | table base + slab-indexed radix64 delta | 989.6 | 1031 | 0.45x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 12 | table base + B-tree of chunk64 | 1078 | 1119 | 0.49x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | fast-hash base + radix64 delta | 2123 | 2335 | 0.97x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 14 | extent base + radix64 delta | 2126 | 2247 | 0.97x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 15 | sorted-chunk base + radix64 delta | 2135 | 2178 | 0.97x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 16 | 3-level table base + radix64 delta | 2146 | 2197 | 0.98x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 17 | sip-hash base + radix64 delta (today) | 2190 | 2320 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 18 | table base + radix16 delta | 2467 | 2673 | 1.13x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 19 | two-level 512; immortal frames | 3142 | 3207 | 1.43x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 20 | plain radix64; immortal template frames | 3524 | 3703 | 1.61x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix8 | 4646 | 4784 | 2.12x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent B-tree (imbl) | 4785 | 4936 | 2.18x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix16 | 5066 | 5273 | 2.31x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix32 | 6350 | 6449 | 2.90x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain persistent radix64 | 7871 | 7997 | 3.59x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain slab-indexed radix64 | 8420 | 8540 | 3.84x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain persistent radix128 | 13157 | 13754 | 6.01x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 28 | flat array; immortal frames (memcpy) | 14050 | 14803 | 6.41x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 29 | plain HAMT (imbl) | 20106 | 22307 | 9.18x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 30 | two-level 512; counted frames | 28738 | 29769 | 13.12x | ≤10 | refuted: best of a quiet pass and a loaded pass |
| 31 | plain persistent radix512 | 32971 | 34079 | 15.05x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 32 | flat array; counted frames | 144619 | 152842 | 66.02x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 33 | sorted vec; copied | 153783 | 157355 | 70.21x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 64 pages** (dense; 8192 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 2159 | 2327 | 0.32x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + hash delta | 2200 | 2241 | 0.33x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + sorted-vec delta | 2315 | 2399 | 0.35x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + bitmap-packed chunk delta | 2382 | 2467 | 0.36x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk16 delta | 2446 | 2580 | 0.37x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | table base + owner-stamped radix64 delta | 2490 | 2588 | 0.37x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + slab-indexed radix64 delta | 2997 | 3081 | 0.45x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | extent base + shared chunk16 array | 3103 | 3437 | 0.46x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | table base + sorted chunk64 delta | 3278 | 3323 | 0.49x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 10 | table base + HAMT delta | 3401 | 3728 | 0.51x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 11 | extent base + shared chunk64 array | 3898 | 4065 | 0.58x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 12 | table base + B-tree of chunk64 | 4391 | 4520 | 0.66x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | 3-level table base + radix64 delta | 6484 | 7215 | 0.97x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 14 | sorted-chunk base + radix64 delta | 6526 | 6577 | 0.98x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 15 | fast-hash base + radix64 delta | 6543 | 6712 | 0.98x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 16 | extent base + radix64 delta | 6607 | 7033 | 0.99x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 17 | sip-hash base + radix64 delta (today) | 6674 | 6998 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 18 | table base + radix16 delta | 8497 | 8730 | 1.27x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 19 | two-level 512; immortal frames | 9482 | 9776 | 1.42x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 20 | plain radix64; immortal template frames | 9512 | 10129 | 1.43x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 21 | flat array; immortal frames (memcpy) | 14413 | 15058 | 2.16x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 22 | plain persistent radix16 | 16733 | 17262 | 2.51x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix8 | 16969 | 17528 | 2.54x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix32 | 18689 | 19284 | 2.80x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain persistent B-tree (imbl) | 19327 | 19812 | 2.90x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix64 | 25246 | 26597 | 3.78x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain slab-indexed radix64 | 26393 | 27557 | 3.95x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix128 | 36220 | 38802 | 5.43x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 29 | plain HAMT (imbl) | 60042 | 63899 | 9.00x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 30 | two-level 512; counted frames | 81779 | 88706 | 12.25x | ≤10 | refuted: best of a quiet pass and a loaded pass |
| 31 | plain persistent radix512 | 89382 | 95684 | 13.39x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 32 | flat array; counted frames | 135768 | 151600 | 20.34x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 33 | sorted vec; copied | 159326 | 161252 | 23.87x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 512 pages** (dense; 8192 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 14164 | 15129 | 0.29x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + owner-stamped radix64 delta | 15219 | 15810 | 0.31x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + hash delta | 17278 | 18208 | 0.35x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 4 | flat array; immortal frames (memcpy) | 18852 | 19730 | 0.39x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + slab-indexed radix64 delta | 21077 | 22126 | 0.43x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + bitmap-packed chunk delta | 24103 | 25742 | 0.49x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 7 | two-level 512; immortal frames | 25098 | 26651 | 0.51x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + sorted chunk16 delta | 27930 | 29929 | 0.57x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | table base + sorted chunk64 delta | 29061 | 30201 | 0.59x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 10 | extent base + shared chunk16 array | 30621 | 31530 | 0.63x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | table base + HAMT delta | 32863 | 36610 | 0.67x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 12 | table base + sorted-vec delta | 32885 | 33404 | 0.67x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 13 | extent base + shared chunk64 array | 36085 | 37140 | 0.74x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 14 | 3-level table base + radix64 delta | 44995 | 46286 | 0.92x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 15 | fast-hash base + radix64 delta | 45750 | 47195 | 0.93x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 16 | sorted-chunk base + radix64 delta | 46049 | 49214 | 0.94x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 17 | extent base + radix64 delta | 47257 | 49101 | 0.96x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | sip-hash base + radix64 delta (today) | 48971 | 50135 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 19 | table base + B-tree of chunk64 | 53565 | 56027 | 1.09x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 20 | plain radix64; immortal template frames | 55201 | 59716 | 1.13x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 21 | table base + radix16 delta | 62659 | 64738 | 1.28x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent radix16 | 109453 | 116622 | 2.24x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 115152 | 118108 | 2.35x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix8 | 122998 | 126530 | 2.51x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain persistent B-tree (imbl) | 135612 | 143458 | 2.77x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 26 | flat array; counted frames | 137923 | 154451 | 2.82x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 27 | plain persistent radix64 | 149385 | 151524 | 3.05x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain slab-indexed radix64 | 151148 | 154474 | 3.09x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 29 | two-level 512; counted frames | 160739 | 163677 | 3.28x | ≤10 | confirmed: best of a quiet pass and a loaded pass |
| 30 | sorted vec; copied | 170362 | 179372 | 3.48x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 31 | plain persistent radix128 | 174876 | 187322 | 3.57x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 32 | plain persistent radix512 | 176578 | 193691 | 3.61x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 33 | plain HAMT (imbl) | 287247 | 358043 | 5.87x | ≤2 | refuted: best of a quiet pass and a loaded pass |

### pagemap/lookup

**Random lookup of template pages; 64 dirty** (dense; 8192 pages), ns/lookup

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | flat array; immortal frames (memcpy) | 3.799 | 4.224 | 0.11x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 2 | flat array; counted frames | 3.936 | 4.271 | 0.11x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 3 | two-level 512; counted frames | 6.245 | 6.774 | 0.18x | ≤10 | confirmed: best of a quiet pass and a loaded pass |
| 4 | two-level 512; immortal frames | 6.308 | 6.712 | 0.18x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + hash delta | 12.5 | 13.8 | 0.36x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + owner-stamped radix64 delta | 12.8 | 13.5 | 0.37x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | plain persistent radix512 | 13.0 | 13.1 | 0.37x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + sorted chunk64 delta | 14.0 | 15.6 | 0.40x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 9 | table base + sorted chunk16 delta | 14.5 | 15.5 | 0.42x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | table base + slab-indexed radix64 delta | 14.6 | 15.2 | 0.42x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 11 | plain owner-stamped radix64 | 14.9 | 15.7 | 0.43x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 12 | plain persistent radix128 | 15.0 | 15.7 | 0.43x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 13 | plain persistent radix64 | 15.1 | 16.2 | 0.44x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 14 | plain radix64; immortal template frames | 15.3 | 15.8 | 0.44x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 15 | 3-level table base + radix64 delta | 15.4 | 16.5 | 0.44x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 16 | table base + sorted-vec delta | 15.4 | 15.8 | 0.45x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 17 | table base + bitmap-packed chunk delta | 15.7 | 16.2 | 0.45x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 18 | table base + HAMT delta | 15.7 | 16.7 | 0.45x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 19 | extent base + shared chunk16 array | 16.3 | 17.9 | 0.47x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 20 | plain slab-indexed radix64 | 17.6 | 17.9 | 0.51x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 21 | extent base + radix64 delta | 18.2 | 20.6 | 0.52x | ≤0.9 | confirmed: noisy: box at load 17-20 on 4 cores |
| 22 | plain persistent radix32 | 18.4 | 18.9 | 0.53x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 23 | extent base + shared chunk64 array | 20.4 | 21.4 | 0.59x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 24 | table base + radix16 delta | 24.0 | 25.5 | 0.69x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 25 | fast-hash base + radix64 delta | 24.1 | 26.1 | 0.70x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix16 | 25.4 | 26.6 | 0.73x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 27 | sorted-chunk base + radix64 delta | 33.4 | 34.0 | 0.96x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 28 | table base + B-tree of chunk64 | 33.7 | 37.0 | 0.97x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 29 | sip-hash base + radix64 delta (today) | 34.7 | 35.4 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 30 | plain persistent radix8 | 35.2 | 36.9 | 1.02x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 31 | plain HAMT (imbl) | 37.2 | 94.7 | 1.07x | ≤2 | confirmed: noisy: median > 1.5x min; best of a quiet pass and a loaded pass |
| 32 | sorted vec; copied | 81.4 | 87.4 | 2.35x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 33 | plain persistent B-tree (imbl) | 114.4 | 133.2 | 3.30x | ≤2 | refuted: best of a quiet pass and a loaded pass |

**Lookup of the machine's own 64 dirty pages** (dense; 8192 pages), ns/lookup

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | flat array; immortal frames (memcpy) | 2.202 | 2.337 | 0.17x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 2 | flat array; counted frames | 2.228 | 2.354 | 0.17x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 3 | two-level 512; immortal frames | 4.309 | 4.476 | 0.34x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 4 | two-level 512; counted frames | 4.460 | 4.528 | 0.35x | ≤10 | confirmed: best of a quiet pass and a loaded pass |
| 5 | plain owner-stamped radix64 | 9.994 | 10.6 | 0.78x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + owner-stamped radix64 delta | 10.1 | 10.6 | 0.79x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | plain persistent radix512 | 10.1 | 10.5 | 0.79x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 8 | table base + hash delta | 11.2 | 11.7 | 0.88x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 9 | table base + B-tree of chunk64 | 11.3 | 11.6 | 0.88x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 10 | plain persistent radix128 | 12.3 | 12.6 | 0.97x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 11 | plain radix64; immortal template frames | 12.6 | 13.0 | 0.99x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 12 | plain persistent radix64 | 12.6 | 13.0 | 0.99x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 13 | fast-hash base + radix64 delta | 12.6 | 13.2 | 0.99x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 14 | sip-hash base + radix64 delta (today) | 12.7 | 13.4 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 15 | sorted-chunk base + radix64 delta | 12.9 | 13.4 | 1.01x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 16 | 3-level table base + radix64 delta | 13.0 | 13.3 | 1.02x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 17 | extent base + radix64 delta | 13.4 | 13.7 | 1.05x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 18 | table base + HAMT delta | 14.5 | 15.4 | 1.14x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 19 | table base + slab-indexed radix64 delta | 14.5 | 14.8 | 1.14x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain slab-indexed radix64 | 14.7 | 15.4 | 1.15x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix32 | 14.7 | 15.1 | 1.16x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 22 | table base + sorted chunk64 delta | 17.2 | 18.3 | 1.35x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 23 | extent base + shared chunk64 array | 17.3 | 17.9 | 1.36x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 24 | extent base + shared chunk16 array | 17.4 | 17.9 | 1.36x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 25 | table base + sorted chunk16 delta | 17.5 | 17.8 | 1.37x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 26 | plain persistent radix16 | 18.7 | 19.9 | 1.47x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 18.8 | 19.5 | 1.48x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 28 | table base + radix16 delta | 19.6 | 20.2 | 1.54x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 29 | table base + sorted-vec delta | 22.1 | 22.6 | 1.74x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 30 | plain persistent radix8 | 23.2 | 24.2 | 1.82x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 31 | table base + bitmap-packed chunk delta | 23.8 | 24.2 | 1.87x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 32 | sorted vec; copied | 49.9 | 53.3 | 3.92x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 33 | plain persistent B-tree (imbl) | 62.6 | 65.5 | 4.92x | ≤2 | refuted: best of a quiet pass and a loaded pass |

### pagemap/refork

**Fork a running machine (2048 scattered dirty) and dirty 1 more** (dense; 8192 pages), ns/fork

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 246.9 | 268.6 | 0.10x | ≤1 | confirmed: noisy: box at load 17-20 on 4 cores |
| 2 | table base + owner-stamped radix64 delta | 272.9 | 295.1 | 0.11x | ≤0.8 | confirmed: noisy: box at load 17-20 on 4 cores |
| 3 | table base + B-tree of chunk64 | 990.5 | 1064 | 0.41x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 4 | plain persistent B-tree (imbl) | 1186 | 1226 | 0.49x | ≤2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 5 | table base + radix16 delta | 1244 | 1337 | 0.52x | ≤0.8 | confirmed: noisy: box at load 17-20 on 4 cores |
| 6 | plain persistent radix8 | 1295 | 1337 | 0.54x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 7 | plain persistent radix16 | 1485 | 1496 | 0.62x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 8 | table base + HAMT delta | 1641 | 1851 | 0.68x | ≤1 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | plain HAMT (imbl) | 1809 | 1872 | 0.75x | ≤2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 10 | plain persistent radix32 | 1910 | 1993 | 0.79x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | table base + slab-indexed radix64 delta | 2216 | 2267 | 0.92x | ≤0.8 | refuted: noisy: box at load 17-20 on 4 cores |
| 12 | fast-hash base + radix64 delta | 2267 | 2364 | 0.94x | ≤0.95 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | sorted-chunk base + radix64 delta | 2284 | 2384 | 0.95x | ≤1 | confirmed: noisy: box at load 17-20 on 4 cores |
| 14 | 3-level table base + radix64 delta | 2324 | 2487 | 0.96x | ≤0.8 | refuted: noisy: box at load 17-20 on 4 cores |
| 15 | extent base + radix64 delta | 2374 | 2511 | 0.98x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 16 | sip-hash base + radix64 delta (today) | 2411 | 2583 | 1.00x |  | control: noisy: box at load 17-20 on 4 cores |
| 17 | plain radix64; immortal template frames | 2431 | 2471 | 1.01x | ≤1.2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 18 | table base + sorted chunk64 delta | 2599 | 2788 | 1.08x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 19 | extent base + shared chunk64 array | 2609 | 2795 | 1.08x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 20 | two-level 512; immortal frames | 2854 | 3199 | 1.18x | ≤2 | confirmed: noisy: box at load 17-20 on 4 cores |
| 21 | plain persistent radix64 | 3077 | 3373 | 1.28x | ≤1.5 | confirmed: noisy: box at load 17-20 on 4 cores |
| 22 | plain slab-indexed radix64 | 3295 | 3514 | 1.37x | ≤1.2 | refuted: noisy: box at load 17-20 on 4 cores |
| 23 | plain persistent radix128 | 4791 | 5062 | 1.99x | ≤1.5 | refuted: noisy: box at load 17-20 on 4 cores |
| 24 | extent base + shared chunk16 array | 8683 | 9468 | 3.60x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 25 | two-level 512; counted frames | 9025 | 9633 | 3.74x | ≤10 | confirmed: noisy: box at load 17-20 on 4 cores |
| 26 | table base + sorted chunk16 delta | 9231 | 9476 | 3.83x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 27 | plain persistent radix512 | 13317 | 14226 | 5.52x | ≤2 | refuted: noisy: box at load 17-20 on 4 cores |
| 28 | table base + sorted-vec delta | 36497 | 38315 | 15.14x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 29 | table base + hash delta | 41202 | 46334 | 17.09x | ≤0.8 | refuted: noisy: box at load 17-20 on 4 cores |
| 30 | table base + bitmap-packed chunk delta | 46306 | 48200 | 19.21x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 31 | flat array; immortal frames (memcpy) | 65423 | 71655 | 27.14x | ≤100 | confirmed: noisy: box at load 17-20 on 4 cores |
| 32 | flat array; counted frames | 140440 | 155101 | 58.25x | ≤1000 | confirmed: noisy: box at load 17-20 on 4 cores |
| 33 | sorted vec; copied | 151042 | 161994 | 62.65x | ≤1 | refuted: noisy: box at load 17-20 on 4 cores |

### pagemap/bytes

**Metadata per live machine with 1 dirty pages** (dense; 8192 pages), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 113.2 | 113.8 | 0.03x | ≤0.7 | confirmed |
| 2 | table base + hash delta | 133.7 | 133.8 | 0.03x | ≤0.8 | confirmed |
| 3 | table base + sorted chunk16 delta | 206.2 | 206.6 | 0.05x | ≤0.7 | confirmed |
| 4 | table base + bitmap-packed chunk delta | 236.1 | 236.3 | 0.05x | ≤0.7 | confirmed |
| 5 | extent base + shared chunk16 array | 240.3 | 240.9 | 0.05x | ≤0.7 | confirmed |
| 6 | table base + sorted chunk64 delta | 387.3 | 387.4 | 0.09x | ≤0.7 | confirmed |
| 7 | extent base + shared chunk64 array | 417.9 | 419.1 | 0.09x | ≤0.7 | confirmed |
| 8 | table base + B-tree of chunk64 | 603.4 | 603.5 | 0.13x | ≤0.7 | confirmed |
| 9 | table base + HAMT delta | 804.1 | 804.1 | 0.18x | ≤1 | confirmed |
| 10 | plain slab-indexed radix64 | 1304 | 1304 | 0.29x | ≤1.2 | confirmed |
| 11 | plain persistent B-tree (imbl) | 1314 | 1314 | 0.29x | ≤2 | confirmed |
| 12 | table base + slab-indexed radix64 delta | 1316 | 1316 | 0.29x | ≤0.8 | confirmed |
| 13 | plain persistent radix8 | 1513 | 1513 | 0.33x | ≤1.5 | confirmed |
| 14 | plain HAMT (imbl) | 2028 | 2028 | 0.45x | ≤2 | confirmed |
| 15 | plain persistent radix16 | 2115 | 2115 | 0.47x | ≤1.5 | confirmed |
| 16 | table base + radix16 delta | 2123 | 2123 | 0.47x | ≤0.8 | confirmed |
| 17 | two-level 512; counted frames | 2245 | 2245 | 0.50x | ≤10 | confirmed |
| 18 | two-level 512; immortal frames | 2245 | 2245 | 0.50x | ≤2 | confirmed |
| 19 | plain owner-stamped radix64 | 2750 | 2750 | 0.61x | ≤1 | confirmed |
| 20 | table base + owner-stamped radix64 delta | 2758 | 2758 | 0.61x | ≤0.8 | confirmed |
| 21 | plain persistent radix32 | 2871 | 2871 | 0.63x | ≤1.5 | confirmed |
| 22 | plain persistent radix64 | 4518 | 4518 | 1.00x | ≤1.5 | confirmed |
| 23 | plain radix64; immortal template frames | 4518 | 4518 | 1.00x | ≤1.2 | confirmed |
| 24 | sip-hash base + radix64 delta (today) | 4526 | 4526 | 1.00x |  | control |
| 25 | fast-hash base + radix64 delta | 4526 | 4526 | 1.00x | ≤0.95 | refuted |
| 26 | sorted-chunk base + radix64 delta | 4526 | 4526 | 1.00x | ≤1 | confirmed |
| 27 | 3-level table base + radix64 delta | 4526 | 4526 | 1.00x | ≤0.8 | refuted |
| 28 | extent base + radix64 delta | 4526 | 4526 | 1.00x | ≤0.9 | refuted |
| 29 | plain persistent radix128 | 8861 | 8861 | 1.96x | ≤1.5 | refuted |
| 30 | plain persistent radix512 | 26768 | 26768 | 5.91x | ≤2 | refuted |
| 31 | flat array; counted frames | 32808 | 32808 | 7.25x | ≤1000 | confirmed |
| 32 | flat array; immortal frames (memcpy) | 32808 | 32808 | 7.25x | ≤100 | confirmed |
| 33 | sorted vec; copied | 131112 | 131112 | 28.97x | ≤1 | refuted |

**Metadata per live machine with 16 dirty pages** (dense; 8192 pages), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 304.3 | 304.4 | 0.06x | ≤0.7 | confirmed |
| 2 | table base + bitmap-packed chunk delta | 335.9 | 336.6 | 0.06x | ≤0.7 | confirmed |
| 3 | table base + sorted chunk16 delta | 491.5 | 491.7 | 0.09x | ≤0.7 | confirmed |
| 4 | extent base + shared chunk16 array | 523.2 | 524.1 | 0.10x | ≤0.7 | confirmed |
| 5 | table base + hash delta | 595.8 | 595.8 | 0.11x | ≤0.8 | confirmed |
| 6 | table base + sorted chunk64 delta | 1251 | 1251 | 0.23x | ≤0.7 | confirmed |
| 7 | extent base + shared chunk64 array | 1282 | 1282 | 0.24x | ≤0.7 | confirmed |
| 8 | table base + B-tree of chunk64 | 1467 | 1467 | 0.27x | ≤0.7 | confirmed |
| 9 | plain slab-indexed radix64 | 2084 | 2084 | 0.39x | ≤1.2 | confirmed |
| 10 | table base + slab-indexed radix64 delta | 2096 | 2096 | 0.39x | ≤0.8 | confirmed |
| 11 | table base + HAMT delta | 2132 | 2132 | 0.40x | ≤1 | confirmed |
| 12 | plain persistent radix8 | 2505 | 2506 | 0.46x | ≤1.5 | confirmed |
| 13 | plain persistent radix16 | 3267 | 3267 | 0.61x | ≤1.5 | confirmed |
| 14 | table base + radix16 delta | 3275 | 3275 | 0.61x | ≤0.8 | confirmed |
| 15 | plain persistent B-tree (imbl) | 3906 | 3906 | 0.72x | ≤2 | confirmed |
| 16 | plain owner-stamped radix64 | 4334 | 4334 | 0.80x | ≤1 | confirmed |
| 17 | table base + owner-stamped radix64 delta | 4341 | 4342 | 0.81x | ≤0.8 | refuted |
| 18 | plain persistent radix32 | 4439 | 4440 | 0.82x | ≤1.5 | confirmed |
| 19 | plain persistent radix64 | 5382 | 5382 | 1.00x | ≤1.5 | confirmed |
| 20 | plain radix64; immortal template frames | 5382 | 5382 | 1.00x | ≤1.2 | confirmed |
| 21 | sip-hash base + radix64 delta (today) | 5390 | 5390 | 1.00x |  | control |
| 22 | fast-hash base + radix64 delta | 5390 | 5390 | 1.00x | ≤0.95 | refuted |
| 23 | sorted-chunk base + radix64 delta | 5390 | 5390 | 1.00x | ≤1 | confirmed |
| 24 | 3-level table base + radix64 delta | 5390 | 5390 | 1.00x | ≤0.8 | refuted |
| 25 | extent base + radix64 delta | 5390 | 5390 | 1.00x | ≤0.9 | refuted |
| 26 | two-level 512; counted frames | 6405 | 6405 | 1.19x | ≤10 | confirmed |
| 27 | two-level 512; immortal frames | 6405 | 6405 | 1.19x | ≤2 | confirmed |
| 28 | plain persistent radix128 | 10493 | 10493 | 1.95x | ≤1.5 | refuted |
| 29 | plain HAMT (imbl) | 18348 | 18348 | 3.40x | ≤2 | refuted |
| 30 | plain persistent radix512 | 30928 | 30928 | 5.74x | ≤2 | refuted |
| 31 | flat array; counted frames | 32808 | 32808 | 6.09x | ≤1000 | confirmed |
| 32 | flat array; immortal frames (memcpy) | 32808 | 32808 | 6.09x | ≤100 | confirmed |
| 33 | sorted vec; copied | 131112 | 131112 | 24.33x | ≤1 | refuted |

**Metadata per live machine with 64 dirty pages** (dense; 8192 pages), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + sorted-vec delta | 1072 | 1072 | 0.11x | ≤0.7 | confirmed |
| 2 | table base + bitmap-packed chunk delta | 1177 | 1179 | 0.13x | ≤0.7 | confirmed |
| 3 | table base + sorted chunk16 delta | 1743 | 1744 | 0.19x | ≤0.7 | confirmed |
| 4 | extent base + shared chunk16 array | 1775 | 1776 | 0.19x | ≤0.7 | confirmed |
| 5 | table base + hash delta | 2248 | 2248 | 0.24x | ≤0.8 | confirmed |
| 6 | table base + sorted chunk64 delta | 4326 | 4326 | 0.46x | ≤0.7 | confirmed |
| 7 | table base + B-tree of chunk64 | 4347 | 4347 | 0.47x | ≤0.7 | confirmed |
| 8 | extent base + shared chunk64 array | 4356 | 4357 | 0.47x | ≤0.7 | confirmed |
| 9 | plain slab-indexed radix64 | 4944 | 4944 | 0.53x | ≤1.2 | confirmed |
| 10 | table base + slab-indexed radix64 delta | 4956 | 4956 | 0.53x | ≤0.8 | confirmed |
| 11 | plain persistent radix8 | 5931 | 5932 | 0.64x | ≤1.5 | confirmed |
| 12 | plain persistent radix16 | 6629 | 6629 | 0.71x | ≤1.5 | confirmed |
| 13 | table base + radix16 delta | 6637 | 6637 | 0.71x | ≤0.8 | confirmed |
| 14 | plain persistent radix32 | 7832 | 7833 | 0.84x | ≤1.5 | confirmed |
| 15 | plain persistent radix64 | 9318 | 9318 | 1.00x | ≤1.5 | confirmed |
| 16 | plain radix64; immortal template frames | 9318 | 9318 | 1.00x | ≤1.2 | confirmed |
| 17 | sip-hash base + radix64 delta (today) | 9326 | 9326 | 1.00x |  | control |
| 18 | fast-hash base + radix64 delta | 9326 | 9326 | 1.00x | ≤0.95 | refuted |
| 19 | sorted-chunk base + radix64 delta | 9326 | 9326 | 1.00x | ≤1 | confirmed |
| 20 | 3-level table base + radix64 delta | 9326 | 9326 | 1.00x | ≤0.8 | refuted |
| 21 | extent base + radix64 delta | 9326 | 9326 | 1.00x | ≤0.9 | refuted |
| 22 | table base + HAMT delta | 9748 | 9748 | 1.05x | ≤1 | refuted |
| 23 | plain owner-stamped radix64 | 10334 | 10334 | 1.11x | ≤1 | refuted |
| 24 | table base + owner-stamped radix64 delta | 10342 | 10342 | 1.11x | ≤0.8 | refuted |
| 25 | plain persistent B-tree (imbl) | 12290 | 12290 | 1.32x | ≤2 | confirmed |
| 26 | plain persistent radix128 | 15389 | 15389 | 1.65x | ≤1.5 | refuted |
| 27 | two-level 512; counted frames | 18885 | 18885 | 2.02x | ≤10 | confirmed |
| 28 | two-level 512; immortal frames | 18885 | 18885 | 2.02x | ≤2 | refuted |
| 29 | flat array; counted frames | 32808 | 32808 | 3.52x | ≤1000 | confirmed |
| 30 | flat array; immortal frames (memcpy) | 32808 | 32808 | 3.52x | ≤100 | confirmed |
| 31 | plain persistent radix512 | 43408 | 43408 | 4.65x | ≤2 | refuted |
| 32 | plain HAMT (imbl) | 50079 | 50079 | 5.37x | ≤2 | refuted |
| 33 | sorted vec; copied | 131112 | 131112 | 14.06x | ≤1 | refuted |

### pagemap/refork

**Fork a running machine (512 dirty) and dirty 16 more** (dense; 8192 pages), ns/fork

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | plain owner-stamped radix64 | 338.5 | 359.5 | 0.14x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + owner-stamped radix64 delta | 391.9 | 394.9 | 0.16x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + slab-indexed radix64 delta | 1541 | 1623 | 0.63x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + sorted chunk64 delta | 1903 | 1926 | 0.78x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 5 | extent base + shared chunk64 array | 2000 | 2124 | 0.82x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 6 | table base + B-tree of chunk64 | 2082 | 2151 | 0.85x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 7 | table base + sorted chunk16 delta | 2181 | 2216 | 0.89x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 8 | sorted-chunk base + radix64 delta | 2264 | 2416 | 0.92x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 9 | fast-hash base + radix64 delta | 2324 | 2406 | 0.95x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 10 | extent base + shared chunk16 array | 2353 | 2419 | 0.96x | ≤0.7 | refuted: noisy: box at load 17-20 on 4 cores |
| 11 | extent base + radix64 delta | 2397 | 2495 | 0.98x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 12 | 3-level table base + radix64 delta | 2404 | 2453 | 0.98x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 13 | sip-hash base + radix64 delta (today) | 2452 | 2484 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 14 | table base + radix16 delta | 2640 | 2766 | 1.08x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 15 | plain radix64; immortal template frames | 2715 | 2841 | 1.11x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 16 | two-level 512; immortal frames | 2811 | 2949 | 1.15x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 17 | plain persistent radix8 | 3739 | 3807 | 1.52x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 18 | plain persistent B-tree (imbl) | 4027 | 4110 | 1.64x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 19 | plain persistent radix16 | 4166 | 4546 | 1.70x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain persistent radix32 | 4796 | 5070 | 1.96x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix64 | 5789 | 6258 | 2.36x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | table base + HAMT delta | 6253 | 6596 | 2.55x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain slab-indexed radix64 | 6666 | 6741 | 2.72x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 24 | table base + hash delta | 8224 | 8782 | 3.35x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 25 | table base + sorted-vec delta | 8307 | 9373 | 3.39x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix128 | 10043 | 10561 | 4.10x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | table base + bitmap-packed chunk delta | 11218 | 11415 | 4.58x | ≤0.7 | refuted: best of a quiet pass and a loaded pass |
| 28 | flat array; immortal frames (memcpy) | 14341 | 14822 | 5.85x | ≤100 | confirmed: best of a quiet pass and a loaded pass |
| 29 | plain HAMT (imbl) | 14723 | 14896 | 6.00x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 30 | two-level 512; counted frames | 22812 | 23069 | 9.30x | ≤10 | confirmed: best of a quiet pass and a loaded pass |
| 31 | plain persistent radix512 | 24882 | 26232 | 10.15x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 32 | flat array; counted frames | 119937 | 126473 | 48.91x | ≤1000 | confirmed: best of a quiet pass and a loaded pass |
| 33 | sorted vec; copied | 125080 | 127515 | 51.01x | ≤1 | refuted: best of a quiet pass and a loaded pass |

### pagemap/boot

**Boot from template and dirty 16 pages** (vmas; 256898 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + bitmap-packed chunk delta | 266.6 | 297.7 | 0.14x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + sorted-vec delta | 338.8 | 354.6 | 0.18x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + sorted chunk16 delta | 418.4 | 452.6 | 0.22x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 4 | table base + HAMT delta | 470.1 | 497.3 | 0.24x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk64 delta | 496.4 | 525.6 | 0.26x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + hash delta | 529.9 | 550.1 | 0.28x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | extent base + shared chunk16 array | 608.9 | 701.4 | 0.32x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 8 | plain owner-stamped radix64 | 624.1 | 647.6 | 0.32x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 9 | table base + owner-stamped radix64 delta | 642.4 | 694.3 | 0.33x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 10 | extent base + shared chunk64 array | 663.6 | 703.0 | 0.34x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 11 | table base + B-tree of chunk64 | 781.2 | 810.9 | 0.41x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 12 | table base + slab-indexed radix64 delta | 808.8 | 834.9 | 0.42x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 13 | sorted-chunk base + radix64 delta | 1919 | 1972 | 1.00x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 14 | extent base + radix64 delta | 1924 | 2007 | 1.00x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 15 | 3-level table base + radix64 delta | 1924 | 1960 | 1.00x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 16 | sip-hash base + radix64 delta (today) | 1924 | 2012 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 17 | fast-hash base + radix64 delta | 1927 | 1994 | 1.00x | ≤0.95 | refuted: best of a quiet pass and a loaded pass |
| 18 | table base + radix16 delta | 2335 | 2444 | 1.21x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 19 | plain persistent radix8 | 5071 | 5137 | 2.64x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain persistent radix16 | 5569 | 5708 | 2.89x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent B-tree (imbl) | 5652 | 5813 | 2.94x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain radix64; immortal template frames | 6662 | 6813 | 3.46x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 6770 | 6871 | 3.52x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix64 | 10369 | 10653 | 5.39x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain slab-indexed radix64 | 10951 | 11243 | 5.69x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix128 | 15721 | 16741 | 8.17x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 28228 | 29787 | 14.67x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 40968 | 42313 | 21.29x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | sorted vec; copied | 3987099 | 4043019 | 2072.03x | ≤1 | refuted: best of a quiet pass and a loaded pass |

**Boot from template and dirty 64 pages** (vmas; 256898 pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + bitmap-packed chunk delta | 1443 | 1488 | 0.20x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + hash delta | 1772 | 1857 | 0.25x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + sorted chunk16 delta | 1906 | 2030 | 0.27x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 4 | table base + sorted-vec delta | 1915 | 1983 | 0.27x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 5 | table base + sorted chunk64 delta | 2313 | 2368 | 0.33x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + owner-stamped radix64 delta | 2344 | 2511 | 0.33x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | plain owner-stamped radix64 | 2388 | 2510 | 0.34x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 8 | extent base + shared chunk16 array | 2444 | 2537 | 0.35x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 9 | table base + HAMT delta | 2474 | 2638 | 0.35x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 10 | table base + slab-indexed radix64 delta | 2676 | 2747 | 0.38x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 11 | extent base + shared chunk64 array | 2978 | 3073 | 0.42x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 12 | table base + B-tree of chunk64 | 3543 | 3598 | 0.50x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | 3-level table base + radix64 delta | 6442 | 6761 | 0.91x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 14 | fast-hash base + radix64 delta | 6568 | 6758 | 0.93x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 15 | sorted-chunk base + radix64 delta | 6586 | 6731 | 0.93x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 16 | extent base + radix64 delta | 6747 | 6968 | 0.96x | ≤0.9 | refuted: noisy: box at load 17-20 on 4 cores |
| 17 | sip-hash base + radix64 delta (today) | 7062 | 7192 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 18 | table base + radix16 delta | 8905 | 9082 | 1.26x | ≤0.8 | refuted: best of a quiet pass and a loaded pass |
| 19 | plain persistent radix8 | 20742 | 21096 | 2.94x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 20 | plain radix64; immortal template frames | 21132 | 22249 | 2.99x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 21 | plain persistent radix16 | 22169 | 22736 | 3.14x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 22 | plain persistent B-tree (imbl) | 24315 | 24926 | 3.44x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 27294 | 28366 | 3.87x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 24 | plain persistent radix64 | 37107 | 40202 | 5.25x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 25 | plain slab-indexed radix64 | 40247 | 40851 | 5.70x | ≤1.2 | refuted: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix128 | 55314 | 58056 | 7.83x | ≤1.5 | refuted: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 124085 | 133617 | 17.57x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 28 | plain persistent radix512 | 125294 | 135922 | 17.74x | ≤2 | refuted: best of a quiet pass and a loaded pass |
| 29 | sorted vec; copied | 3825999 | 4113612 | 541.79x | ≤1 | refuted: best of a quiet pass and a loaded pass |

### pagemap/lookup

**Random lookup of template pages; 64 dirty** (vmas; 256898 pages), ns/lookup

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + bitmap-packed chunk delta | 116.0 | 122.4 | 0.60x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 2 | table base + sorted-vec delta | 116.2 | 119.6 | 0.60x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 3 | table base + sorted chunk64 delta | 116.6 | 120.9 | 0.61x | ≤0.7 | confirmed: best of a quiet pass and a loaded pass |
| 4 | table base + sorted chunk16 delta | 117.3 | 123.9 | 0.61x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 5 | table base + slab-indexed radix64 delta | 118.7 | 123.9 | 0.62x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 6 | table base + hash delta | 119.0 | 123.2 | 0.62x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 7 | table base + owner-stamped radix64 delta | 120.2 | 122.8 | 0.62x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 8 | 3-level table base + radix64 delta | 120.9 | 123.6 | 0.63x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 9 | table base + radix16 delta | 121.2 | 127.0 | 0.63x | ≤0.8 | confirmed: best of a quiet pass and a loaded pass |
| 10 | table base + HAMT delta | 121.8 | 123.9 | 0.63x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 11 | plain persistent radix512 | 122.3 | 127.6 | 0.64x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 12 | table base + B-tree of chunk64 | 123.5 | 126.1 | 0.64x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 13 | extent base + shared chunk64 array | 128.2 | 132.8 | 0.67x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 14 | extent base + shared chunk16 array | 131.3 | 135.3 | 0.68x | ≤0.7 | confirmed: noisy: box at load 17-20 on 4 cores |
| 15 | plain slab-indexed radix64 | 133.7 | 135.3 | 0.69x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 16 | plain persistent radix128 | 136.5 | 142.1 | 0.71x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 17 | extent base + radix64 delta | 136.6 | 139.9 | 0.71x | ≤0.9 | confirmed: noisy: box at load 17-20 on 4 cores |
| 18 | plain owner-stamped radix64 | 145.9 | 152.0 | 0.76x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 19 | plain radix64; immortal template frames | 153.0 | 161.7 | 0.79x | ≤1.2 | confirmed: best of a quiet pass and a loaded pass |
| 20 | plain persistent radix64 | 155.1 | 158.6 | 0.80x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 21 | sorted-chunk base + radix64 delta | 162.9 | 166.6 | 0.85x | ≤1 | confirmed: best of a quiet pass and a loaded pass |
| 22 | fast-hash base + radix64 delta | 179.9 | 183.2 | 0.93x | ≤0.95 | confirmed: best of a quiet pass and a loaded pass |
| 23 | plain persistent radix32 | 184.8 | 188.9 | 0.96x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 24 | sip-hash base + radix64 delta (today) | 192.7 | 196.1 | 1.00x |  | control: best of a quiet pass and a loaded pass |
| 25 | plain persistent radix16 | 219.4 | 233.5 | 1.14x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 26 | plain persistent radix8 | 287.8 | 299.1 | 1.49x | ≤1.5 | confirmed: best of a quiet pass and a loaded pass |
| 27 | plain HAMT (imbl) | 377.6 | 387.7 | 1.96x | ≤2 | confirmed: best of a quiet pass and a loaded pass |
| 28 | sorted vec; copied | 573.3 | 594.7 | 2.98x | ≤1 | refuted: best of a quiet pass and a loaded pass |
| 29 | plain persistent B-tree (imbl) | 598.5 | 635.4 | 3.11x | ≤2 | refuted: best of a quiet pass and a loaded pass |

### copy/page

**Copy one page: source and destination in cache** (1024 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX-512 loop | 6.340 | 6.660 | 0.33x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | AVX2 loop | 9.402 | 9.562 | 0.49x | ≤0.95 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | SSE2 loop | 14.1 | 14.3 | 0.74x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | rep movsb | 17.8 | 18.0 | 0.92x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 5 | rep movsq | 18.3 | 19.1 | 0.95x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 6 | memcpy (glibc) | 19.2 | 23.6 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 7 | movdir64b | 213.9 | 214.7 | 11.12x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX-512 non-temporal | 215.2 | 218.4 | 11.19x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX2 non-temporal | 220.8 | 221.9 | 11.48x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source; recycled hot destination** (1024 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX-512 loop | 75.3 | 85.7 | 0.81x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | rep movsb | 85.0 | 100.2 | 0.92x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | memcpy (glibc) | 92.6 | 104.7 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 4 | AVX2 loop | 99.4 | 122.9 | 1.07x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 5 | rep movsq | 102.5 | 112.3 | 1.11x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | SSE2 loop | 171.9 | 177.1 | 1.86x | ≤1.5 | refuted: noisy: box at load 7 on 4 cores |
| 7 | AVX-512 non-temporal | 239.3 | 246.2 | 2.59x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX2 non-temporal | 241.7 | 250.3 | 2.61x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | movdir64b | 254.6 | 292.7 | 2.75x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source and destination** (1024 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | SSE2 loop | 228.3 | 239.3 | 0.86x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | AVX2 non-temporal | 234.6 | 238.1 | 0.88x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 3 | AVX-512 non-temporal | 237.1 | 239.9 | 0.89x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 4 | AVX2 loop | 238.3 | 243.9 | 0.90x | ≤0.95 | confirmed: noisy: box at load 7 on 4 cores |
| 5 | AVX-512 loop | 243.1 | 247.8 | 0.92x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 6 | movdir64b | 243.1 | 259.4 | 0.92x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 7 | memcpy (glibc) | 265.3 | 280.3 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 8 | rep movsb | 310.3 | 349.5 | 1.17x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 9 | rep movsq | 316.3 | 331.1 | 1.19x | ≤1 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source; hot destination; then read the copy** (1024 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX-512 loop | 96.9 | 107.1 | 0.89x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | rep movsb | 107.6 | 114.5 | 0.99x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | memcpy (glibc) | 109.1 | 115.2 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 4 | AVX2 loop | 115.9 | 124.2 | 1.06x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 5 | rep movsq | 117.0 | 135.8 | 1.07x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | SSE2 loop | 165.4 | 177.4 | 1.52x | ≤1.5 | refuted: noisy: box at load 7 on 4 cores |
| 7 | movdir64b | 433.9 | 485.6 | 3.98x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX2 non-temporal | 435.0 | 456.6 | 3.99x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX-512 non-temporal | 461.1 | 499.6 | 4.23x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: source and destination in cache** (4096 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX2 loop | 103.5 | 103.7 | 0.74x | ≤0.95 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | SSE2 loop | 103.8 | 104.3 | 0.75x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | AVX-512 loop | 109.6 | 109.8 | 0.79x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | rep movsb | 113.4 | 114.0 | 0.82x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 5 | rep movsq | 113.4 | 113.9 | 0.82x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 6 | memcpy (glibc) | 139.0 | 143.2 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 7 | movdir64b | 363.7 | 370.7 | 2.62x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX-512 non-temporal | 377.1 | 397.3 | 2.71x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX2 non-temporal | 396.5 | 406.3 | 2.85x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source; recycled hot destination** (4096 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | rep movsb | 338.4 | 415.1 | 0.76x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | rep movsq | 339.5 | 412.4 | 0.77x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | AVX-512 loop | 340.8 | 407.2 | 0.77x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | AVX2 loop | 378.1 | 466.3 | 0.85x | ≤0.95 | confirmed: noisy: box at load 7 on 4 cores |
| 5 | memcpy (glibc) | 443.5 | 465.3 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 6 | SSE2 loop | 455.0 | 699.8 | 1.03x | ≤1.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 7 on 4 cores |
| 7 | movdir64b | 549.2 | 615.9 | 1.24x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX2 non-temporal | 580.7 | 693.4 | 1.31x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX-512 non-temporal | 594.3 | 640.3 | 1.34x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source and destination** (4096 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | movdir64b | 527.1 | 618.7 | 0.88x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 2 | memcpy (glibc) | 602.2 | 891.3 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 3 | AVX-512 non-temporal | 616.4 | 630.0 | 1.02x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 4 | AVX2 non-temporal | 634.8 | 661.8 | 1.05x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 5 | rep movsb | 649.4 | 722.7 | 1.08x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | rep movsq | 693.9 | 701.3 | 1.15x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 7 | AVX-512 loop | 714.6 | 996.7 | 1.19x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX2 loop | 721.3 | 869.2 | 1.20x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 9 | SSE2 loop | 726.7 | 806.7 | 1.21x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |

**Copy one page: cold source; hot destination; then read the copy** (4096 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX-512 loop | 437.5 | 504.4 | 0.95x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 2 | rep movsb | 440.8 | 465.1 | 0.96x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | rep movsq | 446.3 | 469.7 | 0.97x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | memcpy (glibc) | 458.6 | 468.7 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 5 | AVX2 loop | 496.5 | 570.3 | 1.08x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 6 | SSE2 loop | 534.6 | 794.2 | 1.17x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 7 | AVX-512 non-temporal | 1239 | 1387 | 2.70x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | movdir64b | 1328 | 1370 | 2.90x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX2 non-temporal | 1382 | 1424 | 3.01x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: source and destination in cache** (16384 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | SSE2 loop | 405.9 | 407.2 | 0.85x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | AVX2 loop | 409.5 | 421.3 | 0.86x | ≤0.95 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | rep movsq | 416.8 | 420.8 | 0.87x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | rep movsb | 418.0 | 462.2 | 0.87x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 5 | AVX-512 loop | 423.0 | 457.6 | 0.89x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 6 | memcpy (glibc) | 477.9 | 511.2 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 7 | AVX-512 non-temporal | 937.7 | 998.2 | 1.96x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | movdir64b | 998.4 | 1118 | 2.09x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX2 non-temporal | 1012 | 1086 | 2.12x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source; recycled hot destination** (16384 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | rep movsb | 1283 | 1438 | 0.96x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | rep movsq | 1304 | 1433 | 0.98x | ≤1 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | memcpy (glibc) | 1332 | 1456 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 4 | AVX2 loop | 1378 | 1545 | 1.03x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 5 | AVX-512 loop | 1385 | 1644 | 1.04x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 6 | SSE2 loop | 1750 | 1811 | 1.31x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 7 | movdir64b | 1952 | 2028 | 1.47x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX-512 non-temporal | 1966 | 2111 | 1.48x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX2 non-temporal | 2338 | 2483 | 1.76x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Copy one page: cold source and destination** (16384 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX-512 non-temporal | 2054 | 2324 | 0.76x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | movdir64b | 2136 | 2391 | 0.79x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | AVX2 non-temporal | 2233 | 2395 | 0.83x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 4 | memcpy (glibc) | 2706 | 2931 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 5 | rep movsq | 2770 | 3417 | 1.02x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | rep movsb | 2848 | 3288 | 1.05x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 7 | AVX-512 loop | 2940 | 4100 | 1.09x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX2 loop | 3187 | 3257 | 1.18x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 9 | SSE2 loop | 3207 | 3535 | 1.19x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |

**Copy one page: cold source; hot destination; then read the copy** (16384 B), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | memcpy (glibc) | 1435 | 1495 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 2 | rep movsb | 1540 | 1698 | 1.07x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 3 | rep movsq | 1545 | 1842 | 1.08x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 4 | AVX2 loop | 1626 | 2202 | 1.13x | ≤0.95 | refuted: noisy: box at load 7 on 4 cores |
| 5 | AVX-512 loop | 1688 | 1765 | 1.18x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 6 | SSE2 loop | 1946 | 3022 | 1.36x | ≤1.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 7 on 4 cores |
| 7 | movdir64b | 3271 | 3417 | 2.28x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 8 | AVX-512 non-temporal | 3318 | 3351 | 2.31x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 9 | AVX2 non-temporal | 3567 | 3943 | 2.49x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

### copy/zero

**Clear one 4 KiB page** (hot destination), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | test for zero first | 33.0 | 33.1 | 0.36x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | memset (glibc) | 90.4 | 90.6 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 3 | AVX-512 loop | 92.2 | 92.5 | 1.02x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 4 | rep stosb | 92.5 | 92.8 | 1.02x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 5 | copy a zero page | 117.6 | 133.3 | 1.30x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 6 | AVX-512 non-temporal | 356.6 | 374.4 | 3.94x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |

**Clear one 4 KiB page** (cold destination), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | AVX-512 non-temporal | 337.1 | 339.7 | 0.66x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | test for zero first | 366.3 | 391.2 | 0.72x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | AVX-512 loop | 509.9 | 831.3 | 1.00x | ≤0.9 | refuted: noisy: median > 1.5x min; noisy: box at load 7 on 4 cores |
| 4 | memset (glibc) | 511.0 | 748.9 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 5 | copy a zero page | 511.4 | 674.6 | 1.00x | ≤1.5 | confirmed: noisy: box at load 7 on 4 cores |
| 6 | rep stosb | 619.6 | 810.3 | 1.21x | ≤1 | refuted: noisy: box at load 7 on 4 cores |

### copy/granularity

**CoW page size for 256 uniformly random 8-byte writes** (32 MiB machine), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256-byte pages | 2587 | 2637 | 0.06x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | 1024-byte pages | 8651 | 8891 | 0.20x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | 2048-byte pages | 15674 | 16258 | 0.36x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | 4096-byte pages | 43468 | 45485 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 5 | 16384-byte pages | 284446 | 297103 | 6.54x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | 65536-byte pages | 1017460 | 1056403 | 23.41x | ≤1 | refuted: noisy: box at load 7 on 4 cores |

**CoW page size for 256 uniformly random 8-byte writes** (32 MiB machine), bytes copied/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256-byte pages | 65536 | 65536 | 0.06x | ≤0.8 | confirmed |
| 2 | 1024-byte pages | 262144 | 262144 | 0.26x | ≤0.8 | confirmed |
| 3 | 2048-byte pages | 522240 | 522240 | 0.51x | ≤0.9 | confirmed |
| 4 | 4096-byte pages | 1028096 | 1028096 | 1.00x |  | control |
| 5 | 16384-byte pages | 3915776 | 3915776 | 3.81x | ≤1 | refuted |
| 6 | 65536-byte pages | 12910592 | 12910592 | 12.56x | ≤1 | refuted |

**CoW page size for 85 updates of 8 KiB database pages** (32 MiB machine), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256-byte pages | 2487 | 2532 | 0.14x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 2 | 1024-byte pages | 5833 | 6116 | 0.34x | ≤0.8 | confirmed: noisy: box at load 7 on 4 cores |
| 3 | 2048-byte pages | 10122 | 10428 | 0.59x | ≤0.9 | confirmed: noisy: box at load 7 on 4 cores |
| 4 | 4096-byte pages | 17180 | 18587 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 5 | 16384-byte pages | 81425 | 88096 | 4.74x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | 65536-byte pages | 381602 | 436196 | 22.21x | ≤1 | refuted: noisy: box at load 7 on 4 cores |

**CoW page size for 85 updates of 8 KiB database pages** (32 MiB machine), bytes copied/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256-byte pages | 58112 | 58112 | 0.10x | ≤0.8 | confirmed |
| 2 | 1024-byte pages | 173056 | 173056 | 0.30x | ≤0.8 | confirmed |
| 3 | 2048-byte pages | 346112 | 346112 | 0.61x | ≤0.9 | confirmed |
| 4 | 4096-byte pages | 569344 | 569344 | 1.00x |  | control |
| 5 | 16384-byte pages | 1359872 | 1359872 | 2.39x | ≤1 | refuted |
| 6 | 65536-byte pages | 5111808 | 5111808 | 8.98x | ≤1 | refuted |

**CoW page size for 16 stack or heap runs of 2 KiB** (32 MiB machine), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256-byte pages | 17605 | 18193 | 0.97x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 2 | 2048-byte pages | 17990 | 18352 | 0.99x | ≤0.9 | refuted: noisy: box at load 7 on 4 cores |
| 3 | 4096-byte pages | 18192 | 18855 | 1.00x |  | control: noisy: box at load 7 on 4 cores |
| 4 | 1024-byte pages | 18588 | 18769 | 1.02x | ≤0.8 | refuted: noisy: box at load 7 on 4 cores |
| 5 | 16384-byte pages | 22606 | 23682 | 1.24x | ≤1 | refuted: noisy: box at load 7 on 4 cores |
| 6 | 65536-byte pages | 51012 | 54589 | 2.80x | ≤1 | refuted: noisy: box at load 7 on 4 cores |

**CoW page size for 16 stack or heap runs of 2 KiB** (32 MiB machine), bytes copied/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256-byte pages | 36864 | 36864 | 0.56x | ≤0.8 | confirmed |
| 2 | 1024-byte pages | 49152 | 49152 | 0.75x | ≤0.8 | confirmed |
| 3 | 4096-byte pages | 65536 | 65536 | 1.00x |  | control |
| 4 | 2048-byte pages | 65536 | 65536 | 1.00x | ≤0.9 | refuted |
| 5 | 16384-byte pages | 262144 | 262144 | 4.00x | ≤1 | refuted |
| 6 | 65536-byte pages | 983040 | 983040 | 15.00x | ≤1 | refuted |

### arena/first-touch

**Obtain; touch and return 64 MiB of frames** (one word per 4 KiB frame), ns/frame

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | recycled frames; never returned | 20.5 | 26.6 | 0.02x | ≤0.05 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | reuse after MADV_FREE | 474.3 | 501.0 | 0.47x | ≤0.5 | confirmed: noisy: box at load 6 on 4 cores |
| 3 | anonymous + MADV_HUGEPAGE | 722.4 | 863.1 | 0.71x | ≤0.2 | refuted: noisy: box at load 6 on 4 cores |
| 4 | MADV_POPULATE_WRITE + huge pages | 772.6 | 865.7 | 0.76x | ≤0.2 | refuted: noisy: box at load 6 on 4 cores |
| 5 | shared memfd; already in page cache | 958.4 | 1262 | 0.94x | ≤0.6 | refuted: noisy: box at load 6 on 4 cores |
| 6 | MADV_POPULATE_WRITE | 984.1 | 1282 | 0.97x | ≤0.6 | refuted: noisy: box at load 6 on 4 cores |
| 7 | anonymous 4 KiB pages | 1014 | 1296 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 8 | MAP_POPULATE | 1025 | 1286 | 1.01x | ≤0.6 | refuted: noisy: box at load 6 on 4 cores |
| 9 | MAP_HUGETLB | - | - | - | ≤1 | unavailable: Cannot allocate memory (os error 12) |

### arena/hugepage

**Random dependent 8-byte load over 1 GiB of frames** (warm arena), ns/load

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 2 MiB host pages | 151.3 | 156.1 | 0.55x | ≤0.75 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | 4 KiB host pages | 275.7 | 359.3 | 1.00x |  | control: noisy: box at load 6 on 4 cores |

**Random CoW page copy inside 1 GiB of frames** (warm arena), ns/copy

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 4 KiB host pages | 461.4 | 545.3 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 2 | 2 MiB host pages | 500.3 | 548.1 | 1.08x | ≤0.75 | refuted: noisy: box at load 6 on 4 cores |

**Random store over 1 GiB of frames** (warm arena), ns/store

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 2 MiB host pages | 14.4 | 15.6 | 0.73x | ≤0.75 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | 4 KiB host pages | 19.8 | 26.1 | 1.00x |  | control: noisy: box at load 6 on 4 cores |

### arena/fault

**One hardware page fault** (1024 pages touched; includes mmap and munmap), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | software copy into a recycled frame | 56.9 | 71.1 | 0.07x | ≤0.1 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | private file MADV_POPULATE_READ | 166.9 | 195.6 | 0.20x | ≤0.1 | refuted: noisy: box at load 6 on 4 cores |
| 3 | private file read; fault-around | 167.2 | 189.5 | 0.20x | ≤0.2 | confirmed: noisy: box at load 6 on 4 cores |
| 4 | anonymous write (zero fill) | 848.1 | 959.9 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 5 | private file MADV_POPULATE_WRITE | 903.1 | 1141 | 1.06x | ≤0.6 | refuted: noisy: box at load 6 on 4 cores |
| 6 | private file write (copy) | 1403 | 1638 | 1.65x | ≤1.3 | refuted: noisy: box at load 6 on 4 cores |

### arena/freelist

**Allocate and free a frame** (one store; 64 held), ns/frame

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | LIFO vector; single owner | 9.551 | 10.8 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 2 | lowest-address-first bitmap | 9.559 | 11.7 | 1.00x | ≤1.2 | confirmed: noisy: box at load 6 on 4 cores |
| 3 | FIFO queue | 32.7 | 49.4 | 3.42x | ≤5 | confirmed: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 4 | LIFO behind a mutex | 40.3 | 47.3 | 4.22x | ≤1.2 | refuted: noisy: box at load 6 on 4 cores |
| 5 | mote-mem Frame | 107.3 | 136.4 | 11.23x | ≤1.2 | refuted: noisy: box at load 6 on 4 cores |
| 6 | malloc(4096) aligned | 1725 | 2456 | 180.64x | ≤1.5 | refuted: noisy: box at load 6 on 4 cores |

**Allocate and free a frame** (with 4 KiB copy; 64 held), ns/frame

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | LIFO vector; single owner | 94.8 | 100.4 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 2 | lowest-address-first bitmap | 102.2 | 102.6 | 1.08x | ≤1.2 | confirmed: noisy: box at load 6 on 4 cores |
| 3 | mote-mem Frame | 110.8 | 115.4 | 1.17x | ≤1.2 | confirmed: noisy: box at load 6 on 4 cores |
| 4 | LIFO behind a mutex | 123.6 | 126.2 | 1.30x | ≤1.2 | refuted: noisy: box at load 6 on 4 cores |
| 5 | FIFO queue | 556.0 | 580.7 | 5.87x | ≤5 | refuted: noisy: box at load 6 on 4 cores |
| 6 | malloc(4096) aligned | 1592 | 1735 | 16.80x | ≤1.5 | refuted: noisy: box at load 6 on 4 cores |

### arena/predirty

**Latency from request to guest's write set done** (16 pages written; 32 MiB template), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | hardware CoW mapping; pre-populated | 172.0 | 190.0 | 0.04x | ≤0.2 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | pre-booted pool; write set pre-copied | 1169 | 1176 | 0.27x | ≤0.1 | refuted: noisy: box at load 6 on 4 cores |
| 3 | pool; write set plus as many wrong guesses | 1234 | 1295 | 0.28x | ≤0.1 | refuted: noisy: box at load 6 on 4 cores |
| 4 | pool; half the write set predicted | 2113 | 2189 | 0.49x | ≤0.6 | confirmed: noisy: box at load 6 on 4 cores |
| 5 | boot on request; copy on demand | 4349 | 4871 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 6 | pre-booted pool; copy on demand | 4975 | 5991 | 1.14x | ≤1.1 | refuted: noisy: box at load 6 on 4 cores |
| 7 | boot on request; copy with prefetch | 5526 | 5975 | 1.27x | ≤0.85 | refuted: noisy: box at load 6 on 4 cores |
| 8 | hardware CoW mapping; on demand | 30862 | 35974 | 7.10x | ≤15 | confirmed: noisy: box at load 6 on 4 cores |

**Latency from request to guest's write set done** (64 pages written; 32 MiB template), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | hardware CoW mapping; pre-populated | 465.0 | 522.0 | 0.03x | ≤0.2 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | pre-booted pool; write set pre-copied | 5387 | 6820 | 0.29x | ≤0.1 | refuted: noisy: box at load 6 on 4 cores |
| 3 | pool; write set plus as many wrong guesses | 5467 | 7161 | 0.30x | ≤0.1 | refuted: noisy: box at load 6 on 4 cores |
| 4 | pool; half the write set predicted | 14226 | 19125 | 0.77x | ≤0.6 | refuted: noisy: box at load 6 on 4 cores |
| 5 | boot on request; copy on demand | 18487 | 25981 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 6 | boot on request; copy with prefetch | 22480 | 28018 | 1.22x | ≤0.85 | refuted: noisy: box at load 6 on 4 cores |
| 7 | pre-booted pool; copy on demand | 26127 | 34715 | 1.41x | ≤1.1 | refuted: noisy: box at load 6 on 4 cores |
| 8 | hardware CoW mapping; on demand | 139481 | 148571 | 7.54x | ≤15 | confirmed: noisy: box at load 6 on 4 cores |

**Latency from request to guest's write set done** (256 pages written; 32 MiB template), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | hardware CoW mapping; pre-populated | 1967 | 3044 | 0.02x | ≤0.2 | confirmed: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 2 | pre-booted pool; write set pre-copied | 25885 | 40842 | 0.25x | ≤0.1 | refuted: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 3 | pool; write set plus as many wrong guesses | 28584 | 40981 | 0.28x | ≤0.1 | refuted: noisy: box at load 6 on 4 cores |
| 4 | pool; half the write set predicted | 91152 | 112605 | 0.88x | ≤0.6 | refuted: noisy: box at load 6 on 4 cores |
| 5 | boot on request; copy with prefetch | 100391 | 138194 | 0.97x | ≤0.85 | refuted: noisy: box at load 6 on 4 cores |
| 6 | boot on request; copy on demand | 103869 | 174191 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 7 | pre-booted pool; copy on demand | 184455 | 224903 | 1.78x | ≤1.1 | refuted: noisy: box at load 6 on 4 cores |
| 8 | hardware CoW mapping; on demand | 489198 | 622970 | 4.71x | ≤15 | confirmed: noisy: box at load 6 on 4 cores |

### arena/teardown

**Destroy one machine; as seen by the caller** (16 private pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | park in a per-worker morgue; free when idle | 3.594 | 5.469 | 0.01x | ≤0.1 | confirmed: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 2 | drop in place | 538.1 | 570.7 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 3 | send to a reaper thread | 1015 | 6487 | 1.89x | ≤0.5 | refuted: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 4 | hardware: MADV_FREE | 3944 | 4156 | 7.33x | ≤5 | refuted: noisy: box at load 6 on 4 cores |
| 5 | hardware: MADV_DONTNEED | 4028 | 4394 | 7.49x | ≤10 | confirmed: noisy: box at load 6 on 4 cores |
| 6 | hardware: munmap | 5221 | 5607 | 9.70x | ≤10 | confirmed: noisy: box at load 6 on 4 cores |

**Destroy one machine; as seen by the caller** (256 private pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | park in a per-worker morgue; free when idle | 10.3 | 23.8 | 0.00x | ≤0.1 | confirmed: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 2 | send to a reaper thread | 2869 | 11652 | 0.76x | ≤0.5 | refuted: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 3 | drop in place | 3791 | 4035 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 4 | hardware: MADV_DONTNEED | 13835 | 16059 | 3.65x | ≤10 | confirmed: noisy: box at load 6 on 4 cores |
| 5 | hardware: MADV_FREE | 14778 | 19626 | 3.90x | ≤5 | confirmed: noisy: box at load 6 on 4 cores |
| 6 | hardware: munmap | 15985 | 20002 | 4.22x | ≤10 | confirmed: noisy: box at load 6 on 4 cores |

**Destroy one machine; as seen by the caller** (4096 private pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | park in a per-worker morgue; free when idle | 124.0 | 179.0 | 0.00x | ≤0.1 | confirmed: noisy: box at load 6 on 4 cores |
| 2 | send to a reaper thread | 5904 | 15028 | 0.09x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 6 on 4 cores |
| 3 | drop in place | 68774 | 72828 | 1.00x |  | control: noisy: box at load 6 on 4 cores |
| 4 | hardware: MADV_FREE | 300012 | 344269 | 4.36x | ≤5 | confirmed: noisy: box at load 6 on 4 cores |
| 5 | hardware: MADV_DONTNEED | 390954 | 474354 | 5.68x | ≤10 | confirmed: noisy: box at load 6 on 4 cores |
| 6 | hardware: munmap | 512728 | 566335 | 7.46x | ≤10 | confirmed: noisy: box at load 6 on 4 cores |

### threads/clone

**Clone one hot template** (1 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | leaked template; plain reference | 2.547 | 10.2 | 0.02x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | padded per-thread counter | 34.5 | 99.0 | 0.29x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | global live-machine counter | 36.1 | 78.0 | 0.30x | ≤1 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | template replicated per worker | 92.9 | 188.0 | 0.78x | ≤1 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | shared Arc (PageMap today) | 118.7 | 274.0 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/boot

**Boot from a 32 MiB template and dirty 16 pages** (1 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | mote-mem frozen; shared | 31219 | 49848 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | mote-mem frozen; replicated per worker | 37752 | 59002 | 1.21x | ≤0.7 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | hardware: mmap MAP_PRIVATE; one process | 66574 | 114070 | 2.13x | ≤10 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | mote-mem unfrozen | 183767 | 265066 | 5.89x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/pagemap

**Fork and set 16 entries (map only)** (1 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + hash delta | 2233 | 2988 | 0.12x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | plain owner-stamped radix64 | 8851 | 13571 | 0.48x | ≤0.6 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | table base + sorted chunk64 delta | 15180 | 19255 | 0.82x | ≤0.6 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | sip-hash base + radix64 delta | 18468 | 23263 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | plain radix64; immortal template frames | 26794 | 40665 | 1.45x | ≤2 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 6 | plain persistent radix64 | 106044 | 225101 | 5.74x | ≤4 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/frames

**Allocate and free one frame** (1 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | thread cache; no shared counter | 8.613 | 15.0 | 0.03x | ≤0.6 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | one mutex around a vector | 128.2 | 387.8 | 0.38x | ≤5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | lock-free tagged stack | 194.9 | 299.8 | 0.57x | ≤3 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | mote-mem (thread cache + global live counter) | 340.8 | 602.7 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/clone

**Clone one hot template** (2 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | leaked template; plain reference | 5.532 | 12.0 | 0.09x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | padded per-thread counter | 32.3 | 62.3 | 0.54x | ≤0.5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | shared Arc (PageMap today) | 60.0 | 235.7 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | template replicated per worker | 64.4 | 135.1 | 1.07x | ≤1 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | global live-machine counter | 78.9 | 112.2 | 1.31x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/boot

**Boot from a 32 MiB template and dirty 16 pages** (2 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | mote-mem frozen; shared | 33918 | 46671 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | mote-mem frozen; replicated per worker | 53550 | 65208 | 1.58x | ≤0.7 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | mote-mem unfrozen | 65407 | 224101 | 1.93x | ≤1 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | hardware: mmap MAP_PRIVATE; one process | 73079 | 231055 | 2.15x | ≤10 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/pagemap

**Fork and set 16 entries (map only)** (2 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + hash delta | 4337 | 5466 | 0.28x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | table base + sorted chunk64 delta | 7644 | 20903 | 0.50x | ≤0.6 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | plain owner-stamped radix64 | 9868 | 13167 | 0.64x | ≤0.6 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | sip-hash base + radix64 delta | 15422 | 23763 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | plain radix64; immortal template frames | 34933 | 41476 | 2.27x | ≤2 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 6 | plain persistent radix64 | 83439 | 158906 | 5.41x | ≤4 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/frames

**Allocate and free one frame** (2 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | thread cache; no shared counter | 7.695 | 9.854 | 0.02x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | lock-free tagged stack | 108.1 | 242.7 | 0.31x | ≤3 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | one mutex around a vector | 165.1 | 17348 | 0.48x | ≤5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | mote-mem (thread cache + global live counter) | 347.1 | 479.0 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/clone

**Clone one hot template** (3 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | leaked template; plain reference | 8.204 | 12.3 | 0.05x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | padded per-thread counter | 61.4 | 82.8 | 0.34x | ≤0.5 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | global live-machine counter | 62.0 | 82.1 | 0.34x | ≤1 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | template replicated per worker | 146.4 | 230.9 | 0.81x | ≤1 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | shared Arc (PageMap today) | 181.4 | 212.7 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/boot

**Boot from a 32 MiB template and dirty 16 pages** (3 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | mote-mem frozen; replicated per worker | 34516 | 45055 | 0.92x | ≤0.7 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | mote-mem frozen; shared | 37594 | 49351 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | hardware: mmap MAP_PRIVATE; one process | 128599 | 312475 | 3.42x | ≤10 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | mote-mem unfrozen | 180039 | 235831 | 4.79x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/pagemap

**Fork and set 16 entries (map only)** (3 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + hash delta | 5497 | 6286 | 0.25x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | table base + sorted chunk64 delta | 12393 | 14968 | 0.57x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | plain owner-stamped radix64 | 14458 | 16233 | 0.67x | ≤0.6 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | sip-hash base + radix64 delta | 21700 | 30053 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | plain radix64; immortal template frames | 23925 | 41266 | 1.10x | ≤2 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 6 | plain persistent radix64 | 73775 | 160953 | 3.40x | ≤4 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/frames

**Allocate and free one frame** (3 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | thread cache; no shared counter | 8.830 | 10.9 | 0.02x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | lock-free tagged stack | 215.6 | 244.6 | 0.49x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | mote-mem (thread cache + global live counter) | 441.9 | 1575 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | one mutex around a vector | 510.4 | 62813 | 1.16x | ≤5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/clone

**Clone one hot template** (4 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | leaked template; plain reference | 9.283 | 12.6 | 0.04x | ≤0.5 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | padded per-thread counter | 68.2 | 85.9 | 0.32x | ≤0.5 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | global live-machine counter | 72.6 | 85.3 | 0.34x | ≤1 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | shared Arc (PageMap today) | 211.9 | 236.7 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | template replicated per worker | 222.0 | 260.1 | 1.05x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/boot

**Boot from a 32 MiB template and dirty 16 pages** (4 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | mote-mem frozen; shared | 34968 | 75426 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | mote-mem frozen; replicated per worker | 58591 | 74861 | 1.68x | ≤0.7 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | mote-mem unfrozen | 213981 | 285513 | 6.12x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | hardware: mmap MAP_PRIVATE; one process | 243671 | 325808 | 6.97x | ≤10 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/pagemap

**Fork and set 16 entries (map only)** (4 threads), ns/machine per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | table base + hash delta | 6333 | 7732 | 0.25x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | plain owner-stamped radix64 | 12786 | 25378 | 0.51x | ≤0.6 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | table base + sorted chunk64 delta | 14992 | 21993 | 0.59x | ≤0.6 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | sip-hash base + radix64 delta | 25317 | 32820 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 5 | plain radix64; immortal template frames | 45077 | 61106 | 1.78x | ≤2 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 6 | plain persistent radix64 | 192712 | 235525 | 7.61x | ≤4 | refuted: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### threads/frames

**Allocate and free one frame** (4 threads), ns/op per thread

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | thread cache; no shared counter | 9.213 | 13.9 | 0.02x | ≤0.6 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 2 | lock-free tagged stack | 282.3 | 376.6 | 0.49x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 3 | mote-mem (thread cache + global live counter) | 576.0 | 993.1 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |
| 4 | one mutex around a vector | 785.0 | 118180 | 1.36x | ≤5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; wall time; harness since changed to CPU time |

### tlb/access

**Sequential loads** (32 KiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; mask + dirty byte on store | 0.465 | 0.489 | 0.98x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 0.472 | 0.510 | 1.00x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | raw pointer (no isolation) | 0.472 | 0.480 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; bounds check | 0.711 | 0.757 | 1.50x | ≤1.15 | refuted: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.102 | 1.150 | 2.33x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 6 | last-page register + TLB 256 | 1.412 | 1.454 | 2.99x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 256; split 16-byte entries | 1.623 | 1.671 | 3.43x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 1024; split 16-byte entries | 1.653 | 1.693 | 3.50x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 1024x1 | 1.667 | 1.750 | 3.53x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 4096x1 | 1.689 | 1.716 | 3.57x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 64x1 | 1.696 | 1.744 | 3.59x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 256x1 (mote-cpu) | 1.700 | 1.711 | 3.60x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 128x2 | 1.840 | 1.905 | 3.90x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256x1; machine id in tag | 2.135 | 2.175 | 4.52x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 2.270 | 2.342 | 4.80x | ≤4 | refuted: noisy: box at load 6-11 on 4 cores |

**Sequential loads** (1 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; mask + dirty byte on store | 0.456 | 0.501 | 0.63x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 0.489 | 0.515 | 0.67x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | raw pointer (no isolation) | 0.728 | 0.855 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; bounds check | 0.747 | 0.800 | 1.03x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.205 | 1.230 | 1.66x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | last-page register + TLB 256 | 1.422 | 1.549 | 1.95x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 1024; split 16-byte entries | 1.578 | 1.760 | 2.17x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 256; split 16-byte entries | 1.674 | 1.736 | 2.30x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 256x1 (mote-cpu) | 1.711 | 1.843 | 2.35x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 4096x1 | 1.755 | 1.913 | 2.41x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 1024x1 | 1.761 | 1.811 | 2.42x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 64x1 | 1.804 | 1.929 | 2.48x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 128x2 | 1.950 | 2.110 | 2.68x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256x1; machine id in tag | 2.152 | 2.249 | 2.96x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 2.276 | 2.340 | 3.13x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |

**Sequential loads** (16 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; mask + dirty byte on store | 0.477 | 0.549 | 0.74x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 0.517 | 0.572 | 0.80x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | raw pointer (no isolation) | 0.644 | 0.721 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; bounds check | 0.792 | 0.926 | 1.23x | ≤1.15 | refuted: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.184 | 1.321 | 1.84x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | last-page register + TLB 256 | 1.407 | 1.513 | 2.19x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 1024; split 16-byte entries | 1.708 | 1.860 | 2.65x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 256; split 16-byte entries | 1.748 | 1.863 | 2.71x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 1024x1 | 1.752 | 1.827 | 2.72x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 256x1 (mote-cpu) | 1.789 | 1.938 | 2.78x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 4096x1 | 1.809 | 1.871 | 2.81x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 64x1 | 1.846 | 1.893 | 2.87x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 128x2 | 1.997 | 2.144 | 3.10x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256x1; machine id in tag | 2.256 | 2.351 | 3.50x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 2.272 | 2.416 | 3.53x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |

**Random load + store pairs** (32 KiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; address mask | 0.772 | 0.797 | 0.99x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | raw pointer (no isolation) | 0.778 | 0.783 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; mask + dirty byte on store | 0.801 | 0.881 | 1.03x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; bounds check | 0.915 | 0.999 | 1.17x | ≤1.15 | refuted: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 0.952 | 0.988 | 1.22x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 4096x1 | 1.591 | 1.737 | 2.04x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 256; split 16-byte entries | 1.594 | 1.633 | 2.05x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 1024; split 16-byte entries | 1.609 | 1.719 | 2.07x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 256x1 (mote-cpu) | 1.632 | 1.713 | 2.10x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 1024x1 | 1.649 | 1.693 | 2.12x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 64x1 | 1.665 | 1.767 | 2.14x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 256x1; machine id in tag | 1.829 | 2.028 | 2.35x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | last-page register + TLB 256 | 2.228 | 2.306 | 2.86x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 128x2 | 5.212 | 5.258 | 6.69x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 7.905 | 7.984 | 10.15x | ≤4 | refuted: noisy: box at load 6-11 on 4 cores |

**Random load + store pairs** (1 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; address mask | 0.939 | 0.947 | 0.51x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; bounds check | 1.014 | 1.213 | 0.55x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | flat page table on every access | 1.284 | 1.323 | 0.70x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; mask + dirty byte on store | 1.807 | 1.907 | 0.99x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | raw pointer (no isolation) | 1.832 | 1.949 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 256; split 16-byte entries | 1.843 | 1.915 | 1.01x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 4096x1 | 1.876 | 1.982 | 1.02x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 1024x1 | 1.891 | 1.956 | 1.03x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 1024; split 16-byte entries | 1.897 | 1.943 | 1.04x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 256x1 (mote-cpu) | 1.929 | 1.964 | 1.05x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 256x1; machine id in tag | 1.975 | 2.108 | 1.08x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | last-page register + TLB 256 | 1.978 | 2.043 | 1.08x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 64x1 | 5.021 | 5.055 | 2.74x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 128x2 | 5.302 | 5.491 | 2.89x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 7.997 | 9.084 | 4.36x | ≤4 | refuted: noisy: box at load 6-11 on 4 cores |

**Random load + store pairs** (16 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 2.727 | 2.961 | 0.42x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | flat page table on every access | 3.093 | 3.805 | 0.48x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; address mask | 3.547 | 4.432 | 0.55x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | TLB 4096x1 | 4.176 | 4.399 | 0.65x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | contiguous; mask + dirty byte on store | 5.884 | 6.320 | 0.92x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | raw pointer (no isolation) | 6.423 | 8.852 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 256x1 (mote-cpu) | 6.771 | 7.104 | 1.05x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 64x1 | 6.777 | 7.608 | 1.06x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 128x2 | 6.899 | 7.366 | 1.07x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 1024x1 | 6.976 | 7.352 | 1.09x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | last-page register + TLB 256 | 7.956 | 9.069 | 1.24x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 64x4 | 8.187 | 8.533 | 1.27x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 256x1; machine id in tag | 8.273 | 9.126 | 1.29x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256; split 16-byte entries | 9.540 | 9.904 | 1.49x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 1024; split 16-byte entries | 9.541 | 9.710 | 1.49x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |

**Random load + store pairs** (256 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 3.197 | 3.446 | 0.38x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | flat page table on every access | 3.639 | 4.078 | 0.43x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; mask + dirty byte on store | 4.674 | 4.766 | 0.56x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; address mask | 8.035 | 8.799 | 0.96x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | raw pointer (no isolation) | 8.386 | 9.703 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 256x1 (mote-cpu) | 8.427 | 8.754 | 1.00x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 1024x1 | 8.467 | 8.670 | 1.01x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 64x1 | 8.551 | 9.376 | 1.02x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 128x2 | 8.689 | 9.013 | 1.04x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 4096x1 | 8.775 | 9.447 | 1.05x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | last-page register + TLB 256 | 9.143 | 9.451 | 1.09x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 64x4 | 10.0 | 10.1 | 1.20x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 256x1; machine id in tag | 10.3 | 10.5 | 1.23x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256; split 16-byte entries | 12.2 | 13.2 | 1.46x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 1024; split 16-byte entries | 12.4 | 13.6 | 1.48x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |

**Dependent loads** (32 KiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 4.360 | 4.559 | 0.99x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | raw pointer (no isolation) | 4.394 | 4.408 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; address mask | 4.756 | 4.769 | 1.08x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; mask + dirty byte on store | 4.758 | 4.816 | 1.08x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 6.948 | 7.053 | 1.58x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | last-page register + TLB 256 | 7.477 | 7.641 | 1.70x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 1024; split 16-byte entries | 7.619 | 7.740 | 1.73x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 256; split 16-byte entries | 7.629 | 7.824 | 1.74x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 256x1 (mote-cpu) | 7.636 | 7.718 | 1.74x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 64x1 | 7.638 | 7.787 | 1.74x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 4096x1 | 7.646 | 7.756 | 1.74x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 128x2 | 7.655 | 7.775 | 1.74x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 1024x1 | 7.697 | 7.867 | 1.75x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256x1; machine id in tag | 7.797 | 7.930 | 1.77x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 7.811 | 7.875 | 1.78x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |

**Dependent loads** (1 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 4.371 | 4.610 | 0.95x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | raw pointer (no isolation) | 4.587 | 4.659 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; mask + dirty byte on store | 4.779 | 4.819 | 1.04x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; address mask | 4.790 | 4.839 | 1.04x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 8.816 | 9.032 | 1.92x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 1024; split 16-byte entries | 9.562 | 9.672 | 2.08x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 256; split 16-byte entries | 9.579 | 9.813 | 2.09x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 64x1 | 9.630 | 9.740 | 2.10x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 1024x1 | 9.800 | 10.2 | 2.14x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 4096x1 | 9.858 | 10.2 | 2.15x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 256x1; machine id in tag | 9.890 | 10.1 | 2.16x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 256x1 (mote-cpu) | 9.930 | 10.0 | 2.16x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 128x2 | 9.945 | 10.2 | 2.17x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | last-page register + TLB 256 | 10.0 | 10.3 | 2.18x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x4 | 10.0 | 10.4 | 2.19x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |

**Dependent loads** (16 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 8.006 | 8.267 | 0.85x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 8.440 | 9.036 | 0.90x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; mask + dirty byte on store | 8.601 | 8.676 | 0.91x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | raw pointer (no isolation) | 9.414 | 9.698 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 5 | TLB 64x1 | 16.7 | 17.0 | 1.77x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 256; split 16-byte entries | 16.8 | 17.2 | 1.79x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 256x1 (mote-cpu) | 16.8 | 17.2 | 1.79x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | flat page table on every access | 17.1 | 19.6 | 1.82x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | last-page register + TLB 256 | 17.1 | 17.9 | 1.82x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 1024; split 16-byte entries | 17.2 | 17.6 | 1.82x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 64x4 | 17.5 | 17.7 | 1.86x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 1024x1 | 17.6 | 18.2 | 1.86x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 128x2 | 17.6 | 18.7 | 1.87x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 256x1; machine id in tag | 17.7 | 38.2 | 1.88x | ≤2.6 | confirmed: noisy: median > 1.5x min; noisy: box at load 6-11 on 4 cores |
| 15 | TLB 4096x1 | 19.0 | 19.7 | 2.02x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |

**Dependent loads** (256 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 10.3 | 10.4 | 0.91x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; mask + dirty byte on store | 10.6 | 10.8 | 0.94x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; address mask | 10.6 | 10.8 | 0.94x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | raw pointer (no isolation) | 11.3 | 11.3 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 5 | TLB 256x1 (mote-cpu) | 19.6 | 20.7 | 1.74x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 64x1 | 19.6 | 20.7 | 1.74x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | last-page register + TLB 256 | 19.8 | 24.6 | 1.76x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 64x4 | 19.9 | 28.2 | 1.77x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 256; split 16-byte entries | 20.0 | 20.1 | 1.77x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 1024; split 16-byte entries | 20.2 | 21.7 | 1.80x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 256x1; machine id in tag | 20.2 | 20.6 | 1.80x | ≤2.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 1024x1 | 20.2 | 21.8 | 1.80x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 128x2 | 20.3 | 20.5 | 1.80x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 4096x1 | 22.3 | 27.7 | 1.98x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 15 | flat page table on every access | 23.6 | 24.5 | 2.09x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |

**Sequential copy** (32 KiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw pointer (no isolation) | 0.360 | 0.372 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 0.593 | 0.627 | 1.65x | ≤1.1 | refuted: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; bounds check | 0.651 | 0.690 | 1.81x | ≤1.15 | refuted: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; mask + dirty byte on store | 0.688 | 0.777 | 1.91x | ≤1.3 | refuted: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.124 | 1.203 | 3.12x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 1024; split 16-byte entries | 1.420 | 1.576 | 3.95x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 64x1 | 1.514 | 1.574 | 4.21x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 256x1 (mote-cpu) | 1.548 | 1.614 | 4.30x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 1024x1 | 1.561 | 1.598 | 4.34x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 128x2 | 1.576 | 1.752 | 4.38x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 4096x1 | 1.580 | 1.629 | 4.39x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 256; split 16-byte entries | 1.713 | 1.794 | 4.76x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 256x1; machine id in tag | 1.804 | 1.950 | 5.01x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 14 | TLB 64x4 | 2.026 | 2.154 | 5.63x | ≤4 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | last-page register + TLB 256 | 2.359 | 2.435 | 6.56x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |

**Sequential copy** (1 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw pointer (no isolation) | 0.559 | 0.621 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 0.588 | 0.618 | 1.05x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; bounds check | 0.633 | 0.685 | 1.13x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; mask + dirty byte on store | 0.776 | 0.789 | 1.39x | ≤1.3 | refuted: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.172 | 1.215 | 2.09x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 256x1 (mote-cpu) | 1.430 | 1.616 | 2.56x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 4096x1 | 1.531 | 1.564 | 2.74x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 1024x1 | 1.536 | 1.695 | 2.75x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 1024; split 16-byte entries | 1.547 | 1.621 | 2.76x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 256; split 16-byte entries | 1.698 | 1.808 | 3.04x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 128x2 | 1.721 | 1.819 | 3.08x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 256x1; machine id in tag | 1.816 | 1.951 | 3.25x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 64x4 | 2.089 | 2.217 | 3.73x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 14 | last-page register + TLB 256 | 2.355 | 2.463 | 4.21x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 64x1 | 4.861 | 5.019 | 8.69x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |

**Sequential copy** (16 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 0.559 | 0.679 | 0.83x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | contiguous; address mask | 0.648 | 0.695 | 0.97x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | raw pointer (no isolation) | 0.670 | 0.738 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; mask + dirty byte on store | 0.806 | 0.849 | 1.20x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.061 | 1.184 | 1.58x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 1024; split 16-byte entries | 1.526 | 1.591 | 2.28x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 4096x1 | 1.571 | 1.640 | 2.34x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 128x2 | 1.650 | 1.835 | 2.46x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 256; split 16-byte entries | 1.717 | 1.828 | 2.56x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 64x4 | 2.086 | 2.236 | 3.11x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 256x1 (mote-cpu) | 4.865 | 4.985 | 7.26x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 64x1 | 4.956 | 5.014 | 7.39x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 1024x1 | 4.968 | 5.056 | 7.41x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 14 | last-page register + TLB 256 | 5.840 | 6.026 | 8.71x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 256x1; machine id in tag | 12.1 | 12.3 | 18.10x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |

**Sequential copy** (256 MiB footprint), ns/access

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | contiguous; bounds check | 0.592 | 0.684 | 0.91x | ≤1.15 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | raw pointer (no isolation) | 0.647 | 0.717 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 3 | contiguous; address mask | 0.649 | 0.710 | 1.00x | ≤1.1 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | contiguous; mask + dirty byte on store | 0.804 | 0.882 | 1.24x | ≤1.3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 5 | flat page table on every access | 1.161 | 1.178 | 1.79x | ≤2 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | TLB 1024; split 16-byte entries | 1.589 | 1.676 | 2.45x | ≤2.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 7 | TLB 256; split 16-byte entries | 1.673 | 1.761 | 2.58x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 8 | TLB 128x2 | 1.709 | 1.836 | 2.64x | ≤3 | confirmed: noisy: box at load 6-11 on 4 cores |
| 9 | TLB 64x4 | 2.052 | 2.174 | 3.17x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 10 | TLB 256x1 (mote-cpu) | 4.795 | 5.010 | 7.41x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 11 | TLB 1024x1 | 4.902 | 4.994 | 7.57x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 12 | TLB 4096x1 | 4.925 | 5.027 | 7.61x | ≤2.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 13 | TLB 64x1 | 4.976 | 5.071 | 7.69x | ≤3 | refuted: noisy: box at load 6-11 on 4 cores |
| 14 | last-page register + TLB 256 | 5.794 | 5.933 | 8.95x | ≤2 | refuted: noisy: box at load 6-11 on 4 cores |
| 15 | TLB 256x1; machine id in tag | 12.3 | 12.3 | 18.93x | ≤2.6 | refuted: noisy: box at load 6-11 on 4 cores |

### tlb/switch

**Switch machine and touch its pages again** (4 pages), ns/switch

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 256 entries; machine id in tag | 44.0 | 44.6 | 0.31x | ≤0.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 2 | 1024 entries; machine id in tag | 44.3 | 46.1 | 0.31x | ≤0.6 | confirmed: noisy: box at load 6-11 on 4 cores |
| 3 | 64 entries; full flush | 51.4 | 56.3 | 0.36x | ≤0.5 | confirmed: noisy: box at load 6-11 on 4 cores |
| 4 | 256 entries; full flush | 143.7 | 153.1 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 5 | 1024 entries; full flush | 671.2 | 708.1 | 4.67x | ≤4 | refuted: noisy: box at load 6-11 on 4 cores |
| 6 | 4096 entries; full flush | 3206 | 3450 | 22.31x | ≤16 | refuted: noisy: box at load 6-11 on 4 cores |

**Switch machine and touch its pages again** (32 pages), ns/switch

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 64 entries; full flush | 182.4 | 187.5 | 0.61x | ≤0.5 | refuted: noisy: box at load 6-11 on 4 cores |
| 2 | 256 entries; full flush | 300.4 | 311.8 | 1.00x |  | control: noisy: box at load 6-11 on 4 cores |
| 3 | 256 entries; machine id in tag | 332.0 | 351.9 | 1.11x | ≤0.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 4 | 1024 entries; machine id in tag | 336.1 | 346.5 | 1.12x | ≤0.6 | refuted: noisy: box at load 6-11 on 4 cores |
| 5 | 1024 entries; full flush | 799.1 | 877.3 | 2.66x | ≤4 | confirmed: noisy: box at load 6-11 on 4 cores |
| 6 | 4096 entries; full flush | 3302 | 3440 | 10.99x | ≤16 | confirmed: noisy: box at load 6-11 on 4 cores |

### density/kernel

**Memory per sleeping machine built from kernel objects** (32 MiB template; 1000 machines unless noted), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | software PageMap value (1 000 000) | 32.0 | 32.0 | 0.00x | ≤0.01 | confirmed |
| 2 | mmap MAP_PRIVATE view; untouched (30 000) | 105.3 | 130.5 | 0.00x | ≤0.05 | confirmed |
| 3 | parked thread | 16687 | 25768 | 0.04x | ≤0.5 | confirmed: noisy: median > 1.5x min |
| 4 | forked process; 0 dirty pages | 427937 | 489279 | 1.00x |  | control |
| 5 | forked process; 1 dirty page | 431423 | 486658 | 1.01x | ≤1.1 | confirmed |
| 6 | forked process; 16 dirty pages | 491593 | 553336 | 1.15x | ≤1.6 | confirmed |
| 7 | process in all namespaces (300) | 577358 | 619670 | 1.35x | ≤3 | confirmed |

### density/dirty

**Memory per sleeping machine with 1 dirty pages** (100000 machines unless noted; data included), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | hibernated; 1 000 000 machines | 80.0 | 80.0 | 0.01x | ≤0.1 | confirmed |
| 2 | hibernated: xor with template + lz4 | 80.0 | 80.0 | 0.01x | ≤0.1 | confirmed |
| 3 | PageMap (mote-mem) | 8644 | 8644 | 1.00x |  | control |
| 4 | PageMap; 500 000 machines | 8644 | 8644 | 1.00x | ≤1.05 | confirmed |
| 5 | PageMap; 500 000 machines; whole-process RSS | 8729 | 8729 | 1.01x | ≤1.1 | confirmed |

### density/metadata

**Page-map metadata per sleeping machine with 1 dirty pages** (100000 machines), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | sorted vec delta | 112.0 | 112.0 | 0.02x | ≤0.1 | confirmed |
| 2 | hash delta | 136.0 | 136.0 | 0.03x | ≤0.25 | confirmed |
| 3 | bitmap-packed chunk delta | 240.0 | 240.0 | 0.05x | ≤0.1 | confirmed |
| 4 | sorted chunk64 delta | 400.0 | 400.0 | 0.09x | ≤0.4 | confirmed |
| 5 | slab-indexed radix64 delta | 1316 | 1316 | 0.29x | ≤0.35 | confirmed |
| 6 | radix16 delta | 2136 | 2136 | 0.47x | ≤0.5 | confirmed |
| 7 | owner-stamped radix64 delta | 2776 | 2776 | 0.61x | ≤1 | confirmed |
| 8 | radix64 delta (today) | 4536 | 4536 | 1.00x |  | control |

### density/dirty

**Memory per sleeping machine with 4 dirty pages** (100000 machines unless noted; data included), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | hibernated: xor with template + lz4 | 223.2 | 223.2 | 0.01x | ≤0.1 | confirmed |
| 2 | PageMap (mote-mem) | 21187 | 21187 | 1.00x |  | control |

### density/metadata

**Page-map metadata per sleeping machine with 4 dirty pages** (100000 machines), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | sorted vec delta | 112.0 | 112.0 | 0.02x | ≤0.1 | confirmed |
| 2 | hash delta | 200.0 | 200.0 | 0.04x | ≤0.25 | confirmed |
| 3 | bitmap-packed chunk delta | 265.5 | 265.5 | 0.06x | ≤0.1 | confirmed |
| 4 | sorted chunk64 delta | 629.5 | 629.5 | 0.13x | ≤0.4 | confirmed |
| 5 | slab-indexed radix64 delta | 1526 | 1526 | 0.32x | ≤0.35 | confirmed |
| 6 | radix16 delta | 2485 | 2485 | 0.52x | ≤0.5 | refuted |
| 7 | owner-stamped radix64 delta | 3203 | 3203 | 0.67x | ≤1 | confirmed |
| 8 | radix64 delta (today) | 4779 | 4779 | 1.00x |  | control |

### density/dirty

**Memory per sleeping machine with 16 dirty pages** (25000 machines unless noted; data included), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | hibernated: xor with template + lz4 | 783.4 | 783.7 | 0.01x | ≤0.1 | confirmed |
| 2 | PageMap (mote-mem) | 71357 | 71357 | 1.00x |  | control |

### density/metadata

**Page-map metadata per sleeping machine with 16 dirty pages** (25000 machines), bytes/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | sorted vec delta | 304.0 | 304.0 | 0.05x | ≤0.1 | confirmed |
| 2 | bitmap-packed chunk delta | 525.0 | 525.0 | 0.09x | ≤0.1 | confirmed |
| 3 | hash delta | 615.8 | 615.8 | 0.11x | ≤0.25 | confirmed |
| 4 | sorted chunk64 delta | 1610 | 1610 | 0.28x | ≤0.4 | confirmed |
| 5 | slab-indexed radix64 delta | 2367 | 2367 | 0.41x | ≤0.35 | refuted |
| 6 | radix16 delta | 3881 | 3881 | 0.68x | ≤0.5 | refuted |
| 7 | owner-stamped radix64 delta | 4975 | 4975 | 0.87x | ≤1 | confirmed |
| 8 | radix64 delta (today) | 5749 | 5749 | 1.00x |  | control |

### density/hibernate

**Cost of the sleep/wake transition** (1 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | boot + dirty from scratch | 1070 | 1130 | 1.00x |  | control: noisy: box at load 18 on 4 cores |
| 2 | resume | 1494 | 1577 | 1.40x | ≤2 | confirmed: noisy: box at load 18 on 4 cores |
| 3 | hibernate (diff + xor + lz4) | 1722 | 1923 | 1.61x | ≤5 | confirmed: noisy: box at load 18 on 4 cores |

**Cost of the sleep/wake transition** (16 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | boot + dirty from scratch | 5011 | 5180 | 1.00x |  | control: noisy: box at load 18 on 4 cores |
| 2 | resume | 11628 | 13068 | 2.32x | ≤2 | refuted: noisy: box at load 18 on 4 cores |
| 3 | hibernate (diff + xor + lz4) | 23567 | 24391 | 4.70x | ≤5 | confirmed: noisy: box at load 18 on 4 cores |

**Cost of the sleep/wake transition** (64 dirty pages), ns/machine

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | boot + dirty from scratch | 17539 | 19207 | 1.00x |  | control: noisy: box at load 18 on 4 cores |
| 2 | resume | 44641 | 46895 | 2.55x | ≤2 | refuted: noisy: box at load 18 on 4 cores |
| 3 | hibernate (diff + xor + lz4) | 88492 | 94161 | 5.05x | ≤5 | refuted: noisy: box at load 18 on 4 cores |

### delta/codec

**Checkpoint size: 200 SQLite transactions** (477 pages; 111 of 4096 bytes differ on average), bytes/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | xor + zstd-9 batch | 55.1 | 55.1 | 0.01x | ≤0.04 | confirmed |
| 2 | changed words + zstd-1 batch | 59.2 | 59.2 | 0.01x | ≤0.05 | confirmed |
| 3 | xor + zstd-3 batch | 59.5 | 59.5 | 0.01x | ≤0.05 | confirmed |
| 4 | xor + zstd-1 batch | 66.8 | 66.8 | 0.02x | ≤0.05 | confirmed |
| 5 | changed lines + zstd-1 batch | 86.6 | 86.6 | 0.02x | ≤0.08 | confirmed |
| 6 | xor + zstd-fast batch | 97.2 | 97.2 | 0.02x | ≤0.1 | confirmed |
| 7 | xor + lz4 batch | 98.3 | 98.3 | 0.02x | ≤0.1 | confirmed |
| 8 | xor + zstd-1 per page | 124.8 | 124.8 | 0.03x | ≤0.08 | confirmed |
| 9 | changed lines + lz4 batch | 140.9 | 140.9 | 0.03x | ≤0.12 | confirmed |
| 10 | xor + lz4 per page | 153.7 | 153.7 | 0.04x | ≤0.1 | confirmed |
| 11 | changed 8 B words | 279.2 | 279.2 | 0.07x | ≤0.1 | confirmed |
| 12 | zstd-9 batch | 314.4 | 314.4 | 0.08x | ≤0.2 | confirmed |
| 13 | zstd-3 batch | 326.9 | 326.9 | 0.08x | ≤0.25 | confirmed |
| 14 | zstd-1 batch | 349.1 | 349.1 | 0.09x | ≤0.3 | confirmed |
| 15 | zstd-1 per page | 549.9 | 549.9 | 0.13x | ≤0.35 | confirmed |
| 16 | lz4 per page | 708.6 | 708.6 | 0.17x | ≤0.5 | confirmed |
| 17 | changed 64 B lines | 849.3 | 849.3 | 0.21x | ≤0.2 | refuted |
| 18 | changed 256 B blocks | 1270 | 1270 | 0.31x | ≤0.33 | confirmed |
| 19 | changed 1 KiB blocks | 1965 | 1965 | 0.48x | ≤0.5 | confirmed |
| 20 | raw dirty pages | 4096 | 4096 | 1.00x |  | control |
| 21 | zero-page elision | 4098 | 4098 | 1.00x | ≤0.95 | refuted |

**Checkpoint encode time: 200 SQLite transactions** (477 pages; 111 of 4096 bytes differ on average), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw dirty pages | 365.7 | 465.4 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores |
| 2 | changed 64 B lines | 520.5 | 589.7 | 1.42x | ≤2 | confirmed: noisy: box at load 11-17 on 4 cores |
| 3 | changed 8 B words | 610.7 | 724.3 | 1.67x | ≤4 | confirmed: noisy: box at load 11-17 on 4 cores |
| 4 | changed 256 B blocks | 650.2 | 713.7 | 1.78x | ≤1.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 5 | changed 1 KiB blocks | 789.2 | 874.4 | 2.16x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores |
| 6 | zero-page elision | 987.1 | 1032 | 2.70x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores |
| 7 | changed words + zstd-1 batch | 1638 | 1858 | 4.48x | ≤6 | confirmed: noisy: box at load 11-17 on 4 cores |
| 8 | changed lines + lz4 batch | 1982 | 2038 | 5.42x | ≤2.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 9 | changed lines + zstd-1 batch | 2047 | 2489 | 5.60x | ≤4 | refuted: noisy: box at load 11-17 on 4 cores |
| 10 | xor + zstd-fast batch | 2723 | 3041 | 7.45x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 11 | xor + zstd-1 batch | 2899 | 3438 | 7.93x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 12 | xor + lz4 per page | 2925 | 10927 | 8.00x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 13 | xor + lz4 batch | 3543 | 3662 | 9.69x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 14 | xor + zstd-3 batch | 3702 | 4083 | 10.13x | ≤10 | refuted: noisy: box at load 11-17 on 4 cores |
| 15 | lz4 per page | 4762 | 5007 | 13.02x | ≤20 | confirmed: noisy: box at load 11-17 on 4 cores |
| 16 | zstd-3 batch | 10166 | 15421 | 27.80x | ≤30 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 17 | xor + zstd-9 batch | 14583 | 21372 | 39.88x | ≤100 | confirmed: noisy: box at load 11-17 on 4 cores |
| 18 | zstd-1 batch | 15307 | 16214 | 41.86x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores |
| 19 | xor + zstd-1 per page | 30260 | 44350 | 82.76x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 20 | zstd-1 per page | 36464 | 61903 | 99.72x | ≤50 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 21 | zstd-9 batch | 72039 | 112498 | 197.01x | ≤200 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |

**Checkpoint decode time: 200 SQLite transactions** (477 pages; 111 of 4096 bytes differ on average), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | changed 256 B blocks | 592.1 | 652.3 | 0.91x | ≤1.5 | confirmed: noisy: box at load 11-17 on 4 cores |
| 2 | changed 64 B lines | 615.2 | 654.2 | 0.95x | ≤2 | confirmed: noisy: box at load 11-17 on 4 cores |
| 3 | zero-page elision | 645.3 | 671.8 | 1.00x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores |
| 4 | raw dirty pages | 647.9 | 707.4 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores |
| 5 | changed 1 KiB blocks | 682.0 | 693.6 | 1.05x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores |
| 6 | changed 8 B words | 1174 | 1197 | 1.81x | ≤4 | confirmed: noisy: box at load 11-17 on 4 cores |
| 7 | changed lines + zstd-1 batch | 1319 | 1368 | 2.04x | ≤4 | confirmed: noisy: box at load 11-17 on 4 cores |
| 8 | changed lines + lz4 batch | 1395 | 1421 | 2.15x | ≤2.5 | confirmed: noisy: box at load 11-17 on 4 cores |
| 9 | xor + zstd-3 batch | 1461 | 1551 | 2.25x | ≤10 | confirmed: noisy: box at load 11-17 on 4 cores |
| 10 | xor + zstd-9 batch | 1499 | 1631 | 2.31x | ≤100 | confirmed: noisy: box at load 11-17 on 4 cores |
| 11 | xor + zstd-1 batch | 1534 | 1810 | 2.37x | ≤6 | confirmed: noisy: box at load 11-17 on 4 cores |
| 12 | changed words + zstd-1 batch | 1576 | 1632 | 2.43x | ≤6 | confirmed: noisy: box at load 11-17 on 4 cores |
| 13 | xor + zstd-fast batch | 1890 | 10377 | 2.92x | ≤5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 14 | lz4 per page | 2013 | 18834 | 3.11x | ≤20 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 15 | zstd-9 batch | 2628 | 2710 | 4.06x | ≤200 | confirmed: noisy: box at load 11-17 on 4 cores |
| 16 | zstd-3 batch | 3135 | 11082 | 4.84x | ≤30 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 17 | zstd-1 batch | 3231 | 3476 | 4.99x | ≤20 | confirmed: noisy: box at load 11-17 on 4 cores |
| 18 | xor + lz4 per page | 3265 | 11901 | 5.04x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 19 | xor + lz4 batch | 4747 | 4913 | 7.33x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 20 | xor + zstd-1 per page | 42605 | 63733 | 65.76x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 21 | zstd-1 per page | 43802 | 75452 | 67.60x | ≤50 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |

**Checkpoint size: 1500 JSON documents in Python** (199 pages; 1264 of 4096 bytes differ on average), bytes/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | changed words + zstd-1 batch | 278.4 | 278.4 | 0.07x | ≤0.05 | refuted |
| 2 | changed lines + zstd-1 batch | 300.1 | 300.1 | 0.07x | ≤0.08 | confirmed |
| 3 | xor + zstd-9 batch | 346.2 | 346.2 | 0.08x | ≤0.04 | refuted |
| 4 | xor + zstd-3 batch | 361.6 | 361.6 | 0.09x | ≤0.05 | refuted |
| 5 | xor + zstd-1 batch | 370.1 | 370.1 | 0.09x | ≤0.05 | refuted |
| 6 | xor + zstd-1 per page | 415.6 | 415.6 | 0.10x | ≤0.08 | refuted |
| 7 | changed lines + lz4 batch | 483.3 | 483.3 | 0.12x | ≤0.12 | confirmed |
| 8 | xor + lz4 batch | 650.8 | 650.8 | 0.16x | ≤0.1 | refuted |
| 9 | zstd-9 batch | 697.0 | 697.0 | 0.17x | ≤0.2 | confirmed |
| 10 | xor + lz4 per page | 699.4 | 699.4 | 0.17x | ≤0.1 | refuted |
| 11 | xor + zstd-fast batch | 715.7 | 715.7 | 0.17x | ≤0.1 | refuted |
| 12 | zstd-3 batch | 746.0 | 746.0 | 0.18x | ≤0.25 | confirmed |
| 13 | zstd-1 batch | 790.8 | 790.8 | 0.19x | ≤0.3 | confirmed |
| 14 | zstd-1 per page | 920.8 | 920.8 | 0.22x | ≤0.35 | confirmed |
| 15 | lz4 per page | 1383 | 1383 | 0.34x | ≤0.5 | confirmed |
| 16 | changed 8 B words | 1990 | 1990 | 0.49x | ≤0.1 | refuted |
| 17 | changed 64 B lines | 2051 | 2051 | 0.50x | ≤0.2 | refuted |
| 18 | changed 256 B blocks | 2210 | 2210 | 0.54x | ≤0.33 | refuted |
| 19 | changed 1 KiB blocks | 2703 | 2703 | 0.66x | ≤0.5 | refuted |
| 20 | zero-page elision | 4036 | 4036 | 0.99x | ≤0.95 | refuted |
| 21 | raw dirty pages | 4096 | 4096 | 1.00x |  | control |

**Checkpoint encode time: 1500 JSON documents in Python** (199 pages; 1264 of 4096 bytes differ on average), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw dirty pages | 476.3 | 619.8 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores |
| 2 | changed 256 B blocks | 835.7 | 877.6 | 1.75x | ≤1.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 3 | changed 64 B lines | 853.2 | 972.8 | 1.79x | ≤2 | confirmed: noisy: box at load 11-17 on 4 cores |
| 4 | zero-page elision | 994.9 | 1199 | 2.09x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores |
| 5 | changed 8 B words | 1083 | 1104 | 2.27x | ≤4 | confirmed: noisy: box at load 11-17 on 4 cores |
| 6 | changed 1 KiB blocks | 1203 | 1399 | 2.52x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores |
| 7 | changed lines + lz4 batch | 4681 | 4938 | 9.83x | ≤2.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 8 | xor + zstd-fast batch | 5581 | 5767 | 11.72x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 9 | changed lines + zstd-1 batch | 5636 | 5712 | 11.83x | ≤4 | refuted: noisy: box at load 11-17 on 4 cores |
| 10 | changed words + zstd-1 batch | 5675 | 6577 | 11.91x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 11 | xor + lz4 per page | 5889 | 17764 | 12.36x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 12 | xor + zstd-1 batch | 6641 | 6896 | 13.94x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 13 | xor + zstd-3 batch | 9390 | 29957 | 19.71x | ≤10 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 14 | lz4 per page | 9444 | 10847 | 19.83x | ≤20 | confirmed: noisy: box at load 11-17 on 4 cores |
| 15 | zstd-1 batch | 12321 | 13625 | 25.87x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores |
| 16 | xor + lz4 batch | 19130 | 39667 | 40.16x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 17 | zstd-3 batch | 39805 | 58414 | 83.57x | ≤30 | refuted: noisy: box at load 11-17 on 4 cores |
| 18 | xor + zstd-1 per page | 52830 | 80709 | 110.92x | ≤20 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 19 | zstd-1 per page | 81712 | 122060 | 171.55x | ≤50 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 20 | xor + zstd-9 batch | 132541 | 184038 | 278.27x | ≤100 | refuted: noisy: box at load 11-17 on 4 cores |
| 21 | zstd-9 batch | 194402 | 284097 | 408.14x | ≤200 | refuted: noisy: box at load 11-17 on 4 cores |

**Checkpoint decode time: 1500 JSON documents in Python** (199 pages; 1264 of 4096 bytes differ on average), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw dirty pages | 577.7 | 616.8 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores |
| 2 | changed 256 B blocks | 593.6 | 701.1 | 1.03x | ≤1.5 | confirmed: noisy: box at load 11-17 on 4 cores |
| 3 | zero-page elision | 626.9 | 755.8 | 1.09x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores |
| 4 | changed 1 KiB blocks | 664.1 | 679.3 | 1.15x | ≤1 | refuted: noisy: box at load 11-17 on 4 cores |
| 5 | changed 64 B lines | 690.4 | 882.3 | 1.20x | ≤2 | confirmed: noisy: box at load 11-17 on 4 cores |
| 6 | changed 8 B words | 1241 | 1323 | 2.15x | ≤4 | confirmed: noisy: box at load 11-17 on 4 cores |
| 7 | changed lines + lz4 batch | 1774 | 1982 | 3.07x | ≤2.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 8 | changed lines + zstd-1 batch | 2592 | 2716 | 4.49x | ≤4 | refuted: noisy: box at load 11-17 on 4 cores |
| 9 | xor + zstd-fast batch | 3061 | 3488 | 5.30x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 10 | changed words + zstd-1 batch | 3220 | 3239 | 5.57x | ≤6 | confirmed: noisy: box at load 11-17 on 4 cores |
| 11 | xor + lz4 per page | 3511 | 3773 | 6.08x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 12 | xor + zstd-9 batch | 3537 | 4567 | 6.12x | ≤100 | confirmed: noisy: box at load 11-17 on 4 cores |
| 13 | xor + zstd-1 batch | 3569 | 3707 | 6.18x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 14 | lz4 per page | 3627 | 4059 | 6.28x | ≤20 | confirmed: noisy: box at load 11-17 on 4 cores |
| 15 | xor + zstd-3 batch | 3782 | 3896 | 6.55x | ≤10 | confirmed: noisy: box at load 11-17 on 4 cores |
| 16 | xor + lz4 batch | 4654 | 5043 | 8.06x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 17 | zstd-9 batch | 4936 | 5326 | 8.55x | ≤200 | confirmed: noisy: box at load 11-17 on 4 cores |
| 18 | zstd-1 batch | 5507 | 6003 | 9.53x | ≤20 | confirmed: noisy: box at load 11-17 on 4 cores |
| 19 | zstd-3 batch | 5532 | 5739 | 9.58x | ≤30 | confirmed: noisy: box at load 11-17 on 4 cores |
| 20 | xor + zstd-1 per page | 23646 | 146585 | 40.93x | ≤20 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 21 | zstd-1 per page | 68343 | 148455 | 118.31x | ≤50 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |

**Checkpoint size: full process image; no old version** (1340 pages; 2739 of 4096 bytes differ on average), bytes/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | zstd-9 batch | 331.8 | 331.8 | 0.08x | ≤0.2 | confirmed |
| 2 | xor + zstd-9 batch | 331.8 | 331.8 | 0.08x | ≤0.04 | refuted |
| 3 | zstd-3 batch | 346.1 | 346.1 | 0.08x | ≤0.25 | confirmed |
| 4 | xor + zstd-3 batch | 346.1 | 346.1 | 0.08x | ≤0.05 | refuted |
| 5 | zstd-1 batch | 374.4 | 374.4 | 0.09x | ≤0.3 | confirmed |
| 6 | xor + zstd-1 batch | 374.4 | 374.4 | 0.09x | ≤0.05 | refuted |
| 7 | changed lines + zstd-1 batch | 376.8 | 376.8 | 0.09x | ≤0.08 | refuted |
| 8 | changed words + zstd-1 batch | 384.6 | 384.6 | 0.09x | ≤0.05 | refuted |
| 9 | zstd-1 per page | 544.1 | 544.1 | 0.13x | ≤0.35 | confirmed |
| 10 | xor + zstd-1 per page | 544.1 | 544.1 | 0.13x | ≤0.08 | refuted |
| 11 | xor + lz4 batch | 589.0 | 589.0 | 0.14x | ≤0.1 | refuted |
| 12 | changed lines + lz4 batch | 590.1 | 590.1 | 0.14x | ≤0.12 | refuted |
| 13 | xor + zstd-fast batch | 663.3 | 663.3 | 0.16x | ≤0.1 | refuted |
| 14 | lz4 per page | 731.8 | 731.8 | 0.18x | ≤0.5 | confirmed |
| 15 | xor + lz4 per page | 731.8 | 731.8 | 0.18x | ≤0.1 | refuted |
| 16 | changed 8 B words | 3226 | 3226 | 0.79x | ≤0.1 | refuted |
| 17 | changed 64 B lines | 3438 | 3438 | 0.84x | ≤0.2 | refuted |
| 18 | changed 256 B blocks | 3477 | 3477 | 0.85x | ≤0.33 | refuted |
| 19 | changed 1 KiB blocks | 3520 | 3520 | 0.86x | ≤0.5 | refuted |
| 20 | zero-page elision | 3560 | 3560 | 0.87x | ≤0.95 | confirmed |
| 21 | raw dirty pages | 4096 | 4096 | 1.00x |  | control |

**Checkpoint encode time: full process image; no old version** (1340 pages; 2739 of 4096 bytes differ on average), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw dirty pages | 932.7 | 997.4 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores |
| 2 | changed 256 B blocks | 1478 | 1806 | 1.58x | ≤1.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 3 | changed 64 B lines | 1581 | 19971 | 1.70x | ≤2 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 4 | changed 1 KiB blocks | 2181 | 17229 | 2.34x | ≤1 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 5 | changed 8 B words | 2460 | 14648 | 2.64x | ≤4 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 6 | zero-page elision | 11324 | 20465 | 12.14x | ≤3 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 7 | lz4 per page | 20538 | 37556 | 22.02x | ≤20 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 8 | xor + zstd-1 batch | 21007 | 58086 | 22.52x | ≤6 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 9 | xor + zstd-3 batch | 28971 | 99220 | 31.06x | ≤10 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 10 | xor + lz4 batch | 33013 | 67802 | 35.40x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 11 | changed lines + lz4 batch | 33164 | 47702 | 35.56x | ≤2.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 12 | xor + zstd-fast batch | 44060 | 61268 | 47.24x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 13 | zstd-1 batch | 45292 | 58665 | 48.56x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores |
| 14 | changed lines + zstd-1 batch | 45400 | 68959 | 48.68x | ≤4 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 15 | xor + lz4 per page | 45532 | 54241 | 48.82x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 16 | changed words + zstd-1 batch | 58748 | 72265 | 62.99x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 17 | zstd-3 batch | 65364 | 71022 | 70.08x | ≤30 | refuted: noisy: box at load 11-17 on 4 cores |
| 18 | zstd-1 per page | 163432 | 198811 | 175.23x | ≤50 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 19 | xor + zstd-1 per page | 253194 | 278223 | 271.47x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 20 | xor + zstd-9 batch | 292619 | 520322 | 313.74x | ≤100 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 21 | zstd-9 batch | 382820 | 448100 | 410.45x | ≤200 | refuted: noisy: box at load 11-17 on 4 cores |

**Checkpoint decode time: full process image; no old version** (1340 pages; 2739 of 4096 bytes differ on average), ns/page

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | raw dirty pages | 830.1 | 904.5 | 1.00x |  | control: noisy: box at load 11-17 on 4 cores |
| 2 | zero-page elision | 974.6 | 1026 | 1.17x | ≤3 | confirmed: noisy: box at load 11-17 on 4 cores |
| 3 | changed 256 B blocks | 1441 | 1556 | 1.74x | ≤1.5 | refuted: noisy: box at load 11-17 on 4 cores |
| 4 | changed 1 KiB blocks | 1468 | 25406 | 1.77x | ≤1 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 5 | changed 64 B lines | 1585 | 19590 | 1.91x | ≤2 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 6 | changed 8 B words | 2420 | 20269 | 2.91x | ≤4 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 7 | lz4 per page | 2678 | 26434 | 3.23x | ≤20 | confirmed: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 8 | changed lines + lz4 batch | 15636 | 24193 | 18.84x | ≤2.5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 9 | changed lines + zstd-1 batch | 19528 | 31427 | 23.52x | ≤4 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 10 | xor + zstd-3 batch | 19641 | 37587 | 23.66x | ≤10 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 11 | xor + lz4 per page | 21486 | 26638 | 25.88x | ≤5 | refuted: noisy: box at load 11-17 on 4 cores |
| 12 | xor + zstd-9 batch | 21777 | 29075 | 26.23x | ≤100 | confirmed: noisy: box at load 11-17 on 4 cores |
| 13 | xor + lz4 batch | 24502 | 43657 | 29.52x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 14 | zstd-9 batch | 24653 | 24849 | 29.70x | ≤200 | confirmed: noisy: box at load 11-17 on 4 cores |
| 15 | zstd-3 batch | 24854 | 35792 | 29.94x | ≤30 | confirmed: noisy: box at load 11-17 on 4 cores |
| 16 | zstd-1 batch | 25260 | 28040 | 30.43x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores |
| 17 | xor + zstd-fast batch | 27915 | 42298 | 33.63x | ≤5 | refuted: noisy: median > 1.5x min; noisy: box at load 11-17 on 4 cores |
| 18 | xor + zstd-1 batch | 28466 | 34493 | 34.29x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 19 | changed words + zstd-1 batch | 42822 | 56007 | 51.58x | ≤6 | refuted: noisy: box at load 11-17 on 4 cores |
| 20 | xor + zstd-1 per page | 172832 | 187608 | 208.20x | ≤20 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |
| 21 | zstd-1 per page | 197824 | 223694 | 238.31x | ≤50 | refuted: noisy: box at load 11-17 on 4 cores; includes creating a zstd context per page |

### wal/flush

**Make one log write durable** (4 KiB; ext4 mounted nobarrier), ns/flush

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | no flush (NOT durable) | 2740 | 2925 | 0.03x | ≤0.05 | confirmed: noisy: box at load 20 on 4 cores |
| 2 | zero-filled + O_DIRECT + O_DSYNC | 34228 | 46260 | 0.33x | ≤0.4 | confirmed: noisy: box at load 20 on 4 cores |
| 3 | io_uring O_DIRECT + O_DSYNC | 34406 | 58602 | 0.33x | ≤0.4 | confirmed: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 4 | zero-filled + O_DIRECT + fdatasync | 38760 | 49538 | 0.38x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 5 | zero-filled + fdatasync | 40823 | 58733 | 0.40x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 6 | zero-filled + O_DSYNC | 45890 | 57460 | 0.45x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 7 | sync_file_range (NOT durable) | 47282 | 58874 | 0.46x | ≤0.4 | refuted: noisy: box at load 20 on 4 cores |
| 8 | io_uring write linked to fdatasync | 49768 | 63892 | 0.48x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 9 | fallocate + fdatasync | 70260 | 107896 | 0.68x | ≤0.6 | refuted: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 10 | fallocate + O_DIRECT + O_DSYNC | 83767 | 103908 | 0.81x | ≤1 | confirmed: noisy: box at load 20 on 4 cores |
| 11 | append + fsync | 84469 | 102552 | 0.82x | ≤1.3 | confirmed: noisy: box at load 20 on 4 cores |
| 12 | append + O_DIRECT + O_DSYNC | 94988 | 127795 | 0.92x | ≤1 | confirmed: noisy: box at load 20 on 4 cores |
| 13 | append + fdatasync | 103017 | 165588 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 14 | mmap + msync | 275221 | 331776 | 2.67x | ≤1 | refuted: noisy: box at load 20 on 4 cores |

**Make one log write durable** (64 KiB; ext4 mounted nobarrier), ns/flush

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | no flush (NOT durable) | 9600 | 11437 | 0.04x | ≤0.05 | confirmed: noisy: box at load 20 on 4 cores |
| 2 | zero-filled + O_DIRECT + O_DSYNC | 76910 | 113948 | 0.29x | ≤0.4 | confirmed: noisy: box at load 20 on 4 cores |
| 3 | zero-filled + O_DIRECT + fdatasync | 83382 | 115514 | 0.31x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 4 | io_uring O_DIRECT + O_DSYNC | 96112 | 127474 | 0.36x | ≤0.4 | confirmed: noisy: box at load 20 on 4 cores |
| 5 | sync_file_range (NOT durable) | 99644 | 133088 | 0.37x | ≤0.4 | confirmed: noisy: box at load 20 on 4 cores |
| 6 | zero-filled + O_DSYNC | 119144 | 130644 | 0.44x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 7 | zero-filled + fdatasync | 122420 | 139931 | 0.45x | ≤0.5 | confirmed: noisy: box at load 20 on 4 cores |
| 8 | io_uring write linked to fdatasync | 134211 | 260289 | 0.50x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 9 | fallocate + O_DIRECT + O_DSYNC | 146805 | 185089 | 0.55x | ≤1 | confirmed: noisy: box at load 20 on 4 cores |
| 10 | append + O_DIRECT + O_DSYNC | 199272 | 236203 | 0.74x | ≤1 | confirmed: noisy: box at load 20 on 4 cores |
| 11 | fallocate + fdatasync | 202182 | 262697 | 0.75x | ≤0.6 | refuted: noisy: box at load 20 on 4 cores |
| 12 | append + fdatasync | 269129 | 589534 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 13 | append + fsync | 296873 | 735012 | 1.10x | ≤1.3 | confirmed: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 14 | mmap + msync | 460515 | 668809 | 1.71x | ≤1 | refuted: noisy: box at load 20 on 4 cores |

### wal/group

**Group commit: cost per 200-byte record** (zero-filled; O_DIRECT + O_DSYNC), ns/record

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | 1024 records per flush | 119.5 | 138.3 | 0.00x | ≤0.00126953125 | refuted: noisy: box at load 20 on 4 cores |
| 2 | 256 records per flush | 272.0 | 386.7 | 0.00x | ≤0.005078125 | confirmed: noisy: box at load 20 on 4 cores |
| 3 | 64 records per flush | 1126 | 1261 | 0.02x | ≤0.0203125 | confirmed: noisy: box at load 20 on 4 cores |
| 4 | 16 records per flush | 3497 | 4026 | 0.05x | ≤0.08125 | confirmed: noisy: box at load 20 on 4 cores |
| 5 | 4 records per flush | 15292 | 17728 | 0.22x | ≤0.325 | confirmed: noisy: box at load 20 on 4 cores |
| 6 | 1 record per flush | 68551 | 82201 | 1.00x |  | control: noisy: box at load 20 on 4 cores |

### wal/depth

**Overlapping durable 4 KiB writes** (io_uring; O_DIRECT + O_DSYNC), ns/write

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | queue depth 32 | 8842 | 12417 | 0.13x | ≤0.040625 | refuted: noisy: box at load 20 on 4 cores |
| 2 | queue depth 16 | 9809 | 12680 | 0.15x | ≤0.08125 | refuted: noisy: box at load 20 on 4 cores |
| 3 | queue depth 8 | 11754 | 27319 | 0.18x | ≤0.1625 | refuted: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 4 | queue depth 4 | 19347 | 31961 | 0.29x | ≤0.325 | confirmed: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 5 | queue depth 2 | 34425 | 48498 | 0.52x | ≤0.65 | confirmed: noisy: box at load 20 on 4 cores |
| 6 | queue depth 1 | 66622 | 98106 | 1.00x |  | control: noisy: box at load 20 on 4 cores |

### wal/tenants

**Many tenants committing at once** (1 tenants; 200-byte records), ns/commit overall

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | one shared log; group-commit thread | 180285 | 499740 | 0.90x | ≤1.5 | invalid: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores; timing included file creation; fixed; not rerun |
| 2 | one log file and fdatasync per tenant | 200420 | 319706 | 1.00x | ≤1 | invalid: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores; timing included file creation; fixed; not rerun |

**Many tenants committing at once** (8 tenants; 200-byte records), ns/commit overall

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | one log file and fdatasync per tenant | 121518 | 136423 | 1.00x | ≤1 | invalid: noisy: box at load 20 on 4 cores; timing included file creation; fixed; not rerun |
| 2 | one shared log; group-commit thread | 128791 | 187196 | 1.06x | ≤0.375 | invalid: noisy: box at load 20 on 4 cores; timing included file creation; fixed; not rerun |

**Many tenants committing at once** (32 tenants; 200-byte records), ns/commit overall

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | one shared log; group-commit thread | 71808 | 124967 | 0.79x | ≤0.09375 | invalid: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores; timing included file creation; fixed; not rerun |
| 2 | one log file and fdatasync per tenant | 90586 | 99901 | 1.00x | ≤1 | invalid: noisy: box at load 20 on 4 cores; timing included file creation; fixed; not rerun |

### wal/interference

**Log flush while a neighbour writes checkpoints** (16 MiB bursts; same file system), ns/flush

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | zero-filled + O_DIRECT + O_DSYNC | 54346 | 102213 | 0.33x | ≤0.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 2 | zero-filled + fdatasync | 60877 | 67110 | 0.37x | ≤0.6 | confirmed: noisy: box at load 20 on 4 cores |
| 3 | append + fdatasync | 164002 | 1113504 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |

### wal/checkpoint

**Write an 8 MiB checkpoint durably** (zero-filled file), ns/MiB

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | O_DIRECT; 1 MiB writes | 453275 | 492604 | 0.82x | ≤0.9 | confirmed: noisy: box at load 20 on 4 cores |
| 2 | buffered; 64 KiB writes + fdatasync | 514299 | 987094 | 0.93x | ≤1.2 | confirmed: noisy: median > 1.5x min; noisy: box at load 20 on 4 cores |
| 3 | buffered; 1 MiB writes + fdatasync | 551002 | 639442 | 1.00x |  | control: noisy: box at load 20 on 4 cores |
| 4 | O_DIRECT; 64 KiB writes | 925545 | 1025947 | 1.68x | ≤2 | confirmed: noisy: box at load 20 on 4 cores |
| 5 | O_DIRECT; 4 KiB writes | 11917550 | 15452345 | 21.63x | ≤10 | refuted: noisy: box at load 20 on 4 cores |

### iso/syscall

**System call inside a sandboxed worker** (getppid), ns/call

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | Landlock | 91.0 | 108.4 | 0.98x | ≤1.05 | confirmed: noisy: box at load 11 on 4 cores |
| 2 | no sandbox | 92.6 | 102.9 | 1.00x |  | control: noisy: box at load 11 on 4 cores |
| 3 | seccomp; 64 rules | 100.4 | 109.8 | 1.08x | ≤1.3 | confirmed: noisy: box at load 11 on 4 cores |
| 4 | seccomp; 1 rule | 101.4 | 127.7 | 1.10x | ≤1.3 | confirmed: noisy: box at load 11 on 4 cores |
| 5 | seccomp; 4 stacked filters | 102.1 | 122.1 | 1.10x | ≤1.3 | confirmed: noisy: box at load 11 on 4 cores |
| 6 | seccomp; 256 rules | 102.2 | 128.6 | 1.10x | ≤1.3 | confirmed: noisy: box at load 11 on 4 cores |
| 7 | seccomp; argument check | 129.2 | 141.5 | 1.40x | ≤1.5 | confirmed: noisy: box at load 11 on 4 cores |
| 8 | seccomp; 64 rules + argument check | 153.8 | 191.6 | 1.66x | ≤3 | confirmed: noisy: box at load 11 on 4 cores |

### iso/open

**open + close under a sandbox** (/etc/hostname), ns/call

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | no sandbox | 601.1 | 623.0 | 1.00x |  | control: noisy: box at load 11 on 4 cores |
| 2 | Landlock; 8 rules | 730.1 | 741.4 | 1.21x | ≤1.4 | confirmed: noisy: box at load 11 on 4 cores |
| 3 | Landlock; 2 rules | 733.3 | 835.0 | 1.22x | ≤1.3 | confirmed: noisy: box at load 11 on 4 cores |
| 4 | Landlock x3 + seccomp | 830.2 | 854.2 | 1.38x | ≤1.6 | confirmed: noisy: box at load 11 on 4 cores |

### iso/install

**Enter a sandbox (once per worker)** (in a fresh process), ns

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | Landlock; 4 rules | 10383 | 10813 | 0.04x | ≤2 | confirmed: noisy: box at load 11 on 4 cores |
| 2 | seccomp; 64 rules | 267155 | 285360 | 1.00x |  | control: noisy: box at load 11 on 4 cores |
| 3 | seccomp; 256 rules | 969036 | 1486487 | 3.63x | ≤4.5 | confirmed: noisy: median > 1.5x min; noisy: box at load 11 on 4 cores |
| 4 | fork + namespaces + Landlock + seccomp + exit | 1689492 | 4310853 | 6.32x | ≤60 | confirmed: noisy: median > 1.5x min; noisy: box at load 11 on 4 cores |
| 5 | fork + Landlock + seccomp + exit | 4146161 | 4247742 | 15.52x | ≤20 | confirmed: noisy: box at load 11 on 4 cores |

### iso/crossing

**Round trip into the tenant's protection domain** (8-byte message), ns/round trip

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | in-process call under catch_unwind | 0.670 | 0.705 | 0.00x | ≤0.001 | confirmed: noisy: box at load 11 on 4 cores |
| 2 | in-process call through a vtable | 1.418 | 1.793 | 0.00x | ≤0.001 | confirmed: noisy: box at load 11 on 4 cores |
| 3 | process per tenant; spinning on shared memory | 155.6 | 2108 | 0.04x | ≤0.1 | confirmed: noisy: median > 1.5x min; noisy: box at load 11 on 4 cores |
| 4 | process per tenant; pipe | 4066 | 7874 | 1.00x |  | control: noisy: median > 1.5x min; noisy: box at load 11 on 4 cores |
| 5 | process per tenant; eventfd | 4994 | 13352 | 1.23x | ≤0.95 | refuted: noisy: median > 1.5x min; noisy: box at load 11 on 4 cores |
| 6 | process per tenant; futex | 7322 | 24093 | 1.80x | ≤0.9 | refuted: noisy: median > 1.5x min; noisy: box at load 11 on 4 cores |
| 7 | process per tenant; socketpair | 10438 | 11368 | 2.57x | ≤1.5 | refuted: noisy: box at load 11 on 4 cores |

### iso/page

**Change what one page allows** (4 KiB), ns

| # | POC | min | median | vs control | predicted | verdict |
|--:|---|--:|--:|--:|--:|---|
| 1 | software TLB entry invalidate | 1.662 | 1.961 | 0.00x | ≤0.01 | confirmed: noisy: box at load 11 on 4 cores |
| 2 | mprotect on + off | 5337 | 5560 | 1.00x |  | control: noisy: box at load 11 on 4 cores |
| 3 | write fault handled by SIGSEGV + mprotect | 8882 | 10507 | 1.66x | ≤3 | confirmed: noisy: box at load 11 on 4 cores |
| 4 | MPK: wrpkru domain switch | - | - | - | ≤1 | unavailable: pkey_alloc: Invalid argument (os error 22); the hypervisor hides PKU |
