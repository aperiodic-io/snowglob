//! Does `crates/flake/src/slab.rs` rely on x86's strong memory ordering? qemu on an x86-64 host cannot
//! show that, because the host never reorders what an arm64 processor may. This runs the same protocol
//! (`incref`, `unique` before writing in place, `decref`, reuse through the shared free list) through
//! every interleaving and reordering the C11 model allows, and checks that weaker orderings are caught.
//! Keep `Orders::SLAB` equal to the orderings in slab.rs; scripts/check.sh compares them.
use loom::cell::UnsafeCell;
use loom::sync::atomic::{AtomicU32, Ordering, Ordering::*};
use loom::sync::{Arc, Mutex};
use loom::thread;

#[derive(Clone, Copy)]
struct Orders {
    init: Ordering,
    incref: Ordering,
    unique: Ordering,
    decref: Ordering,
}
impl Orders {
    const SLAB: Orders = Orders { init: Relaxed, incref: Relaxed, unique: Acquire, decref: AcqRel };
}

struct Slab {
    o: Orders,
    rc: AtomicU32,
    data: UnsafeCell<u64>,
    free: Mutex<Vec<u32>>,
}
// SAFETY: that is what the model checks; loom reports any unsynchronised access to `data`.
unsafe impl Sync for Slab {}
unsafe impl Send for Slab {}
impl Slab {
    fn new(o: Orders, refs: u32) -> Arc<Slab> {
        Arc::new(Slab { o, rc: AtomicU32::new(refs), data: UnsafeCell::new(1), free: Mutex::new(vec![]) })
    }
    fn unique(&self) -> bool {
        self.rc.load(self.o.unique) == 1
    }
    fn read(&self) -> u64 {
        // SAFETY: checked by loom.
        self.data.with(|p| unsafe { *p })
    }
    fn write(&self, v: u64) {
        // SAFETY: checked by loom.
        self.data.with_mut(|p| unsafe { *p = v })
    }
    /// `make_mut`: write in place if nobody else holds the cell. Dropping ends the reference.
    fn write_if_unique(&self) {
        if self.unique() {
            self.write(2);
        }
    }
    fn release(&self) {
        if self.unique() || self.rc.fetch_sub(1, self.o.decref) == 1 {
            self.write(0); // the owner may do anything: free lists of maps drop their children here
            self.free.lock().unwrap().push(0);
        }
    }
    fn reuse(&self) {
        if self.free.lock().unwrap().pop().is_some() {
            self.rc.store(1, self.o.init);
            self.write(3);
        }
    }
}

/// Two owners read; each then tries to write in place, and gives its reference up.
fn two_owners(o: Orders) {
    let s = Slab::new(o, 2);
    let t = {
        let s = s.clone();
        thread::spawn(move || {
            s.read();
            s.write_if_unique();
            s.release();
        })
    };
    s.read();
    s.write_if_unique();
    s.release();
    t.join().unwrap();
}
/// A clone is made and dropped on one thread while the other drops its own and a third reuses the cell.
fn clone_and_reuse(o: Orders) {
    let s = Slab::new(o, 2);
    let a = {
        let s = s.clone();
        thread::spawn(move || {
            s.rc.fetch_add(1, s.o.incref);
            s.read();
            s.release();
            s.read();
            s.release();
        })
    };
    let b = {
        let s = s.clone();
        thread::spawn(move || s.reuse())
    };
    s.read();
    s.release();
    a.join().unwrap();
    b.join().unwrap();
}

fn main() {
    let variants = [
        ("slab.rs", Orders::SLAB),
        ("relaxed uniqueness check", Orders { unique: Relaxed, ..Orders::SLAB }),
        ("relaxed release", Orders { decref: Relaxed, ..Orders::SLAB }),
    ];
    // A failing model may abort, so each variant gets its own process.
    if let Some(i) = std::env::args().nth(1) {
        let o = variants[i.parse::<usize>().unwrap()].1;
        loom::model(move || two_owners(o));
        loom::model(move || clone_and_reuse(o));
        return;
    }
    for (i, (name, _)) in variants.iter().enumerate() {
        let me = std::env::current_exe().unwrap();
        let r = std::process::Command::new(me).arg(i.to_string()).output().unwrap();
        let log = String::from_utf8_lossy(&r.stderr);
        match i {
            0 => assert!(r.status.success(), "slab.rs needs stronger memory ordering:\n{log}"),
            // The model must be able to fail, and for this reason.
            _ => assert!(log.contains("Causality violation"), "the model misses a {name}: {log}"),
        }
        println!("ordering: {name}: {}", if i == 0 { "sound under the C11 memory model" } else { "caught" });
    }
}
