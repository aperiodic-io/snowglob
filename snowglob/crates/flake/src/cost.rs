//! What the host spends on somebody besides frames: processes that run its programs, and their page tables. It is counted in pages
//! beside the frames, so whoever limits those limits this too.
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};

use crate::slab::bits::net_add;
use crate::PAGE_SIZE;

static BY: [AtomicI64; 1 << 16] = [const { AtomicI64::new(0) }; 1 << 16];
static ALL: AtomicI64 = AtomicI64::new(0);

/// Pages that are counted on somebody for as long as this exists.
#[derive(Default)]
pub struct Cost {
    n: i64,
    on: u16,
}
impl Cost {
    fn add(&mut self, n: i64) {
        BY[self.on as usize].fetch_add(n, Relaxed);
        ALL.fetch_add(n, Relaxed);
        self.n += n;
    }
    /// So many bytes from now on. What this thread adds to somebody or takes back is in `net`, as with frames.
    pub fn set(&mut self, bytes: u64) {
        let more = bytes.div_ceil(PAGE_SIZE as u64) as i64 - self.n;
        if more != 0 {
            self.add(more);
            if self.on != 0 {
                net_add(more);
            }
        }
    }
    /// It is somebody else's from now on, who gets all of it at this moment.
    pub fn give(&mut self, to: u16) {
        if self.on != to {
            let n = self.n;
            self.add(-n);
            self.on = to;
            self.add(n);
            net_add(if to == 0 { -n } else { n });
        }
    }
}
impl Drop for Cost {
    fn drop(&mut self) {
        self.add(-self.n);
    }
}
/// Pages: all, those counted on `n`, and those counted on others, not on nobody.
pub fn costs(n: u16) -> (usize, usize, usize) {
    let of = |n: u16| BY[n as usize].load(Relaxed);
    let (all, own, nobody) = (ALL.load(Relaxed), of(n), if n == 0 { 0 } else { of(0) });
    // Read one after the other while others add and take away.
    (all.max(0) as usize, own.max(0) as usize, (all - own - nobody).max(0) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net;
    #[test]
    fn what_is_given_away_counts_on_the_other() {
        let mut c = Cost::default();
        c.set(5000);
        assert_eq!((costs(65_000).1, costs(65_001).1), (0, 0));
        let before = net();
        c.give(65_000);
        assert_eq!((costs(65_000).1, net() - before), (2, 2), "whoever gets it grows by it");
        assert!(costs(65_001).2 >= 2 && costs(65_000).0 >= 2);
        c.set(4096);
        assert_eq!((costs(65_000).1, net() - before), (1, 1));
        c.give(65_001);
        assert_eq!((costs(65_000).1, costs(65_001).1), (0, 1));
        drop(c);
        assert_eq!(costs(65_001).1, 0);
    }
}
