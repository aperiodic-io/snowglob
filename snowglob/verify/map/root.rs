//! What Verus is given: the shipped crates/flake/src/map.rs, its specification, and stand-ins for what it takes from the rest of the crate,
//! which the proof doesn't look at. Nothing of the file is copied. README.md says what is proven.
#![feature(proc_macro_hygiene)]
#![allow(unused, dead_code)]
pub use vstd::prelude;
use vstd::prelude::*;

pub const PAGE_SIZE: usize = 4096;
/// Stand-ins: the slab of nodes, and the frames. Only the functions of map.rs whose bodies are not looked at use them.
#[verus_verify(external)]
mod slab {
    pub struct Slab;
    pub struct Local;
    impl Local {
        pub fn new(_: &'static Slab) -> Local { unimplemented!() }
    }
    impl Slab {
        pub fn new(_: usize, _: usize, _: usize, _: bool) -> Slab { unimplemented!() }
        pub fn ptr(&self, _: u32) -> *mut u8 { unimplemented!() }
        pub fn alloc(&self, _: &'static std::thread::LocalKey<Local>) -> u32 { unimplemented!() }
        pub fn free(&self, _: &'static std::thread::LocalKey<Local>, _: u32) { unimplemented!() }
        pub fn incref(&self, _: u32) { unimplemented!() }
        pub fn decref(&self, _: u32) -> bool { unimplemented!() }
        pub fn unique(&self, _: u32) -> bool { unimplemented!() }
        pub fn count(&self, _: u32) -> u32 { unimplemented!() }
        pub fn give_back(&self) -> usize { unimplemented!() }
        pub fn stats(&self) -> (usize, usize) { unimplemented!() }
    }
}
#[verus_verify(external)]
mod arena {
    pub fn retain_raw(_: u32) { unimplemented!() }
    pub fn release_raw(_: u32) { unimplemented!() }
    pub fn is_unique_raw(_: u32) -> bool { unimplemented!() }
    pub fn count_raw(_: u32) -> u32 { unimplemented!() }
    pub mod limbo {
        pub fn keep_map(_: u32, _: u32) -> bool { unimplemented!() }
    }
}
#[verus_verify(external)]
#[derive(Debug)]
pub struct Unread;
verus! {
/// A frame with one reference of its own.
#[verifier::external_body]
pub struct Frame(u32);
impl Frame {
    /// Its number. Numbers 0 and 1 are never those of a frame: the slab of frames begins at 2.
    #[verifier::external_body]
    pub fn into_raw(self) -> (r: u32) ensures r > 1 { unimplemented!() }
}
}
#[verus_verify(external)]
impl Frame {
    pub fn zeroed() -> Frame { unimplemented!() }
    pub fn copy(&self) -> Result<Frame, Unread> { unimplemented!() }
    pub fn own_ptr(&mut self) -> Result<*mut u8, Unread> { unimplemented!() }
    pub fn index(&self) -> u32 { unimplemented!() }
    pub fn ptr(&self) -> *mut u8 { unimplemented!() }
    pub unsafe fn bytes(&self) -> &[u8; PAGE_SIZE] { unimplemented!() }
}
#[verus_verify(external)]
impl Clone for Frame {
    fn clone(&self) -> Frame { unimplemented!() }
}
#[verus_verify(external)]
pub fn switch(_: &str) -> Result<String, std::env::VarError> { unimplemented!() }

#[path = "../../crates/flake/src/map.rs"]
mod map;
fn main() {}
