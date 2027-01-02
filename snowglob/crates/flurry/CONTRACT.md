# What the engine promises, and what Linux may use of it

27 December 2026, with the split of `crates/cpu` and `crates/kernel` into these two crates. Approved by nobody yet but its author.

* **`crates/flurry` (`snowglob-flurry`)** runs guest code and owns guest memory: the confined processes and their places, the address spaces and who owns a page, the copy to and from the guest, the CPUs of a machine. All `unsafe` and all calls of the host are here.
* **`crates/crystal` (`snowglob-crystal`)** is what Linux is to its programs: calls, processes, signals, files, sockets, time. `#![forbid(unsafe_code)]`, no `libc`. It depends on the engine, never the other way.

Confinement is a crate of its own, `crates/dome` ([its contract](../dome/CONTRACT.md)): the filters, Landlock, the rights given up, the program of the confined
processes and how the zygote is started. The engine keeps its two doors to it: `procs.rs`, which starts the zygote through `snowglob_dome::zygote::spawn`, checks its
first word and decides by the Landlock level it reached whether guests may run; and `enter.rs`, its side of a stop. Both count as walls (`scripts/risk.txt`).

## The rule

**No sequence of calls that safe code in `snowglob-crystal` can make reads or writes host memory outside of the guest's own pages, or maps a page for a guest that its address space doesn't hold, or one for writing that somebody else has, too.** A mistake in `snowglob-crystal` may give a guest a wrong answer; it must not give it the host. So whatever could break the rule is private to the engine, or takes a type that only the engine makes.

## What Linux gives (the traits it implements)

| Trait | Implemented by | What it says |
|---|---|---|
| `guest::Memory` | `Machine` | where the address spaces, the files and the marks of the confined processes are; how many pages a space may still take; the account after a change; that a CPU must look |
| `guest::Reach` | `K` | the machine, the CPU and the address space of the thread whose call is being answered |
| `smp::System` | `Machine` | the queue, the clocks and the events that the CPUs look at, and one turn of kernel work under the lock |

An implementation that lies (a wrong space, a wrong limit) gives wrong answers or a wrong account, and nothing worse: the engine takes pages from `Pages` alone. `parts` and `spaces` must only lend: see below.

## The doors (what Linux may call)

[SURFACE.md](SURFACE.md) lists every public item with the reason why any use of it is safe; `scripts/surface.py` compares it with what the compiler finds. In short:

| Door | For | What it can't do |
|---|---|---|
| `Hands`, lent for one turn | point at an address space, copy it, take over a stop, forget a range | give out the CPU, its translations or a confined process: all private. `Lent`, the CPU for one access, is good for `Reach` only |
| `Reach::get`, `put`, `piece`, `word`, `words`, `peek`, `gather`, `scatter`, `load_file`, `store_file`; `Memory::mm_read`, `mm_write`, `mm_update` | bytes of the guest | give out a host address, or keep one: a `Piece` is made by the engine, lies in one page, is used up by one copy, and holds the borrow of the machine until then. Nor write to a page that a copy has as well: a `Piece` and `peek` are for reading, and `word`, `words` and `put` ask for a page of the machine's own |
| `Mm` | mappings, and what is known of the pages | change a page or a mapping without the process hearing of it: its pages, its name, its plans and the list of what is to be told are private. Whoever looks at the map of its pages, or copies it, has said so by that |
| `Want`, the answer of a turn | who runs next, where, and on whose behalf | enter a process: the engine does that after the turn, and compares the space once more |
| `Smp`, `Cpus` | run a machine | look at it without the lock, or from inside another one |

`Place`, `Pages`, `Space`, `HostPage`, `Cpu`, `Shadow`, `Procs` and `Slots` have no door. `src/closed.rs` shows each way to them that was open, as a program that must not compile
(the first is that of a review, 27 December 2026, with which safe code mapped 4,095 frames that its machine never had), beside one that must.

