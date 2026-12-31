//! Outbound networking for guests: off by default, and only to hosts the operator allows.
//!
//! `docs/NETWORK.md` has the design. Two halves live here, and neither knows the guest kernel:
//!
//! * For the worker, which runs guests: [`Names`] answers the guest's DNS queries with made-up addresses,
//!   and [`proto`] is the language it speaks with the broker.
//! * The [`broker`], a process of its own: it decides, resolves, connects, relays, counts, logs, and adds
//!   secrets. It trusts neither the guest, nor the remote server, nor (beyond the tenant's policy) the worker.
#![deny(unsafe_op_in_unsafe_fn)]
pub mod addr;
pub mod audit;
pub mod broker;
pub mod ca;
mod dial;
mod dns;
mod filter;
mod hello;
#[doc(hidden)]
pub mod http;
mod leak;
pub mod ledger;
mod limits;
mod name;
#[cfg(test)]
#[path = "../../noise.rs"]
mod noise;
#[cfg(test)]
#[path = "../../not_run.rs"]
mod not_run;
pub mod policy;
pub mod process;
pub mod proto;
use snowglob_dome::broker as sandbox;
pub use walls::libraries;
mod secret;
pub use snowglob_dome::walls;

pub use dns::{Names, Target, RESOLVER};
pub use hello::{server_name, BadHello};
pub use limits::{Limits, Questions, SESSION};
pub use name::Name;
pub use policy::{Effective, Operator, Policy};
#[doc(hidden)]
pub use secret::fuzz_secret;
pub use secret::Secret;

/// Why a connection was not made or was cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No rule allows this name or address on this port.
    NotAllowed,
    /// Every address the name has is one we never connect to.
    Blocked,
    /// The name has no address.
    NoSuchHost,
    /// Too many connections, too fast, or no bytes left.
    Limit,
    /// The audit log could not be written.
    Audit,
    /// Too many different destinations: each costs a line of the audit log.
    Many,
    Refused,
    Unreachable,
    TimedOut,
}

impl Refused {
    /// What `connect` returns in the guest (Linux numbers, the same on all our hosts and guests).
    pub fn errno(self) -> i32 {
        match self {
            Refused::NotAllowed | Refused::Blocked | Refused::Audit => 13, // EACCES
            Refused::NoSuchHost | Refused::Unreachable => 113,             // EHOSTUNREACH
            Refused::Limit | Refused::Many => 99, // EADDRNOTAVAIL. After EAGAIN callers wait, and find no error the second time
            Refused::Refused => 111,              // ECONNREFUSED
            Refused::TimedOut => 110,             // ETIMEDOUT
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Refused::NotAllowed => "not allowed by the policy",
            Refused::Blocked => "address is blocked",
            Refused::NoSuchHost => "name has no address",
            Refused::Limit => "limit reached",
            Refused::Audit => "audit log not writable",
            Refused::Many => audit::MANY,
            Refused::Refused => "connection refused",
            Refused::Unreachable => "unreachable",
            Refused::TimedOut => "timed out",
        }
    }
}
