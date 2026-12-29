# fs: data-structure experiments

Reproduce: `cargo run --release -p mote-fs --example poc` (structures) and
`cargo run --release -p mote-fs --example bench -- /usr/lib` (the finished crate).
Taken on the shared 4-vCPU sandbox while other builds ran, so differences under about 20% mean
nothing. Structure numbers are the best of 5 runs except the session columns, which are one timed
run of 1000 sessions per thread.

## Inode table
"After snapshot" is clone + first update. A session is clone, update 50 inodes, drop; x4 runs one
per thread from one shared table. Inodes are 192-byte values in an `Arc`.

| variant | n | get ns | clone ns | update ns | after snapshot ns | session x1 us | session x4 us | verdict |
|---|---|---|---|---|---|---|---|---|
| own radix, fan-out 16 | 2k | 3.1 | 15 | 41 | 749 | 25 | 59 | **kept** for the delta |
| own radix, fan-out 32 | 2k | 3.2 | 16 | 43 | 1177 | 29 | 65 | no gain in get, slower snapshots |
| own radix, fan-out 64 | 2k | 2.1 | 15 | 32 | 1531 | 43 | 82 | copies too much after a snapshot |
| imbl HashMap | 2k | 27 | 15 | 54 | 1438 | 37 | 70 | dropped |
| imbl OrdMap | 2k | 69 | 15 | 90 | 826 | 30 | 58 | dropped: slow get |
| imbl Vector | 2k | 13 | 78 | 51 | 1870 | 39 | 98 | dropped: slow clone |
| flat base + radix 16 | 2k | 0.7 | 16 | 47 | 771 | 25 | 52 | **kept** |
| own radix, fan-out 16 | 100k | 18 | 15 | 78 | 1298 | 64 | 95 | |
| own radix, fan-out 32 | 100k | 24 | 19 | 62 | 1947 | 74 | 121 | |
| own radix, fan-out 64 | 100k | 10 | 16 | 48 | 2626 | 90 | 134 | |
| imbl HashMap | 100k | 101 | 15 | 175 | 2456 | 103 | 143 | |
| imbl OrdMap | 100k | 164 | 15 | 252 | 1438 | 76 | 110 | |
| imbl Vector | 100k | 67 | 78 | 154 | 4138 | 117 | 174 | |
| flat base + radix 16 | 100k | 3.6 | 15 | 85 | 1335 | 58 | 95 | **kept** |

The flat base wins on reads (3-5x). On sessions it is level with the plain radix: the x4 column does
not show a refcount-contention benefit, which was the original reason for the split.

## Directory

"Change after snapshot" is the mean of one remove and one insert, each on a freshly cloned directory.

| variant | n | lookup ns | insert ns | change after snapshot ns | iterate ns/entry | verdict |
|---|---|---|---|---|---|---|
| hash trie, flat leaves of 64 | 12 | 41 | 73 | 209 | 3.0 | **kept** |
| imbl OrdMap by name | 12 | 14 | 60 | 271 | 3.7 | |
| imbl HashMap by name | 12 | 18 | 76 | 343 | 5.8 | |
| sorted `Arc<Vec>` | 12 | 29 | 88 | 297 | 0.2 | |
| hash trie, flat leaves of 64 | 200 | 50 | 104 | 520 | 3.2 | **kept** |
| imbl OrdMap by name | 200 | 34 | 114 | 806 | 3.9 | |
| imbl HashMap by name | 200 | 22 | 135 | 909 | 4.6 | |
| sorted `Arc<Vec>` | 200 | 68 | 166 | 2932 | 0.2 | |
| hash trie, flat leaves of 64 | 1000 | 59 | 154 | 754 | 5.2 | **kept** |
| imbl OrdMap by name | 1000 | 88 | 149 | 1105 | 3.5 | |
| imbl HashMap by name | 1000 | 34 | 177 | 1398 | 7.1 | fastest lookup, needs a second index for cookies |
| sorted `Arc<Vec>` | 1000 | 100 | 223 | 14784 | 0.3 | dropped: O(n) after a snapshot |
| hash trie, flat leaves of 64 | 50k | 136 | 227 | 1128 | 13 | **kept** |
| imbl OrdMap by name | 50k | 175 | 223 | 1919 | 6.9 | |
| imbl HashMap by name | 50k | 71 | 244 | 2285 | 18 | |

The trie is not the fastest at lookup. It was kept because the hash doubles as the readdir cookie:
one structure gives lookup, stable cookies and deterministic order, and it copies least after a
snapshot. About 17 ns of each lookup is SipHash-1-3, paid so that a guest cannot build collisions.

| leaf size | lookup, n=1000 | insert, n=1000 | change after snapshot, n=50k | verdict |
|---|---|---|---|---|
| 16 | 55 | 159 | 1186 | |
| 32 | 55 | 167 | 1660 | |
| 64 | 59 | 154 | 1128 | **kept**; the choice is within noise |
| 128 | 63 | 111 | 1608 | |

## Other choices

| idea | number | verdict |
|---|---|---|
| open references inside the inode | not measured | rejected by design: each open would copy a template inode |
| references in their own radix, entry removed at zero | 1087 ns, then 247 ns after the change below (open + close, loaded machine) | replaced |
| same, zero kept until the inode dies | 92 ns (quieter run, batched timer) | **kept** |
| identical pages stored once at freeze | 55 692 page references became 49 528 frames on 1000 synthetic 16 KB files + 210 MB of /usr/lib; about 2 400 of the pages saved are from /usr/lib (under 5%) | **kept**, a modest gain |
| zero pages become holes at freeze | 45 pages on the same tree | **kept**, small |
| whole-image checksum (per 1 MB chunk, before parsing) | included in decode below | **kept** |

## Finished crate
4 853 inodes, 228 MB, 201 MB image, load average about 15 on 4 vCPUs. Best of many 200-op batches.

| operation | time |
|---|---|
| clone + drop | 16 ns |
| stat | 3 ns |
| resolve `/pgdata/16999` (1000-entry directory) | 107 ns |
| resolve + stat, 3150 real paths in random order | 240 ns |
| read_at 8K | 124 ns |
| write_at 8K, page already owned | 298 ns |
| clone, then write_at 8K | 1.8 us |
| page_mut, page already owned | 151 ns |
| create + unlink in a 1000-entry directory | 1.1 us |
| session: clone, create, write 1K, drop | 3.1 us |
| changes_since, 52 inodes changed | 23 us |
| encode_pages, same delta (100 pages, 1663 bytes) | 31 us |
| freeze | 66 ms |
| encode | 191 ms |
| decode from tmpfs file | 180 ms |

## What the host comparison taught
`tests/host.rs` runs random operations on `Fs` and on tmpfs (Linux 6.18). Behaviour it corrected:
`O_CREAT|O_EXCL` on "../" is EEXIST but on "x/" is EISDIR, even for an over-long name; the
protected-hardlink check comes before the directory permission check; "/" as a last component needs no
search permission; chown(-1, -1) needs ownership if it would drop setuid; everything in a removed
directory is ENOENT, before ENAMETOOLONG. `tests/props.rs` found that filling a hole in the page that
holds the end of file must move `epoch`.
