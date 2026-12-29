# Who remembers which frame is behind a page of a guest, and when each is told

Written by a second reviewer from the code (commit 44787237), without seeing the other model (`Pages.tla` in this folder, once both branches are together). Native engine only.
Compared afterwards: 7, 8, 10, 11, 13, 15, 17 and the pool in 2b are not in that model, and 1 is told at once there and at the next run in the code.
The truth is in two places: `Mm::pages` for private memory, `Fs` (the page map of an inode) for files, shared memory and
untouched private file pages. Everything below is a memory of an answer of `Space::translate`.

| # | Who | Remembers | Told by, when | If it is not told |
|--:|---|---|---|---|
| 1 | `Cpu::tlb`, one per slot (address space of a machine) | page -> host address, separately for reading and writing | `invalidate_page`, `flush_tlb` at the change; `fill_tlb` also calls 2's `check`; `drop_writable` on all slots at the next run after a copy of the machine (`TlbState::shared`); `flush_tlb` when the slot's `epoch` is not that of `Fs`, or the slot changes its address space | our kernel reads or writes the wrong page for a system call |
| 2 | `Shadow::dirs` | page -> frame, W, X: what the worker's mappings will be when 3 is done | `unmap`, `put`, `check`, `protect_all`, `restrict`, `unmap_quietly` with `unmap_missing`, `empty`, `recycle` | 3 and 4 stay wrong |
| 2a | `Shadow::written` | pages mapped writable since the last `protect_all`: only these are taken back at a copy | filled by `put` and `fill`; emptied by `protect_all` | a page stays writable after a copy |
| 2b | `Shadow::pool` | that all pages of the pool are mapped writable | set to 0 by `unmap` there, `protect_all`, `empty`, `unmap_quietly`; it reaches the lane only with `Go::load`, word 96, at its next stop | the worker hands out a page of the pool that is shared or gone |
| 3 | `Shadow::ops`, then `Stub::queue`, then the command page | changes on their way: `mmap`, `munmap`, `mprotect` with frame numbers | in order; `publish` moves them, `catch_up` carries them out | the order is the only protection: a change that overtakes another leaves the older one |
| 4 | the worker's mappings in the host kernel, its page tables, and the host's own reading ahead around a fault (`POPULATE`) | page -> frame | when `catch_up(n)` has returned for a number not below that of the command | the guest reads or writes a frame that is somebody else's |
| 5 | the processor's own cache of 4, on every CPU that runs a lane of this worker | the same | by the host kernel, within `munmap`/`mprotect` | trusted |
| 6 | a lane that runs guest code now | what it has in registers and in flight | not told: 4 is changed under it, without a stop | see 12 |
| 7 | `Mm::plan` (`Plan::dirs`, `ops`, `hold`) | the pages of an address space that has not run yet, all read-only | replaced by `install` at its first run, with `seen`; then `Mm::stale` and the log of moved file pages (9) say what changed since. `Plan::hold` keeps the frames alive | a copy starts with a page that was replaced before its first run |
| 8 | `Host::armed` and `Shadow::root` | workers that have a template's plan mapped already, for whoever comes | `install` takes one and queues the difference (`differ`) between the template's `dirs` and the copy's; dropped with the plan's `tag` | the copy sees the template's page |
| 9 | `Shadow::seen` with `Fs::moved` | not a translation: how far in the log of replaced file pages this slot has read. Too far behind: all file pages are unmapped | `catch_up` in follow.rs, before the address space is used and, for those that run, in `Hands::flush`. `Seen` names the list, too: with other files everything is forgotten, after a copy all rights to write are | an old page of a file, also of shared memory |
| 10 | `Pages::told` | not a translation: private pages whose place changed, as ranges, all of them beyond 1,024 pieces; and whether rights to write are gone | filled by every function of `Pages` that changes one; `all_know` by who has changed 1 and 2 himself, otherwise emptied by `take_told` in `catch_up`, before each entry and in `Hands::flush` | an old page goes on being read |
| 11 | (gifts: removed on 26 December 2026) | | | |
| 12 | limbo (`release_raw`, one list per thread) | frames that nobody owns any more, and that 4 to 6 may still have | `settle`: after `catch_up` of all in `behind`, `leave_limbo` | the frame is given to another while a lane still has it |
| 13 | a pointer from `page` (guest.rs), `mm_read`, `mm_update`, `gets`, held by our own code during a call | host address of a page | nobody: it holds "until the next operation that changes memory", by discipline of who writes the code | our kernel writes into a page that was replaced a moment ago |
| 14 | `Used` (workers of this machine kept for reuse) and `READY` | nothing should be left: emptied by the last command in their queue, and by `recycle` | the command `munmap` of everything is queued before `reuse`, and carried out before the next `mmap` | the next address space sees the last one's |
| 15 | the slots of a machine that rests (`REST_OF`), or that replaces another (`Procs::adopt`) | 1 to 3 | `adopt` compares every page with `translate`, protects all, and unmaps what differs; without PK_KEEP=1 the workers go too | after going back a guest sees pages from after the snapshot |
| 16 | `Mm::wrote`, `ahead`, `children`, `guess` | page numbers only, no frames | need not be told: each goes through `translate` or `write_ahead` again | time, not data |
| 17 | cold frames (mem/cold.rs) | frame -> where its bytes are | taken away when it is read; must not outlive the frame's number | a new owner of the frame gets old bytes |
| 18 | frame counts (`Frame`, `is_owned`) | whether somebody else has the frame. Not a translation, but every "write in place" rests on it | at each copy; not lowered while the frame is in 12 | two owners write one page |

**No holders, looked at because they could be:** futex waiters (`FutexKey` is address space or inode with an offset, no frame), waiting system calls (they keep guest addresses and translate again when they go on), the vector lists of `readv` and the like (addresses).

**What I would ask a model to show, from reading the code**
* A copy of a machine and the write of another CPU in the same address space: 2a, 2b, 4 and 18 must change in one step as seen by the guest.
* 9 and 10 for an address space that runs on a CPU while another CPU causes the change (`Hands::flush`), not only for one that is about to run.
* 8 with 7: an armed worker was filled from the template, and a page of the template's file was replaced since.
* 13 is the only holder without any mechanism. It is not in the reach of a model of the others; item 6 makes it a type.
