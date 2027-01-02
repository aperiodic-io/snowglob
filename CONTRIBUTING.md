# Contributing to snowglob

For everyone who changes this repository, a person or a coding assistant. All of the code is in [snowglob/](snowglob).
snowglob runs whole Linux programs in small machines that can be copied in milliseconds, on hosts without KVM and without root. It is for the sandboxes of AI agents and for tests that branch from a prepared state. snowglob runs on amd64 Linux only.
How it works and why: [DESIGN.md](snowglob/docs/DESIGN.md).

Write the test first, prove what guards a wall where a proof is possible, attack it all the same, measure what claims to be fast, and keep changes small.

## Rules that must never break

1. **A guest never reaches the host or another tenant.** One kernel process serves one tenant. Everything a guest or a confined worker can write (memory, counts, words of the shared pages, answers) is hostile input, checked at every use.
2. **Copies never affect each other** or what they were copied from: not in memory, files, open descriptors, random numbers or time.
3. **What was acknowledged survives a crash** of the machine, the server and the host, in every durability mode that promises it.
4. **Never silently wrong.** A call, flag or argument we don't support is refused with the errno Linux would give; damaged or foreign stored data is refused and left alone. A field is right or absent, not invented.
5. **Resources a guest can use up are counted and limited**, those our kernel spends for it included. One guest or client can't stop its neighbours.
6. **Reused memory, processes and places are wiped** before anybody else sees them.

## Test first

1. **Write the test**, so that it says why the behaviour matters.
2. **Watch it fail** for the reason you expect, on the code before the change. Rebuild what the test starts: server tests run the built example programs, so build with `--bins --examples` or you test old code.
3. **Then change the code** until it passes, and run the suites the change touches.

Say in the commit or pull request which test failed first. Where none can (a pure refactor, a change for speed), say so and what covers it.

**A test of a wall or a race needs a control**: a switch or a planted fault that takes the protection away, with which the same test must find wrong data. A control that fails because nothing ran is no control. Plant the fault in the engine, not in the checker: a fault written into the checker's own records shows that its rule works, not that it would notice.

**Prefer tests that find what nobody thought of**: the same random sequence of calls here and on Linux, everything a program can read compared before and after a copy, a kill at any moment. Silent faults (`cat a >> b`, lost signals, repeated random numbers) were found that way, not by reading.

**A test that can't run is skipped aloud**, with the reason, and doesn't count as passed: `#[ignore = "needs VARIABLE=..."]`, or `not_run(why)` from `crates/not_run.rs` where only the run shows it. `check.sh full` fails on both. A fault that is fixed leaves a test behind.

**Joining branches loses repairs**, silently: it happened with the watchdog. After every join run `scripts/lost-lines.py` and go through its hits by hand.

## Acceptance tests

What a user or operator can observe gets a test on the real path, in the same pull request: the real server over its API, a real image, the real kernel. With the fault that would break the promise where there is one: the server killed, the machine crashed, the disk full, a file damaged, a client that sends half a request.

**Linux is the reference.** Behaviour of the kernel is compared with the same program run natively, in a setup that is otherwise the same (user, network, limits, CPUs). A difference caused by the setup is not a finding.

## Formal verification

* **What a proof covers is said exactly:** this property, this file, these sizes, these assumptions. Never "snowglob is verified".
* **The proven file is the shipped file**, not a copy. A change that breaks a proof isn't merged until proof or specification is right again.
* **A specification is approved by somebody else**, who also plants a fault that its author doesn't know. A proof that doesn't notice it is not finished.
* **A gap that a reviewer finds in a model or a proof isn't cleared by naming it:** build the failing input that lies in the gap, or show that there is none. The same holds for "beyond what we promise".
* `assume`, `admit` and the like stand only in the list of assumptions. A check refuses them elsewhere.
* **Write code that can be proven:** decisions as pure functions without input and output, one owner per state with private fields, one door for each kind of change, foreign values checked in one place and turned into a type that can't be wrong. If going around the door doesn't compile, that's better than a test.
* A proof replaces neither a test nor an attack.

What is proven, and how to run it: [verify/README.md](snowglob/verify/README.md).

## Security

