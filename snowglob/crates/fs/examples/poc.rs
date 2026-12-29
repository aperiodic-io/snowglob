//! Data-structure bake-off behind docs/lab/fs.md. `cargo run --release -p snowglob-fs --example poc`
#![allow(dead_code)]
use std::hint::black_box as bb;
use std::sync::Arc;
use std::time::Instant;
#[path = "../src/dir.rs"]
mod dir;
#[path = "../src/radix.rs"]
mod radix;
// Errno, which types.rs re-exports from crates/seal, is not used here.
#[allow(unused_imports)]
#[path = "../src/types.rs"]
mod types;
use radix::Radix;
use types::{Ino, Kind};

type Inode = Arc<[u64; 24]>;

fn rng() -> impl FnMut(u64) -> u64 {
    let mut s = 0x9E3779B97F4A7C15u64;
    move |n| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    }
}
/// Best of 5, ns per op.
fn t(n: usize, mut f: impl FnMut()) -> f64 {
    (0..5)
        .map(|_| {
            let s = Instant::now();
            f();
            s.elapsed().as_nanos() as f64 / n as f64
        })
        .fold(f64::MAX, f64::min)
}

macro_rules! table {
    ($name:expr, $n:expr, $new:expr, $ins:expr, $get:expr, $upd:expr) => {{
        let mut m = $new;
        for i in 0..$n as u64 {
            $ins(&mut m, i, Arc::new([i; 24]));
        }
        let mut r = rng();
        let ks: Vec<u64> = (0..100_000).map(|_| r($n as u64)).collect();
        let get = t(ks.len(), || {
            for &k in &ks {
                bb($get(&m, k));
            }
        });
        let clone = t(100_000, || {
            for _ in 0..100_000 {
                bb(m.clone());
            }
        });
        let upd = t(ks.len(), || {
            for &k in &ks {
                $upd(&mut m, k);
            }
        });
        // First write after a snapshot: every node on the path is shared.
        let cow = t(2000, || {
            for &k in &ks[..2000] {
                let snap = m.clone();
                $upd(&mut m, k);
                bb(snap);
            }
        });
        // A session: clone the template, touch 50 inodes, drop. On 1 and 4 threads.
        let sess = |th: usize| {
            let s = Instant::now();
            std::thread::scope(|sc| {
                for x in 0..th {
                    let (m, ks) = (&m, &ks);
                    sc.spawn(move || {
                        for i in 0..1000 {
                            let mut c = m.clone();
                            for j in 0..50 {
                                $upd(&mut c, ks[(x * 7919 + i * 50 + j) % ks.len()]);
                            }
                        }
                    });
                }
            });
            s.elapsed().as_micros() as f64 / 1000.0
        };
        println!(
            "| {:<22} | {:>6} | {:>6.1} | {:>5.1} | {:>6.1} | {:>7.0} | {:>7.1} | {:>7.1} |",
            $name,
            $n,
            get,
            clone,
            upd,
            cow,
            sess(1),
            sess(4)
        );
    }};
}
fn tables() {
    println!("| inode table | n | get ns | clone | update in place | update after snapshot | session x1 us | session x4 us |\n|---|---|---|---|---|---|---|---|");
    for n in [2_000usize, 100_000] {
        fn touch(i: &mut Inode) {
            Arc::make_mut(i)[3] += 1;
        }
        table!(
            "own radix F=16",
            n,
            Radix::<Inode, 16>::default(),
            |m: &mut Radix<Inode, 16>, k, v| {
                m.insert(k, v);
            },
            |m: &Radix<Inode, 16>, k| m.get(k).unwrap()[1],
            |m: &mut Radix<Inode, 16>, k| touch(m.get_mut(k).unwrap())
        );
        table!(
            "own radix F=32",
            n,
            Radix::<Inode, 32>::default(),
            |m: &mut Radix<Inode, 32>, k, v| {
                m.insert(k, v);
            },
            |m: &Radix<Inode, 32>, k| m.get(k).unwrap()[1],
            |m: &mut Radix<Inode, 32>, k| touch(m.get_mut(k).unwrap())
        );
        table!(
            "own radix F=64",
            n,
            Radix::<Inode, 64>::default(),
            |m: &mut Radix<Inode, 64>, k, v| {
                m.insert(k, v);
            },
            |m: &Radix<Inode, 64>, k| m.get(k).unwrap()[1],
            |m: &mut Radix<Inode, 64>, k| touch(m.get_mut(k).unwrap())
        );
        type H = imbl::HashMap<u64, Inode>;
        table!(
            "imbl HashMap",
            n,
            H::new(),
            |m: &mut H, k, v| {
                m.insert(k, v);
            },
            |m: &H, k| m.get(&k).unwrap()[1],
            |m: &mut H, k| touch(m.get_mut(&k).unwrap())
        );
        type O = imbl::OrdMap<u64, Inode>;
        table!(
            "imbl OrdMap",
            n,
            O::new(),
            |m: &mut O, k, v| {
                m.insert(k, v);
            },
            |m: &O, k| m.get(&k).unwrap()[1],
            |m: &mut O, k| touch(m.get_mut(&k).unwrap())
        );
        type V = imbl::Vector<Inode>;
        table!(
            "imbl Vector",
            n,
            V::new(),
            |m: &mut V, _k, v| {
                m.push_back(v);
            },
            |m: &V, k| m.get(k as usize).unwrap()[1],
            |m: &mut V, k| touch(m.get_mut(k as usize).unwrap())
        );
        // Immutable flat base + radix delta: what snowglob-fs uses.
        #[derive(Clone)]
        struct Two {
            base: Arc<Vec<[u64; 24]>>,
            delta: Radix<Inode, 16>,
        }
        table!(
            "flat base + radix 16",
            n,
            Two { base: Arc::new((0..n as u64).map(|i| [i; 24]).collect()), delta: Radix::default() },
            |_: &mut Two, _k, _v| {},
            |m: &Two, k| m.delta.get(k).map_or_else(|| m.base[k as usize][1], |i| i[1]),
            |m: &mut Two, k| {
                if m.delta.get(k).is_none() {
                    let v = Arc::new(m.base[k as usize]);
                    m.delta.insert(k, v);
                }
                touch(m.delta.get_mut(k).unwrap())
            }
        );
    }
}

