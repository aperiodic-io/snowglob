# The public CI, prepared and not switched on

This folder holds the CI workflows of the public repository (**snowglob**), written here in the
private one (**vms**) where GitHub never runs them: GitHub reads workflows only from
`.github/workflows/` of the repository they run in, and this folder is `snowglob/packaging/public-ci/`,
not `.github/workflows/`.

The export step (the last pull request of the open-sourcing plan) copies `workflows/` into
snowglob's `.github/workflows/`. Until then nothing here runs. The switch to
`ubuntu-latest` happens **after** the open-sourcing, in `aperiodic-io/snowglob`, not sooner. `vms`
keeps its own runners and its own `.github/workflows/` unchanged.

## What is here

| File | What it is |
|---|---|
| `workflows/ci.yml` | A pull request that is ready, from anybody, forks included: `lint`, `test`, the quick `hostile`, the newcomer path (`release.sh --quick`, `try.sh`). At most 90 runner minutes. |
| `workflows/night.yml` | Every night on the newest `main`: the proofs (Kani, Verus, TLC, `heart.py`), the real-image tests, `tests/native/test.sh ""` in full, `memory.py`, `perf-gate.sh` against the last night, gitleaks. Each part its own job, all under 6 hours. |
| `workflows/upstream.yml` | Manual `workflow_dispatch` only: the 10 pinned upstream suites in `tests/upstream/`, native baseline + snowglob, reports as artifacts, disk cleanup. Never on pull requests, pushes or a schedule. |
| `roots.sh` | The three test containers (xcc, xpy, xpg) from Alpine's public package server alone. The private `arch/faults/roots.sh` stays private; this is the public, self-contained copy. |
| `check.py` | The static checks: YAML parses, every path a `run:` names exists in the tree, the private runner's name stands nowhere, every job on `ubuntu-latest` with a timeout under 6 hours. |
| `check-test.py` | The test of `check.py`: each fault must be caught, each check has a control. |

## The rules these workflows keep

* **Everything on `ubuntu-latest`.** The private runner's name stands in no file here; `check.py`
  fails if it appears.
* **Forks run too.** No condition on `github.event.pull_request.head.repo.full_name`; the runners
  are GitHub's, not ours.
* **Every commit signs off (the DCO).** `lint` refuses a pull request whose commits lack a
  `Signed-off-by:` line, merges excepted, which git writes itself. This check lives here, not in
  `vms`'s own `.github/workflows/`, whose existing pull requests carry no sign-offs.
* **Every job writes the image's version and `uname -r`** into its log, so a change of results can
  be told from a change of host (`ubuntu-latest` moves without notice).
* **Speed reports without gating until the noise is known.** The first night in snowglob measures
  the noise of `perf-gate.sh` against itself and says so aloud in its log; the gate is not active
  until a few runs have shown how much a shared runner varies. Nothing is measured in `vms`.
* **A test that cannot run is not run, not passed.** Where a prover is missing, Docker does not work
  or root is not available, the job says so and stops (exit 77), and the log says NOT RUN.

## What will be tried first in snowglob

The first runs may fail; they are repaired there, not here. In order:

1. **gitleaks** in `night.yml` is pinned to v8.24.3 by the SHA-256 of its archive, the one that the
   release's own `gitleaks_8.24.3_checksums.txt` gives; see that the first night downloads and checks it.
2. **`hostile` on a shared runner.** `tests/native/runner.sh` has timings written for the private
   runners (2 CPUs, a known kernel); the quick set on `ubuntu-latest` must be seen to judge the
   same, and the known-failures list adjusted where the shared kernel answers differently.
3. **The real-image cache.** The first night downloads every image from the public registries; the
   Actions cache keeps them after that. Watch that nothing private lands in `SNOWGLOB_REAL_DATA`.
4. **The noise of `perf-gate.sh`** on a shared runner, measured by the first run against itself;
   the 5% gate stays off until the noise is known.
5. **`try.sh` on the runner.** It needs Docker and root; where they work on `ubuntu-latest` it runs,
   where they don't it says NOT RUN. See which it is.
6. **The provers** (`verify/tools.sh`): Verus builds from source (10-20 minutes) on the first run
   and is cached after; watch that the cache key (`hashFiles('snowglob/verify/tools.sh')`) changes when
   the pins change.

## The static checks

```
python3 -I snowglob/packaging/public-ci/check.py        # from the repository's root
python3 -I snowglob/packaging/public-ci/check-test.py   # the test of the checks
```

`check.py` needs PyYAML (`python3 -c "import yaml"`). Both are run before every push of this
folder's changes; their outputs go into the pull request.
