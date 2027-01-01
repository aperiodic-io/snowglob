//! Cost of cloning a sealed template and dirtying some of its pages.
use snowglob_flake::*;
use std::{hint::black_box, time::Instant};
fn main() {
    prefault(20_000);
    let mut t = PageMap::new();
    (0..8000).for_each(|i| unsafe { t.get_mut(i * 3) }[0] = 1);
    let t = t.freeze();
    for d in [0u64, 1, 10, 64, 400] {
        let mut best = f64::MAX;
        for _ in 0..200 {
            let s = Instant::now();
            for _ in 0..50 {
                let mut m = t.clone();
                (0..d).for_each(|i| unsafe { m.get_mut(i * 3) }[0] = 2);
                black_box(&m);
            }
            best = best.min(s.elapsed().as_nanos() as f64 / 50.0);
        }
        println!("clone + dirty {d:>3} pages + drop: {best:>9.0} ns (best of 200)");
    }
}
