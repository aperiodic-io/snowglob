# What Linux can reach of the engine, and why any use of it is safe

Every public item of `snowglob-flurry`, for [CONTRACT.md](CONTRACT.md). "Safe" means its rule: whatever safe code in `snowglob-crystal` passes in, in whatever order, no
memory of the host is touched and no guest has a page mapped that its machine doesn't hold. A wrong answer, a wrong account and the end of that machine are not
excluded.

`scripts/surface.py` (in `check.sh fast`) compares the first column with what the compiler finds: a new public item needs a row and a reason, and one that is gone has to go
here, too. What must not even compile is in `src/closed.rs`. `host` isn't here: it is for whoever starts the machines, and the same script keeps Linux from naming it.

**A public trait's functions are of two kinds.** What Linux implements can answer wrongly: the right column says why that is all it can do. What the
engine implements for it is a door.

## Memory of guests (`guest`)

| Items | Why |
|---|---|
| `guest::{MAX_RW, pages_up, range, end}` | numbers in, numbers out; proven with Kani |
| `guest::Iov`, `guest::Iov::{one, outside, apart, len, chunk, seek}` | a list of guest addresses with private fields. Nothing is reached with them but through `piece`, which looks each up |
| `guest::Piece`, `guest::Piece::{len, copy_to, push_to, push_to_ring}` | for reading only, as its page may be a copy's too; only the engine makes one, for part of one live page; a copy uses it up and checks the length; it borrows the machine, so that nothing changes under it |
| `guest::Memory`, `guest::Memory::{spaces, spaces_ref, may_own, charge, attend, tlb, seal_all_but}` | implemented by Linux. Pages come from `Pages` and `Fs` of whatever it lends, so another space gives another answer. A page that is given up between the look-up and the use stays live until the turn ends (limbo), and outside of a turn nothing of Linux is called in between |
| `guest::Memory::{mm_read, mm_write, mm_update}` | look each page up in the space they are called for; a stale id is an error |
| `guest::Reach`, `guest::Reach::{M, parts, space}` | implemented by Linux, with a `Lent` that only `Hands` gives, and `parts` is the one way to it: the CPU that is asked is the one that is filled. A translation is kept only if the CPU points at that very space and those very files (`Cpu::is_of`) |
| `guest::Reach::{piece, get, put, put_partial, get_n, get_u32, get_u64, put_u32, put_u64, get_str, get_path, iov, iov_elsewhere, readable, scatter, gather}` | by way of `piece`, for any address and length; `put_partial` stops at the first page that may not be written and says how many bytes were written |
| `guest::Reach::{word, words, peek}` | atomic words in one live page, aligned or refused, as long as the machine is borrowed. Who gets the words themselves gets a page that is this machine's alone; `peek` gives the number |
| `guest::Reach::{load_file, store_file}` | both ends stay inside of one page. Told `mapped: false` for a file that is mapped, the two may be the same page: then its bytes are wrong, which `raw::copy` allows |

## The turn (`hands`)

| Items | Why |
|---|---|
| `hands::Hands`, `hands::Hands.{icount, time_base}` | only the engine makes one, lends it for one turn, and checks everything again after it. The two fields are clocks that only Linux reads |
| `hands::Hands::lend`, `hands::Lent` | the CPU, with a private field and bound to its thread: good for `Reach` only. Before the first `use_mm` it has no translations |
| `hands::Hands::use_mm` | looks at the space, its files and its machine: whatever differs from what the process had is taken from it first |
| `hands::Hands::{foresee, forget, handle, open_pool}` | do nothing unless the CPU points at the space that is named; map only what `Space::translate` gives for it; ranges are cut at `VA_LIMIT` |
| `hands::Hands::fork` | takes the right to write from the parent's process and waits for it before the child exists |
| `hands::Hands::prepare` | maps by a plan that the engine makes from the space itself, for reading |
| `hands::Hands::{flush_tlb, close_pool, pool, allow}` | forget, take away, a number, and an account |
| `hands::Stop`, `hands::Stop::why` | made by the engine from words that it has checked; names a reason |
| `hands::Who`, `hands::Who.{fixed, groups}`, `hands::Who: Clone` | compared, never used as rights: a process that was left behind goes on only for the same `Who` in the same machine |
| `hands::{FS, GS, POOL_MOST, POOL_PAGES, clock}` | constants, and the host's monotonic clock |

## Address spaces (`mm`)

