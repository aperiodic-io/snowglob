//! What a program touches when it starts, so that the next run gets it with fewer stops. Only page numbers are kept, no
//! contents: they say where to look, and the answer comes from the files and mappings of the run that asks.
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::Access;
use snowglob_fs::Ino;

/// Pages written, and pages first read or executed, that are kept for one program.
pub(crate) const MOST: usize = 1024;
/// Programs remembered.
const PROGRAMS: usize = 256;

#[derive(Clone, Default)]
struct Hint {
    runs: u32,
    writes: Arc<Vec<u64>>,
    reads: Arc<Vec<u64>>,
}
/// Of one machine. Not part of its state.
#[derive(Clone, Default)]
pub struct Hints(Arc<BTreeMap<Ino, Hint>>);

/// Of one address space.
#[derive(Clone, Default)]
pub struct Guess {
    /// The program, if this run is watched to learn from it.
    learn: Ino,
    seen: Vec<u64>,
    writes: Vec<u64>,
    reads: Vec<u64>,
    /// There is a new mapping since the last look.
    pub(crate) news: bool,
}
fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !snowglob_flake::switch("NK_GUESS").is_ok_and(|v| v == "0"))
}
impl Hints {
    /// A run of `exe` begins. The first two runs are watched, and later one in 32: what programs need changes.
    pub fn begin(&mut self, exe: Ino) -> Guess {
        if !on() {
            return Guess::default();
        }
        let m = Arc::make_mut(&mut self.0);
        if m.len() >= PROGRAMS && !m.contains_key(&exe) {
            m.clear();
        }
        let h = m.entry(exe).or_default();
        h.runs += 1;
        if h.runs <= 2 || h.runs.is_multiple_of(32) {
            return Guess { learn: exe, ..Guess::default() };
        }
        Guess { writes: h.writes.to_vec(), reads: h.reads.to_vec(), news: true, ..Guess::default() }
    }
    /// A run is over that wrote `wrote`, in this order.
    pub fn end(&mut self, g: &Guess, wrote: &[u64]) {
        if g.learn == 0 {
            return;
        }
        let once = |v: &[u64]| {
            let mut v = v[..v.len().min(MOST)].to_vec();
            v.sort_unstable();
            v.dedup();
            v
        };
        let (mut w, r) = (once(wrote), once(&g.seen));
        if let Some(h) = Arc::make_mut(&mut self.0).get_mut(&g.learn) {
            if h.runs == 2 {
                w.retain(|p| h.writes.binary_search(p).is_ok());
            }
            (h.writes, h.reads) = (Arc::new(w), Arc::new(r));
        }
    }
}
impl Guess {
    /// The guest was stopped by a fault here.
    pub(crate) fn saw(&mut self, page: u64, acc: Access) {
        if self.learn != 0 && acc != Access::Write && self.seen.len() < MOST {
            self.seen.push(page);
        }
    }
    /// What may be possible now and was not before.
    pub(crate) fn due(&mut self) -> Option<(Vec<u64>, Vec<u64>)> {
        let any = std::mem::take(&mut self.news) && !(self.writes.is_empty() && self.reads.is_empty());
        any.then(|| (std::mem::take(&mut self.writes), std::mem::take(&mut self.reads)))
    }
    pub(crate) fn keep(&mut self, writes: Vec<u64>, reads: Vec<u64>) {
        (self.writes, self.reads) = (writes, reads);
    }
}
