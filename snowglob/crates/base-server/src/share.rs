//! What each session holds on the server's disk, and how much it and all sessions of one key may.
//!
//! A session holds its own pages (of its files, its memory and its named checkpoints, as far as they differ from what it was made
//! of) and those of every copy point between it and its image, which stay as long as it does. A key holds what its sessions wrote,
//! each page once however many copies share it, until nobody refers to it any more.
//!
//! The last fifth of a share is only for commands, so that whoever is in it can still clean up: no copies, no named checkpoints, no
//! uploads. Beyond it nothing more is stored, except a state that needs less than the stored one.
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex};

pub use snowglob_storage::tree::Account;

use crate::util::lock;

/// A page, as it is counted.
pub const PAGE: u64 = 4096;

fn mib(n: u64) -> String {
    format!("{:.1} MiB", n as f64 / (1 << 20) as f64)
}
fn room_for_copies(max: u64) -> u64 {
    max - max / 5
}

#[derive(Default)]
pub struct Share {
    /// The key it is counted on. None: nobody's, such as one made on the command line.
    pub key: Option<Arc<Account>>,
    /// Whether that happens here. A tree does it itself, page by page.
    here: bool,
    /// Bytes of its own, and of what it was made of.
    own: AtomicU64,
    below: u64,
    /// 0: no limit.
    max: u64,
    /// Why its last state was not stored.
    why: Mutex<Option<String>>,
}
impl Share {
    pub fn new(key: Option<Arc<Account>>, here: bool, below: u64, max_mib: u64) -> Share {
        Share { key, here, own: AtomicU64::new(0), below, max: max_mib.saturating_mul(1 << 20), why: Mutex::default() }
    }
    /// A share of the same key for `own` bytes that are no session's any more, until it is dropped.
    pub fn beside(&self, own: u64) -> Share {
        let s = Share::new(self.key.clone(), self.here, 0, 0);
        s.set(own);
        s
    }
    pub fn key_id(&self) -> &str {
        self.key.as_ref().map_or("", |k| k.id())
    }
    pub fn own(&self) -> u64 {
        self.own.load(Relaxed)
    }
    pub fn max(&self) -> u64 {
        self.max
    }
    pub fn all(&self) -> u64 {
        self.below + self.own()
    }
    /// Whether its next state, with `own` bytes, fits into its own share. What needs less than the last one always does.
    fn mine(&self, own: u64) -> Result<(), String> {
        let need = self.below + own;
        if self.max > 0 && need > self.max && own >= self.own().max(1) {
            return Err(format!("this session needs {} on the server's disk and may have {}", mib(need), mib(self.max)));
        }
        Ok(())
    }
    pub fn key_full(&self) -> String {
        let k = self.key.as_ref();
        let (id, used, max) = k.map_or(("", 0, 0), |k| (k.id(), k.used(), k.max()));
        format!("the sessions of {id} hold {} on the server's disk and may have {}", mib(used), mib(max))
    }
    /// The same, and for the share of its key: `fresh` bytes are new and `gone` no longer needed. For a store that counts itself.
    pub fn fits(&self, own: u64, fresh: u64, gone: u64) -> Result<(), String> {
        self.mine(own)?;
        if self.key.as_ref().is_some_and(|k| !k.fits(fresh, gone)) {
            Err(self.key_full())
        } else {
            Ok(())
        }
    }
    /// Take what the next state needs, if it fits. One at a time for each session.
    pub fn take(&self, own: u64) -> Result<(), String> {
        self.mine(own)?;
        let old = self.own();
        if let Some(k) = self.key.as_ref().filter(|_| self.here) {
            if own > old && !k.take(own - old, 0) {
                return Err(self.key_full());
            }
            k.sub(old.saturating_sub(own));
        }
        self.own.store(own, Relaxed);
        *lock(&self.why) = None;
        Ok(())
    }
    /// It holds this much from now on.
    pub fn set(&self, own: u64) {
        let old = self.own.swap(own, Relaxed);
        if let Some(k) = self.key.as_ref().filter(|_| self.here) {
            k.add(own);
            k.sub(old);
        }
        *lock(&self.why) = None;
    }
    pub fn add(&self, n: u64) {
        self.own.fetch_add(n, Relaxed);
        if let Some(k) = self.key.as_ref().filter(|_| self.here) {
            k.add(n);
        }
    }
    pub fn refused(&self, why: String) {
        *lock(&self.why) = Some(why);
    }
    pub fn why(&self) -> Option<String> {
        lock(&self.why).clone()
    }
    /// Why this session may not be copied or added to at the moment.
    pub fn no_growth(&self) -> Option<String> {
        let (all, max) = (self.all(), self.max);
        if max > 0 && all >= room_for_copies(max) {
            return Some(format!(
                "this session holds {} on the server's disk; the last fifth of {} is only for commands",
                mib(all),
                mib(max)
            ));
        }
        self.key.as_deref().and_then(no_more)
    }
    /// The whole share is used.
    pub fn spent(&self) -> Option<String> {
        let (all, max) = (self.all(), self.max);
        if max > 0 && all >= max {
            return Some(format!("this session holds {} on the server's disk and may have {}", mib(all), mib(max)));
        }
        self.key.as_ref().filter(|k| k.max() > 0 && k.used() >= k.max()).and_then(|k| no_more(k))
    }
}
/// Why this key may not make sessions at the moment.
pub fn no_more(k: &Account) -> Option<String> {
    (k.max() > 0 && k.used() >= room_for_copies(k.max())).then(|| {
        format!(
            "the sessions of {} hold {} on the server's disk; the last fifth of {} is only for commands",
            k.id(),
            mib(k.used()),
            mib(k.max())
        )
    })
}
impl Drop for Share {
    fn drop(&mut self) {
        if let Some(k) = self.key.as_ref().filter(|_| self.here) {
            k.sub(self.own());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const M: u64 = 1 << 20;

    #[test]
    fn a_key_counts_what_its_sessions_hold() {
        let k = Arc::new(Account::new("key_a", 10 * M));
        let (a, b) = (Share::new(Some(k.clone()), true, 0, 0), Share::new(Some(k.clone()), true, 0, 0));
        a.set(3 * M);
        b.set(4 * M);
        a.set(2 * M);
        a.add(M);
        assert_eq!(k.used(), 7 * M);
        assert!(a.no_growth().is_none() && a.spent().is_none());
        assert!(a.fits(7 * M, 4 * M, 0).unwrap_err().contains("key_a"));
        // Less than before always fits, however full it is.
        b.set(9 * M);
        assert!(a.no_growth().unwrap().contains("key_a") && a.spent().is_some());
        assert!(a.fits(M, 1, 2 * M).is_ok());
        drop(b);
        assert_eq!(k.used(), 3 * M);
        drop(a);
        assert_eq!(k.used(), 0);
    }
    #[test]
    fn what_it_was_made_of_counts_for_a_session() {
        let s = Share::new(None, true, 6 * M, 10);
        s.set(M);
        assert!(s.no_growth().is_none());
        assert!(s.fits(5 * M, 4 * M, 0).unwrap_err().contains("11.0 MiB"));
        s.set(5 * M);
        assert!(s.fits(5 * M, 0, 0).is_err() && s.fits(4 * M, M, 2 * M).is_ok());
        assert!(s.spent().is_some());
    }
}
