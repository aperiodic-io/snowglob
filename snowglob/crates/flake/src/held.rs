//! What takes memory besides pages, and what each thread takes. Both only for limits: nothing is allocated here.
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

/// Threads count in different places, so that they do not wait for each other. Alone, a place can be negative.
#[repr(align(64))]
struct Place(AtomicIsize);
static PLACES: [Place; 16] = [const { Place(AtomicIsize::new(0)) }; 16];
static NEXT: AtomicIsize = AtomicIsize::new(0);
thread_local! {
    static MINE: Cell<usize> = const { Cell::new(usize::MAX) };
    static MADE: Cell<u64> = const { Cell::new(0) };
}
fn add(n: isize) {
    let i = MINE.with(|m| {
        if m.get() == usize::MAX {
            m.set(NEXT.fetch_add(1, Relaxed) as usize % PLACES.len());
        }
        m.get()
    });
    PLACES[i].0.fetch_add(n, Relaxed);
}
/// Bytes that all `Held` stand for.
pub fn held() -> usize {
    PLACES.iter().map(|p| p.0.load(Relaxed)).sum::<isize>().max(0) as usize
}
/// Bytes that this thread has ever taken, in pages and otherwise. It does not go down when they are given back.
pub fn made() -> u64 {
    MADE.with(Cell::get)
}
#[inline]
pub(crate) fn note(bytes: usize) {
    MADE.with(|m| m.set(m.get().wrapping_add(bytes as u64)));
}

/// Stands for memory that its owner takes in the ordinary way. A copy of the owner is as large again.
#[derive(Default)]
pub struct Held(u32);
impl Held {
    pub fn new(bytes: usize) -> Held {
        let n = bytes.min(u32::MAX as usize);
        note(n);
        add(n as isize);
        Held(n as u32)
    }
    pub fn set(&mut self, bytes: usize) {
        if bytes != self.0 as usize {
            *self = Held::new(bytes);
        }
    }
}
impl Clone for Held {
    fn clone(&self) -> Held {
        Held::new(self.0 as usize)
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        if self.0 != 0 {
            add(-(self.0 as isize));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copies_count_and_go() {
        // Other tests run beside this one, but none of them uses it.
        let (before, made0) = (held(), made());
        let mut v: Vec<Held> = (0..100).map(|_| Held::new(1000)).collect();
        let w = v.clone();
        v[0].set(500);
        assert_eq!(held() - before, 199_500);
        // Given back by another thread.
        std::thread::spawn(move || drop(v)).join().unwrap();
        assert_eq!(held() - before, 100_000);
        drop(w);
        assert_eq!((held() - before, made() - made0), (0, 200_500));
    }
}