**`snowglob_flurry::host`** is for whoever starts the machines: switches of the walls, `Layout` (which believes its caller about the pages he holds), what the host is asked. Linux
may not name it. That, and what `#![forbid(unsafe_code)]` doesn't see (`unsafe` in a macro of another crate, another dependency, `/proc/self/mem` through
`std::fs`, a thread of its own), `scripts/surface.py` refuses, with a planted fault for each. It reads three things, since spellings were got around three times on
27 December 2026 (reviews 3 and 4): the sources; snowglob-crystal as the compiler has it when all macros are gone; and its MIR, where every path is the full one. Of the
standard library it may use what a list there names, so neither the host's time (`Instant` measures, no more) nor its random numbers.
Nor may Linux name a function of snowglob-fs that hands out a page of a file, or a map of them, without the engine hearing of it, or implement a trait to
which snowglob-fs hands pages: which those are, the check reads from the types that rustdoc finds (through aliases, public fields, bounds, callbacks, trait methods
and re-exports under another name, with a planted fault for each); the doors that are let through are listed in it, each with its reason.
Calls through a `dyn` of another crate are seen as calls of the trait, not of what stands behind it. Not seen: code under a `cfg` other than the features `native` and `hostile`, and a safe function of another
crate that does what it shouldn't, which is for whoever reviews that crate.

## What a change must keep

1. Unmaps and protections reach each confined process in the order in which they were decided, and a frame is used again only when every running lane has come that far.
2. A page that moved is told to whoever has it mapped (`Pages::take_told`).
3. A place is wiped before another gets it.
4. Whatever a guest or a confined process can write is checked at every use.

## Open: where the rule still rests on Linux being right

1. **What it takes out of a machine.** Linux may put a page, a file system or an address space of one machine into a `static` during a turn. If another thread lets go of it
   before the turn is over, the frames are free while a process of the first machine may still have them mapped, for as long as the turn lasts. Nothing in `snowglob-crystal` does this,
   and it can't start a thread of its own as long as `scripts/surface.py` holds: this rests on that check and on nothing in the engine.
2. **Bytes.** Linux reads and writes the memory of its machines: whoever writes one that holds two of them can copy from one to the other. No crate boundary prevents that.
3. **The check.** `host`, `std::fs` and the like are kept from Linux by `scripts/surface.py`, not by a type: they stand in crates that others need whole.
4. **Not done yet** (follow-ups of the split, 27 December 2026): `snowglob_flake::at_rest` is an `unsafe fn` now, so host code that calls it says why in a
   `SAFETY` comment, and Linux can't call it at all; what is still open is that such a comment can be wrong, and nothing but review checks it. Since 2 January 2027 one that is wrong about the engine's own machine inside a run is found: `Cpus::run` marks the machine from `begin` to `end` while the engine holds it, and each door of the machine that copies it, stores it or reads its pages asks `Machine::check_rest` on whatever thread it is (control `PK_COPYRUN`). The server's comments can't be caught so: during a run its `Real` holds a stand-in, and `&mut` and `Mutex<Core>` keep its threads off the machine; they are kept by reading. Also open:
   planted faults for a function pointer, a `static`, a `Drop` and `println!` in `scripts/surface.py`; the check on the build as it is shipped, not only on that of the tests.

Closed on 27 December 2026, each with a test that fails without the repair: `Mm::pages`, `all_know` and `all_know_rights` in the hands of Linux (private now, and the changes
write themselves down); a copy of a machine that may be running (`may_copy`: refused unless somebody has said on this thread that it is at rest, which Linux can't, so neither beside its turn nor on
another thread; a review); the marks of two machines swapped, after which one guest ran in what another had left
(`Procs::files`); a piece or a word asked for reading and then
written to, which a copy had as well (`Piece::copy_from`, `word`; a review); an `Arc` of a table's entry, from which safe code could make a second owner (`Table::raw`). `load_file` told `mapped: false` for a mapped file gives wrong
bytes and no more. `send_away` and its list belong to `host`.
