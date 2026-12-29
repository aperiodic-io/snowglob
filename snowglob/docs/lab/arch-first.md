# Can native execution without KVM fork and rewind fast enough? First answers

Preliminary: C programs on this container (4 vCPUs, Linux 6.18, other builds running), no real guest yet. Code: `mote/arch/first/`.
Every test was meant to kill candidate B of [architecture.md](architecture.md). None did.

| # | Hypothesis | Result | Verdict |
|---|---|---|---|
| 1 | Catching every system call is too slow | plain call 0.19 us; seccomp trap 1.16; syscall user dispatch 1.24; ptrace 3.1 | survives; seccomp and dispatch are equal, ptrace is out |
| 2 | Handing the call to another process, where hostile code cannot touch our kernel, is too slow | both awake 0.34 us (p99 0.5); spin 2,000 rounds, then sleep 0.5 (1.1); same core 2.4 (5.8); asleep on two cores 36 (3,900) | survives if the kernel process stays awake for a moment or shares the core |
| 3 | Mapping a machine is slow | 300 MB from a memfd: 12 to 14 us | survives; page faults come later, 0.7 to 3.3 us each |
| 4 | Rewind is slow | drop everything: 5 to 17 ms. Find and drop only written pages (`PAGEMAP_SCAN`, `MADV_DONTNEED`): 0.2 ms for 64 kB, 0.3 ms for 1 MB, 0.7 ms for 4 MB, 2.5 ms for 16 MB | survives: under 1 ms up to about 4 MB written |
| 5 | Host `fork` of a frozen process is the better way | 4 to 10 ms for the same machine | loses to 3 and 4 |
| 6 | Real programs make too many system calls | see below | survives for Python and tests; git and grep must be watched |

What catching (1 us) and catching plus handing over on one core (3.4 us) would add, calculated from counted calls:

```
python3 -c               27.8 ms     520 calls  +2% to +6%
pytest, 30 tests        310.4 ms    9796 calls  +3% to +11%
git status               10.5 ms    2741 calls  +26% to +89%
git log                   5.9 ms     711 calls  +12% to +41%
grep -rn                 12.0 ms    1810 calls  +15% to +51%
```
Our kernel may answer such calls faster than the host does, since its files are in memory; that isn't counted here.

**Not available here:** KVM, protection keys, `userfaultfd` for ordinary users.

**Open, in order of danger**
1. What hostile native code can still reach. Containment then rests on the host kernel's own process isolation and a tiny list of system calls, as in
   gVisor, and no longer on checking machine code.
2. The kernel has to work on memory it shares with a hostile, running process, which can change it at any time.
3. Exact replay: native code reads the clock and CPU features and is interrupted at arbitrary points. Probably lost, or a mode of the software engine.
4. Checkpoints in the middle of a session need the written pages copied or remapped, not only dropped.
5. Many guest processes: one host process each, or address spaces switched inside a few.
