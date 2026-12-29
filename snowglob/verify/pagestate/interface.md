# One owner of page state: the interface (step 2d)

**Built on 26 December 2026, simpler than proposed.** What follows is the proposal; this is what differs:

| Proposed | Built | Why |
|---|---|---|
| `Seen { Here, Later }`, and `Forget` for `Cpu` | every change goes on the list, always; who has changed both tables himself takes it off with `all_know` | one way instead of two, no `dyn` on the first write, and forgetting the call costs a second look instead of an old page |
| a list of pages | a list of ranges, joined if one follows the other; and `rights` for "all rights to write are gone" | `unmap`, `share_all` and `freeze` tell too |
| the list is looked at when an address space is loaded | also before each entry (`K::enter`) | our kernel changes pages of the program that it serves |
| `HostPage` with private fields, a type for frames that can't be cloned | `heart.py` counts who makes a `HostPage` and who keeps a frame | the same places, no new types |
| `Clone` and `Deref` go | they stay | a copy of a machine has only `&self`; `TlbState::share` tells those who may write, with `PK_NOSHARE` as control. `Deref` is for looking |

`write_ahead` leaves its pages on the list, so the repairs in `pool.rs` and `follow.rs` are gone, and the control `PK_OLDREAD` moved from `try_pool` into `catch_up`. What callers still owe is in [ASSUMPTIONS.md](../ASSUMPTIONS.md).

## The proposal

Step 2d of `docs/lab/simplify.md` (on the main branch), from [plan 4.1](../../docs/lab/verification-plan.md). One side (native) writes the code, the other (host kernels) the specification; the other approves and plants faults. Changed on 25 December after the other side's specification (`specification.md` in this folder, a755059d), which goes first where the two differ. The code starts when 2b (shortcuts that expire by themselves) is on the main branch, as both change the same files.

**Done when:** nothing outside of `pagestate.rs` can change the frame behind a private page, or take the right to write, without whoever remembers the old place being told. Going around it doesn't compile.

## Today

The frame behind a page is changed only through `Pages` ([README](README.md)). That those who remember the old place are told is up to each caller:

| Who remembers | How it is told today | Where |
|---|---|---|
| our own translations (`Cpu::tlb`) | `invalidate_page`, `flush_tlb` | `follow.rs`, `pool.rs`, `memsys.rs`, `kern.rs`, `slots_native.rs` |
| what the confined process has mapped (`Shadow`) | `put`, `unmap`, `protect_all` | the same, and `ahead.rs` through a closure |
| a process that isn't running now | a push to `Mm::stale`, which `catch_up` reads later | `kern.rs` (`wrote_to`), `layout.rs`, `lib.rs` |
| copies of the machine | `TlbState::share` | `lib.rs`, `changes.rs` |

Two of our real faults were a caller that forgot one line of this table: `try_pool` (our own translation) and `write_ahead` after going back (the same). `go_ahead` and `try_pool` each have their own repair for it today.

## Proposed

`Pages` keeps the map and the count, and gets the list of what changed. All fields are private.

    pub struct Pages { map: PageMap, present: usize, moved: Moved }   // Moved replaces Mm::stale; no Clone, no Deref

**Whoever changes a page says who remembers it.** Every operation that can change the frame behind a page, or take a right away, wants a `Seen`:

    pub enum Seen<'a> {
        /// The address space is the one that this CPU has. Its translation and its mapping of the page are changed at once.
        Here(&'a mut dyn Forget),
        /// Somebody else changes it. It goes on the list, and the address space hears of it before it runs again.
        Later,
    }
    pub trait Forget { fn forget(&mut self, page: u64); fn forget_range(&mut self, pages: Range<u64>); fn forget_rights(&mut self); }

`Cpu` has `Forget`: it drops its translation and unmaps the page in its `Shadow`, in one function. There is no third variant that means "nobody": an address space that never ran has an empty list, which costs one push.

**`Here` is made in one place**, which compares the number of the address space (`Mm::stamp`) with the one that this CPU stands for, and gives `Later` if they differ. Otherwise the wrong one would forget, and no statement below would notice.

**The list has an end**: beyond 1,024 pages it says "all", and `catch_up` forgets everything of this address space. Today no guest can make it long (a second reviewer, by reading); a call that writes into other processes could.

