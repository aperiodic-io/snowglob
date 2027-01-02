# Performance POCs: findings and recommendations

Microbenchmarks and proof-of-concept optimizations for snowglob's hot paths. Every number comes
from `bench/micro/` on this machine (release build). Each benchmark checks its answers: a timed
run whose result is wrong panics, it is not timed.

## Method

* Wall-clock around many iterations, p50 and p99 of per-iteration times, nearest-rank.
* One machine, nothing else running. Identical runs differ by up to about 10%.
* Baselines taken on `main` before any POC.

## Results summary

| # | POC | File | Baseline p50 | POC p50 | Speedup |
|---|-----|------|-------------|---------|---------|
| 1 | `Table<T>` delta-based CoW: `get_mut` after clone is O(1), not O(n) | `flurry/src/util.rs` | 9,199 ns | 49.9 ns | **184x** |
| 2 | `Map<T>` delta-based CoW, same idea | `flurry/src/util.rs` | 9,674 ns | 50.1 ns | **193x** |
| 3 | `#[inline(always)]` on `Mm::find`, `Mm::find_hint` | `flurry/src/mm.rs` | — | — | small |
| 4 | `#[inline(always)]` on `K::fd`, `K::fd_now`, `K::file` | `crystal/src/vfs.rs` | — | — | small |

## The big finding: `Table<T>` and `Map<T>` copied the entire vector on first write after a clone

`Table<T>` (used for `Machine`'s `files`, `mms`, `timerfds`, `ttys`, `shms`, `sems`, `msgqs`,
`posix_msgqs`, `users`, `pidns`, `nets`, `utses`, `ipcs`, `cgroups`, `mntns`, `mounts`, `fscs`)
and `Map<T>` (used for `tasks`, `procs`) stored their entries as `Arc<Vec<...>>`. Cloning was O(1)
(one reference count), but the first `get_mut` after a clone called `Arc::make_mut` on the outer
`Arc`, copying the **entire pointer vector** — O(n) for one entry change.

Measured on a 1000-entry table: clone + one `get_mut` took **9,199 ns** (`Table`) and **9,674 ns**
(`Map`), against **13.1 ns** for a `PageMap` clone of 4096 entries. That is ~700x slower than the
persistent radix tree doing the same job.

The POC adds a delta list: `get_mut` clones only the touched entry's `Arc` into a side list,
leaving the shared base untouched. `insert`/`remove`/`enc`/`raw` consolidate the delta into the
base first. A fast path mutates the base in place when it is uniquely owned and the delta is empty.

* `Table::get_mut` after clone: 9,199 ns → **49.9 ns** (184x)
* `Map::get_mut` after clone: 9,674 ns → **50.1 ns** (193x)

This affects every fork, branch, checkpoint restore, and template boot: the first syscall that
touches any machine table used to pay O(table size). With the delta, it pays O(1).

**Caveats a reviewer must check:**

* `Codec::enc` for `Table`/`Map` and `Table::raw` were made delta-aware (they apply overrides
  during encoding/iteration). The encoded bytes are identical when the delta is empty; when it is
  non-empty they now correctly include the pending changes.
* `Table::iter` and `Map::iter` are now O(n × delta) in the worst case. For small deltas (the
  common case after a fresh clone) this is fine; a sorted delta with binary search would fix the
  worst case.
* The delta grows without bound until an `insert`/`remove`/`enc` consolidates it. A threshold
  (e.g. consolidate at 64 entries) would bound memory and read cost. Not implemented in this POC.
* `Weighed<T>` and `WeighedMap<T>` deref to `Table`/`Map` and needed no changes; their `dec`
  needed `all.0.v` → `all.base.v`.

## Current benchmark numbers (with POCs applied)

