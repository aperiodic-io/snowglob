//! What a client talks to, and nothing behind it: no machine, no engine, no Linux of ours. Everything here reads what a client
//! sends, which is hostile input: it is checked once, here, and what comes out is a type that can't be wrong. See
//! [README.md](../README.md).
pub mod api;
pub mod auth;
pub mod door;
pub mod front;
pub mod http;
pub mod json;
pub mod keys;
pub mod pace;
pub mod util;
