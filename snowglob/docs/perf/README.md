# Measured performance

`scripts/perf-gate.sh --against REV` compares two commits: the same programs in turns, on the same machine, with their answers checked. Its
rules are in `scripts/perf-gate.py --help`. From outside, with a release server and an open loop: `scripts/outside.py http pg storm`, and
`density --machines N` or `soak --hours H` for memory.

**The files of numbers in this folder were measured with the engines for RISC-V programs**, which are gone since December 2026
([removal.md](../lab/removal.md)), and with a gate of their own. They say nothing about snowglob today. Every file names its commit, processor,
load and stolen CPU time. Numbers without these do not belong here.

## Reading `outside.py`
- **Open loop**: arrival times are random and fixed in advance, and latency counts from the arrival, so a
  stall is charged to every request it delays. `late` is how late requests left the generator. If it is
  large, the generator's threads were all waiting: the rate is above capacity.
- The generator shares the machine's cores with the server. Rates near capacity are therefore too pessimistic.
