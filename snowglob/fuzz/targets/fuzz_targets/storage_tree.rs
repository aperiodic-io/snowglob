#![no_main]
//! `storage/src/tree.rs`: the tree store's records. A SUPER block place, an END note, a log
//! batch's header and the records of a batch (STATE, HEAD, DROP, MARK, GEN) are decoded from raw
//! bytes: no panic, no hang, a damaged or foreign record is refused and left alone. One input takes
//! no more than `input_max` bytes: every count is paid for by input bytes before memory is reserved
//! for it.
use libfuzzer_sys::fuzz_target;
use snowglob_storage::tree::fuzz::{batch_head, batch_records, end_note_of, super_place};

#[path = "../alloc.rs"]
mod alloc;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// What one round may take for an input of `n` bytes: the name a SUPER place carries (bounded by
/// the input), the records a batch holds (each paid for by input bytes) and the batch header's
/// copy. Four times the input and 64 KiB cover them.
fn input_max(n: usize) -> usize {
    n.saturating_mul(4).saturating_add(64 << 10)
}

fuzz_target!(|data: &[u8]| {
    let m = alloc::mark();
    // A SUPER block place: the note, the block count and the name, if the checksum holds.
    let _ = super_place(data);
    // An END note of 36 bytes.
    let _ = end_note_of(data);
    // A log batch's 32-byte header at every position the input could hold one.
    for pos in [0u64, 4096, u64::from_le_bytes(data.get(..8).map_or([0; 8], |b| b.try_into().unwrap()))] {
        let _ = batch_head(data, pos);
    }
    // The records of a batch: the input after a 32-byte header, as the recovery path reads them.
    if data.len() > 32 {
        let _ = batch_records(&data[32..]);
    }
    let _ = batch_records(data);
    assert!(alloc::grew(m) <= input_max(data.len()), "tree round of {} bytes took {} bytes", data.len(), alloc::grew(m));
});
