# Which log counts at a start: the second look

26 December 2026, on aa2a604b. **Not approved as it stood: one real fault, outside of what the proof looks at.** Both faults below are repaired in the commits that brought this page and its correction; somebody else looks at the repairs.

## The first fault: numbers that come again

`END` and `SUPER` also say `mark`: contents of states with lower numbers are on the disk, so a start doesn't look at them. Two things didn't fit together:

* A start gave out state numbers from the highest one found in the log. After a rewrite of the log, which leaves out dropped states, or if the last record was lost, that is lower than `mark`: numbers came again.
* `END` is written without a flush. After a loss of power it can be the one from before the last start, with the old, higher `mark` and the same log.

So: a server starts, works, and loses power before the system has written `END` back (up to about 30 seconds), while a change is under way whose record arrives without its contents. The next start takes the contents for present. **The machine is at a state nobody was told of, whose pages can't be read, and what was acknowledged before is gone** (rule 3). No damage is needed.

`a_note_from_before_the_last_start_says_nothing_of_later_states` (tests/tree.rs) builds this disk and failed on aa2a604b; the same disk with a fresh `END` was right there. Repair: numbers go on from `mark` at least. The format stays.

Why nobody saw it: the model has `mark: 0` everywhere and the proofs use only the first half of what `reached` returns. `power.rs` takes `END` for flushed, and cuts the power in the first life of a store and while it opens, never in work after a second start.

## The model of the disk

| Real disk | In the author's model | In `second` (valid.rs) |
|---|---|---|
| a write torn, or missing | yes, as unreadable or not there | the same |
| writes in another order | only what `tree.rs` leaves open; each waits for the one before | the same: assumed, `power.rs` tries it |
| `END` old | yes, two values | any value |
| lengths in older notes, the older log | fixed numbers (7, 9, half) | any that fit together |
| logs further apart than one number, as after a crash within a rewrite | no | yes |
| one place in `SUPER` older, or a log with fewer batches | not by itself | yes |
| a rewrite torn over the older log | no | yes; with the newer log's third batch, which `compact` sees to |
| `mark` | no | **no**: the test above, nothing for all values |
| a flush that lies, two damages, a whole older directory | no, and said so | no |

All ten proofs of `second` pass: the honest crash for numbers up to 2^62, each damage for numbers up to 255.

## The second fault: a rewrite over the older log

**Corrected on 26 December, 05:55 UTC.** This page called it a gap (`CUT`) and no objection, as it needs a crash and a damage together. Our rule since then: a gap is closed by the input that lies in it, or by showing that there is none. There is one.

The log was switched, nothing written since, and the next rewrite was cut off over the older log. If `SUPER` is now as it was before the switch, a start took what was left of the older log. If only its last batch was hit, no later batch gave the hole away: **an older state, without a word**. `a_log_that_is_written_over_is_not_gone_back_to` (tests/tree.rs) builds this disk and failed on 827b1c35.

Repair: `compact` writes the third batch of a log, which proves that it counts, before it writes over the one before. That costs one flush for each rewrite. The model has it as `whole || third`; without that assumption `second_older_0` to `_3` fail. A start that leaves out the end of a log rewrites without it: a batch there would vouch for contents that are missing. The first version of the repair did that, and `power.rs` found it.

## Planted faults

Six that the author didn't know, against all tests of the crate:

| Fault | Noticed by |
|---|---|
| `reached` says that all contents are there | `power.rs`; **not by the proofs** |
| `mark` one too high | `power.rs` |
| `SUPER` names the new log before its second batch | `power.rs` |
| two batches count as three | nothing. Harmless: with the second batch the log has everything |
| a rewrite doesn't skip the number of an unnamed log | nothing. Harmless as far as I see: the random number tells them apart |
| a log counts in either file | nothing. Harmless: the numbers are compared as well |

For the fourth the controls of `power.rs` weren't run to their end (time limit); the other tests were.

## Left to do, not a condition

`power.rs`: work after a second start, and an `END` that may be any earlier one. That would have found the fault by itself.
