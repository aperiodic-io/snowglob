# Performance budgets

Speed is the product. Every number must come from a release build, on real work, with contents
checked afterwards. Report p50, p99 and the minimum; a median alone hides stalls.

| path | budget | why |
|---|---|---|
| boot: request dispatched to first guest instruction | p50 <= 5 us, p99 <= 20 us | 50x under the 261 us target |
| branch / undo / checkpoint in memory | <= 1 us | a value clone |
| TLB miss fill, page present | <= 50 ns | decides cold-start time |
| first write to a shared page | <= 200 ns | a 4 KiB copy; nothing else should show |
| guest syscall, trivial (`getppid`) | <= 50 ns | host syscall costs ~100 ns here |
| guest context switch (pipe ping-pong) | <= 300 ns | Postgres client/backend/WAL-writer hops |
| Python `print("hi")` through HTTP on loopback | p50 <= 500 us | Burst reports 3.34 ms end to end |
| Postgres: asleep to `SELECT 1` answered | p50 <= 1 ms | the headline |
| Postgres: awake `SELECT 1` round trip | <= 100 us | |
| commit, durable | one `fdatasync` (~100 us here), group committed | |
| idle machine | <= 16 KiB beyond its dirtied pages | density |

These are targets, not results. Results go in `docs/lab/` and are summarised in the README.

## Rules
1. Profile before optimising, and keep the profile with the result.
2. Never trade away isolation, durability or a check of foreign input for speed. Report the cost instead.
3. No host page faults, locks, or allocation on the boot path after warm-up.
4. The 4 cores are shared while crates are being built, so mark such timings "noisy". Final numbers
   are taken with nothing else running.
