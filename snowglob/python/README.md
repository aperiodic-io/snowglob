# Fast Python commands for agents

*A report from before the engines for RISC-V programs were taken out of snowglob in December 2026 ([removal.md](../docs/lab/removal.md)). Its figures for snowglob, and programs it names that ran on them, belong to commit f9de542c and earlier.*

An agent runs `python -m pytest -q` again and again, and each time a new interpreter imports pytest. This directory measures where that time
goes and has a prototype that removes most of it: an interpreter that has done its imports is **frozen** in the template, and `python`
and `pytest` continue from there. It needs a change to the kernel, [kernel.patch](kernel.patch), which is a proposal and not applied to `crates/`.

`pytest -q` on a small repository (4 tests, 1 fails), `python:3.12-trixie`, 4 noisy cores, 2026-12-24. Eight runs each, in new forks:

| | instructions | ms, code compiled in advance | ms, not in advance (first run, later runs) |
|---|---|---|---|
| no `.pyc` files, as in the official image | 7,200 M | | 14,000 to 20,000 |
| `.pyc` files | 1,120 M | about 2,100 (1) | 5,400, then 3,300 to 5,000 |
| frozen interpreter | 270 to 290 M | **450 to 890** | 1,500, then 1,000 to 2,100 |
| native, x86-64, Python 3.13 | 664 M (2) | 260 to 410 | |

`python -c 'print(1)'`: 10 M instructions, 20 ms, instead of 52 M and 80 to 190 ms. (1) Only with a larger table, see below. (2) valgrind, other
instruction set.

**The goal, 0.4 s, is not reached reliably.** With the same machine load, snowglob needs about twice as long as native. What remains is pytest
itself: registering 40 plugins, collecting, and formatting the failure. At the 0.5 G instructions per second that Python reaches here, 0.4 s are
200 M instructions. A passing run has 240 to 264 M.

On a real server with the patch, without warming, `mcp/examples/fix_test.py` took 5.6 to 7.2 s instead of 23.9 s, and pytest 0.8 to 1.5 s a call.

## Where the instructions go

1. **`.pyc` files.** The official images delete them. Compiling the standard library parts and pytest costs 6,000 M instructions, in *every fork*
   whose template never ran the command. Compile in the template, with `--invalidation-mode unchecked-hash`. pytest compiles its plugins in its own
   way (assertion rewriting), so also run it once.
2. **The import itself**, 780 M: 286 modules are read and executed. No single one stands out, and path searches are a small part.
3. **pytest after the import**, 340 M: 60 M for `gc.collect`, which looks at every object (`gc.freeze` helps); about 130 M to find the path of every
   module when the first failure is printed (a cache in `inspect` that can be filled in advance); 25 more modules; the rest is work.

Then there is the speed per instruction:

* **The budget for compiling (`compile_share`, 5%) is too small for this.** Frozen, runs 2 to 10 took 1.4 to 1.8 s with 5, 0.65 to 0.85 s with 50. Ordinary
  pytest: 3.5 to 4.9 s against 2.5 to 4.3 s. Proposal: 50, or no limit while a core is idle.
* **The table of compiled code overflows** (`SLOTS`, 2^18). Warming with ordinary pytest fills it, everything is thrown away, and 97% runs in the
  interpreter afterwards: *slower* than without warming (5 s). With 2^21 entries it takes 2.1 s. `Shared::warm` should at least report it.

## How it works

`prctl(SNOWGLOB_FREEZE, name)` makes the next `fork` of the process keep the child as an image instead of starting it. `prctl(SNOWGLOB_THAW, name, argv,
envp)` is an `execve` whose program is that image: it returns 0 from the fork, in the process that called. The image is part of the machine's
state, so forks, checkpoints and templates have it. No process sleeps, and a start costs as much as a fork.

A server process that forks for each command, the usual way to do this, would need no kernel change. But then the program is a child of the server and not
of the shell: signals, process groups, the terminal, `wait`, limits and `/proc` would all need forwarding, and some cannot be. Here pid, parent,
descriptors, directory, umask, limits, signal mask and ignored signals are simply those of the caller.

* `template/launch.c`, 1.7 kB, is installed as `python`, `python3` and `pytest` in `/opt/snowglob/bin`. It thaws, or starts the real program if it cannot.
  **It is opt-in:** without this directory in `PATH`, nothing changes. `sys.executable` and `/usr/local/bin/python3` are the real ones.
* `template/ready.py` imports what agents use and then **removes it from `sys.modules`**. An import takes a module back, with exactly the modules that it
  imports itself, if a normal search would find the same unchanged file. So a `json.py` in the project still wins, and `pip install` after freezing works.
* It hands over to the real interpreter for: options other than `-c` and `-m`, a terminal as program source, `PYTHON*` or `LC_*` variables other than when
  frozen, a user site directory, new `.pth` files, and directories or archives as programs. This costs 1 M instructions.

It also works in a running session, not just in a template: `/opt/snowglob/launch freeze python /usr/local/bin/python3 /opt/snowglob/ready.py [MODULE...]`.

## What a program can notice

`tests/run.sh` runs 98 programs both ways and compares output and exit status. 95 are the same, on Debian and on Alpine. The others:

* one more stack frame at the bottom (`traceback.print_stack()`, `inspect.stack()[-1]`), hence one level less of recursion;
* the order of `sys.modules`.

Not tested by it, but true:

* **The secret for hashing strings is the same in all runs**, so the order of sets is too. Real interpreters differ from run to run. Tests that fail
  only for some orders are no longer found, and it is no protection against hash flooding. Addresses are the same as well (no ASLR). `random`, `uuid` and `secrets` differ.
* `gc.get_objects()` lacks what was there when frozen. `sys.meta_path` has one more entry.
* What modules do once when imported (`atexit`, `copyreg`, `codecs`) has happened for all preloaded modules.
* A preloaded file that changes while a program runs, before the program imports it, may go unnoticed.
* A terminal has not been tested, nor threads started while importing (there must be none), nor C extensions such as numpy. Add those only with tests of their own.

## For the kernel's owner

90 lines and a test; the kernel's tests pass. Only the same user and group may thaw, since the image holds that user's memory. 16 images per machine; their pages
count towards the memory limit. It changes the encoding of machines, so `state/3` must become `state/4`. Numbers of the two `prctl` operations are made up.

## Files

| | |
|---|---|
| `template/prepare.sh`, `template.toml` | a template with pytest, compiled files and the frozen interpreter |
| `tests/run.sh` | copies the crates, applies the patch, builds the template (about 100 s once), compares |
| `tests/run.sh n=8 'warm=python -m pytest -q' 'python -m pytest -q' 'real: python -m pytest -q'` | the measurements; `share=50` sets `compile_share` |
