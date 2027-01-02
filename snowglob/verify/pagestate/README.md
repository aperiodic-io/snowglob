# pagestate.rs: who has a private page, and is it told when that changes?

`Pages` in [pagestate.rs](../../crates/flurry/src/pagestate.rs) holds the private pages of an address space. Everybody may look at them; only the functions of this file can change which frame is behind a page.

**Proven** with Verus for the file as it is shipped, for all sizes of address spaces and any order of calls, under the [assumptions](../ASSUMPTIONS.md):

1. A page is given out for writing (`write`, `put`, `place`, `renew`, and `read` where it says so) only at the frame that the map has now, and only if nobody else has it: no other address space, no snapshot, no copy of the machine.
2. If the frame behind a page changed, the answer of `write` says `Moved`; `Own`, `Missing` and `Full` mean that nothing changed at all.
3. If a page can't be read, `read`, `write` and `renew` say so and give no place; the pages, how many there are and whose alone each is are as before. It is never taken for a missing one, whose place zeros could take.
4. The copy holds what the page held before. A new page holds what the mapping showed, or zeros.
5. No other page changes, and none is taken for ours alone that wasn't. None that was stops being so, unless all rights to write are said to be gone.
6. After `share_all` parent and child have the same pages, and neither may write to any of them; the same after `freeze`.
7. What somebody remembers of a page still holds if `still` says so: the page is in that frame, and if it was writable, nobody else has it. `catch_up` in follow.rs asks this; before, it compared only the frame, and a page shared since kept its right to write. The other way round it promises an answer for reading only: a wrong "no" for writing costs a page fault, not safety.
8. The count of pages is right, and `write` keeps to the limit of frames.
9. Whatever changes the frame behind a page, makes the first one or drops it, puts the page on the list; `share_all` and `freeze` say that all rights to write are gone, and no change of a page takes that back. No caller can forget it. It stays on the list until `take_told` hands all of it out or somebody says `all_know` for just these pages; a child gets the same list. Beyond 1,024 pieces the list says "all" instead of growing: nobody is charged for it.

`heart.py pagestate` takes about 2 seconds. `heart.py --plant pagestate` puts 54 faults into a copy; 43 must make the proof fail, 3 second doors to the map are found by a search in the file, and 8 ways around it by a search in all others. Real ones among them: `write_ahead` replaced a page without a word, and counted it twice.

**How the file helps.** There is no `DerefMut`, so changing the map elsewhere doesn't compile. Verus doesn't look at functions without a specification, so `heart.py` refuses a new one, and counts the words that give out the map. It also knows the five places that may empty the list, the four that may say `all_know`, who makes a `HostPage`, who keeps a frame, and where other `Pages` may take the place of these. That found one way around it (`poke`) while the code was moved here.

**Not proven**

* That who says `all_know` has changed both tables, and that `catch_up` forgets what is on the list. The [model](../pages/README.md), the traces of real runs and the tests in follow.rs look at that.
* That an address space that runs hears of it: `Hands::flush`. The program `told` (tests/native/guest/own) tests that, with `PK_UNTOLD` as control.
* `PageMap` itself: that it holds what was put in. Its tests compare it with a plain map. That `is_owned` says yes only for a page whose frame and nodes have one reference, and that `insert` makes a new frame's page ours alone, is proven on map.rs ([map/](../map/README.md)), with what is left there.
* `Clone` of a whole machine: `TlbState::share` takes back the write rights.
* `Space::translate` around it: which mapping covers an address and what it allows.
* Shared memory and pages of files.

**Specification:** [spec.rs](spec.rs) and the `verus_spec` lines in the file. Approved by a second reviewer on 25 December 2026, on the condition of that search; it is in now. `still` too, as of 96f676c8. `place`, which is `put` without asking where the page lies, came after that. Item 9 was approved on 26 December (d3d568f4), with nine faults of the second reviewer; the search for full names and replaced `Pages` came from there. Its wider form (ranges, `rights`, `all_know`, `freeze`) was refused the same day at 81033c08: rights that were gone could come back with a change of another page, and such a change could share all other pages without a word. The code did neither. The lines that close both are the second reviewer's (d8e3c98e), with a test for each in follow.rs; the code's side, which didn't write them, approved them with three faults of its own.
