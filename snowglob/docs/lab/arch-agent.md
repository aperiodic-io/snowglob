# What must the architecture offer an agent?

The follow-up, frozen whole-process images at `execve`, is in [arch-images.md](arch-images.md): right and 2 to 4 times faster per program, but a whole session hardly gains.
The one after that, ordinary cold starts on the common base, is in [arch-start.md](arch-start.md).

Report of worker **agent** for [architecture.md](architecture.md). Code: `mote/arch/agent/`.
Every measured number is **preliminary**: one container, 4 vCPUs, no KVM, other builds sometimes running. *Calculated* and *published* are marked.

## Answer

1. **Processor speed first.** The same 36-call session on Django takes 46 s of tool time on mote, 3.9 to 4.8 s as native processes and 2.8 to 2.9 s
   with a warm Python. No trick around a slow engine closes that gap: warm Python on today's engine still leaves about 3.9x native (calculated).
2. **Then process start.** Once code runs at native speed, half of an ordinary session is Python starting and importing. A warm Python that also holds
   *the project's own modules*, renewed while the model thinks, removes most of it.
3. **Undoing files does not need a forking machine.** An unprivileged process does it in about 1 ms for a tree of 8,127 files.
4. **Only a forking machine can do these**: rewind or branch *running* processes (Postgres with open connections, servers), start multi-threaded programs
   such as node from a warm image, make a warm start that no program can detect, and continue a test run from its middle.
   They matter in searches, training and database work, not in the median session: 0.4% of the sessions I read had a server.

So: **native execution under our own kernel (candidate B), with frozen process images at `execve`.** On native processes alone the prototype is already fast, but
it isn't a safe sandbox and loses every process on a rewind.

## Experiments

### The session

| # | Hypothesis | Measurement | Verdict |
|---|---|---|---|
| 1 | Sessions are many short calls | 4,096 public sessions (SWE-rebench, OpenHands; sorted by patterns): median 56 calls, p90 90. Read 27%, edit 18%, test 17%, search 17%, Python 15%, git 3%. 47% only read | true |
| 2 | Tests are short | printed test time: median 0.23 s, mean 1.44, p99 23. **But 64% of test time is in runs over 5 s** | both matter: start-up for most calls, processor for most seconds |
| 3 | Answers can be reused when command and state are identical | 0.2 to 0.6% of runs, 0.2 to 1.1% of test time | **dead**: agents rarely ask twice without a change, and a wrong hit is a wrong answer |
| 4 | Run ahead while the model thinks | 22 to 25% of runs repeat an earlier text after a change: 11 to 20% of test time at best | weak. Renewing imports in the same pause needs no guess |
| 5 | Agents rewind often | 15.5% of sessions take something back by hand | useful, rarely decisive. Searches and training aren't in this data |
| 6 | Batching saves more than any engine | read-only calls come 4.2 in a row. Sent together: about 36% fewer model steps, 99 s per session against 20 s of tools (calculated, upper bound) | **worth most, engine-independent**, but the model has to do it |
| 7 | One request for many commands is much cheaper | 10 commands: 12 ms in one request, 41 ms in ten | only 3 ms per call; the gain is in 6 |

### Warm interpreters

| # | Hypothesis | Measurement | Verdict |
|---|---|---|---|
| 8 | A forked warm Python removes start-up | small pytest 220 to 95 ms; Django `test_text` 400 to 105, `basic` 549 to 257; `import pytest` 164 to 2.6 | **wins** |
| 9 | It helps the smallest commands too | `python -c pass` 11 ms cold, 12 to 24 warm | **loses**; most of it is interpreter shutdown |
| 10 | It must hold project modules, which go stale | thrown away on a file change; warm again in 0.2 to 0.4 s. A command right after an edit: 240 to 300 ms, cold 380 | wins: the model's pause (median 4.9 s, published) hides it |
| 11 | Results stay the same | 201 of 201 Django test labels give the cold output, in 131 s instead of 194. 92 of 98 programs written by the `mote-mcp` session do; of the other six, two are the harness and four see process details | holds **now**, after ten real bugs; see "What went wrong" |
| 12 | No program can tell | 74 of 104 probes equal; 15 of 52 subjects differ: same hash seed in every run, `gc` counts, `__subclasses__()`, order of names, parent process, command line | **fails.** Hiding modules in a live interpreter can't be made perfect |
| 13 | The saving is the same on each engine | bubblewrap: as native. gVisor: pytest 423 to 215 ms, `basic` 980 to 388, but `-c` 44 to 98 | holds for tests |
| 14 | Start-up is file searches | `import pytest` 147 ms; unchecked `.pyc` 155; zip 170; one blob 142, with 760 file calls instead of 4,322 | **dead**: it is processor time |
| 15 | Node can be kept warm the same way | 7 threads, so no host `fork`. TypeScript check 1.45 s, V8 snapshot 1.28, compile cache 1.41 | **dead on the host**; needs whole-process images |
| 16 | A run can go on from before the edited file was read | of 510 ms (`basic`), 132 are left if the test changed, 289 for `query.py` (bound) | promising, needs a forking engine that records reads |

