# Holes in shared files, 2026-12-29

**A hole punched into a shared file took every page of the file from every process that mapped it**, and each one asked for its
pages again. The job `dogfood` (snowglob's tests in a snowglob machine) showed it: its shard with `snowglob-flake` took about twice
as long as on the host. Measured on main 4e64370, before and after this change.

Intel(R) Xeon(R) Processor @ 2.10GHz (model 207), 4 cores, Linux 6.18.44; nothing else ran. The machine is `pk run ROOT 4` (release,
feature `hostile`, so `IM_CALLS=1` counts the calls); ROOT is the image of `scripts/dogfood.sh` with the test programs built in it.
Bare is the same image in Docker, with 4 CPUs.

## The profile, before

`cargo test -p snowglob-flake -p snowglob-mold` alone: 17.9 s bare, 93 to 105 s in the machine. The system calls cost about 1 s in our
kernel; the rest is page faults. For the whole run: 3.0 million faults, 6.2 million commands that map pages into the confined
processes, 60 s in them (`map_us`), 7.8 s in the faults themselves (`fault_us`), 20.7 s under the kernel lock (`hold_us`).

Nearly all of it is one test, `slab::bits::tests::trim_gives_back_only_what_is_free`: 0.70 s bare, 62.1 s in the machine. The 26 other
unit tests of flake together took 1.5 times as long as bare. Its slab is a shared mapping of a memfd of 4 GiB. Four threads write cells
while a fifth gives free ones back with `madvise(MADV_REMOVE)`. That made 43,000 holes and 1.67 million faults, against about 230,000
on the host (`getrusage`).

`Fs::punch_hole` told whoever maps the file "any page of it" (`note_moved(ino, u64::MAX)`), and `catch_up` (flurry, follow.rs) then
unmapped the whole mapping in every address space. Now the moved pages are listed as runs: a page number and a length in one entry
(`fs::moved_pages`). A hole with more than 64 runs still counts as any page. `truncate` stays as it was: past the new end even a hole
that was mapped as zeroes is wrong.

## Before and after, 5 rounds in turn

| what | side | s, each round | min | p50 | max | faults, p50 | map, s, p50 |
|---|---|---|--:|--:|--:|--:|--:|
| the test above | before | 72.3 70.3 62.4 70.9 69.3 | 62.4 | 70.3 | 72.3 | 1,667,972 | 53.1 |
| the test above | after | 46.6 38.6 39.1 44.0 42.1 | 38.6 | 42.1 | 46.6 | 1,264,217 | 29.5 |
| flake and mold | before | 106.5 100.6 109.4 113.4 104.6 | 100.6 | 106.5 | 113.4 | 3,033,607 | 60.7 |
| flake and mold | after | 81.6 78.2 80.7 80.6 85.4 | 78.2 | 80.7 | 85.4 | 2,584,958 | 40.1 |

All 15 test programs passed in every round. The commands that map pages went down from 4.85 million to 1.29 million for the test
above, and the pages mapped from 5.2 million to 1.26 million.

## What is left

Still 1.26 million faults for that test, one page each, and each command that maps a page costs about 24 us. Bare is still 4.5 times
faster on this shard: the price of a fault is the next thing to measure. Other shards, alone on 4 CPUs: `fs`, `glint`, `seal`,
`base-sched`, `base-edge` 25.4 s bare against 29.7 s; a clean `cargo build -p snowglob-fs -p snowglob-storage --tests` 22.8 s
against 28.0 s (232,000 faults, 5.8 s of mapping). Not measured here: the whole job `dogfood` on the runners, where the shards run at
the same time.
