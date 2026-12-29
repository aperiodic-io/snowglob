//! How long a commit takes: `commits DIR WRITERS SECONDS [PAUSE_US]`. Each writer changes one page of its own machine per commit, which is durable
//! on return. Prints commits per second, p50 and p99 in microseconds. At the end the store is opened again, and every machine must be right.
use snowglob_storage::tree::{Op, Put, Tree};
use std::time::{Duration, Instant};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let num = |i: usize| a.get(i).map_or(0, |n| n.parse::<u64>().unwrap());
    let dir = std::path::Path::new(&a[1]).join("commits");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.join("store");
    Tree::create(&d, "bench", 256 << 20).unwrap();
    let t = Tree::open(&d, "bench").unwrap();
    let t0 = Instant::now();
    let l: Vec<(u64, Vec<u32>)> = std::thread::scope(|s| {
        let l: Vec<_> = (1..=num(2))
            .map(|m| {
                let t = &t;
                s.spawn(move || {
                    let (mut n, mut l) = (0u64, vec![]);
                    while t0.elapsed() < Duration::from_secs(num(3)) {
                        n += 1;
                        let mut p = [m as u8; 4096];
                        p[..8].copy_from_slice(&n.to_le_bytes());
                        let parent = t.head(m);
                        let b = Instant::now();
                        let changes = [(n % 64, Some(&p))];
                        t.apply(&[Op::Put(Put {
                            machine: m,
                            parent: parent.as_ref(),
                            changes: &changes,
                            meta: &n.to_le_bytes(),
                            account: None,
                        })])
                        .unwrap();
                        l.push(b.elapsed().as_micros() as u32);
                        if num(4) > 0 {
                            std::thread::sleep(Duration::from_micros(num(4)));
                        }
                    }
                    (n, l)
                })
            })
            .collect();
        l.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let took = t0.elapsed().as_secs_f64();
    drop(t);
    let t = Tree::open(&d, "bench").unwrap();
    for (m, (n, _)) in (1..).zip(&l) {
        let s = t.head(m).unwrap();
        assert_eq!(s.meta(), n.to_le_bytes());
        let mut right = false;
        t.load(&s, |_| true, |k, p| right |= k == n % 64 && p[..8] == n.to_le_bytes()).unwrap();
        assert!(right, "machine {m}");
    }
    drop(t);
    let mut all: Vec<u32> = l.into_iter().flat_map(|l| l.1).collect();
    all.sort_unstable();
    println!("{:.0} {} {}", all.len() as f64 / took, all[all.len() / 2], all[all.len() * 99 / 100]);
    std::fs::remove_dir_all(dir).unwrap();
}
