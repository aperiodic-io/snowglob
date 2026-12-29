//! What snowglob stores, and how. [`contract`]: what every engine promises (docs/lab/storage-contract.md). The two engines: [`wal`] and
//! [`image`], the log and the files of machines of `--store files`; [`tree`] with [`staged`], machines as references to stored pages,
//! `--store tree`. [`model`] (a feature): a disk that loses power, for tests.
//!
//! What was here before (an append-only log with checkpoints and replication to a second node, which no server used) went in December
//! 2026; it is in the history at 943993ba, as `docs/STORE.md` says.
pub mod contract;
#[cfg(feature = "fake")]
pub mod fake;
pub mod files;
pub mod image;
mod io;
#[cfg(feature = "model")]
pub mod model;
pub mod shared;
pub mod staged;
pub mod tree;
mod util;
mod valid;
pub mod wal;

#[cfg(test)]
#[path = "../../noise.rs"]
mod noise;
#[cfg(test)]
#[path = "../../not_run.rs"]
mod not_run;