* Whoever writes a mechanism doesn't clear it. Anything a guest can touch is attacked by somebody else, by reading and by running, before it reaches the main branch. For outside contributors: the maintainers attack and clear.
* A clearance holds for the change that was attacked: the pull request's net change in the reviewed code, what its squash puts on main there (`git patch-id --stable` of `git diff <merge-base with main>..<head>` in the reviewed crates, without `tests` directories and .md files). Rebasing the pull request, merging main into it, or adding a test under `tests/` or a document keeps the clearance. After any other change of the reviewed code, also in a `mod tests` block or in the resolution of a conflict, only that change needs review: the check compares the two net diffs hunk by hunk and shows the hunks that differ (the interdiff) in its run's log, and the reviewer who has read them writes a line for the new head. Joined with another feature, the mechanism is looked at again: two sound parts have made a hole together.
* **A clearance lives on the pull request**, as a comment of a reviewer with a line of its own, `cleared <head> against <base> by review`, both full hashes, not in a quote or a code block; a line relayed for a reviewer who can't write here says so ("relayed from review 3"). Only comments of a person (not a bot or an app) who may write to the repository (admin, maintain or write) count, by the permission GitHub gives for each login, not by the comment's association. The check `review` ([scripts/review.py](snowglob/scripts/review.py), always as it is on main) passes when nothing needs review or a line covers the change. Product code of dome, flake, flurry, crystal, fs, storage, net, base-edge, base-server, mold and seal, the workspace's `Cargo.toml` and `Cargo.lock`, and every change of the workflows (`.github/workflows/`) and of the checks' scripts (`scripts/review.py`, `check.sh`, `release-tests.py`, `controls.py`, `commit-msg.py`, `risk.txt`) need review; glint and base-sched don't; none is needed for: a crate's `tests/`, a module that its parent declares `#[cfg(test)] mod x;` (not `#[cfg(any(test, …))]`), documents, comments, the lines that only bind a switch, a planted block that a change adds whole and that only fails, or a merge of main whose resolution brings no code of its own. What the check can't judge needs review.
* **What a merge needs:** `lint`, `review` and `gate`, required by the rules of main. `gate` waits for the other jobs of `ci.yml` and passes where each passed or was left out; it fails on a draft, a closed pull request and one into another branch, and `review` judges against main whatever the base. The short way for a change that can break little is that little runs for it: docs alone run only the checks of text, the suites and the hostile programs run only where the change can break what they test, and review is asked only for the code named above.
* **What the check guards against:** outsiders, and honest mistakes. Not a holder of write access: whoever can push can also write a clearance or a status. A pull request from a fork gets a token that reads only, and can't post the status. Whoever merges by hand or by a tool checks that the status `review` was posted by `github-actions[bot]` and links to a run of `review.yml`; where the rules of the branch require it, they pin it to GitHub Actions.
* **Every `unsafe` of the server has its row** in [UNSAFE.md](snowglob/docs/UNSAFE.md): what it rests on, and the test, proof or control that
  checks it, or "by reading only". A new one, one moved to another function and one whose text changed fail `check.sh` (step `unsafe`)
  until its author has written the row (`scripts/unsafe-list.py --update` adds it as TODO). The script reads text, not what the compiler
  builds; what it can't see is listed in UNSAFE.md ("What the script can't see").
* A new shortcut (an answer without a stop, a shared page, a reused process) lists what takes it back. **What the list doesn't name counts as a danger**, never as harmless.
* A new system call says what it does in namespaces: whose pid, uid and gid does it take and return, and with whose rights?
* A security fix goes before everything else and gets a test that stays.

## Performance