### Undo, branches, databases

| # | Hypothesis | Measurement (8,127 files, 3,505 directories, 100 MB) | Verdict |
|---|---|---|---|
| 17 | Undo per file is cheap enough | save / rewind: `tree.c` **0.3 / 1.1 ms**; btrfs 8.6 / 4.8; shadow git 46 / 124; `cp -a` 209 / 323 | **wins**, without root or a special file system |
| 18 | It is exact | 501 of 501 random rewinds exact with the current version, 613 before that | holds |
| 19 | It works everywhere | needs inotify watches (128,399 here, one per directory and copy). Without them it scans: 35 / 54 ms | holds, 30 to 50 times slower |
| 20 | Overlay layers do it as well | 4 ms; 40 layers work, 100 are refused | dead for hundreds of commands |
| 21 | Postgres survives an undo of files | restarted: data right every time, 26 to 74 ms, all connections lost. **Under a running server: wrong rows, silently** | only with a restart. A forking machine wins here |
| 22 | Branches run side by side | fork with a spare 2.8 ms (max 22). Computing at once on 4 processors: 1 branch 286 ms, 4 298, 8 1,059 | holds up to the number of processors |

### Cost and the whole

| # | Hypothesis | Measurement | Verdict |
|---|---|---|---|
| 23 | Idle sandboxes are cheap | bubblewrap and shell at most 0.9 MB; a fork of a 50 MB Python 0.2 to 1.0 MB, 0.7 ms. A garbage collection adds 11 MB | holds. The warm process itself is about 50 MB, but can be dropped: 302 ms to return |
| 24 | gVisor is a ready candidate | processor 228 ms against 239 natively, but `git status` 476 against 30, `grep` 192 against 25, `true` 17.6 | files and process start decide, not the processor |
| 25 | The combination works end to end | `fix_test.py`, 18 calls, time in calls: mote 22.8 to 23.9 s; prototype cold 1.8 to 2.1; warm 1.5 to 1.7. With 1 s pauses: cold 1.5 to 2.0, warm **0.7** (first run 1.0) | wins, **but only if the model pauses**; without pauses almost nothing is gained |
| 26 | Also on a real project | Django, 36 calls, 0.7 s pauses: mote 46.3 s; cold 3.9 to 4.8; warm **2.8 to 2.9**. Outputs equal, except the line order of one unsorted `grep` | wins |
| 27 | A slower engine can win by rewinding faster | see below | only with processes, or almost no computing |

**Streaming** was not measured by itself. It changes when a person sees output, not how long the agent waits. For the **1,000 idle sandboxes** I measured memory of
idle processes in this container; 1,000 real sandboxes with a woken Postgres were not built. **CRIU** could not be installed here, so its numbers are published ones.

## Where each engine wins (calculated)

Tool time per session of 56 calls, against native processes started anew. It uses the start-up times of an earlier, slightly faster and less careful version:

| Engine | median test 0.23 s | mean test 1.44 s | one test in ten 60 s |
|---|---|---|---|
| native, warm Python | 0.51x | 0.79x | 0.94x |
| **native code under our kernel, warm** (assumes 1.05x processor time) | 0.53x | 0.83x | 0.98x |
| gVisor, warm | 0.79x | 0.97x | 1.06x |
| software engine at 2x, warm | 0.99x | 1.57x | 1.87x |
| mote today, warm | 2.4x | 3.9x | 4.7x |
| mote today | 4.9x | 4.9x | 5.0x |

A software engine needs about 2x native to be even on light sessions, and can't win where tests are long.

A forking machine that is `c` times slower wins only if less than this much processor time lies between two rewinds:

| Rival | c = 1.1 | c = 2 | c = 5 |
|---|---|---|---|
| undo of files (1.1 ms) | 10 ms | 1 ms | 0.2 ms |
| and a Postgres restart (50 ms) | 500 ms | 50 ms | 12 ms |
| CRIU (610 ms, published) | 6.1 s | 610 ms | 152 ms |

One pytest run is about 100 ms or more. **Against file undo, fast forks never pay for a slow processor. Against restarting a database they pay only near native speed.**

## Against N1 to N9

For the prototype (native processes, bubblewrap, warm Python, file undo):

