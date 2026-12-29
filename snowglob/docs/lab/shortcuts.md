# What each shortcut of the native engine is worth

A shortcut is an answer or a mapping that the guest gets without asking our kernel. Each one needs rules for when it is no longer true, and a rule that was missing has been a hole (K3).
So the rule of [simplify.md](simplify.md) 2b is: whatever brings less than 5 % on real programs goes.

**Four of six went. The two that stay are worth it for whole classes of programs.**

**Gifts are gone (26 December 2026), and `grep -r` loses by it: 10 % (5 to 14) with the switch off before, 7 % (6 to 8) [by the removal itself](#what-the-removal-of-gifts-costs).** That is accepted: nine other programs showed nothing, and for this one gain the engine needed a list by hand of the calls that
take a gift back (K3 was a hole in it), pages shared with a process that may be hostile, a word in them that the guest could write, a place more to wipe, and rules of its own in the proofs. All calls on opened files
reach our kernel again. The figures of what the removal costs are [below](#what-the-removal-of-gifts-costs).

| Shortcut | Switch | Worth | Decision |
|---|---|---|---|
| Pool: small mappings made without us | `NK_POOL=0` | Postgres read 96 %, write 43 %, set-up 30 %, `tsc` 11 % | stays |
| Learned touches: what earlier runs of a program touched is mapped at its start | `NK_GUESS=0` | 1,000 short programs 9 % (4 to 14), `make` 4 % (-1 to 8) | stays |
| Gifts: calls on an opened file answered in advance | was `NK_GIFT=0` | `grep -r` 10 % (5 to 14), nothing shown elsewhere | gone, with the loss on `grep -r` |
| Gifts: the number of a copied descriptor too | was `NK_COPY=0` | at most 4 %, nothing shown | gone |
| Write rights back for a whole block after a dropped snapshot | was `NK_OWN=0` | at most 1 %, nothing shown | gone |
| Taking write rights away in place instead of unmapping | was `NK_RESTRICT=0` | at most 4 %; starts of `sh` on one CPU 5 % (1 to 9) | gone |

## Measured

`scripts/perf-gate.py --off NAME=0 --rounds 12`: the same program on both sides, alternating, one with the switch; answers checked. 4 cores of an Intel Xeon (virtual machine), nothing else running but the containers the
programs come from. Each number is the time without the shortcut divided by the time with it, with the 95 % interval.

| | `NK_GIFT` | `NK_POOL` | `NK_COPY` | `NK_GUESS` | `NK_OWN` | `NK_RESTRICT` |
|---|--:|--:|--:|--:|--:|--:|
| 1,000 short programs | 1.00 (0.97-1.04) | 1.02 (0.97-1.08) | 1.00 (0.97-1.04) | **1.09** (1.04-1.14) | 0.96 (0.92-1.00) | 1.03 (0.97-1.08) |
| make -j4 | 1.01 | 0.97 (0.94-1.00) | 0.97 (0.93-1.01) | 1.04 (0.99-1.08) | 1.01 (0.99-1.04) | 0.99 (0.95-1.03) |
| Postgres read | 1.01 (0.96-1.05) | **1.96** (1.88-2.04) | 1.04 (0.98-1.10) | 0.98 (0.95-1.02) | 1.01 (0.96-1.06) | 1.04 (1.00-1.08) |
| Postgres write | 1.01 (0.95-1.07) | **1.43** (1.39-1.47) | 1.02 (0.98-1.07) | 1.00 (0.96-1.03) | 1.00 (0.95-1.05) | 0.97 (0.93-1.00) |
| Postgres set up and end | 1.00 | **1.30** (1.26-1.34) | 1.00 (0.97-1.02) | 1.01 (0.96-1.07) | 1.01 (0.97-1.05) | 1.03 (0.99-1.06) |
| Go build | 0.98 | 0.99 (0.97-1.01) | 1.00 (0.97-1.04) | 1.01 (0.99-1.04) | 1.00 (0.97-1.03) | 0.99 (0.96-1.01) |
| tsc on Alpine | 1.00 | **1.11** (1.06-1.15) | 0.99 (0.96-1.03) | 1.02 (1.00-1.05) | 0.98 (0.95-1.01) | 1.02 (1.00-1.04) |
| grep -r over /usr/include, 5x | **1.10** (1.05-1.14) | 0.98 (0.92-1.03) | 1.02 (0.97-1.08) | 1.00 (0.93-1.06) | 1.01 (0.91-1.11) | 0.99 (0.95-1.04) |
| git add, 10x status and diff | 1.02 (0.98-1.05) | 0.98 (0.95-1.02) | 0.98 (0.93-1.03) | 0.98 (0.93-1.04) | 1.00 (0.96-1.04) | 0.98 (0.95-1.01) |
| pytest, 8 files | 1.02 (0.95-1.11) | 0.98 (0.93-1.04) | 1.04 (0.92-1.17) | 1.02 (0.95-1.09) | 0.97 (0.91-1.05) | 0.95 (0.89-1.01) |

**What this does not show:** where an interval reaches above 1.05, a gain of 5 % isn't excluded, only not found. For the three that went this concerns `NK_COPY` on Postgres, grep and pytest, `NK_OWN` on Postgres and grep,
and `NK_RESTRICT` on short programs and Postgres. 

**The first three deletions together** cost nothing that can be shown: the state after them against the one before (9c8b6410), 12 rounds of all ten programs, then 48 of the two that were unclear.

| new / old | |
|---|--:|
| 1,000 short programs, 48 rounds | 1.011 (0.995-1.026) |
| pytest, 48 rounds (12 rounds gave 1.07, 0.99-1.16) | 0.976 (0.949-1.005) |
| make -j4 | 0.985 (0.959-1.011) |
| Postgres read / write | 0.998 (0.934-1.065) / 1.009 (0.967-1.053) |
| Postgres set up and end | 0.975 (0.952-0.999) |
| Go build / tsc | 1.012 (0.989-1.035) / 1.009 (0.988-1.030) |
| grep / git | 0.967 (0.916-1.021) / 0.960 (0.917-1.006) |

## Where gifts gave nothing

Until they were removed. A worker could only put an answer where the guest may write. After a copy, or after the host has looked at the files (`Machine::fs`), all pages are read-only until the guest writes to them itself. A buffer that only `read` fills never gets the
right back, so those reads went to our kernel: slower, not wrong. Rights by the block had hidden this. The control of `hostread` found nothing any more without them, since its buffer was such a one; then the test wrote to it. Since the
removal it doesn't have to: the control is a fault of its own (`PK_OLDFILE=1`).

## The cases they were built for

These ten programs don't contain what two of the three were made for, so that was measured by itself.

| Shortcut | Case | Rounds | Without / with |
|---|---|--:|--:|
| copied descriptors | `grep -r` over 161 directories of Python packages, 5 times, 1 CPU / 4 CPUs | 16 | 0.99 (0.96-1.02) / 1.01 (0.97-1.05) |
| rights in place | 100 starts of `sh`, 1 CPU / 4 CPUs | 16 | 1.05 (1.01-1.09) / 1.03 (0.98-1.08) |
| rights in place | 20 starts of Python, 1 CPU / 4 CPUs | 16 | 1.02 (0.97-1.07) / 1.01 (0.96-1.07) |
| rights for a block | 64 MB written again and again while 400 snapshots are made and dropped, one every 4 ms | 12 | 1.03 (0.94-1.13); 127,600 stops instead of 7,500 |

Earlier reports gave more: copied descriptors 10 to 16 % of grep over Django ([arch-native.md](arch-native.md)), rights in place 25 % of a start of `sh` ([arch-start.md](arch-start.md)). Both were measured on another state of
the engine and another machine; I haven't looked for what has taken the gain away since.

## What the removal of gifts costs

Measured on 26 December 2026 with `scripts/perf-gate.sh --against dea16571 --rounds 12 --cases search,make,short,pg,pytest`: both sides alternating on one machine with 4 CPUs (Xeon at 2.30 GHz), nothing else running. Medians; the ratio is the mean of the rounds' ratios.

| | with gifts | without | without/with | 95 % interval |
|---|--:|--:|--:|---|
| `grep -r` over /usr/include, 5x, ms | 1,992.0 | 2,148.1 | **1.072** | 1.064 to 1.081 |
| `make -j4`, ms | 3,362.4 | 3,368.4 | 0.999 | 0.983 to 1.016 |
| 1,000 short programs, ms | 651.6 | 654.2 | 1.002 | 0.992 to 1.012 |
| Postgres, a write, us | 494.5 | 490.4 | 1.003 | 0.972 to 1.034 |
| Postgres, set up and end, ms | 1,787.5 | 1,794.0 | 0.995 | 0.982 to 1.008 |
| Postgres, a read, us | 98.1 | 98.8 | 0.998 | 0.969 to 1.028 |
| pytest, 8 files, ms | 1,707.8 | 1,711.0 | 1.007 | 0.995 to 1.019 |

**We are slower at reading many small files: 7 % on `grep -r`.** That is a regression by our own rule, and it was accepted for the code that goes: the gate says WORSE and ends with 1. Nothing else measured lost anything beyond the noise. Not measured: go, tsc, git, node, and other hosts.
