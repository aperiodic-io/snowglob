# Faster checks after the modularization

27 December 2026. Once the crates are on main (ea167136), making tests and verification faster comes first; the open faults of [security-layers.md](security-layers.md) part A come after it, except a fault that lets a guest reach the host or another tenant or loses acknowledged data.

**What stays as it is:** the nightly full run on the newest main, planted controls for every wall and race, an attack by somebody else on what a guest can touch, and Linux as the reference. Nothing here makes a check weaker; it runs a check where it can find something, and only once for the same tree.

## Where the time goes today

Measured on 27 December 2026, on the integration machine. One run of each; these are starting points, not a benchmark.

| Step | Time | Source |
|---|---|---|
| `check.sh full` on the modular landing (ea167136) | 1587 s | the queue's join message |
| `check.sh full` on the Landlock landing (2df64cb0) | 1475 s | the queue's join message |
| `tests/native/test.sh` without `quick` | about 25 min | AGENTS.md |
| A typical change from push to main, with review and waiting | about 90 min of checks, plus waiting for clearance lines | today's landings |

Not measured yet, and the first step of item 2: the time per crate of `cargo test`, the share of the build in each step, and how often a run is repeated only because its lines were missing or a timing test failed. **Target:** a change that touches one crate outside the walls is on main 10 to 20 minutes after its review. A change to a wall takes longer: its attack review stays.

## Steps, in order, one pull request each

