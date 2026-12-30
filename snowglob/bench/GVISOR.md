# The dogfood work in snowglob, gVisor and bare runc

One run, on 29 December 2026: the work of the CI job `dogfood` (build the workspace and its tests, then the four test shards at once)
in four places on one GitHub runner, in turns. It is incomplete: only the first round ran, gVisor's systrap side did not finish it,
and gVisor's KVM side and the checkpoint did not run. What is here is all there is; nothing is filled in.

## How

```sh
# from snowglob/ of a checkout; ENGINE is the snowglob program built from main, as for scripts/dogfood.sh
sh bench/gvisor-dogfood.sh ENGINE 3 150
```

[gvisor-dogfood.sh](gvisor-dogfood.sh) says what each place is. In short, all four start from the image that `scripts/dogfood.sh` builds
(same toolchain, crates already fetched, no network, empty target directory):

- **bare**: a Docker container of the image (runc), files on the runner's disk;
- **snowglob**: `scripts/dogfood.sh`, guest side: the build in a machine, then each shard in its own copy of the built machine;
- **gVisor systrap / KVM**: `runsc run` of the image's files, `--network=none --overlay2=root:memory`, all shards in the one sandbox.

| | |
|---|---|
| runner | GitHub `ubuntu-latest`: Ubuntu 26.04.1, kernel 7.0.0-1024-azure, 4 vCPUs (AMD EPYC 9V74), 16 GB, `/dev/kvm` present |
| snowglob | main at f2c7244 (before the change of #33, which made shard 3 faster) |
| gVisor | release-20261228.0, the published tarball checked by its SHA-512; gVisor's KVM platform worked on this runner |
| order | round 1: snowglob, bare, systrap, then KVM |
| run | [52602770305](https://github.com/aperiodic-io/snowglob/actions/runs/52602770305) |

## Round 1, seconds

| | build | shard 1 | shard 2 | shard 3 | shard 4 | shards, all at once | all of it |
|---|--:|--:|--:|--:|--:|--:|--:|
| bare (runc) | 198.9 | 82.4 | 148.9 | 91.8 | 95.0 | 148.9 | 349.0 |
| snowglob | 309.4 | 158.7 | 214.6 | 232.0 | 89.7 | 232.0 | 607.6 |
| gVisor systrap | 249.3 | 116.0 | 152.9 | **hung** | 137.0 | - | - |
| gVisor KVM | not run | | | | | | |

**One round is one sample**: each number is a single measurement, with no spread and no repeat. Every shard that finished exited 0. snowglob's four copies of the built machine took 0.01 s.

- **systrap, shard 3** started at 20:28 and was still running at 00:48, when the script's limit of 280 minutes ended the run. Shard 3 is the
  tests of `snowglob-flake` and `snowglob-mold`, among them one that punches tens of thousands of holes with `madvise`. Which test
  hung, the log does not say. The
  script had no limit per shard, which is how one hang took the rest of the run with it; it has one now (`SHARD_LIMIT`, 20 minutes,
  and it names the tests that were still running). A second run with it was stopped by hand 5 minutes into its first round, when CI's runners were needed; it will be run again.
- **Not run:** gVisor KVM, rounds 2 and 3, gVisor's checkpoint of the built sandbox and a restore of it: the run ended first.

## Reading

**snowglob was the slowest place here**: 607.6 s in all against 349.0 s for bare runc, 1.74x; the build 309.4 s against 198.9 s, 1.56x.
gVisor's systrap built in 249.3 s (1.25x) and ran three of the four shards faster than snowglob. One sample of each, before #33: enough to say which way it goes, not by how much.

Where the time goes, as far as it is known [our profiling, on a 4-core Xeon, not on this runner; [../docs/perf/holes.md](../docs/perf/holes.md)]:

- **Mapping and faults, not CPU.** Guest code runs natively; what costs is each change of the address space and each fault, which
  our kernel handles outside the program. A mapping command cost about 24 µs. A build is thousands of short processes (rustc, the
  linker, build scripts) that map, fault and exit, which is where the build's extra 56 % goes [inference]; on the 4-core Xeon,
  `cargo build -p snowglob-fs -p snowglob-storage --tests` took 28.0 s against 22.8 s bare, with 232,000 faults and 5.8 s of
  mapping.
- **Shard 3** (2.53x here) is mostly one test, `slab::bits::tests::trim_gives_back_only_what_is_free`: 0.70 s bare against 62.1 s
  in snowglob, with 1.67 million faults against about 230,000. Each hole a test punched took every page of the file from every process that mapped
  it, and they all faulted back. #33 makes a hole take only its own pages; locally that took shard 3 from 106.5 s to 80.7 s
  (median of 5). It was not in this run's engine.
- **Shard 4** (`snowglob-net` and `snowglob-crystal`'s library tests) did as well as bare, 89.7 against 95.0 s; why, not profiled.
- **Shard 1** (`snowglob-fs`, `glint`, `seal`, `base-sched`, `base-edge`) took 1.93x here; locally it was 29.7 s against 25.4 s bare,
  1.17x. The runner's gap is wider than the Xeon's, for this shard and the build; that is not understood yet.

Where gVisor wins, then: on this work, plain wall time, with no KVM needed for systrap. What snowglob had that the others didn't
use here: a copy of the whole built machine, with its memory, for each shard, in 0.01 s for four. gVisor can copy a sandbox too
(`runsc checkpoint` and `restore`); how long that takes for a built sandbox of this size is not measured here, because that step did
not run. Neither copy pays for itself in this job, whose shards could share one machine.
