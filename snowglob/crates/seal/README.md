# snowglob-seal: the pure decoders

What a guest, a confined helper or a client hands us is hostile input. This crate holds the code that turns such bytes and numbers
into typed values, or refuses them: functions of a slice or a number, with no input or output, no unsafe code and no other crate of
ours. Its release build keeps overflow checks on. The proofs about it run with `verify/edges/kani.py` (crate `snowglob-seal`).

* [`addr`](src/addr.rs): which addresses the host may connect to for a guest (the broker) or a pull (mold): ranges, the forms of
  IPv6 that carry an IPv4 address, the operator's permits. Which addresses are this host's own is asked of the kernel by the caller.
* [`calls`](src/calls.rs): which command of a batch the worker refused, from the count it gives back.
* [`errno`](src/errno.rs): the errors of Linux by their numbers, which every refusal of a guest's value is.
* [`guest`](src/guest.rs): the starts and lengths of a guest's calls: whole pages, ranges, ends below a top, lists of buffers
  walked a page at a time. Where a piece of a page lies and what is copied there stays in the engine's `guest.rs`, with its pointers.
* [`place`](src/place.rs): where in the pages shared with a confined process a word or some bytes may lie.
* [`varint`](src/varint.rs): numbers as LEB128 varints, with and without a sign, and bytes taken in order, of which files and
  stored machines are made.

The broker's language (`net/src/proto.rs`) stays in snowglob-net: two of its messages are JSON, and serde may not be below the kernel's
crates, which use this one (`scripts/surface.py`, BUILT).

What reads the bytes (sockets, the shared pages, the memory of a guest) stays in the crates that own them; they call this one.
