//! A counting global allocator: what one small input makes a decoder take must stay within a bound.
//! `mark` notes the bytes held and returns them; `grew` says how much more was held at the peak
//! since. One-time allocations (thread stacks, the test harness) fall before the first mark of a
//! test and are not counted against any input.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub struct Counting;

static HELD: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let now = HELD.fetch_add(l.size(), Relaxed) + l.size();
        PEAK.fetch_max(now, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        HELD.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, old: Layout, new: usize) -> *mut u8 {
        match new.cmp(&old.size()) {
            std::cmp::Ordering::Greater => {
                let now = HELD.fetch_add(new - old.size(), Relaxed) + (new - old.size());
                PEAK.fetch_max(now, Relaxed);
            }
            std::cmp::Ordering::Less => {
                HELD.fetch_sub(old.size() - new, Relaxed);
            }
            std::cmp::Ordering::Equal => {}
        }
        System.realloc(p, old, new)
    }
}

/// Notes the bytes held now and returns them; the peak starts from here.
pub fn mark() -> usize {
    let now = HELD.load(Relaxed);
    PEAK.store(now, Relaxed);
    now
}

/// How much more was held at the peak since `mark` returned `since`.
pub fn grew(since: usize) -> usize {
    PEAK.load(Relaxed).saturating_sub(since)
}