| Items | Why |
|---|---|
| `mm::{PAGE, R, WR, X, SHARED, MAYWRITE, HEAP, STACK, VDSO, NOEXEC, LOCKED, MIN_ADDR, VDSO_VA, VVAR_VA, CLOCK_VA, STACK_TOP, MMAP_TOP, PIE_BASE}` | constants |
| `mm::Vma`, `mm::Vma.{start, end, ino, off, shm, mnt, prot, flags}`, `mm::Vma::{shared, page_of, told}`, `mm::Vma: Clone` | a description; it counts only once `insert` has accepted it |
| `mm::Mm`, `mm::Mm::new` | its mappings, pages, name, plans and lists of what is to be told are private |
| `mm::Mm.{brk0, brk, users, origin, filtered, charged, freed, small, pool_try, full, claimed}` | numbers for Linux's own use; the engine only stores them |
| `mm::Mm.pool` | the engine hands the program only the pool that `open_pool` made |
| `mm::Mm.guess` | pages that may be needed: each is looked up like any other |
| `mm::Mm: Clone` | gets a name, so a process, of its own; no page is alone after it, which both hear before they run. Unless the host or `Smp::with` has said that the machine is at rest, it ends the machine (`may_copy`) |
| `mm::Mm::insert` | refuses what isn't whole pages below `VA_LIMIT`, or overlaps |
| `mm::Mm::{remove, protect, drop_pages, move_pages, release}` | write down what changed, whoever asked; the process hears it before it runs, or, if it runs, before the turn's frames are free |
| `mm::Mm::{show, poke, freeze}` | go by way of `Pages`: a page that somebody else has is copied before it is written to (proven: `verify/pagestate`). Without a mapping over it, nobody sees such a page |
| `mm::clock_word` | returns a raw pointer, whose dereference is unsafe. It makes the page the machine's own first, as a write would (`Fs::page_ptr`), so a write through it changes no copy, and keeps no reference that could make the page look shared |
| `mm::Mm::{set_dontfork, lock, code_changed}` | marks |
| `mm::Mm::pages` | to look at. Who has the map can keep a page, so from there on none counts as alone |
| `mm::Mm::{vmas, find, overlapping, maps_as, maps_ino, inodes, mapped_bytes, list_frames, cost, find_gap, find_gap_below, has_page, first_page, count_pages, own_frames, present, most, file_pages, locked, first_writes, may_move}` | answers |
| `mm::Mm::{enc, dec}` | `dec` takes foreign bytes: ranges, order, rights, the pool and stray pages are checked, and the space is a new one |
| `mm::Note`, `mm::Note: Clone` | why there was no page |

## CPUs (`smp`)

| Items | Why |
|---|---|
| `smp::System`, `smp::System::{Event, nothing, asked, must_stop, on, icount, time_base, now, next_timer, earliest_timer, waiting, pinned, each_waiting, events, news, out_bytes, halted, begin, end, add_busy, count_kept, show}` | implemented by Linux: clocks, queues and wishes. Wrong ones make the machine wait, wake or end. What has to be taken from a process that runs, the engine finds out by itself |
| `smp::System::turn`, `smp::Shift`, `smp::Shift.{i, me, regs, back, stop, again, leave, bare}` | the thread's registers, and what stopped it: values. The CPU's place is found anew, whatever is written there |
| `smp::Want` | a wish: the engine points at the space and compares it once more before the guest runs. No such space ends the machine |
| `smp::Me`, `smp::Me.{cur, start, end}`, `smp::Me: Clone`, `smp::Me: Default` | numbers; its place among the processes is private and cut to what there is |
| `smp::Smp`, `smp::Smp::{new, start, with, freeze, thaw, drive, drive_for, finish, rest, lost, show}` | one machine behind its lock. `with` and the like from inside a turn end the machine (`apart`): its pages would be free too early |
| `smp::Hold`, `smp::Hold::{made, live, adopt}` | counts; `adopt` looks up every page in the new machine and keeps no process that ran for the old one |
| `smp::Cpus`, `smp::Cpus::{new, run}`, `smp::Cpus: Drop` | as `Smp`, for one call |
| `smp::Smp.times`, `smp::{Times, NR, LONGEST, count_call}`, `smp::Times::all`, `smp::Times: Default` | counters; the index is cut |
| `smp::{Tune, tune, crew, ncpu}`, `smp::Tune.{rounds, linger, rest, crew}` | what was set at the start, to read |
| `smp::{Run, OUT_MAX, GONE}`, `smp::Run: Clone` | values |
| `slots::TlbState`, `slots::TlbState::{new, share, is_shared, forget, tables}`, `slots::TlbState: Clone`, `slots::TlbState: Drop` | the mark by which a machine finds its processes again. Under the mark of another, or with other files, it gets none of them (`Procs::files`) |
| `slots::fault` | asks for a switch of the tests; in the product the answer is always no |

## Registers and values

