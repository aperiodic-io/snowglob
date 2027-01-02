#![no_main]
//! `mold/src/config.rs`: the image manifest's config. The fuzz input is parsed as JSON and checked
//! as `ImageConfig::from_json` checks it: no panic, no hang, NUL bytes refused, ports bounded,
//! `argv` answers. One input takes no more than `input_max` bytes: the parsed value and the config
//! follow from the input's size.
use libfuzzer_sys::fuzz_target;

#[path = "../alloc.rs"]
mod alloc;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// What one parse may take for an input of `n` bytes: the JSON value, the `ImageConfig` built from
/// it (env, entrypoint, cmd, labels, each paid for by input bytes) and the `argv` copy. Four times
/// the input and 64 KiB cover them.
fn input_max(n: usize) -> usize {
    n.saturating_mul(4).saturating_add(64 << 10)
}

fuzz_target!(|data: &[u8]| {
    let m = alloc::mark();
    let _ = snowglob_mold::fuzz_config(data);
    assert!(alloc::grew(m) <= input_max(data.len()), "manifest parse of {} bytes took {} bytes", data.len(), alloc::grew(m));
});