0. **A dry run of the queue** (`queue.py lines HASH`): it lists every clearance line a landing needs (all high commits and merges below it, with their domains) before anything is built. On 27 December the modular landing came back twice for lines alone: `domain=modular` matches no file, and then 71 commits had none. Done (28 December): `queue.py lines HASH...` prints, for the change and each commit below it, every high domain with its line (`have`) or why there is none (`need`: missing, taken back, cleared with a main that main has gone past, stale since main changed the domain), every line whose `domain=` the commit doesn't touch (`stray`), and the lines to write; exit 1 if one is missing. It runs no step.
1. **Tests that don't depend on time.** `epolls*`, `bombs`, `fair.rs other_orders_are_late_or_unfair` and the timer tests fail under load (KNOWN_ISSUES: "Tests with time limits of their own", "Two tests of hostile programs"). They count work or run on a logical clock instead. Then CI's `test` and `hostile` gate again, and a landing doesn't rerun them.
2. **Run what a change can break.** `cargo test` for the changed crates and those that depend on them (`cargo metadata`); the hostile parts by crate (PR 107's table of parts); the real images only for changes to `server`, `oci`, `engine` or `linux`. Each selection has a control: a planted fault in a crate that the selection must pick up.
3. **Proofs by content.** A proof whose inputs (the proven files, the specification, the tool's version) haven't changed isn't run again: Kani first (PR 107), then Verus, TLC and `heart.py`. Small crates such as `wire` are proven on every change, not only at night.
4. **Several machines, one build.** One shared build per run, hostile programs and real images split over machines, `MOTE_REAL_DATA` as a shared cache. The landing reuses results for an identical tree (decision of 17:05 UTC).
5. **Instruction counts for speed.** `counts.yml` runs on every pull request (done; limits set after a few runs); the timed `perf-gate.sh` runs at night and before a release.
6. **Reviews by domain.** A change is reviewed in the domains of `risk.txt` that it touches; a move (`moves.py` exits 0) needs none. Done (28 December) for the commits below a change: the queue asks main's `moves.py` about each one without a line of its own, and one that only moves needs none; the change itself still needs its lines, and its reviewer looks at the places that `moves.py` lists (AGENTS.md, "For now"). `queue.py lines` names them as `moved`.
7. **Every commit builds alone**, so that a bisect can find the commit that broke something. On 27 December some commits of `wire` and `cde2c1a9` didn't. Done (28 December): the queue runs `cargo check --workspace --all-targets` on each commit below the change's last one that changes what is built. Measured once on the integration's history: 4 commits of 3d532cda in 61 s from nothing (53 s for the first), the 25 of f9f3c543 in 77 s after that.

**Steps 2 and 3, as they are now (28 December 2026).**
* *What runs in a landing and in CI's job `test`:* the tests and controls of the crates that the change touches and of all that depend on them (`scripts/affected.py`; `check.sh --crates`). Everything is still built. A change to the tests of a crate runs that crate alone. A file outside of the crates belongs to those that `scripts/affected.txt` names; a file that nobody named, a `Cargo.toml` or a file shared by crates runs all. The queue takes the table of main, CI its program, too.
* *What no longer runs there:* the tests of the other crates. The join's message names those that ran. `check.sh full` without `--crates` still runs all, at night and before a release.
* *Real images:* a landing runs them for changes to `server`, `oci`, `engine` or `linux` if `MOTE_REAL_DATA` is set. **What this leaves open:** a change to `mem`, `fs`, `storage`, `walls`, `wire`, `net` ... can break them, too, and is then noticed only at night.
* *Proofs:* an unchanged one isn't run again, for Kani, Verus and TLC. `mote-wire` and `mote-net` are proven in each landing (step `small`), also with `--without proofs=night`. CI proves nothing, as before: its runners have no provers.
* *Time* (28 December 2026, 4 CPUs, cd9b5dc8, `scripts/landing-time.py`, alternating; without real images, licences and the nightly proofs): a change to `template` 147 and 179 s, one to `net` 790 s (758 to 800, 3 rounds), all crates, as before, 1,042 s (1,036 to 1,141, 3 rounds). **Fewer than the 5 rounds that we ask for:** the measurement was cut off after 2 hours, and one round of `net` didn't count, because a test failed. `net` gains little, since `server` depends on it and has the long tests. Heart, its planted faults and the model: 457 s run anew (413 to 489), 3 s if nothing changed (5 rounds each).

Each step says, in its pull request, the time before and after on the same machine, and what it no longer runs where.

## Steps 4 and 5, 28 December 2026 (pull request 117)

**Where the build's time goes.** On a machine like the integration machine (4 CPUs, 15 GB), with nothing else running, one run each: `check.sh full --only tests,controls,release` took 987 s from a cold target and 701 s warm with nothing changed (tests 777 and 577 s, controls 205 and 119 s). So building is 286 s, 29% of these steps, from cold, and nearly nothing warm. The queue keeps its tree warm between landings. In CI the last full run on main had lint 57 s, test 21 min and hostile 30 min, of which 50 s was the hostile build. **A shared build cache (sccache) is therefore left out:** it would save at most about 5 minutes on a cold machine, and nothing across machines, which share no disk.

**Done:**

* `MOTE_REAL_DATA/blobs` gets what each test downloads (`real.rs`), so that copying that folder alone seeds another machine. Not measured: what that machine saves.
* `counts.yml` gates (step 5). 5 rounds; `count.py`'s verdict now holds only if the noise can't have made it (`judge`, tested by `count.py rule-test` in the step `tools`). Five runs by hand on the runners, 5 rounds each: with the same program on both sides new/old was 0.997 to 1.0014 and rounds lay at most 1.4% apart (pipe); the control was 2.9% to 40% worse. With the old rule pipe came out unclear in 2 of 4 runs with the same program, and in the control. On the commit that gates (86801431), a run with the control failed the job, WORSE in all four cases, and one with the same program passed, "same" in all four. A run takes 4 to 8 minutes, mostly the build.
* The timed `perf-gate.sh` runs only as the last step of `check.sh full`, which the night and a release run. The queue's steps (`FULL` in `queue.py`) and CI leave it out, so nothing had to change. Its case `git` was WRONG on both sides on the night of 28 December, because `xcc` had no git: `roots.sh` gives it git now.

* `queue.py` remembers what passed by tree: a step of `check.sh` that printed `ok` on a join isn't run again on a join of the same tree (`git rev-parse JOIN^{tree}`) with the same compiler (`rustc -V`), and the join's message says "Reused: ...". `queue.py check HASH... --steps A,B` makes the same join on another machine and runs those steps there; `land --results FILE` takes its records in. So the real images and controls can run on one machine while another lands. Tested in `queue-test.py`, with a control for each part of the key (tree, compiler, the other machine's file). Not measured on a real landing; not yet tried with two real machines.
