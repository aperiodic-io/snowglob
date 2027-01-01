//! Do `crates/flake/src/slab.rs`, the cold pages of `crates/flake/src/cold.rs` and the table of measured CPUs in
//! `crates/flurry/src/watchdog.rs` rely on x86's strong memory ordering? qemu on an x86-64 host cannot show that, because the host
//! never reorders what an arm64 processor may. This runs each protocol through every interleaving and reordering the C11 model
//! allows, and checks that weaker orderings are caught:
//! * slab.rs: `incref`, `unique` before writing in place, `decref`, reuse through the shared free list;
//! * cold.rs: a page read in by one thread (`warm`, then `forget`) and looked at by another through `is`, the fast way that skips
//!   the bit once no page is cold;
//! * watchdog.rs: an offset stored before the bit of its CPU (`measure`), and read after it (`known`, `table`); and that the host is
//!   skewed (`SKEWED`), stored before such a bit and read after the bits (`Go::load` in native.rs: `table`, then `mode`);
//! * the clock page between `Go::load`, which writes the mode and the offset, then the bit with Release, and the guest's reader in
//!   crates/crystal/src/vdso/amd64.c, which reads the mode, the bit and the offset, then the mode again. Its loads are amd64's, each
//!   of which acquires;
//! * the same page with two lanes writing it at once, one with an older table than the other (`Go::load` runs without the
//!   machine's lock): what decides how the guest reads may only grow.
//!
//! Keep the orderings here equal to those in the sources; scripts/ordering.sh compares them.
use loom::cell::UnsafeCell;
use loom::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering, Ordering::*};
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

/// watchdog.rs and native.rs: in which order `measure` stores `SKEWED` and the bit of a CPU with an offset, and in which order
/// `Go::load` reads them.
#[derive(Clone, Copy)]
struct Skew {
    /// `measure` stores `SKEWED` before the bit.
    skewed_first: bool,
    /// `Go::load` reads the bits (`table`) before `SKEWED` (`mode`).
    table_first: bool,
}
impl Skew {
    const WATCHDOG_RS: Skew = Skew { skewed_first: true, table_first: true };
}
/// A CPU whose counter is behind joins the mask and is measured while a lane writes the clock page: a page with its bit and offset
/// must say mode 2, which takes the offset off. With mode 1 the guest takes the counter as it is, and its clock goes back later.
fn mode_with_offset(o: Skew) {
    let (known, off, skewed) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicI64::new(0)), Arc::new(AtomicBool::new(false)));
    let t = {
        let (known, off, skewed) = (known.clone(), off.clone(), skewed.clone());
        thread::spawn(move || {
            off.store(-5, Relaxed);
            if o.skewed_first {
                skewed.store(true, Relaxed);
            }
            known.fetch_or(1, Release);
            if !o.skewed_first {
                skewed.store(true, Relaxed);
            }
        })
    };
    let (bits, mode2) = if o.table_first {
        let bits = known.load(Acquire);
        (bits, skewed.load(Relaxed))
    } else {
        let mode2 = skewed.load(Relaxed);
        (known.load(Acquire), mode2)
    };
    if bits & 1 != 0 && off.load(Relaxed) != 0 {
        assert!(mode2, "mode 1 with a non-zero offset");
    }
    t.join().unwrap();
}

/// The clock page: whether `Go::load` sets the bit with Release after the mode and offset, and whether the guest reads the bit inside
/// its loop, before it reads the mode again, or after the loop, as it did.
#[derive(Clone, Copy)]
struct Page {
    release: bool,
    bit_in_loop: bool,
}
impl Page {
    const NOW: Page = Page { release: true, bit_in_loop: true };
}
/// A lane writes mode 2 and the bit of a CPU with an offset while a guest on another lane reads the clock: it must not take the new
/// bit with mode 1.
fn guest_reads_the_page(o: Page) {
    let (mode, bit, off) = (Arc::new(AtomicU64::new(1)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicI64::new(0)));
    let t = {
        let (mode, bit, off) = (mode.clone(), bit.clone(), off.clone());
        thread::spawn(move || {
            // In `Go::load`: amd64 would keep these in order, arm64 only with the Release.
            mode.fetch_max(2, Relaxed);
            off.store(-5, Relaxed);
            bit.fetch_or(1, if o.release { Release } else { Relaxed });
        })
    };
    let read_bit = || {
        let b = bit.load(Acquire);
        (b, if b != 0 { off.load(Acquire) } else { 0 })
    };
    let (m, (b, v)) = loop {
        let m = mode.load(Acquire);
        let bv = if o.bit_in_loop { Some(read_bit()) } else { None };
        // `*m!=CTL[3]`: read again if the mode changed.
        if mode.load(Acquire) == m {
            break (m, bv.unwrap_or_else(read_bit));
        }
    };
    if b != 0 && v != 0 {
        assert_eq!(m, 2, "the guest took a new bit with the old mode");
    }
    t.join().unwrap();
}

