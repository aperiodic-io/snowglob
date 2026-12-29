//! What Verus is given: the shipped crates/flurry/src/pagestate.rs, its specification, and what is assumed of `PageMap` and `Frame`
//! (crates/flake): the signatures are theirs, the bodies are not looked at. Nothing of the file is copied. README.md says what is proven.
#![feature(proc_macro_hygiene)]
#![allow(unused, dead_code)]
pub use vstd::prelude;
use vstd::prelude::*;

pub mod snowglob_flake {
    use super::*;
    use std::ops::Range;
    pub const PAGE_SIZE: usize = 4096;
    /// Only for a body that isn't looked at.
    #[cfg_attr(verus_keep_ghost, verifier::external)]
    pub mod raw {
        pub unsafe fn copy(_: *const u8, _: *mut u8, _: usize) { unimplemented!() }
    }
    verus! {
    pub const MAX_PAGES: u64 = 0x10_0000_0000;
    /// A page: its frame, and what is in it.
    pub struct Page { pub frame: nat, pub bytes: Seq<u8> }
    /// Where a frame lies.
    pub uninterp spec fn at(frame: nat) -> *mut u8;
    pub open spec fn zeros() -> Seq<u8> { Seq::new(4096, |i: int| 0u8) }

    pub open spec fn inside(m: Map<u64, Page>, s: u64, e: u64) -> Set<u64> { m.dom().filter(|i: u64| s <= i < e) }

    /// The disk doesn't give a page.
    pub struct Unread;
    #[verifier::external_body]
    pub struct Frame { i: u32 }
    impl Frame {
        pub uninterp spec fn page(&self) -> Page;
        /// Nobody else has it.
        pub uninterp spec fn new(&self) -> bool;
        #[verifier::external_body]
        pub fn ptr(&self) -> (r: *mut u8) ensures r == at(self.page().frame) { unimplemented!() }
        #[verifier::external_body]
        pub fn ready(&self) -> (r: Result<*mut u8, Unread>) ensures r matches Ok(p) ==> p == at(self.page().frame) { unimplemented!() }
        #[verifier::external_body]
        pub fn index(&self) -> (r: u32) ensures r == self.page().frame { unimplemented!() }
    }
    #[verifier::external_body]
    pub struct PageMap { i: u32 }
    impl PageMap {
        pub uninterp spec fn pages(&self) -> Map<u64, Page>;
        /// It has this page, and nobody else has it.
        pub uninterp spec fn has_alone(&self, i: u64) -> bool;
        pub uninterp spec fn frames(&self) -> nat;
        #[verifier::external_body]
        pub fn own_frames(&self) -> (r: usize) ensures r == self.frames() { unimplemented!() }
        #[verifier::external_body]
        pub fn get(&self, idx: u64) -> (r: Option<&Frame>)
            ensures r is None <==> !self.pages().contains_key(idx), r matches Some(f) ==> f.page() == self.pages()[idx]
        { unimplemented!() }
        #[verifier::external_body]
        pub fn is_owned(&self, idx: u64) -> (r: bool)
            ensures r ==> self.has_alone(idx) && self.pages().contains_key(idx)
        { unimplemented!() }
        /// It panics if the number is too high.
        #[verifier::external_body]
        pub fn insert(&mut self, idx: u64, f: Frame)
            ensures idx < MAX_PAGES, final(self).pages() == old(self).pages().insert(idx, f.page()), f.new() ==> final(self).has_alone(idx),
                final(self).frames() <= old(self).frames() + 1, forall|j: u64| j != idx ==> (#[trigger] final(self).has_alone(j) <==> #[trigger] old(self).has_alone(j))
        { unimplemented!() }
        #[verifier::external_body]
        pub fn remove_range(&mut self, r: Range<u64>)
            ensures final(self).pages() == old(self).pages().remove_keys(inside(old(self).pages(), r.start, r.end)),
                forall|j: u64| #[trigger] final(self).has_alone(j) ==> old(self).has_alone(j),
                forall|j: u64| !(r.start <= j < r.end) && #[trigger] old(self).has_alone(j) ==> final(self).has_alone(j)
        { unimplemented!() }
    }
    }
    // Named only in functions whose bodies are not looked at.
    #[verus_verify(external)]
    impl PageMap {
        pub fn own_ptr(&mut self, _: u64) -> Result<*mut u8, Unread> { unimplemented!() }
        pub fn freeze(&self) -> PageMap { unimplemented!() }
        pub fn for_each(&self, _: Range<u64>, _: impl FnMut(u64, &Frame)) { unimplemented!() }
    }
    #[verus_verify(external)]
    impl Clone for PageMap {
        fn clone(&self) -> PageMap { unimplemented!() }
    }
}
#[path = "../../crates/flurry/src/pagestate.rs"]
mod pagestate;
fn main() {}