| | Result | |
|---|---|---|
| N1 agent command, 1.5x | small pytest 0.43 to 0.47x native; `python -c` 1.1 to 2.2x, a few ms | met for tests, **not always for `python -c`** |
| N2 processor, 2x | 1.0x | met |
| N3 fork, rewind with Python and Postgres, 1 ms | files 1.1 ms; processes are not carried; Postgres 26 to 74 ms with restart; not durable | **missed** |
| N4 connection to a forked Postgres, 1 ms | no live fork; `create database ... template` 29 ms | **missed** |
| N5 sleeper, 1 MB | at most 0.9 MB, if the warm process is dropped | met for a shell |
| N6 two walls | one, bubblewrap: guest code talks to the host kernel | **missed, not safe for untrusted code** |
| N7 ordinary container | runs without root here, but needs user namespaces, which many containers forbid | partly |
| N8 amd64 images | yes, `python:3.12-trixie` unpacked as it is | met |
| N9 exact replay | none | missed |

## What I would build

1. **Candidate B**: amd64 code runs directly, our kernel answers every system call. [arch-first.md](arch-first.md) puts that at 2 to 11% for Python and pytest.
2. **Frozen process images at `execve`.** The first `python -m pytest` runs normally; at a safe point the kernel keeps its pages. The next `execve` with the same program,
   arguments, environment and *files read so far* starts from that image, with new process id, clock and random numbers. One image per entry point, so nothing has to be hidden
   (12) and node works too (15).
3. **Two levels**: image one ends before the first project file is read, image two after the project's imports. After an edit, image two is remade in the model's pause.
4. **The kernel records what an image has read.** That is the proof that it is still valid, and later gives runs that go on from their middle (16).
5. **Files and pages in one store**, so that one rewind covers files, processes and database.
6. **In the API, whatever the engine**: many commands and edits in one request, a rewind point per command kept by the server, spares made ahead, sleep that drops images.

A branch since removed already froze an interpreter at `execve` on the engine of the time (its README: pytest 270 to 290 instead of 1,120 million instructions; `fix_test.py` 5.6 to 7.2 s).
Its method is the better one: process id, parent, group and signals are simply the caller's. What it lacks is level two, the project's own modules.

**Until B exists**, the file undo and warm Python could give native-speed sandboxes, but only inside a wall that someone else has proven. In gVisor, `git` and `grep` get much slower (24).

## Largest risk

**Containment (N6).** Everything above rests on native code, and none of my experiments tests whether hostile native code can be held by two independent walls without KVM.
If B fails there, this recommendation falls. gVisor with a warm Python is then the fallback, at 0.8 to 1.1x (calculated).

Second: **a stale or altered warm image gives a wrong answer that looks right.** That is worse than a slow one, and it has already happened ten times:

## What went wrong, and is worth knowing

* **Two rounds of tests passed while the warm Python was still wrong.** First 4 of 69 Django labels failed that pass cold: `pyexpat` puts `pyexpat.model` into
  `sys.modules` from C, and my code lost it. After that fix all 201 labels passed. Then the `mote-mcp` session named likely gaps from reading the code, and seven were real:
  `sys.path.insert` and `TZ` were ignored, as were an emptied `sys.path`, a new `.pth` file, a deleted module and a replaced dependency; `python -c` without an argument crashed.
  Now each import checks that everything the kept module rests on is still what a new import would find.
* **Two more came up while fixing those.** `six`, inside pip, had left its import hook in every program. And a change of `site-packages` could end programs still running
  in the warm process, such as an installer. All ten are fixed and have a test (`exp/gaps.sh`, `exp/battery.py`), except the last, which I tried by hand.
* The lesson for the decision: **an ordinary test suite does not find these faults.** They argue for whole-process images (point 2 above), where most of them can't occur, and against
  shipping a warm interpreter of this kind in a hurry. Still open: import side effects other than import hooks, such as `atexit`, `codecs` and `copyreg`.
* All forks share one hash seed, so set order no longer varies between runs. A test that depends on it passes or fails always.
* **Plain Python has a hazard of its own**: an edit of the same length within one second runs the *old* code in 27 of 30 tries, since `.pyc` files are checked by second and size.
  Agents edit that fast. The prototype deletes the `.pyc` on each write; mote's `write_file` should do the same.
* The first V8 snapshot number (96 ms) was wrong: it hadn't checked anything. One battery run compared cold with cold; the script now refuses that.
* Forks of numpy repeat the same random numbers unless reseeded. They are reseeded now.

## Running it

`proto/build.sh OUT shared` builds the programs, `proto/image.sh ROOTFS` installs them in an unpacked `python:3.12-trixie`, and
`python3 proto/agentbox.py --rootfs ROOTFS --scratch DIR --port N` serves mote's HTTP API (`--cold` for no warm Python). Then point `mcp/examples/fix_test.py` or
`exp/django_session.py` at it. **Do not run untrusted code in it.** Not carried over: `rpc`, services, processes across forks and rewinds. Raw results: `results/`.
