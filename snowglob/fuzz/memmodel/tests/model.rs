//! `PageMap` against a `BTreeMap` model, on one thread and with maps handed between threads.
//! `MODEL_SECS` sets the running time of each test (default 10).
use snowglob_flake::{Frame, PageMap, MAX_PAGES};
use std::collections::BTreeMap;
use std::sync::{atomic::{AtomicU64, Ordering::Relaxed}, Mutex};
use std::time::{Duration, Instant};

type Model = BTreeMap<u64, u64>;
struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) % n
    }
}
fn limit() -> Duration {
    Duration::from_secs(std::env::var("MODEL_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(10))
}
fn word(f: &Frame) -> u64 {
    // SAFETY: no guest maps these pages, and whoever holds a map holds it alone: nobody writes the page meanwhile.
    let b = unsafe { f.bytes() };
    let first = u64::from_le_bytes(b[..8].try_into().unwrap());
    // First and last word are always written together.
    assert_eq!(first, u64::from_le_bytes(b[4088..].try_into().unwrap()), "torn or recycled page");
    assert!(b[8..4088].iter().all(|&x| x == 0), "old contents visible");
    first
}
fn page(v: u64) -> [u8; 4096] {
    let mut p = [0; 4096];
    p[..8].copy_from_slice(&v.to_le_bytes());
    p[4088..].copy_from_slice(&v.to_le_bytes());
    p
}
fn step(r: &mut Rng, m: &mut PageMap, o: &mut Model, stamp: u64) {
    let i = match r.below(4) { 0 => MAX_PAGES - 1 - r.below(200), 1 => r.below(64) << 12, _ => r.below(300) };
    match r.below(100) {
        // SAFETY: the map is this thread's alone, and no guest maps its pages.
        0..=44 => { *unsafe { m.get_mut(i) } = page(stamp); o.insert(i, stamp); }
        45..=59 => { m.insert(i, Frame::from_slice(&page(stamp))); o.insert(i, stamp); }
        60..=69 => { m.remove(i); o.remove(&i); }
        70..=77 => {
            let e = (i + r.below(500)).min(MAX_PAGES);
            m.remove_range(i..e);
            o.retain(|k, _| !(i..e).contains(k));
        }
        78 => *m = m.freeze(),
        _ => assert_eq!(m.get(i).map(word), o.get(&i).copied()),
    }
}
fn check(m: &PageMap, o: &Model) {
    let mut seen = Model::new();
    m.for_each(0..MAX_PAGES, |i, f| { seen.insert(i, word(f)); });
    assert_eq!(&seen, o);
}
#[test]
fn threads_share_and_drop_maps() {
    let pool: Mutex<Vec<(PageMap, Model)>> = Mutex::new(vec![Default::default()]);
    let (ops, end) = (AtomicU64::new(0), Instant::now() + limit());
    std::thread::scope(|s| {
        for t in 0..4u64 {
            let (pool, ops) = (&pool, &ops);
            s.spawn(move || {
                let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (t + 1) << 32);
                let mut n = 0u64;
                while Instant::now() < end {
                    let (mut m, mut o) = {
                        let g = pool.lock().unwrap();
                        g[r.below(g.len() as u64) as usize].clone()
                    };
                    for _ in 0..200 { n += 1; step(&mut r, &mut m, &mut o, n << 2 | t); }
                    check(&m, &o);
                    // Replaced maps are dropped here, outside the lock, racing with other threads.
                    let old = {
                        let mut g = pool.lock().unwrap();
                        if g.len() < 16 { g.push((m, o)); None }
                        else { let k = r.below(16) as usize; Some(std::mem::replace(&mut g[k], (m, o))) }
                    };
                    drop(old);
                }
                ops.fetch_add(n, Relaxed);
            });
        }
    });
    for (m, o) in pool.lock().unwrap().iter() { check(m, o); }
    println!("operations: {}", ops.load(Relaxed));
    drop(pool);
    assert_eq!(snowglob_flake::arena_stats().0, 0, "frames leaked");
}
