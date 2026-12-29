# One server that works for a long time

The question: does a mote server that has been busy for hours still answer right and fast, and does it give back what it took?
The harness is in [bench/soak](../../bench/soak); this page says what it does, what it found, and what nobody has tested yet.
All numbers are from one host with 4 CPUs and 16 GB, native engine, durability `delta`. Server and harness share CPUs 0 to 2,
so the latencies are those of a crowded host and no measure of mote's speed. Other work ran on the host at times.

## What runs

One server, over its real HTTP API, started with an empty environment:

* **agents** that edit, build and test two small open source projects (Python and Go), with checkpoints, undo, branches, copies;
* **test suites** on copies of a prepared shop with Postgres and Redis: purchases, SQL, a changed schema, a broken database;
* **short commands**, and machines that are **deleted in the middle of work**;
* **24 machines that wait**, from 15 s to most of the run, and then have to know their memory, connections and timers;
* **clients that misbehave**, in nine ways: they vanish, send half a request, never read.

Every answer is compared with a known one. A list of what must exist is compared with what the server lists, both ways: machines
nobody owns, and machines that are gone. Every so often all rounds end and delete their machines (a *quiet moment*): what is
left then is compared from the second quiet moment to the last. At the end everything is deleted, and the server restarted.

The known answers of the two projects come from runs inside mote, not from Linux: they prove that nothing changes over time and
between copies, not that the first answer was right.

## Is the measuring any good?

Each fault was planted, and has to be found:

| Planted | Found |
|---|---|
| a file of a machine changed behind its worker's back (`--plant wrong`) | yes, two failures in a run of 90 s |
| machines that nobody owns (`--plant machine`) | yes, 7 of 7 |
| answered state taken back at a restart (`--plant answer`) | yes |
| 256 KiB lost with every 20th command (`leak.patch`) | yes, by both rules for memory, in 10 minutes |

Two of these controls were worthless at first, and only failing to find the fault showed it. `--plant answer` changed something
that was hardly ever looked at. The compiler removed the planted leak, because nobody read the memory: 1,000 commands took 5 to
8 MiB with it and without. Now it is 5 to 20, as calculated.

**What the memory rule can't see.** Freed memory goes back in steps, over minutes. Without a leak the server's own memory differs
by up to 90 MiB between quiet moments, and stands 90 to 170 MiB above the start after everything was deleted. The limits (60 MiB of
growth between quiet moments, 180 above the start) were set from those runs, before the 1-hour stage. They are wider than the first
ones (12 and 60), as is that for guest memory (64 MiB instead of 24): with the first limits the 1-hour stage would not pass. A leak below about 60 MiB in
a run is not noticed; over an hour that is roughly 0.6 KiB per command.

## Found and fixed

1. **A plain stop lost state.** With the default store and `delta`, a server that was stopped in order (SIGTERM) saved only
   machines with a log record newer than their checkpoint. What a service did for its clients, or a timer, writes none: up to
   30 s of it, 300 s in a nearly idle machine, was gone after the next start (`Files::finish` in `crates/server/src/keep.rs`). The
   tree store was right. Test: `a_stop_in_order_keeps_everything_delta`.
2. **A client that left interrupted somebody else's command.** The server finds out about 20 s late that the client of a stream
   has stopped reading. It then interrupted whatever ran in that machine, by then another client's command: code 130, no output.
   Test: `a_client_that_leaves_ends_only_its_own_command`.
3. **Memory never went back.** Output for a client that does not read waits in small pieces, and the C library keeps them after
   they are freed: 459 MiB after 32 such clients, with everything deleted. Now it is given back once a minute: 26 MiB. The call
   took 12 to 16 ms for 192 MiB. Test: `freed_memory_goes_back_to_the_host`.

The fixes aren't on the main branch yet: nobody but their author has attacked them. They are [patches](../../bench/soak/fixes)
for `git am` on `13b81c7`.

## Seen and left

* After a command ran into its time limit, its processes can still be visible to the next command for a moment on a busy host
  (11 of 180 tries under load, 0 of 180 without; gone within 0.2 s). The harness counts it and goes on.
* Descriptors stay at the most the server ever needed: one for each confined process, until its place is used again. Bounded, by
  design.