* A claim has a number, the number has a script in the repository, and the script checks that the answers are right.
* Compare both sides on the same machine, alternating, 5 rounds (more only where 5 can't tell); give p50 and p99 and say what else ran. Numbers of different machines are never put side by side without saying so.
* Say where we are slower, and report other projects' figures as theirs.
* A loss above 5% beyond the noise is a regression (`perf-gate.sh`); a trade needs a reason in the pull request. Measure only a change that can make something slower: not documents, tests, tools or checks.

## Commands

**Choose the checks a change needs, no more.** Before you run, ask for or plan a check,
say what could break: which rule above, and by which path through the change. Run the checks that would find that, and nothing
else. A check that can't fail because of this change is unnecessary work. The rules on this page are the most a change may
need, not a list to go through every time. Examples: a rename with a reverse check doesn't need the hostile suite, but it does
need the filters, because the walls name paths; a document needs its links; a change to the engine needs the hostile suite. Say in
the pull request what you left out and why. When in doubt about a wall, stored data or a silently wrong value, run the check.

Checks run on your own machine first. GitHub Actions (`.github/workflows/ci.yml`) repeats the quick checks, the workspace's suites and the commit convention of every commit for a pull request that isn't a draft; pushes to work branches run nothing. Open a pull request as a draft and make it ready once, when it is finished: a whole run may cost at most 90 runner minutes. A change to the kernel or the engine runs the hostile programs, too, as far as the runners can judge them (`tests/native/runner.sh`). Real images, proofs, crash tests and speed are not in it. All from `snowglob/`:

| What | Command |
|---|---|
| Before every push: format, clippy, unit tests, links | `scripts/check.sh fast` (`scripts/install-hooks.sh` installs that hook and the commit-message check, `scripts/commit-msg.py`) |
| Everything | `scripts/check.sh full` (`--list`, `--only A,B`, `--skip A,B`) |
| Before a release: everything, nothing left out, every expected test passed | `scripts/check.sh release` ([RELEASE.md](snowglob/docs/RELEASE.md)) |
| Server and kernel | `cargo build --release --workspace --bins --examples`, then `cargo test --release --workspace`. The 31 tests with real images: `SNOWGLOB_REAL_DATA=DIR` and `-- --include-ignored` for `--test real` |
| The kernel's hostile, snapshot and program tests | `cargo build --release -p pk --features hostile`, then `tests/native/test.sh "" quick` (needs Docker; without `quick` everything, about 25 minutes) |
| What a new user and an operator meet | `packaging/release.sh --quick`, then `packaging/try.sh` (needs Docker and root); `packaging/trouble.py target/release/snowglob`; `packaging/update.sh OLD NEW` |
| Which crates a change can break, and only their tests | `scripts/affected.py --diff origin/main HEAD`, then `scripts/check.sh full --crates A,B` |
| Speed against another commit | `scripts/perf-gate.sh --against REV` (needs Docker and the containers named in `scripts/perf-gate.py`) |
| Sessions of an older version go on in this one | `crates/base-server/tests/upgrade.py OLD NEW DIR` |
| Links in the documents | `python3 -I scripts/check-links.py .` |

## Layout

Paths below are relative to `snowglob/`.

| Folder | Contents |
| `crates/flake`, `flurry`, `fs`, `crystal`, `net` | memory with cheap copies, running guest code, files, our Linux kernel, network |
| `crates/dome` | everything that confines a process: filters, Landlock, the rights given up, the program of the confined processes ([CONTRACT.md](snowglob/crates/dome/CONTRACT.md)). A change here, or to the engine's two doors to it (`flurry/src/enter.rs`, `flurry/src/procs.rs`), needs the filter checks and an attack on the walls |
| `crates/pk`, `agent`, `tests/native` | the native kernel by itself: hostile guests, their controls, measurements |
| `crates/base-server`, `storage`, `mold` | API and sessions, storage, container images |
| `crates/flurry/CONTRACT.md`, `SURFACE.md` | what Linux may use of the engine. A new public item of `flurry` needs a row there that says why any use of it is safe (`scripts/surface.py`) |
| `crates/glint` | the one door for lines of the log that a guest or client can cause: use `say!`, not `eprintln!` |
| `sdk`, `python`, `mcp`, `console` | what users call |
| `docs/` | reference |

## Pull requests

* One logical change per commit; documentation in the same commit as the code. Keep the history: no force-push of a branch others use.
* The text says what changed and why, which test failed first, what was measured, **and what was not tested**. A change to code under proof says so.
* A result that turns out wrong is corrected where it was stated.
* Taking over another branch: only the files it changed, and look at the deletions before you commit.
* Code of others comes with its licence and a word of credit. No secrets, no customer data, no names of private people, no model names in the repository.
* **Name the files you add; never `git add -A` or `git add .`**, and read `git status` before the commit. A memory dump (`core`) holds every key of its process' environment. Start debuggers and programs that crash with `ulimit -c 0` and an empty environment (`env -i PATH="$PATH" HOME="$HOME" ...`), outside of the working tree.

## Commit messages

Every commit follows the Angular convention:

```
<type>(<scope>): <subject>

<body>

<footer>
```

* **type**, one of: `feat` (a new feature), `fix` (a bug fix), `docs` (documents only), `style` (formatting, no change of meaning), `refactor` (neither a fix nor a feature; a commit that only moves code is `refactor`), `perf` (faster or smaller), `test` (tests added or corrected), `build` (build, toolchain, packaging, dependencies), `ci` (CI and the queue's checks), `chore` (anything else that doesn't touch the product, such as clearances), `revert`, `merge` (a join, as the queue writes it: `merge(queue): join <hash>: <subject>`).
* **scope**: the crate or area the change is in, as named in the layout: `flake`, `flurry`, `fs`, `crystal`, `net`, `dome`, `pk`, `base-server`, `storage`, `mold`, `glint`, `seal`, `base-edge`, `base-sched`, `sdk`, `python`, `mcp`, `console`, `queue`, `verify`, `tests`, `docs`, and `agents` (this file) and `clearances`. Leave it out only when the change has no single home.
* **subject**: imperative, lower case, no full stop (`fix(crystal): refuse MADV_DONTFORK with EINVAL`). Its length isn't limited.
* **body**: what changed and why, and which test failed first (see "Test first").
* **footer**: `BREAKING CHANGE: ` and what a user or operator must do, for a change that breaks the API, the stored format or a flag; `Fixes #N` or `Refs #N` for issues; trailers such as `Co-Authored-By:` last.
* A security fix is `fix` with the scope of the wall it repairs; a revert is `revert: <subject of the reverted commit>` with `This reverts commit <hash>.` in the body.

## Sign-off (DCO)

Every commit carries a `Signed-off-by` line with the author's name and email, the Developer Certificate of Origin; there is no CLA. By signing off, you certify that you have the right to submit the change under the project's licence, Apache-2.0. The one exception: commits that the maintainers' coding agents make on a branch of this repository (author `noreply@anthropic.com`) carry no sign-off, because only a person can certify the DCO; a maintainer reviews and merges them. A pull request from a fork always needs the sign-off.
