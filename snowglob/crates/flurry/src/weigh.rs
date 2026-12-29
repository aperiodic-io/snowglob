//! What the mappings of confined processes cost the host: page tables, records in the host's kernel, and lists in ours. A guest
//! decides how many there are by looking at memory that it never wrote, which the limit of its machine doesn't count.
//! All of it is a copy of what our kernel knows anyway. So a machine that is at its limit loses mappings, which come back when
//! they are used, and no program ever sees an error for it.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use snowglob_flake::{counted_on, Cost};

/// Bytes for a piece of 2 MB in which anything is mapped: a page table of the host, and our list of its pages.
pub(crate) const PIECE: u64 = 4096 + 2112;
/// For the first of 512 such pieces: a page table one level up. Any piece may be the first.
pub(crate) const UPPER: u64 = 4096;
/// For one mapping: the host's record (192 bytes) and its place in the index of records.
pub const MAPPING: u64 = 256;
/// For a command that is waiting, or part of a plan.
pub(crate) const COMMAND: u64 = 64;

/// What a confined process costs the host before anything is mapped in it: its record, two stacks in the host's kernel, descriptors,
/// and the tables of our own code in it. Measured 165 KiB on Linux 6.18; it is counted on whoever uses the process.
pub(crate) const PROCESS: u64 = 192 << 10;

/// Bytes of all machines, and of what belongs to none yet.
static ALL: AtomicU64 = AtomicU64::new(0);
/// What a machine may have even when there is nothing left, and what goes without saying.
pub(crate) const LITTLE: u64 = 1 << 20;
/// From here on a machine gets no more than an equal part of it: a sixteenth of the host's memory. The machines together, which are
/// one tenant's, can then have twice that at most, if some took theirs before the others came.
/// PK_MAPPED: MB, for tests.
fn most() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    *N.get_or_init(|| {
        if let Some(n) = snowglob_flake::switch("PK_MAPPED").ok().and_then(|v| v.parse::<u64>().ok()) {
            return n << 20;
        }
        // SAFETY: all zeros is a valid value, and the call fills it in.
        let i = unsafe {
            let mut i: libc::sysinfo = std::mem::zeroed();
            libc::sysinfo(&mut i);
            i
        };
        (i.totalram as u64 * i.mem_unit as u64 / 16).max(256 << 20)
    })
}
/// PK_WEIGHTLESS=1, the control of the tests: nothing is ever too much.
fn off() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| snowglob_flake::switch("PK_WEIGHTLESS").is_ok_and(|v| v == "1"))
}
/// PK_TARDY: ms that the thread which empties processes waits before each, for tests: no limit may depend on its speed.
pub(crate) fn tardy() -> u64 {
    static N: OnceLock<u64> = OnceLock::new();
    *N.get_or_init(|| snowglob_flake::switch("PK_TARDY").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}
fn part() -> u64 {
    LITTLE.max(most() / super::machines())
}
/// Ask the host once, at the start: threads that run guests may not.
pub fn start() {
    most();
    off();
    tardy();
}
/// Bytes that mappings cost now, for all machines.
pub fn all() -> u64 {
    ALL.load(Relaxed)
}

/// What one machine has.
#[derive(Default)]
pub(crate) struct Account {
    /// What the host spends at this moment.
    n: AtomicU64,
    /// And when everything that is decided has been done: a process with 30,000 mappings takes 30 ms to empty, for which
    /// nobody waits.
    soon: AtomicU64,
    limit: AtomicU64,
}
impl Account {
    /// For a machine with so much memory: a quarter more, and never less than 32 MB, as a hundred small processes need it too.
    /// Measured: Postgres with 200 connections takes 1 MB for each. With an eighth it lost half its speed in a machine of 1 GB.
    pub fn allow(&self, memory: u64) {
        self.limit.store((memory / 4).max(32 << 20), Relaxed);
    }
    fn limit(&self) -> u64 {
        match self.limit.load(Relaxed) {
            // Nobody said how much memory it has.
            0 => 32 << 20,
            n => n,
        }
    }
    pub(crate) fn now(&self) -> u64 {
        self.n.load(Relaxed)
    }
    pub(crate) fn soon(&self) -> u64 {
        self.soon.load(Relaxed)
    }
    /// Whether this and `more` bytes are too much, for the machine or for all of them.
    pub(crate) fn over(&self, more: u64) -> bool {
        let n = self.soon() + more;
        !off() && (n > self.limit() || all() + more > most() && n > part() || self.late())
    }
    /// So much waits to be unmapped that the machine must wait for it, or it would have no limit: a quarter more than it may, or
    /// than its part when all of them together have a quarter too much. One thread empties the processes of all machines, and no limit
    /// may depend on how fast it is.
    pub(crate) fn late(&self) -> bool {
        let n = self.now();
        !off() && (n > self.limit() / 4 * 5 || all() > most() / 4 * 5 && n > part() / 4 * 5)
    }
    /// How much one process may have while the machine has too much: with nothing at all it would never get anywhere.
    pub fn share(&self) -> u64 {
        (self.limit() / 8).min(if all() > most() { part() / 8 } else { u64::MAX }).max(LITTLE)
    }
}
/// For what belongs to no machine: plans of snapshots and processes prepared for them. They have a quarter of everything.
pub(crate) fn nobody() -> &'static Arc<Account> {
    static A: OnceLock<Arc<Account>> = OnceLock::new();
    A.get_or_init(|| {
        let a = Account::default();
        a.limit.store(most() / 4, Relaxed);
        Arc::new(a)
    })
}

