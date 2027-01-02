//! Who runs next. With the native engine each thread has a clock of its own that goes on while it computes. Whoever wakes
//! passes those that compute and are further ahead, but not others that woke: sorted by what they used, threads of a kind would
//! stand next to each other, run at the same time and fight over their locks. A thread that slept doesn't find its clock where
//! it left it, or it would have saved up hours: it is two slices behind the others at most. So it comes first once, and then has
//! its share like everybody else. A thread that is new starts one slice ahead, or a program that starts others without end would
//! keep all the others waiting.
//! The other engine takes them in turn, as the order there is part of what a machine must repeat exactly.
use crate::*;

/// Why a thread waits for a CPU.
#[derive(Clone, Copy, PartialEq)]
pub enum Why {
    Woken,
    New,
    /// It ran just now, or was stopped.
    Again,
}
/// A turn costs at least this, ns. Time stands still while we answer calls, so threads that only wake each other would
/// never pay for anything, and always be first.
#[cfg(feature = "native")]
const TURN: u64 = 10_000;
/// Who is behind by less than this doesn't pass.
#[cfg(feature = "native")]
const NEAR: u64 = kern::SLICE / 2;
#[cfg(feature = "native")]
#[derive(Clone, Copy, Default)]
struct Clock {
    ns: u64,
    /// It waits because it was stopped or is new, not because it woke.
    computes: bool,
}
/// Not part of the state: a machine from storage begins with equal clocks.
#[derive(Clone, Default)]
pub struct Clocks {
    #[cfg(feature = "native")]
    of: std::collections::HashMap<u32, Clock, std::hash::BuildHasherDefault<ByNumber>>,
    /// The clock of whoever was behind the most when it got a CPU. Never goes back.
    #[cfg(feature = "native")]
    now: u64,
}
/// Our own numbers of threads, which no guest chooses, need no hash that withstands an attack. Two or three of them are looked
/// up for each thread that wakes, with the kernel's lock held.
#[cfg(feature = "native")]
#[derive(Default)]
struct ByNumber(u64);
#[cfg(feature = "native")]
impl std::hash::Hasher for ByNumber {
    fn write(&mut self, _: &[u8]) {
        unreachable!("only u32")
    }
    fn write_u32(&mut self, n: u32) {
        self.0 = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}
#[cfg(not(feature = "native"))]
impl Machine {
    pub(crate) fn line_up(&mut self, tid: u32, _: Why) {
        // As in the other engine: SIGCONT may have queued it while it was on the CPU.
        self.runq.retain(|t| *t != tid);
        self.runq.push_back(tid);
    }
}
#[cfg(feature = "native")]
impl Clocks {
    pub fn ran(&mut self, tid: u32, ns: u64) {
        self.of.entry(tid).or_default().ns += ns.max(TURN);
    }
    pub fn gone(&mut self, tid: u32) {
        self.of.remove(&tid);
    }
    /// The same thread under another number: a new clock would be credit for the asking.
    pub fn renamed(&mut self, from: u32, to: u32) {
        if let Some(c) = self.of.remove(&from) {
            self.of.insert(to, c);
        }
    }
    pub fn picked(&mut self, tid: u32) {
        self.now = self.now.max(self.get(tid).ns);
    }
    fn get(&self, tid: u32) -> Clock {
        self.of.get(&tid).copied().unwrap_or_default()
    }
}
#[cfg(feature = "native")]
impl Machine {
    pub(crate) fn line_up(&mut self, tid: u32, why: Why) {
        // SIGCONT queues whoever was stopped, also a thread still on a CPU. Before its turn comes, that CPU may queue it again, or it
        // waits for something and is woken: it keeps one place, the new one.
        self.runq.retain(|t| *t != tid);
        match old() {
            1 => return self.runq.push_back(tid),
            2 => {
                // Also when its time is over before it sleeps again: on a host with much to do that is how it goes.
                let c = self.clocks.of.entry(tid).or_default();
                c.computes = why == Why::New || why == Why::Again && c.computes;
                return if c.computes { self.runq.push_back(tid) } else { self.runq.push_front(tid) };
            }
            _ => {}
        }
        let c = &mut self.clocks;
        let at = c.get(tid).ns.max(if why == Why::New { c.now + kern::SLICE } else { c.now.saturating_sub(2 * kern::SLICE) });
        c.of.insert(tid, Clock { ns: at, computes: why != Why::Woken });
        let past = |t: &u32| {
            let c = c.get(*t);
            c.computes && c.ns > at + NEAR
        };
        let i = self.runq.iter().position(past).unwrap_or(self.runq.len());
        self.runq.insert(i, tid);
    }
    /// Whether nobody waits who is further behind than `tid`.
    pub(crate) fn still_first(&self, tid: u32) -> bool {
        self.runq.front().is_none_or(|f| old() == 0 && self.clocks.get(tid).ns < self.clocks.get(*f).ns)
    }
}
/// For the controls of the tests. PK_FIFO=1: in turn, as it was. 2: whoever woke is first, always, until it sleeps again.
#[cfg(feature = "native")]
fn old() -> u8 {
    static N: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *N.get_or_init(|| snowglob_flurry::mem::switch("PK_FIFO").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}
