//! A log in memory for the tests of those who use one (feature `fake`): `Place` is sealed, so a fake can't be made outside this crate.
//! On the "disk" is only what somebody waited for, if `works`; without `room` nobody gets a Room without waiting.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

use crate::contract::{Order, Place, Room};

pub struct Log {
    recs: Mutex<Vec<(u64, Vec<u8>)>>,
    durable: AtomicU64,
    cut: AtomicU64,
    /// Whether `commit` works: false, a disk that fails.
    pub works: bool,
    /// Whether there is room now, for `try_room`.
    pub room: bool,
    /// What `drops` says: whether a cut would drop anything.
    pub drops: bool,
}
impl Default for Log {
    fn default() -> Log {
        Log { recs: Mutex::default(), durable: AtomicU64::new(0), cut: AtomicU64::new(0), works: true, room: true, drops: false }
    }
}
impl Log {
    pub fn new(works: bool, room: bool, drops: bool) -> Log {
        Log { works, room, drops, ..Log::default() }
    }
    /// Every record: its position (1, 2, ...) and body.
    pub fn records(&self) -> Vec<(u64, Vec<u8>)> {
        self.recs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// Up to where it was cut (`retire`).
    pub fn cut(&self) -> u64 {
        self.cut.load(Relaxed)
    }
}
impl crate::contract::sealed::Sealed for Log {}
impl Place<(), &[u8]> for Log {
    fn take(&self, _: Room, _: (), b: &[u8]) -> u64 {
        let mut l = self.recs.lock().unwrap_or_else(|e| e.into_inner());
        let at = l.len() as u64 + 1;
        l.push((at, b.into()));
        at
    }
    fn make_room(&self) {}
    fn has_room(&self) -> bool {
        self.room
    }
}
impl Order for Log {
    fn request(&self, _: u64) {}
    fn commit(&self, l: u64) -> bool {
        self.works && {
            self.durable.fetch_max(l, Relaxed);
            true
        }
    }
    fn durable(&self) -> u64 {
        self.durable.load(Relaxed)
    }
    fn on_durable(&self, _: Box<dyn Fn() + Send>) {}
    fn trouble(&self) -> Option<String> {
        None
    }
}
impl crate::wal::Log for Log {
    fn full(&self) -> Option<String> {
        None
    }
    fn end(&self) -> u64 {
        self.recs.lock().unwrap_or_else(|e| e.into_inner()).len() as u64
    }
    fn retire(&self, lsn: u64) {
        self.cut.fetch_max(lsn, Relaxed);
    }
    fn drops(&self, _: u64) -> bool {
        self.drops
    }
    fn ending(&self) {}
    fn stop(&self) {}
}