* `undo` takes back the last command of the machine, whoever gave it. Two clients of one machine have to know that.
* Freed guest memory is not all given back. `trim` (`crates/mem/src/bits.rs`) returns only ranges of 64 pages that are wholly free
  and keeps 64 MiB ready. In the hour the memory held beyond the pages in use went from 230 to 308 MiB at quiet moments, most
  of it early. After the runs with kills 101 to 122 MiB of it stayed with every machine deleted, against 69 without kills. The pages in
  use were back at the start (605.9 MiB) each time, so none is lost. That scattered pages are the cause is our reading of the
  code, not measured. A run of 6 hours has to show whether it levels off.

## Results

**One hour, no faults: clean.** Commit `7df1202`, which is `9fde091` with the three fixes above. 214,642 requests, 97,375 commands,
13,274 machines made, 17,132 copies, 104 wake-ups of waiting machines: no wrong answer, no machine lost, none left over.

| MiB, or pieces | start | quiet moments, about every 9 minutes | all deleted | restarted |
|---|---|---|---|---|
| the server's own memory (RssAnon) | 43 | 282, 206, 233, 234, 246, 238, 233 | 192 | 22 |
| guest memory (memfd) | 615 | 1297, 1333, 1360, 1374, 1403, 1379, 1388 | 675 | 606 |
| of it in use | 606 | 1067, 1070, 1077, 1081, 1084, 1078, 1081 | 606 | 606 |
| page tables of the server | | 4.2 to 4.5 | 4.3 | 1.8 |
| descriptors | 39 | 357, 332, 324, 325, 357, 370, 320 | 246 | 40 |
| processes | 10 | 32, 20, 16, 16, 32, 38, 14 | 10 | 11 |
| store without images | 624 | 989, 983, 983, 999, 1006, 989, 990 | 624 | 640 |

Under load at most 698 MiB of its own memory, 140 processes, 614 descriptors, 12 MiB of page tables in all confined processes.
The host always had 13 GB available.

| Under full load, ms | first third, p50 | last third, p50 | p99, median of the minutes | worst minute's p99 |
|---|---|---|---|---|
| a small command | 13.9 | 15.6 | 88 | 353 |
| make a machine, one command, delete | 24.9 | 30.3 | 88 | 230 |
| a program of the host, to compare | 1.23 | 1.44 | | |

mote got 12% and 22% slower from the first third to the last, the host's own program 17%: no creeping that this can tell from noise.

**With kills, 6 minutes** (2 crashes, 3 stops in order): no wrong answer in 15,750 requests, 64 machines checked after a restart. It
counts as *not clean* because of the 122 MiB above (limit 80). The same before fix 1 had one wrong answer in 18,782 requests, which
led to that fix.

**Before these:** 10 minutes on the older base `1f9856a` with fixes 2 and 3: no wrong answer in 24,679 requests, not clean by the first memory
limits. A first try at the hour was stopped after half of it with one failure, which was the harness': `pg_dump` writes a random key
into its output, and one that ended in "sh" was counted as a row.

## Not tested

* **6 hours**, and anything that shows only then.
* **Too few descriptors** (`--files`) and **a full store** (`--store tree --store-mib`): the harness has both, neither was run.
* The `tree` store and `replay` durability under this load; the JIT engine; ARM; several tenants; the outbound network; a crash of
  the host rather than of the server.
* The known answers of the two projects against a native Linux run.
* Fix 2 where the command of the client that left is still waiting in the queue: written, no test.
* The limits on mapped memory, beyond their own tests: no load here comes near them.
* Fix 3's effect on the latency of others in the moment it runs, on a server with much more freed memory.

## To run it

```
cargo build --release -p mote-server --no-default-features --features native --bins
python3 -I bench/soak/setup.py INPUTS
python3 bench/soak/soak.py --mote target/release/mote --inputs INPUTS --data DATA --out OUT --minutes 60 --floor 8
```

`--kill 45` kills or stops the server about every 45 s, `--files 1024` gives it few descriptors, `--store tree --store-mib 2048`
a store that gets full. It stops by itself below 5 GB of free memory or disk (`--keep-memory`, `--keep-disk`).
