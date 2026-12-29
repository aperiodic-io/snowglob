# mem: page map redesign

Adopted from the lab (docs/lab/substrate.md): 256-byte nodes of `u32` in a slab with side-table
reference counts, permanent zero node, variable height, and a frozen tree of the same nodes as the base.

`cargo run --release -p mote-mem --example boot`: clone a sealed 8,000-page template, dirty N pages,
drop. Best of 200 batches, old and new run back to back on a shared machine (noisy).

| dirty pages | before | after |
|---|---|---|
| 0 | 18 ns | 19 ns |
| 1 | 507 ns | 114 ns |
| 10 | 2,107 ns | 1,161 ns |
| 64 | 12,522 ns | 8,763 ns |
| 400 | 117,662 ns | 98,223 ns |

What remains is mostly the 4 KiB page copies themselves.
