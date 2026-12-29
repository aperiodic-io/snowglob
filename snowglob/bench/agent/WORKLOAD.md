# What agents really do in a sandbox, and the benchmark made from it

**The benchmark that keeps us honest.** No architecture is chosen, and no speed is claimed for agents, without it.

## What is known

Sources: [AgentCgroup](https://arxiv.org/html/2602.09345) (a coding agent on 144 SWE-rebench tasks, the only one that measures inside the sandbox),
[TraceLab](https://arxiv.org/html/2606.30560v1) (4,265 real sessions of 43 developers), [FreeInference](https://arxiv.org/html/2612.11778v1) (12,002 real sessions),
[SWE-chat](https://arxiv.org/html/2604.20779v1) (6,000 real sessions), [Crab](https://arxiv.org/html/2604.28138v1) and [DeltaBox](https://arxiv.org/html/2605.22781)
(checkpoints for agents). Items marked * come from automatically summarised parts of a paper: check before quoting them.

| Question | Finding |
|---|---|
| Calls per session | median 25 (TraceLab) or 36 (FreeInference); p90 176, p99 1,438 |
| Which calls, by count* | read 20%, edit and write 22%, git 12%, grep and glob 12%, build 8%, `ls`/`cd`/`find` 7% (SWE-chat) |
| Which commands, by time | **running tests 45 to 73%** of shell time, Python snippets up to 27%, package installation about 10% (AgentCgroup) |
| How long a call takes | median 0.3 s, p90 13.6 s, p99 3.6 min; **calls over 1 min: 4% of calls, 85% of the time** (TraceLab) |
| The model between two calls | median 4.9 s, p90 20.2 s per step |
| Tools as a share of a task | 13 to 24%; starting container and agent 31 to 48%; model 40 to 45% (AgentCgroup) |
| Memory | about 185 MB at rest, most of it the agent program; peaks 0.2 to 4 GB, 1 to 2 s long, mostly tests |
| Processor | 8 to 13% of one core on average, more than one core at peaks |
| Image | 2.9 to 17.3 GB, middle 3.5 GB |
| Calls that change nothing worth saving | over 75%; files change in 28%*, processes in 5%* |
| Repetition | 85 to 97% of tasks run the same test command three times or more in a row; 7 to 21% of the time |
| Rewinds | search: 30 steps with 26 checkpoints and 28 restores*; training: 4 branches, up to 64* |
| Checkpoint / restore elsewhere* | DeltaBox 11 / 2 ms, CRIU 568 / 610 ms, E2B 1,072 / 425 ms; other hardware than ours |

**What follows.** The user waits for tests and Python, not for the sandbox to fork. An engine that is 5 times slower than native loses on ordinary
sessions, whatever its forks cost. Cheap forks decide only searches, training and mistakes. Idle time dominates cost: for most of a session's life nothing runs.
What the sources do not give: shares of shell commands by category *and* count, times by category beyond means, and how often people
(as opposed to search algorithms) rewind. Those parts of the mix below are our choice.

## The benchmark: `snowglob/bench/agent`, set `real`

One real project, not a toy: **Django** from its source archive on PyPI (its tests need no network, and run on SQLite or Postgres),
in a git repository with history, plus a small data set. Commands are fixed; no model is called. All outputs are compared with a native run.

| Session | Stands for | Content |
|---|---|---|
| `fix` (weight 40%) | the median coding task | 36 calls: 7 reads, 8 edits or writes, 4 git, 5 searches, 3 `ls`/`find`, 4 Python snippets, 5 runs of a test selection (3 of them the same command), no rewind |
| `long` (20%) | the p90 session | 176 calls in the same mix; test selections up to 60 s natively, so that long calls carry about 85% of the time; one `pip install` from a local index |
| `data` (15%) | code interpreter | 12 snippets in one Python that stays alive: load CSV, group, plot data, one error; numpy where the image has it |
| `app` (15%) | program with a database | Postgres and a web server running; migration, requests, tests on Postgres; one mistake that needs a rewind of files, rows and processes |
| `search` (10%) | tree search, training | one prepared state; 30 steps with a checkpoint each and 28 rewinds; then 16 branches at once, each an edit and a test run |
| `fleet` (separate) | cost | 100 `fix` sessions with pauses drawn from the measured model times (median 4.9 s, p90 20.2 s), then all idle |

**Answers it gives**, each against native processes on the same machine, and gVisor and bubblewrap as rivals:

1. **Waiting**: time the agent spends in tools per session, as a multiple of native. Headline: weighted geometric mean over the five sessions. Always shown with
   the worst session beside it.
2. **Light calls**: p50 and p99 of reads, edits, git, search. **Heavy calls**: total of tests and Python.
3. **State**: time and bytes for checkpoint, rewind, branch; and what of files, rows, processes and open connections comes back.
4. **Cost**: processor seconds per session; memory per idle session; sessions per machine.
5. **Correct**: every output equal to the native one. A session with a wrong answer has no time.

## Bars

| | Must | Want |
|---|---|---|
| Waiting, weighted mean / worst session | 1.5x / 2x native | 1.1x / 1.3x, `search` faster than native with copies of files |
| Light calls | p50 not above native + 5 ms | |
| Rewind with processes | 10 ms | 2 ms |
| 100 idle sessions | 50 MB each | 5 MB each |

A smaller version (`real --quick`: `fix`, `app` and 5 steps of `search`, under 3 minutes) is for every experiment; the full one is for decisions.
