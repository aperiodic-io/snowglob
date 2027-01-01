//! Templates from a file: an image, booted, filled, warmed and sealed, ready to be forked.
//!
//! A [`Recipe`] is an image and a list of steps. A [`Builder`] runs them; after each step the machine,
//! running processes and open databases included, is settled, sealed and stored under a hash of
//! everything that went into it. The next build starts from the last step whose hash is known.
//!
//! ```no_run
//! let recipe = snowglob_scene::Recipe::load("postgres/template.toml".as_ref())?;
//! let builder = snowglob_scene::Builder::new("/var/cache/snowglob".into())?;
//! // The images are local to this build and shared with no running machine outside it.
//! let t = unsafe { builder.build(&recipe)? };
//! let machine = t.fork([1; 32]); // use a secret, random seed
//! # Ok::<(), snowglob_scene::Error>(())
//! ```
//! The file format and the reasons behind it are in `docs/TEMPLATES.md`.
#![deny(unsafe_code)]

mod builder;
mod error;
mod files;
#[cfg(test)]
#[path = "../../noise.rs"]
mod noise;
mod pg;
mod recipe;
mod sql;
mod store;
mod vm;
mod watch;

pub use builder::{Builder, Report, Template};
pub use error::{Error, Result};
pub use pg::Pg;
pub use recipe::{Action, Recipe, Step};
pub use store::{RandomUse, Service};
pub use vm::{Halt, Vm};