/// One lane's `Go::load` of the clock page, with the table and mode it read: the words as plain stores, as before, or only growing.
fn write_page(p: &[Arc<AtomicU64>; 3], off: &AtomicI64, (n, bits, mode, offset): (u64, u64, u64, i64), grow: bool) {
    let [p_mode, p_bits, p_num] = p;
    if grow {
        p_mode.fetch_max(mode, Relaxed);
        if p_num.load(Relaxed) < n {
            if bits & 1 != 0 {
                off.store(offset, Relaxed);
            }
            p_bits.fetch_or(bits, Release);
            p_num.fetch_max(n, Relaxed);
        }
    } else {
        p_mode.store(mode, Relaxed);
        if p_num.load(Relaxed) != n {
            off.store(offset, Relaxed);
            loom::sync::atomic::fence(Release);
            p_bits.store(bits, Relaxed);
            p_num.store(n, Relaxed);
        }
    }
}
/// Two lanes write lane 0's page at once: one read the table before a CPU with an offset was measured (number 1, mode 1), the other
/// after (number 2, mode 2, its bit and offset). A guest reads as vdso/amd64.c does. It must never take the bit with mode 1.
fn two_writers(grow: bool) {
    // As the page was after an earlier load with the old table.
    let p = [Arc::new(AtomicU64::new(1)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0))];
    let off = Arc::new(AtomicI64::new(0));
    let lane = |t: (u64, u64, u64, i64)| {
        let (p, off) = (p.clone(), off.clone());
        thread::spawn(move || write_page(&p, &off, t, grow))
    };
    let (old, new) = (lane((1, 0, 1, 0)), lane((2, 1, 2, -5)));
    let [mode, bit, _] = &p;
    let (m, b, v) = loop {
        let m = mode.load(Acquire);
        let b = bit.load(Acquire);
        let v = if b & 1 != 0 { off.load(Acquire) } else { 0 };
        if mode.load(Acquire) == m {
            break (m, b, v);
        }
    };
    if b & 1 != 0 && v != 0 {
        assert_eq!(m, 2, "two writers: new bit with the old mode");
    }
    old.join().unwrap();
    new.join().unwrap();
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
        ("native.rs: table, then mode", Box::new(|| loom::model(|| mode_with_offset(Skew::WATCHDOG_RS))), ""),
        (
            "mode: skewed after the bit, as before",
            Box::new(|| loom::model(|| mode_with_offset(Skew { skewed_first: false, table_first: false }))),
            "mode 1 with a non-zero offset",
        ),
        (
            "mode: skewed after the bit",
            Box::new(|| loom::model(|| mode_with_offset(Skew { skewed_first: false, ..Skew::WATCHDOG_RS }))),
            "mode 1 with a non-zero offset",
        ),
        (
            "mode: mode before the table",
            Box::new(|| loom::model(|| mode_with_offset(Skew { table_first: false, ..Skew::WATCHDOG_RS }))),
            "mode 1 with a non-zero offset",
        ),
        ("vdso/amd64.c: the bit inside the loop", Box::new(|| loom::model(|| guest_reads_the_page(Page::NOW))), ""),
        (
            "page: the bit after the loop, as before",
            Box::new(|| loom::model(|| guest_reads_the_page(Page { bit_in_loop: false, ..Page::NOW }))),
            "the old mode",
        ),
        (
            "page: the bit without Release",
            Box::new(|| loom::model(|| guest_reads_the_page(Page { release: false, ..Page::NOW }))),
            "the old mode",
        ),
        ("native.rs: two lanes, the page only grows", Box::new(|| bounded(|| two_writers(true))), ""),
        ("page: two lanes with plain stores, as before", Box::new(|| bounded(|| two_writers(false))), "new bit with the old mode"),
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
/// Three threads with a loop between them: every interleaving with at most 3 preemptions, as loom suggests for models of this size
/// (unbounded, it did not end in ten minutes). Every reordering that the C11 model allows is still tried within them.
fn bounded(f: fn()) {
    let mut b = loom::model::Builder::new();
    b.preemption_bound = Some(3);
    b.check(f);
}
/// Both models of slab.rs.
fn run_slab(o: Orders) {
    loom::model(move || two_owners(o));
    loom::model(move || clone_and_reuse(o));
}
