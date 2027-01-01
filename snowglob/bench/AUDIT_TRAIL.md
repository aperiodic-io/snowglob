# Copy-on-write audit-trail storage prototype

What continuous snapshots of an agent's workspace cost, measured with snowglob's copy-on-write filesystem and incremental storage codec. The prototype is [crates/storage/examples/audit_trail.rs](../crates/storage/examples/audit_trail.rs).

**Scope:** one Linux workspace's files. This is not a whole-computer measurement: RAM, running processes, and kernel objects are excluded.

## Run it

From `snowglob/`, with Python 3, Git, a C compiler, and make:

```sh
cargo run --release -p snowglob-storage --example audit_trail -- \
  --out target/audit-trail --cycles 4 --interval-ms 1000 --resample-ms 10000
```

The output directory must be new. It holds the workload, both encoded images, per-snapshot CSV data, command timings, and `results.md`.

Each cycle runs 15 real commands: reads and searches, Python edits, repeated `unittest` runs, Git diffs and commits, C clean/build/test steps, report and data analysis, log append/search, and cleanup. Four cycles make 60 commands at one-second targets. Two sequential runs took 60.002 s each; 53 of the 60 post-initial snapshots changed. The final workspace was 552,960 bytes.

The importer preserves inode replacements and changed 4 KiB chunks. Access times are normalized to modification times and change times are fixed so that observation and timestamp noise do not inflate the measurements.

## Measured storage

Both runs started with the same 259,943-byte (0.248 MiB) encoded base image. Diff figures exclude that base; total figures include it. The images contain full 4 KiB page payloads, 8-byte page IDs, filesystem metadata, and 8-byte record headers. There is no compression, encryption, WAL marking, or retention garbage collection.

| run | raw diff bytes | raw diff MiB | 10 s diff bytes | 10 s diff MiB | saving | raw total MiB | 10 s total MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | 722,779 | 0.689 | 560,854 | 0.535 | 22.40% | 0.937 | 0.783 |
| 2 | 726,898 | 0.693 | 560,860 | 0.535 | 22.84% | 0.941 | 0.783 |

| retention | snapshots | fresh 4 KiB pages, run 1 / 2 | mean diff | max diff |
|---|---:|---:|---:|---:|
| every second | 61 including base | 172 / 173 | 11.8 KiB | 57.3 KiB |
| 10-second resampling | 7 including base and final state | 134 / 134 | 91.3 KiB | 110.6 KiB |

Resampling selects the first snapshot at least 10 seconds after the previous retained one, plus the final state. Each retained diff is encoded against the previous retained snapshot.

The main contributors in run 1 were the two Git-commit steps (about 0.36 MB of the 0.72 MB raw diff), log append/search (about 0.10 MB), and C build/rebuild steps (about 0.15 MB). Snapshots with no fresh page payload cost 52 to 196 bytes of metadata. A small source edit commonly cost one 4 KiB page plus metadata.

Every retained snapshot was decoded and fingerprint-checked while writing. The final state was decoded again from each image on disk. The example's two unit tests cover resampling endpoints and page-chunk selection.

## What to expect

* **Unchanged data is nearly free.** A retained history pays for newly written pages and changed metadata, not the workspace size again.
* **The granularity is 4 KiB.** A one-byte edit can cost a full page. Repeatedly rewritten binaries, package installations, database files, and logs can dominate source edits.
* **Resampling saves much less than the snapshot-count reduction suggests.** Here it reduced 61 snapshots to 7 but saved only 22–23% of diff bytes. Each retained diff covers more changes, and page payload was about 97% of the raw diff.
* **A simple planning formula** is `base + sum over retained intervals of (new 4 KiB pages × (4096 + 8) + changed metadata + record headers)`. Actual products also need indexing, replication, compression, encryption, and retention policy.

If this exact busy command mix continued, the two-run average extrapolates to:

| retention | diff MiB/hour | diff GiB/day |
|---|---:|---:|
| every second | 41.5 | 0.97 |
| 10-second resampling | 32.1 | 0.75 |

That is a scaling illustration, **not an average-agent forecast**. This workload issues one command per second and is write-heavy. The [agent workload review](agent/WORKLOAD.md) reports a median 4.9 s between calls and files changing in 28% of calls; pauses and read-only work lower the rate, while large builds and data workloads raise it.

## Limits

* Commands run natively at command boundaries. A path-based importer reconciles their final files into snowglob's COW filesystem; this is not a kernel-level live capture.
* It measures retained state differences, not every write. Intermediate states within one command and rewrites that leave identical bytes can be collapsed, so a write-amplification measurement would be higher.
* Whole-machine snapshots need a separate measurement including memory and process state. No whole-computer storage claim is made here.
