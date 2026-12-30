//! The pure decoders of snowglob: what a guest, a helper or a client hands us, as bytes or numbers, turned into typed values or refused.
//! Nothing here reads or writes anything, and there is no unsafe code: what comes in is a slice or a number, what goes out is a value.
//! Overflow checks stay on in release builds (the workspace's Cargo.toml), so an arithmetic slip is a panic, not a wrong value. The
//! proofs about these files run with `verify/edges/kani.py`. See [README.md](../README.md).
#![forbid(unsafe_code)]
pub mod addr;
pub mod calls;
pub mod errno;
pub mod guest;
pub mod place;
pub mod varint;
