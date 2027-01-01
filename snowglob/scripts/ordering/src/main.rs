//! Do `crates/flake/src/slab.rs`, the cold pages of `crates/flake/src/cold.rs` and the table of measured CPUs in
//! `crates/flurry/src/watchdog.rs` rely on x86's strong memory ordering? qemu on an x86-64 host cannot show that, because the host
//! never reorders what an arm64 processor may. This runs each protocol through every interleaving and reordering the C11 model
//! allows, and checks that weaker orderings are caught:
//! * slab.rs: `incref`, `unique` before writing in place, `decref`, reuse through the shared free list;
//! * cold.rs: a page read in by one thread (`warm`, then `forget`) and looked at by another through `is`, the fast way that skips
//!   the bit once no page is cold;
//! * watchdog.rs: an offset stored before the bit of its CPU (`measure`), and read after it (`known`, `table`).
//!
//! Keep the orderings here equal to those in the sources; scripts/ordering.sh compares them.
use loom::cell::UnsafeCell;
use loom::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering, Ordering::*};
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

/// cold.rs: how many pages are cold, and one bit for the page.
#[derive(Clone, Copy)]
struct Cold {
    /// `COLD` in `is`.
    look: Ordering,
    /// `COLD` in `forget`.
    count_off: Ordering,
}
impl Cold {
    const COLD_RS: Cold = Cold { look: Acquire, count_off: Release };
}
/// One thread reads the last cold page in; another, which holds the same frame, looks at it and reads it if it is not cold.
fn last_cold_page(o: Cold) {
    struct Page {
        cold: AtomicUsize,
        bit: AtomicU64,
        bytes: UnsafeCell<u64>,
    }
    // SAFETY: that is what the model checks; loom reports any unsynchronised access to `bytes`.
    unsafe impl Sync for Page {}
    unsafe impl Send for Page {}
    let p = Arc::new(Page { cold: AtomicUsize::new(1), bit: AtomicU64::new(1), bytes: UnsafeCell::new(0) });
    let t = {
        let p = p.clone();
        thread::spawn(move || {
            // `warm`: the contents, then `forget`.
            // SAFETY: checked by loom.
            p.bytes.with_mut(|b| unsafe { *b = 7 });
            p.bit.fetch_and(!1, Release);
            p.cold.fetch_sub(1, o.count_off);
        })
    };
    // `is`; if cold, `warm` would take the locks, which the model leaves out.
    if !(p.cold.load(o.look) != 0 && p.bit.load(Acquire) & 1 != 0) {
        // SAFETY: checked by loom.
        assert_eq!(p.bytes.with(|b| unsafe { *b }), 7, "a page that is no longer cold is read before its contents");
    }
    t.join().unwrap();
}

/// watchdog.rs: the bit of a measured CPU and its offset.
#[derive(Clone, Copy)]
struct Table {
    /// `KNOWN` in `measure`.
    set: Ordering,
    /// `KNOWN` in `known` and `table`.
    look: Ordering,
}
impl Table {
    const WATCHDOG_RS: Table = Table { set: Release, look: Acquire };
}
/// One thread measures a CPU; another reads its offset once it finds the bit.
fn offset_after_bit(o: Table) {
    let known = Arc::new(AtomicU64::new(0));
    let off = Arc::new(AtomicI64::new(0));
    let t = {
        let (known, off) = (known.clone(), off.clone());
        thread::spawn(move || {
            off.store(-5, Relaxed);
            known.fetch_or(1, o.set);
        })
    };
    if known.load(o.look) & 1 != 0 {
        assert_eq!(off.load(Relaxed), -5, "a CPU is measured but its offset is not there");
    }
    t.join().unwrap();
}

fn main() {
    /// Each model with the orderings of the source, and with each weaker one that it must catch, and the word it is caught by.
    type Run = Box<dyn Fn()>;
    let variants: Vec<(&str, Run, &str)> = vec![
        ("slab.rs", Box::new(|| run_slab(Orders::SLAB)), ""),
        ("slab: relaxed uniqueness check", Box::new(|| run_slab(Orders { unique: Relaxed, ..Orders::SLAB })), "Causality violation"),
        ("slab: relaxed release", Box::new(|| run_slab(Orders { decref: Relaxed, ..Orders::SLAB })), "Causality violation"),
        ("cold.rs", Box::new(|| loom::model(|| last_cold_page(Cold::COLD_RS))), ""),
        (
            "cold: relaxed look at the count",
            Box::new(|| loom::model(|| last_cold_page(Cold { look: Relaxed, ..Cold::COLD_RS }))),
            "Causality violation",
        ),
        (
            "cold: relaxed count off",
            Box::new(|| loom::model(|| last_cold_page(Cold { count_off: Relaxed, ..Cold::COLD_RS }))),
            "Causality violation",
        ),
        ("watchdog.rs", Box::new(|| loom::model(|| offset_after_bit(Table::WATCHDOG_RS))), ""),
        (
            "table: relaxed bit",
            Box::new(|| loom::model(|| offset_after_bit(Table { set: Relaxed, ..Table::WATCHDOG_RS }))),
            "its offset is not there",
        ),
        (
            "table: relaxed look",
            Box::new(|| loom::model(|| offset_after_bit(Table { look: Relaxed, ..Table::WATCHDOG_RS }))),
            "its offset is not there",
        ),
    ];
    // A failing model may abort, so each variant gets its own process.
    if let Some(i) = std::env::args().nth(1) {
        return (variants[i.parse::<usize>().unwrap()].1)();
    }
    for (i, (name, _, caught_by)) in variants.iter().enumerate() {
        let me = std::env::current_exe().unwrap();
        let r = std::process::Command::new(me).arg(i.to_string()).output().unwrap();
        let log = String::from_utf8_lossy(&r.stderr);
        if caught_by.is_empty() {
            assert!(r.status.success(), "{name} needs stronger memory ordering:\n{log}");
        } else {
            // The model must be able to fail, and for this reason.
            assert!(!r.status.success() && log.contains(caught_by), "the model misses a {name}: {log}");
        }
        println!("ordering: {name}: {}", if caught_by.is_empty() { "sound under the C11 memory model" } else { "caught" });
    }
}
/// Both models of slab.rs.
fn run_slab(o: Orders) {
    loom::model(move || two_owners(o));
    loom::model(move || clone_and_reuse(o));
}
