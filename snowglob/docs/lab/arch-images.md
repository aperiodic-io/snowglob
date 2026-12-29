# Frozen process images at `execve`

Follow-up of [arch-agent.md](arch-agent.md) by worker **agent**. Built twice: `mote/arch/agent/images/` is a patch on the native prototype ([arch-native.md](arch-native.md), `ff5b919`),
`mote/arch/agent/images/base/` a patch on the common base (`mote/arch/base`, `f53040e`). Every number is **preliminary**: one container, 4 vCPUs, Xeon at 2.1–2.3 GHz (varies by host), no KVM. *Calculated* is marked.

## Answer

**It works, it gave no wrong answer that is left unexplained, and it is not worth building into the product now.**

* **One program is 2 to 4 times faster** from an image: `python3 -c 'print(1)'` 16.2 → 7.1 ms, a small pytest run 338 → 134 ms, numpy 135 → 31 ms, `git diff` in Django 36 → 2.7 ms.
* **A session is not.** On `real --quick` images were used for **0 of 64** starts in `fix`, because the key is the exact command line and an agent hardly ever repeats one. Made beside the running
  commands they cost time: **1.1 to 1.4 times slower** than without, with 1.9 to 2.0 times the CPU. With pauses of 5 s per model call: 2 hits, no gain.
* **The most it could give**, when every start is known beforehand: `fix` 25.6 → 20.8 s (−19 %), from 1.21 times native to 0.98; `app` 6.65 → 6.45 s (−3 %). That needs a session on the same task before it and about 15 s of extra CPU for each
  session, since every Python start draws a random hash seed and therefore uses up its image.
* Public traces say how often a start is known (*estimate*): 17 % of the starts were seen earlier in the session, 21 % with other sessions on the same task, 31 % when the host also guesses the first run of a new script.
  That leaves about 3 to 5 % of a session (*calculated*: 19 % × 17…29 %).

**Decision:** keep it as a patch. Take it up again only for fleets that run one task many times (evaluation, training), where the starts are known.

## How it works

A guest starts a program. If the machine holds an image for exactly this start, the program continues from there; otherwise it starts cold, unchanged.

1. **Making one.** The host does it in a pause, or on another CPU while the guest runs (common base). It copies the machine, removes all processes from the copy and runs the program there, up to the first system call whose effect is visible
   from outside: a write, a read of its input, a new process or thread, a new file. That call is not made; the process is kept as it is just before it.
2. **Twice.** The two runs get different clocks, process ids, cycle counters, pipe numbers, free memory. Then both memories and all registers are compared word by word. A word that differs must
   be one of the numbers we told, in a known form (seconds, a float, a split nanosecond count, ...). Its address is noted, to be filled in at each start. **Any other difference: no image.**
3. **What it has seen.** The filesystem notes every file read, directory searched, name looked up and *not found*. An image is used only if each is still the same version. This compares pointers in our
   copy-on-write filesystem, so neither time stamps nor hashes are involved.
4. **Up to three stops per program**: before the first path in the working directory, before the first file that made an earlier image stale, and at the first effect. After an edit the latest valid one is used.
5. **Using one**: fork the memory, fill in the noted words, rebuild the descriptor table on the pipes of the caller, continue with the pending system call.

There is nothing about Python in it. The same code serves git, grep, sed, the shell and pytest.

### Rules asked for

| What | Rule |
|---|---|
| Program, arguments, whole environment, directory, user and groups, limits, umask, signal settings, descriptors, host name | part of the key, compared in full |
| Files, directories, failed lookups | every one noted by the kernel; same version or cold |
| Process ids | filled in at start; the pattern (is it its own session leader? is the parent process 1?) is in the key |
| Clock | each reading gets the present time, in order. A program that stored a *duration* gets no image |
| Cycle counter | trapped while recording, filled in |
| **Random numbers, hash seed** | **fresh for every run.** Any image made after a random number was drawn is used once, then thrown away; a copied machine drops them |
| `/proc` | 13 files that are constant or whose numbers differ in the twins; anything else ends the recording |
| `mmap` addresses | not promised. On the common base the pool for small `mmap` is off while recording, so objects can lie elsewhere than after a cold start; Linux varies them on every start |
| Threads, sockets, epoll, inherited files, terminals | no image |
| Opt-out | `Mode::Off` per machine. `Mode::Reuse` uses random images again and is **not** right, only for comparison |

## Experiments

