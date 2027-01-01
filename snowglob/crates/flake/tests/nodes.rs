//! The memory of page maps goes back to the host when they are gone: a machine with many files had left it to the server for good.
//! A process of its own, because it looks at what the whole process has.
use snowglob_flake::{give_back_nodes, Frame, PageMap};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Private memory of this process, in KiB.
fn held() -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    s.lines().find_map(|l| l.strip_prefix("RssAnon:")).unwrap().trim().trim_end_matches(" kB").parse().unwrap()
}
/// A map with one page in each of `n` leaves.
fn wide(n: u64) -> PageMap {
    let f = Frame::zeroed();
    let mut m = PageMap::new();
    (0..n).for_each(|i| m.insert(i * 64, f.clone()));
    m
}

#[test]
fn nodes_go_back_to_the_host() {
    const LEAVES: u64 = 200_000;
    let mut kept = wide(1000);
    let start = held();
    let most = std::thread::scope(|s| {
        s.spawn(|| {
            let m = wide(LEAVES);
            let most = held();
            drop(m);
            most
        })
        .join()
        .unwrap()
    });
    assert!(most > start + 45_000, "the test made nothing: {start} to {most} KiB");
    give_back_nodes();
    let left = held();
    assert!(left < start + 8_000, "{start} KiB before, {most} at most, {left} stay");

    // Meanwhile others take nodes and leave them, and nobody finds another's.
    let end = AtomicBool::new(false);
    std::thread::scope(|s| {
        for t in 0..4u64 {
            let end = &end;
            s.spawn(move || {
                let mut round = t;
                while !end.load(Relaxed) {
                    round += 4;
                    let mut m = PageMap::new();
                    (0..3000).for_each(|i| unsafe { m.get_mut(i * 64) }[..8].copy_from_slice(&(round << 32 | i).to_le_bytes()));
                    let copy = m.clone();
                    drop(m);
                    (0..3000).for_each(|i| assert_eq!(unsafe { copy.get(i * 64).unwrap().bytes() }[..8], (round << 32 | i).to_le_bytes()));
                    assert!((0..3000).all(|i| copy.get(i * 64 + 1).is_none()), "a node with something of another");
                }
            });
        }
        (0..300).for_each(|_| _ = give_back_nodes());
        end.store(true, Relaxed);
    });
    assert!((0..1000).all(|i| unsafe { kept.get(i * 64).unwrap().bytes() }.iter().all(|&b| b == 0) && kept.get(i * 64 + 1).is_none()));
    unsafe { kept.get_mut(0)[0] = 1 };
}
