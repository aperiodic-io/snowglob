//! What Verus is given: the shipped crates/flurry/src/place.rs, the specification it refers to, and stand-ins for the few names that
//! it takes from native.rs. Nothing of the file is copied. README.md says what is proven.
#![feature(proc_macro_hygiene)]
#![allow(unused, dead_code)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::Mutex;
use std::time::Instant;
use vstd::prelude::*;

// The shipped crates/flake/src/raw.rs; the proof uses nothing of it.
#[verus_verify(external)]
#[path = "../../crates/flake/src/raw.rs"]
mod raw;
mod snowglob_flake {
    pub(crate) use crate::raw;
}

// The shipped crates/seal/src/place.rs, for functions that the proof doesn't look into. Kani shows what they answer (edges/README.md).
#[verus_verify(external)]
#[path = "../../crates/seal/src/place.rs"]
mod wire_place;
mod snowglob_seal {
    pub(crate) use crate::wire_place as place;
}

const VA_LIMIT: u64 = place::abi::VA_LIMIT;
/// Stand-ins. The proof uses nothing of them.
#[verus_verify(external)]
#[derive(Default)]
pub struct Weight(u64);
#[verus_verify(external)]
impl Weight {
    pub fn get(&self) -> u64 {
        self.0
    }
    pub fn set(&self, _: u64, _: u64) {}
    pub fn leave(&mut self) {}
}
#[verus_verify(external)]
fn memfd(_: &str, _: usize) -> OwnedFd {
    unimplemented!()
}
#[verus_verify(external)]
fn map(_: &OwnedFd, _: usize) -> *mut u8 {
    unimplemented!()
}
#[verus_verify(external)]
fn gone(_: &OwnedFd, _: i32) -> bool {
    unimplemented!()
}

#[path = "../../crates/flurry/src/place.rs"]
mod place;
fn main() {}