| # | Hypothesis | Measured | Verdict |
|---|---|---|---|
| 1 | Kill test: outputs, exit codes and files are those of a cold start (native prototype) | 98 programs of `mote/python/tests`, 52 of my battery (atexit, codecs, copyreg, random, `/proc`), 26 fault programs, 29 more (numpy, pytest, git, sh): 0 wrong after the fixes below. Django, 201 test labels: 199 same, 1 varies cold too (random file names), 1 without image | holds |
| 2 | The same on the common base | the same 205 programs, each twice from an image: 1 differs, in object addresses only; with the `mmap` pool off everywhere it is the same as well. 7 vary cold too (random numbers, hash order, function addresses, git index times). Django: 199 of 201 same, 1 varies cold too, 1 without image | holds |
| 3 | One start gets much faster | table below; battery: median 4.1 times, p10 1.07, p90 5.9 | yes |
| 4 | Making one is cheap | python 32–60 ms, numpy 0.26 s, pytest 0.5 s, Django tests 0.85–1.0 s of one CPU; two runs each | only in a pause |
| 5 | `real` gets faster without pauses, native prototype | no hit in 3 rounds | **no** |
| 6 | ... with a pause of 5 s before each call | 2 hits of 64 in `fix`, 0 in `search`; `fix` 31.1 → 31.4 s | **no** |
| 7 | ... on the common base, made on another CPU at the same time | hits in every round: `fix` 0 of 64, `app` 2–3 of about 230, each branch of `search` 1–2 of 59; slower in all 3 rounds, table below | **no, harmful** |
| 8 | Upper bound: every start is known from the same session before | 61 of 64 starts from images, 26 of them stopped before the project's own files; `fix` −19 %, `app` −3 % | the ceiling |
| 8b | Images may be used by another machine of the same template | the 205 programs again, images made in a machine with a longer history: all the same or explained. Fails (panic) without the fix below | holds |
| 9 | Agents repeat command lines | 4,096 public traces, 150,072 starts: 16.7 % seen before in the session (tests 15 %, Python scripts 38 %, `python -c` 3.5 %, git 6.7 %) | rarely |
| 10 | Guess: the host prepares the first run of a script when it is written | that run 79 → 27 ms; known starts 17 → 31 %, scripts 96 % | helps scripts only |
| 11 | An image that fits any arguments | not possible without trusting the interpreter: Python copies and parses its arguments first. Freezing before they are touched saves only the dynamic linker (*argued*) | given up |

### One program (cold → image, ms, one CPU)

| Program | Cold | Image |
|---|---|---|
| `/bin/true` | 1.7 | 0.94 |
| `python3 -c 'print(1)'` | 15.7 | 6.5 |
| `import json, logging` | 52.9 | 18.9 |
| numpy import and sum | 135 | 31 |
| small pytest | 338 | 134 |
| one Django test label | 637 | 273 |
| `git status` / `git diff` | 5.3 / 35.9 | 3.0 / 2.7 |
| `git diff --stat` on the Alpine root (starts threads) | 54 | 53 |

### `real --quick`, tools in seconds

**Without pauses**, 3 alternating rounds, median. All outputs right in every run.

| | fix | app | search |
|---|---|---|---|
| native | 20.4 | 5.7 | 12.8 |
| native prototype, images off | 30.3 | 8.0 | 18.5 |
| native prototype, images on | 29.5 | 7.3 | 18.9 |
| native (second series) | 22.5 | 6.1 | 14.3 |
| common base, images off | 27.3 | 7.0 | 8.4 |
| common base, images on | 30.2 | 8.0 | 11.7 |

With no hits, images on and off differ in the native prototype only by noise (about 5 %).

**With 5 s of pause before each call**, one round, native prototype: `fix` off 31.1, on 31.4; `search` off 26.2, on 24.2 with no hit, so noise.

**Upper bound**, common base, images of all starts of the session before; making them (`fix` 15–19 s, `app` 6–7 s on 3 CPUs) is not in these times:

| | rounds | native | images off | images of all earlier starts |
|---|---|---|---|---|
| fix | 4 each | 21.2 (20.6–21.6) | 25.6 (24.4–26.1) | **20.8** (20.1–21.1) |
| app | 4 each | 5.9 (5.7–6.0) | 6.65 (6.6–6.8) | 6.45 (5.9–6.7) |

## What went wrong on the way

* **Four wrong outputs in `real`**: prepared worker processes were filed under the *address* of a page plan. When images come and go, addresses repeat, and a program started on another one's pages. Now each plan has a number. The common base has the same latent defect;
  its owner knows.
* **A crash when images crossed to another session**: an image remembered its position in the machine's log of replaced file pages, which means nothing in another history (also after a rewind). With a longer log it would have missed changes silently.
  The start itself now sets the position, right after all mapped files were found unchanged. `PK_CROSS=1` tests it; with `PK_NOFIX=1` it fails.
* Three wrong answers: the list of seen files was taken where the recording was switched off, and came out empty.
* "This directory no longer exists" was not noted as something seen; git failed in a new directory.
* Time stood still while recording; `timeit` noticed. Clocks now move with each reading.
* The kill test used each image once, so the pages copied ahead for the second start were untested. It now starts twice.

## Limits

* Only exact command lines; standard input or output on a file means a cold start.
* Programs that start threads or use sockets stop recording there (`git diff --stat` on Alpine, psql).
* A program that *decides* by the clock or by free memory is caught only if the two recordings take different paths. This is the **largest risk**: two samples are not a proof.
* Images hold memory (about 11 MB of pages for Python, mostly shared with files) and were kept for the last 24 programs.
* **For a port to a newer base:** from `6d153db` the worker also answers `fstat`, `read`, `getdents64` and others on files just opened ("gifts"), unseen by our kernel. A recording would then miss files that were read,
  and give wrong answers. Like the `mmap` pool, gifts must be off while recording. The patch here is for `f53040e`, which has none.
* Not tried: Node.

## Run it again

```
cd mote/arch/agent/images/base && ./mk.sh
build/build/target/release/pk images ROOT -n 8 -- /usr/local/bin/python3 -c 'print(1)'
NK_IMAGES=once NK_DEPTH=1 python3 ../bench.py 0 OUT build/build/target/release/agent
NK_IMAGES=once NK_PAST=1 python3 ../bench.py 0 OUT build/build/target/release/agent -s fix --rounds 3
```
`NK_IMAGES` is `off` by default; `lists.py` writes the program lists for `pk kill`. Results: `images/results/`.