| Items | Why |
|---|---|
| `Regs`, `Regs.{x, f, pc}`, `Regs::{fp_bytes, fp_bytes_mut, fp_used}`, `Regs: Clone`, `Regs: Default`, `RegsPlace` | registers of a guest, which could write anything there itself; the kernel of the host checks them, and it is the confined process that they are loaded in. How many bytes are used is private |
| `RET`, `INSN`, `VA_LIMIT` | constants |
| `Access`, `Access: Clone`, `Exit`, `Exit: Clone` | values |
| `guess::Hints`, `guess::Hints::{begin, end}`, `guess::Hints: Clone`, `guess::Hints: Default`, `guess::Guess`, `guess::Guess: Clone`, `guess::Guess: Default` | lists of page numbers, looked up before use |
| `mem::{Frame, PageMap, MAX_PAGES}` | `snowglob-flake` counts who has a frame, and nothing safe makes one from a number. One that is written to belongs to its only owner |
| `mem::Frame: Clone`, `mem::Frame: Drop`, `mem::Frame::{index, is_unique, zeroed, from_slice}` | reference counts and limbo keep a mapped page live; `zeroed` and `from_slice` fill every byte; the others are numbers |
| `mem::Frame::{assign, ready, ptr, own_ptr, copy, peek, seems_cold, is_cold, cold}` | `ready`, `ptr` and `own_ptr` return a raw pointer, whose dereference is unsafe; `copy` and `peek` read each byte once; cold pages come from a checked `Source`; the others are accounting or hints |
| `mem::Frame::{bytes, read}` | unsafe: the caller keeps the page in memory and nobody writes it while the returned slice is in use; `read` first brings a cold page in |
| `mem::Frame::make_mut` | unsafe: the page is in memory and the caller keeps every other reader and writer away while the returned slice is in use |
| `mem::Frame::{extent, run}` | unsafe: the caller overwrites every returned page before sharing it, reading it or mapping it for a guest |
| `mem::Frame::from_raw` | unsafe: the source is readable for `len` bytes and `len <= PAGE_SIZE` |
| `mem::PageMap: Clone`, `mem::PageMap: Default`, `mem::PageMap::{new, get, own_frames, for_each, diff, freeze, insert, remove, remove_range}` | persistent nodes and frame references are counted; a map obtained from `Mm::pages` or `Fs::pages` is already shared with the engine; replacements and removals go through limbo |
| `mem::PageMap::{own_ptr, is_owned}` | `own_ptr` copies a shared page before returning a raw pointer, whose dereference and cached translations obey the crate contract; `is_owned` is a number |
| `mem::PageMap::get_mut` | unsafe: the page is in memory and the caller keeps every other reader and writer away while the returned slice is in use |
| `mem::{Cost, costs, count_on, counted_on}`, `mem::Cost: Default`, `mem::Cost: Drop`, `mem::Cost::{give, set}` | accounts: a wrong number charges the wrong one |
| `mem::switch` | as `slots::fault` |

## Tables (`util`)

| Items | Why |
|---|---|
| `util::Table`, `util::Table::{get, get_mut, insert, remove, len, iter, raw, from_raw}`, `util::Table: Clone`, `util::Table: Default`, `util::Map`, `util::Map::{get, get_mut, insert, remove, len, iter, keys}`, `util::Map: Clone`, `util::Map: Default` | their one `unsafe` (`own`) needs that nobody else has an `Arc` or `Weak` of an entry: none is shown. A copy of a table is refused like that of `Mm`. At rest it takes no right away by itself: it shares the entries, and every guest enters by `Hands::point`, whose `get_mut` divides the address space (`own`), whose `Copied` then says that no page is alone, which `catch_up` tells the process before it runs (crates/base-server/tests/copies.rs) |
| `util::Weighed`, `util::Weighed::{get_mut, insert, remove, weigh, sweep, weighed}`, `util::Weighed: Clone`, `util::Weighed: Default`, `util::Weighed: Deref`, `util::WeighedMap`, `util::WeighedMap::{get_mut, insert, remove, weigh, weighed}`, `util::WeighedMap: Clone`, `util::WeighedMap: Default`, `util::WeighedMap: Deref` | the same with an account, without `unsafe` of their own |
| `util::{Weight, Listed}`, `util::Weight::{weight, slack, trim}`, `util::Listed::list` | implemented by Linux: numbers for that account |
| `util::{Codec, W, R}`, `util::Codec::{enc, dec}`, `util::W.{out, sink}`, `util::R.{inp, src}`, `util::codec!` | bytes to values, with bounds checked; the macro writes no `unsafe` (`scripts/surface.py`) |
| `util::Rng`, `util::Rng::{new, fill}`, `util::Rng: Clone` | random numbers from a seed |
| `util::FAR`, `trace!` | a constant, and a line for the tests |