| benchmark | p50 ns | notes |
|---|---|---|
| `pagemap_get_sequential` | 4.1 | 4096-entry frozen map, sequential access |
| `pagemap_get_random` | 4.4 | random access pattern |
| `pagemap_get_sparse` | 8.0 | sparse map (256 entries spread over 256M pages) |
| `pagemap_clone` | 13.1 | O(1) arc clone of 4096-entry map |
| `pagemap_diff` | 4,700 | diff of two 4096-entry maps with 64 changes |
| `pagemap_insert_sequential` | 22,246 | 200 sequential inserts into fresh map |
| `frame_zeroed` | 49.0 | allocate zeroed 4 KiB frame |
| `frame_from_slice` | 57.7 | allocate frame from slice |
| `table_get_mut_after_clone` | **49.9** | **was 9,199 ns** — clone + one get_mut on 1000-entry table |
| `map_get_mut_after_clone` | **50.1** | **was 9,674 ns** — clone + one get_mut on 1000-entry map |
| `table_get_only` | 0.9 | read-only get on 1000-entry table |
| `fs_create_files` | 112,894 | 200 file creates + 64-byte writes in fresh fs |
| `fs_lookup_only` | 80.3 | lookup in dir with 500 files |
| `fs_resolve_short` | 62.9 | resolve `/a/b/f` (3 components) |
| `fs_write_read` | 128.5 | 4 KiB write + read |
| `fs_stat` | 2.3 | stat a single inode |
| `fs_clone` | 49.3 | clone fs with 200 files |
| `crystal_machine_new` | 36,920 | create machine (includes vfs::populate) |
| `crystal_machine_clone` | 549.6 | clone empty machine |

## What was not done, and why

* **PageMap::diff optimization** (was 3.8x in a previous session): the current code has Verus
  verification attributes (`#[cfg_attr(verus_keep_ghost, verus_verify)]`) throughout
  `flake/src/map.rs`. The optimization requires changing the internal `diff` walk to compare
  effective frames directly, which interacts with the verification annotations. Not attempted in
  this session to avoid breaking the proof.
* **PageMap fanout change** (tested in a previous session): 64-way (256-byte nodes) is the
  cache-friendly sweet spot. 128-way causes more cache misses; 32-way adds tree levels. Both
  measurably slower.
* **FS directory optimizations** (`Dir::insert` single walk, `free_name` single lookup): the fs
  code has changed since the previous session. These need re-analysis against the current code.
* **VMA lookup cache** (`flurry/src/mm.rs` `find_hint`): the single-entry hint already handles
  sequential access; a direct-mapped cache would help alternating access between a few VMAs but
  adds complexity.
* **FD lookup cache** (`crystal/src/vfs.rs` `fd`): the `held` and `resolved` Vecs are typically
  tiny (per-syscall), so linear search is already fast. `fd_now` is O(1) array indexing.
* **`Machine::new` populate cost** (~37 µs): one-time cost of `vfs::populate` creating /proc,
  /sys, /dev entries. Not a hot path; could be cached as a template.

## Benchmark infrastructure

`bench/micro/` is a standalone crate (own `Cargo.toml`, `[workspace]` table to stay out of the
main workspace). It links against the real crates by path and times their public APIs. Add a
benchmark by adding a fn to `benches.rs` and registering it in `all()`.

Run: `cargo run --release --manifest-path bench/micro/Cargo.toml -- [filter]`

Note: clones of `Table`, `Map`, `Fs`, and `Machine` must be wrapped in
`unsafe { snowglob_flake::at_rest(|| ...) }` because `Clone` calls `may_copy()` which asserts
the machine is at rest.

## Files changed

| file | change |
|---|---|
| `crates/flurry/src/util.rs` | POC 1+2: Table/Map delta CoW + delta-aware enc/raw/iter |
| `crates/flurry/src/mm.rs` | POC 3: inline(always) on find, find_hint |
| `crates/crystal/src/vfs.rs` | POC 4: inline(always) on fd, fd_now, file |
| `bench/micro/` | new: benchmark crate (Cargo.toml, main.rs, benches.rs, README.md) |
| `docs/PERF_POCS.md` | this document |
