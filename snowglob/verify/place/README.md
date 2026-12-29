# place.rs: nobody gets a place that wasn't wiped

A *place* is what a confined process shares with our kernel: control pages for each lane, and commands. It is used again after its process ended. In December 2026 a place kept what the last guest had left there.

**Proven** with Verus for [place.rs](../../crates/flurry/src/place.rs) as it is shipped, for all numbers of places up to `MOST` and any order of calls, under the [assumptions](../ASSUMPTIONS.md):

1. What `Places::clean` hands out, and with it `take`, has been wiped as a whole, both parts to the last byte, after the last one had it. If the host refuses, it isn't handed out.
2. What `lane` and `commands` give lies inside of these parts, without overlap, and leaves out nothing. So there is no byte that somebody gets and the wiping misses.
3. Places with different numbers share no byte, and lie inside of the mapping.
4. **Nobody else has the same place.** Every place carries a right to its number that exists for the proof only; of each number there is one, and it can't be copied. So a place is at one spot: with a process, in one of the lists, or in the hand of whoever took it out. This holds for places given back, for those the host wouldn't wipe, and for new ones.

`heart.py place` takes about 3 seconds. `heart.py --plant place` puts 19 faults into a copy. 15 must make the proof fail; two, copies of a place that stays in the list, must not even compile; two are found by a search in the file. Two of them are like real ones: only the head of what our kernel writes is wiped (once it was the answers in advance, a third part of a place until 26 December 2026, that stayed), and a used place was handed on as it was.

5. `number` tells the other side the number of this place and no other. **No proof covers the way from there:** that the confined process maps the pages of the number it is told (place number, offset in the memfd: `new_child` in native.rs and the C side).

**How the file helps.** Wiped memory has a type of its own, `Empty`, which only `erase` makes, and a wiped place is a `Clean`, which `begin` uses up. Handing on a place without wiping it doesn't compile outside of this file. Verus shows the rest inside of it. `heart.py place` also counts where the two are made, and refuses a function without a specification that isn't in its list, since Verus skips those.

**Not proven**

* That callers ask only for lanes below `LANES`: they aren't under proof, so `lane` checks it when it runs, and `heart.py` counts the check.
* That `dig` gives a place only after its process has ended, and takes it out of the list: Verus doesn't look into it. A test does, `a_place_waits_for_the_end_of_its_process`. Nor does it look into the list of those the host wouldn't wipe.
* That no place is lost. One that the host refused to wipe and that is put into the wrong list is wiped before its next use all the same.
* **Corrected on 25 December 2026:** point 4 only said that a *new* number is new. The other lane planted a place that is given back and stays in the list, so that two processes get it, and the proof passed. The code never did that.
* `Pages` (looks at single words): Kani, by the other lane.
* `new`, and the counter in `take`: a few lines, by reading. `bury` and `settle`: they don't hand out anything.
* A build with the feature `hostile`, in which PK_NOWIPE=1 takes the wiping away, for the controls. That switch was in the product before, and is no longer.
* What a process does with its pages while it lives, and that the host kernel wipes what it says.

**Specification:** [spec.rs](spec.rs) and the `verus_spec` lines in the file. The other lane approved it on 25 December 2026 on one condition, a specification for `number`; that is in now. The removal of the answers in advance (26 December) took their lines out of it and adds none; approval by the other lane is still to come.
