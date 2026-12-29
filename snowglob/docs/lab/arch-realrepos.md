# Does the result hold on work it has never seen?

Held-out set: 14 agent sessions (12 open source projects with real past bug fixes, one data job, one scraping job), frozen on 2026-12-24 at 16:11:49 UTC (298c9cb), before the first run on mote. Code, sources and raw results: `mote/arch/realrepos`.

## Answer

**Not quite, and right answers are the weaker half.** Three alternating rounds on the state 7efc329, 2026-12-24, 18:49 to 22:00 UTC, 4 CPUs of an Intel Xeon 2.30 GHz VM without KVM. A session is right only if it was right in every round.

| | native | base | gVisor |
|---|---|---|---|
| right / all | 14 / 14 | **11 / 14** | **12 / 14** |
| crashes in 42 session runs each | 0 | 0 | 0 |
| time, mean over its right sessions | 1 | **1.42x** | **1.99x** |
| time, mean over all 14, which all finished | 1 | 1.41x | 1.97x |
| the same without the Java session | 1 | 1.44x | 2.00x |
| worst session (small Rust library) | 1 | 2.72x | 4.39x |
| wait per command, p50 / p90 / p99 | 0.006 / 3.6 / 24 s | 0.012 / 4.5 / 33 s | 0.032 / 6.6 / 53 s |

Times are without checkpoints, rewinds and branches; with them: base 1.42x, 1.41x, 1.43x, gVisor 1.99x, 1.97x, 2.00x. Medians of three rounds, geometric mean over sessions. Round by round over all 14: base 1.42, 1.42, 1.43; gVisor 2.00, 1.85, 1.99. Native against itself: up to 1.19x between rounds.

- The claim was "about 1.2x to 1.4x". On this set it is about 1.4x, between 1.06x and 2.72x by project.
- Faster than gVisor in all 14 sessions, but **one right session behind it**.
- Do not quote 1.41x alone: it holds the Java session, in which the base does less work (below).
- **This set is no longer unseen.** Faults it found have been fixed. Claims about unseen work can only come from the second set.

## The sessions that are not right

| session | who | what | state |
|---|---|---|---|
| TypeScript | base, round two of three | 1 of 3072 tests failed, one with 10 and 20 ms timers | probably the late timers below; that link is not shown |
| Go, second project | base and gVisor, always | the text of one "no network" message | a weakness of the set: such texts should not count. Counted against both all the same |
| | base, always | 3 more differences: tests that fail natively pass | probably because the base shows an `eth0` and the other boxes only a loopback. Not proven until native has one too |
| Java | base, always | the full test passes; natively 4 failures and 2 errors | the same |
| | gVisor, always | one error fewer than native | open |

**Late timers, a fault of the base.** A thread woken by a timer goes to the end of the one run queue and waits for a whole round of 2 ms slices. Typical delay (p50) of a 10 ms timer beside 40 computing processes: native 0.1 ms, gVisor 0.4 ms, base 21.9 ms; beside 20 half of that. With `woken.patch`: 1.4 ms at both, and the computing processes still share evenly. One run each. Reproducer `crowd.py`; the effect of the patch on speed and on the base's tests is not checked.

## The first round, as it was

2026-12-24, 16:18 to 17:56 UTC, one round, states f4b8d1e and 534c4d0, the first contact of the set with mote:

| | native | base f4b8d1e | base 534c4d0 | gVisor |
|---|---|---|---|---|
| right / all | 14 / 14 | **9 / 14** | 8 / 14 | 12 / 14 |
| mean over its right sessions | 1 | 1.38x | 1.37x | 1.96x |
| mean over all that finished | 1 | 1.48x (12) | | 1.94x (14) |

What it found: memory beyond the box's limit of 4 GB (9 GB and more of the host, two sessions killed); missing calls for extended attributes on amd64 (Python, data); missing questions about network interfaces (Go, Java). All are fixed in 7efc329. So 11 of 14 is the result after repairs, 9 of 14 the one on unseen work. From round two on every command writes both outputs into one pipe on all systems; before that only the base had two.

## Where the time is lost

260 s of 813 s in one round, by kind of command:

| | native s | base s | lost | share of the loss |
|---|---|---|---|---|
| tests | 565 | 743 | 178 | 68% |
| builds | 155 | 211 | 56 | 22% |
| own scripts | 84 | 106 | 21 | 8% |
| git, search, list, read, edit | 7.9 | 12.6 | 4.7 | 2% |

1. **Test runs with many processes and threads**, 1.3x. The largest single one is the full TypeScript test run, 31 s or 12%, 2.0x.
2. **Compilers and the tools around them**, 1.4x: configure and make 1.7x, `cargo doc` 2.0x, a small `cargo test` 3.1x.
3. **Scripts**, 1.25x.

This says where, not why. For Java the reason was counted (state b0a1f1b, one run): 37 of 38 million stops were output of a single byte. For the small Rust library the count is still to come.

**gVisor**: 63 of its 710 s lost in round one come from one small script with many short local HTTP connections (113x). That is one special case; its cause has not been looked at.

## Which weights of `real` and `tools` were wrong

Share of native time, without state calls (`real`: benchmark session, state e241bbe):

| | `real` | held-out |
|---|---|---|
| tests | 75% | 70% |
| builds | 0% | 19% |
| search | 21% | 0.1% |
| scripts | 3% | 10% |
| git, list | 1% | 1% |

- `real` has no builds and no Rust, C or JVM work. Here builds are a fifth of the time and of the loss.
- `real` has far too much search. Agents search often, but on a warm project it takes milliseconds.
- `real`'s 1.09x with state calls comes from slow native copies (53 s of checkpoints, rewinds and branches). Here state calls hardly change the mean. Their share is our own choice in both sets, so quote results without them first.
- `real` without state calls is 1.25x, `tools` 1.64x to 1.72x. The held-out 1.42x lies between.

## Largest remaining risk

**Right answers, not speed.** Each new state and each kind of project has brought differences so far: five sessions at first contact, a new one in round two. One of 42 base runs failed by chance, so three rounds cannot tell how often rare faults occur.

## Limits

- Projects were drawn by lot under published rules, but images over a size limit were left out: large projects are missing.
- More git and tests and fewer edits than in the published agent runs the command numbers come from.
- The base ran as in the prototype, native and gVisor as root; gVisor with systrap, no KVM.
- The run stopped at a two-hour limit in round two and went on about a minute later: the C compression project of that round has gVisor before and the other two after the break. No finished result was lost or repeated.
- Still to come: native and gVisor with an `eth0`; Java on native's state; the count for the Rust library; the second set.