macro_rules! dirs {
    ($name:expr, $n:expr, $T:ty, $ins:expr, $get:expr, $rm:expr, $iter:expr) => {{
        let names: Vec<Vec<u8>> = (0..$n).map(|i| format!("{}{i}.py", ["base", "pg_filenode", "x"][i % 3]).into_bytes()).collect();
        let reps = (20_000 / $n).max(1);
        let ins = t(names.len() * reps, || {
            for _ in 0..reps {
                let mut d = <$T>::default();
                for (i, n) in names.iter().enumerate() {
                    $ins(&mut d, n, i as u64);
                }
                bb(&d);
            }
        });
        let mut d = <$T>::default();
        for (i, n) in names.iter().enumerate() {
            $ins(&mut d, n, i as u64);
        }
        let get = t(names.len() * reps, || {
            for _ in 0..reps {
                for n in &names {
                    bb($get(&d, n));
                }
            }
        });
        let cow = t(500, || {
            for i in 0..500 {
                let snap = d.clone();
                let n = &names[i * 31 % $n];
                $rm(&mut d, n);
                let s2 = d.clone();
                $ins(&mut d, n, 1);
                bb((snap, s2));
            }
        }) / 2.0;
        let iter = t(names.len() * reps, || {
            for _ in 0..reps {
                bb($iter(&d));
            }
        });
        println!("| {:<26} | {:>6} | {:>6.1} | {:>6.1} | {:>8.0} | {:>5.1} |", $name, $n, get, ins, cow, iter);
    }};
}
fn directories() {
    println!("| directory | n | lookup ns | insert in place | change after snapshot | iterate/entry |\n|---|---|---|---|---|---|");
    type Name = Arc<[u8]>;
    for n in [12usize, 200, 1000, 50_000] {
        type D = dir::Dir;
        dirs!(
            "hash trie, flat leaves",
            n,
            D,
            |d: &mut D, n: &Vec<u8>, i| d.insert(n, i, Kind::File).unwrap(),
            |d: &D, n: &Vec<u8>| d.get(n),
            |d: &mut D, n: &Vec<u8>| {
                d.remove(n);
            },
            |d: &D| d.iter_from(0).map(|e| e.ino).sum::<u64>()
        );
        type O = imbl::OrdMap<Name, Ino>;
        dirs!(
            "imbl OrdMap<name>",
            n,
            O,
            |d: &mut O, n: &Vec<u8>, i| {
                d.insert(n[..].into(), i);
            },
            |d: &O, n: &Vec<u8>| d.get(&n[..]).copied(),
            |d: &mut O, n: &Vec<u8>| {
                d.remove(&n[..]);
            },
            |d: &O| d.iter().map(|e| *e.1).sum::<u64>()
        );
        type H = imbl::HashMap<Name, Ino>;
        dirs!(
            "imbl HashMap<name>",
            n,
            H,
            |d: &mut H, n: &Vec<u8>, i| {
                d.insert(n[..].into(), i);
            },
            |d: &H, n: &Vec<u8>| d.get(&n[..]).copied(),
            |d: &mut H, n: &Vec<u8>| {
                d.remove(&n[..]);
            },
            |d: &H| d.iter().map(|e| *e.1).sum::<u64>()
        );
        if n > 1000 {
            continue;
        }
        type S = Arc<Vec<(Name, Ino)>>;
        dirs!(
            "sorted Arc<Vec>",
            n,
            S,
            |d: &mut S, n: &Vec<u8>, i| {
                let v = Arc::make_mut(d);
                if let Err(p) = v.binary_search_by(|e| (*e.0).cmp(&n[..])) {
                    v.insert(p, (n[..].into(), i))
                }
            },
            |d: &S, n: &Vec<u8>| d.binary_search_by(|e| (*e.0).cmp(&n[..])).ok().map(|i| d[i].1),
            |d: &mut S, n: &Vec<u8>| {
                if let Ok(p) = d.binary_search_by(|e| (*e.0).cmp(&n[..])) {
                    Arc::make_mut(d).remove(p);
                }
            },
            |d: &S| d.iter().map(|e| e.1).sum::<u64>()
        );
    }
}
fn main() {
    tables();
    directories();
}