/// Bytes on an account for as long as this exists.
pub struct Weight {
    n: u64,
    soon: u64,
    on: Arc<Account>,
    /// The same for the key whose machine it is. What is about to go doesn't count there any more.
    cost: Cost,
}
impl Weight {
    pub(crate) fn new(on: &Arc<Account>, n: u64) -> Weight {
        let mut w = Weight { n: 0, soon: 0, on: on.clone(), cost: Cost::default() };
        w.cost.give(w.whose());
        w.set(n, n);
        w
    }
    /// The number of the key for which this thread works, if it is a machine's.
    fn whose(&self) -> u16 {
        if Arc::ptr_eq(&self.on, nobody()) {
            0
        } else {
            counted_on()
        }
    }
    /// What it is now, and what it will be.
    pub(crate) fn set(&mut self, n: u64, soon: u64) {
        let by = n.wrapping_sub(self.n);
        self.on.n.fetch_add(by, Relaxed);
        ALL.fetch_add(by, Relaxed);
        self.on.soon.fetch_add(soon.wrapping_sub(self.soon), Relaxed);
        (self.n, self.soon) = (n, soon);
        self.cost.set(n);
    }
    /// It goes; how soon is for the host to say.
    pub fn leave(&mut self) {
        self.set(self.n, 0);
        self.cost.set(0);
    }
    pub fn get(&self) -> u64 {
        self.n
    }
    /// From now on it is somebody else's.
    pub(crate) fn give(&mut self, to: &Arc<Account>) {
        if !Arc::ptr_eq(&self.on, to) {
            let (n, soon) = (self.n, self.soon);
            self.set(0, 0);
            self.on = to.clone();
            self.cost.give(self.whose());
            self.set(n, soon);
        }
    }
}
impl Default for Weight {
    fn default() -> Weight {
        Weight::new(nobody(), 0)
    }
}
impl Drop for Weight {
    fn drop(&mut self) {
        self.set(0, 0);
    }
}

/// Commands of a confined process that wait, and what the process weighs. It never weighs less than it does: more counts from
/// the moment it is decided, and less only when the host has done it.
pub(crate) struct Queue<T> {
    ops: Vec<T>,
    /// The number of the last command.
    pub(crate) last: u64,
    pub(crate) weight: Weight,
    /// The most it will weigh while the commands are carried out that wait now.
    peak: u64,
}
impl<T> Default for Queue<T> {
    fn default() -> Queue<T> {
        Queue { ops: vec![], last: 0, weight: Weight::default(), peak: 0 }
    }
}
impl<T> Queue<T> {
    /// More commands, and what the process will weigh after them.
    pub(crate) fn push(&mut self, ops: &mut Vec<T>, then: u64) {
        self.last += ops.len() as u64;
        self.ops.append(ops);
        self.peak = self.peak.max(then);
        let most = self.weight.get().max(self.peak + self.ops.len() as u64 * COMMAND);
        self.weight.set(most, then);
    }
    /// To be carried out now: the commands, the number of the last, and what the process weighs then.
    pub(crate) fn take(&mut self) -> (Vec<T>, u64, u64) {
        self.peak = self.weight.soon;
        (std::mem::take(&mut self.ops), self.last, self.weight.soon)
    }
    /// What `take` gave has been done.
    pub(crate) fn done(&mut self, then: u64) {
        let more = if self.ops.is_empty() { 0 } else { self.peak + self.ops.len() as u64 * COMMAND };
        self.weight.set(then.max(more), self.weight.soon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_process_weighs_what_it_has_until_the_host_took_it_away() {
        let a = Arc::new(Account::default());
        let mut q = Queue::<u8> { weight: Weight::new(&a, 0), ..Default::default() };
        q.push(&mut vec![1, 2], 5000);
        assert_eq!(a.now(), 5000 + 2 * COMMAND);
        let (_, _, then) = q.take();
        q.push(&mut vec![3], 0); // unmapped again, but nobody did it yet
        q.done(then);
        assert_eq!((a.now(), a.soon()), (5000 + COMMAND, 0), "the unmapping waits, and the pages are still there");
        let (_, _, then) = q.take();
        q.done(then);
        assert_eq!(a.now(), 0);
        q.push(&mut vec![4], 700);
        let b = Arc::new(Account::default());
        q.weight.give(&b);
        assert_eq!((a.now(), b.now(), b.soon()), (0, 700 + COMMAND, 700));
        drop(q);
        assert_eq!((b.now(), b.soon()), (0, 0));
    }
    #[test]
    fn a_machine_has_a_quarter_of_its_memory() {
        let a = Account::default();
        a.allow(1 << 30);
        assert!(!a.over(256 << 20) && a.over((256 << 20) + 1));
        a.allow(64 << 20);
        assert!(!a.over(32 << 20) && a.over((32 << 20) + 1));
    }
    /// While a first batch is being carried out, much is mapped and all of it taken away again. The host will have all of it for
    /// a moment, so it counts until then.
    #[test]
    fn what_comes_and_goes_in_one_batch_counts() {
        let a = Arc::new(Account::default());
        let mut q = Queue { ops: vec![], last: 0, weight: Weight::new(&a, 0), peak: 0 };
        q.push(&mut vec![1], 100);
        let first = q.take();
        q.push(&mut vec![2], 5000);
        q.push(&mut vec![3], 0);
        q.done(first.2);
        assert!(a.now() >= 5000, "{} counted, and 5000 are about to be mapped", a.now());
        assert_eq!(a.soon(), 0);
        let second = q.take();
        assert!(a.now() >= 5000, "it is being mapped just now");
        // What comes meanwhile starts from what there is after the batch.
        q.push(&mut vec![4], 300);
        q.done(second.2);
        assert_eq!(a.now(), 300 + COMMAND);
        let third = q.take();
        q.done(third.2);
        assert_eq!((a.now(), a.soon()), (300, 300));
    }
}