| Operation | Does | Tells | In place of |
|---|---|---|---|
| `read(page, may_write)` | where it is, and whether it may be written | – | as today |
| `write(page, most, seen)` | the page to write to; copied if shared | if it moved, or is there for the first time | `write` + the callers' `invalidate_page` |
| `put(page, frame, seen)`, `place(..)` | this frame is the page now | always: where there was no private page, the process may have the file's page mapped, or zeros | `put`, `place` |
| `renew(page, frame, below, seen)` | the page in a new frame, with its contents | always | `renew` + the lines after it in `ahead.rs`, `pool.rs`, `follow.rs` |
| `unmap(range, seen)` | the pages are gone | the whole range | `drop_pages` + `flush_range` |
| `move_to(from, to, len, seen)` | `mremap` | both ranges | `Mm::move_pages` |
| `share_all(seen)` | a copy for a child | all rights to write | `share_all` + `protect_all` |
| `for_copy(tlb)`, `freeze(tlb)` | the same pages for a copy of the machine, in a layer of their own if it is a template | the `TlbState`, which it marks as shared | `Clone`, `freeze` + `TlbState::share` |
| `get(page)`, `for_each(range)` | to look at a frame: a type that can't be cloned, so nobody shares a page without a word | – | `Deref` to the map |
| `still(page, frame, writable)` | does what is remembered hold | – | as today |
| `catch_up(cpu)` | brings one address space up to date | from the list, which is empty afterwards | the first half of `follow::catch_up` |

Not in it: `translate`. It decides by the mapping (rights, file, size of the file) which of these to call and stays in `mm.rs`; its one caller for a guest's bytes becomes `guest.rs`, once fcfbb069 is joined. **Files and shared memory** keep `fs.moved_since`. If 2b gives them a number that counts up inside the function that changes them, `Moved` gets the same form, and `catch_up` has one loop instead of two. That is why 2b goes first.

**A place can't be made up.** `Shadow::put` and `Cpu::fill_tlb` take a `HostPage`, whose fields everybody can fill in. They become private, with one `unsafe` constructor; `heart.py` counts its uses, as it does for `Place`.

## What the specification should say

For all address spaces and any order of calls, with `told(page)` for what `Forget` was called with or the list holds:

Lane B's `specification.md` is the text that counts. In short:

1. If the frame behind a page differs before and after an operation, or there is one only before or only after, the page was told.
2. If somebody could write to a page before (`alone`) and may not after, it was told.
3. An operation with `Here` adds nothing to the list; one with `Later` calls nothing.
4. `catch_up` leaves an empty list, and everything that was on it is either forgotten or `still` true, asked with the right that was remembered.
5. The statements of the [README](README.md) stay.

1 and 2 are what isn't proven today and only the [model](../pages/README.md), the traces and the [book](../book/README.md) look at. **What stays unproven:** that `Forget` for `Cpu` does it (it is in `cpu`, with system calls), that the host carries the unmap out before the frame is used again (`limbo`), and that `Here` is made only in its one place (`heart.py` counts it). An address space that **runs** while another CPU changes it with `Later` is told by `K::flush` in `smp.rs` before the lock is given up; that stays a duty of this caller, listed in `ASSUMPTIONS.md`, with a test that has a control.

## Order of the steps

Each is a commit of its own on the newest main, with the same behaviour, up to about 400 lines:

1. `Moved` in `Pages` in place of `Mm::stale`; `catch_up` split. No caller can push any more. *Built: `tell(page)` is still a call that somebody can forget; that ends with step 2.*
2. `Seen` for `renew`, `put`, `write`; the repairs in `pool.rs` and `follow.rs` go.
3. `unmap`, `move_to`, `share_all`, `for_copy`, `freeze`; `flush_range` and `protect_all` lose their callers outside. `Clone` and `Deref` go.
4. `HostPage` with private fields.

**Faults that the proof must notice**, besides those that the second reviewer keeps private: `try_pool` and `write_ahead` without our own translation (both real); `put` that tells only if there was a page; `share_all` that takes the right from the child only; `catch_up` that asks `still` with `writable: false`.

**Tests that decide:** the parts `evil`, `book` and `model` of `test.sh`, with their controls. `PK_OLDREAD` leaves out our own `invalidate_page` in `try_pool`; after step 2 there is no such line, so the control moves into `Forget`. **Speed:** `short`, `make`, `pg`, `copies` and `wake` of `perf-gate.py` against the commit before, and the first write to a page (1.6 µs) by itself: a call through `dyn` there may show, and then `Seen` becomes generic.
