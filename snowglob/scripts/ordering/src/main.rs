//! Do snowglob's shared-memory protocols rely on x86's strong memory ordering? qemu on an x86-64 host cannot show that, because
//! the host never reorders what an arm64 processor may. This runs each protocol through the interleavings and reorderings the C11
//! model allows (with the stated preemption bound for the larger models), and checks that weaker orderings are caught:
//! * slab.rs: `incref`, `unique` before writing in place, `decref`, reuse through the shared free list;
//! * cold.rs: a page read in by one thread (`warm`, then `forget`) and looked at by another through `is`, the fast way that skips
//!   the bit once no page is cold;
//! * watchdog.rs: an offset stored before the bit of its CPU (`measure`), and read after it (`known`, `table`); and that the host is
//!   skewed (`SKEWED`), stored before such a bit and read after the bits (`Go::load` in native.rs: `table`, then `mode`);
//! * the clock page between `Go::load`, which writes the mode and the offset, then the bit with Release, and the guest's reader in
//!   crates/crystal/src/vdso/amd64.c, which reads the mode, the bit and the offset, then the mode again. Its loads are amd64's, each
//!   of which acquires;
//! * the same page with two lanes writing it at once, one with an older table than the other (`Go::load` runs without the
//!   machine's lock): what decides how the guest reads may only grow;
//! * smp.rs: the futex machine lock around `st`, Bell's expected-count wake-up, and two CPUs parking before the host takes the
//!   machine back. The lock and Bell have separate models; the parking model uses Loom's mutex for the state and park/unpark for
//!   the waits, so it does not repeat the custom lock's state machine;
//! * base-sched.rs: a waiter joining the slot line while the owner returns the slot, including both SeqCst fences and the condvar;
//! * watchdog.rs and native.rs: `kick`, `act` and `over` across two turns with the same end, and the `ASLEEP`/end store-buffering
//!   protocol. Loom has no futex, so expected-count loops or park/unpark stand for its wait and wake. The ASLEEP model makes the
//!   SeqCst boundaries explicit because Loom 0.7 does not fully model SeqCst accesses.
//!
//! These are models of the host-side C11 accesses, not of guest/kernel shared pages, descriptor reuse, or the host futex itself.
//! Keep the orderings here equal to those in the sources; scripts/ordering.sh compares them.
use loom::cell::UnsafeCell;
use loom::sync::atomic::{fence, AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering, Ordering::*};
use loom::sync::{Arc, Condvar, Mutex};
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

/// flurry/src/smp.rs: the futex word is a lock around `st`, not just a counter. The fast CAS and the contended swap both
/// acquire, and the unlock releases; the model leaves the futex wait as a yield, which does not change the C11 accesses.
#[derive(Clone, Copy)]
struct LockOrders {
    acquire: Ordering,
    release: Ordering,
}
impl LockOrders {
    const NOW: LockOrders = LockOrders { acquire: Acquire, release: Release };
}
struct MachineLock {
    o: LockOrders,
    word: AtomicU32,
    st: UnsafeCell<u64>,
}
// SAFETY: `st` is accessed only while `word` says that this thread owns the machine lock; loom checks that premise.
unsafe impl Sync for MachineLock {}
unsafe impl Send for MachineLock {}
impl MachineLock {
    fn lock(&self) {
        if self.word.compare_exchange(0, 1, self.o.acquire, Relaxed).is_ok() {
            return;
        }
        while self.word.swap(2, self.o.acquire) != 0 {
            thread::yield_now();
        }
    }
    fn unlock(&self) {
        self.word.swap(0, self.o.release);
    }
    fn read(&self) -> u64 {
        // SAFETY: the caller holds the machine lock.
        self.st.with(|p| unsafe { *p })
    }
    fn write(&self, v: u64) {
        // SAFETY: the caller holds the machine lock.
        self.st.with_mut(|p| unsafe { *p = v })
    }
}
fn machine_lock(o: LockOrders) {
    let m = Arc::new(MachineLock { o, word: AtomicU32::new(0), st: UnsafeCell::new(0) });
    let worker = |m: Arc<MachineLock>| {
        thread::spawn(move || {
            m.lock();
            let old = m.read();
            m.write(old + 1);
            assert_eq!(m.read(), old + 1, "the machine state changed inside its lock");
            m.unlock();
        })
    };
    let a = worker(m.clone());
    let b = worker(m.clone());
    a.join().unwrap();
    b.join().unwrap();
    assert_eq!(m.read(), 2, "a machine turn was lost");
}

/// `Bell` is the expected-count futex protocol in smp.rs. Loom has no futex, so `wait` spins on the same acquire load;
/// the cell is the state published before `ring` and read after the wake, which is what the Release/Acquire pair orders.
#[derive(Clone, Copy)]
struct BellOrders {
    ring: Ordering,
    now: Ordering,
}
impl BellOrders {
    const NOW: BellOrders = BellOrders { ring: Release, now: Acquire };
}
struct Bell {
    o: BellOrders,
    ticks: AtomicU32,
    published: UnsafeCell<u64>,
}
// SAFETY: the cell is published by `ring` and read only after `wait` observes a new tick; loom checks that pair.
unsafe impl Sync for Bell {}
unsafe impl Send for Bell {}
impl Bell {
    fn new(o: BellOrders) -> Bell {
        Bell { o, ticks: AtomicU32::new(0), published: UnsafeCell::new(0) }
    }
    fn now(&self) -> u32 {
        self.ticks.load(self.o.now)
    }
    fn wait(&self, seen: u32) {
        while self.now() == seen {
            thread::yield_now();
        }
    }
    fn wait_park(&self, seen: u32) {
        while self.now() == seen {
            thread::park();
        }
    }
    fn ring_count(&self) {
        self.ticks.fetch_add(1, self.o.ring);
    }
    fn ring(&self, v: u64) {
        // SAFETY: checked by loom.
        self.published.with_mut(|p| unsafe { *p = v });
        self.ring_count();
    }
    fn read(&self) -> u64 {
        // SAFETY: checked by loom.
        self.published.with(|p| unsafe { *p })
    }
}
fn bell_wakeup(o: BellOrders) {
    let b = Arc::new(Bell { o, ticks: AtomicU32::new(0), published: UnsafeCell::new(0) });
    let t = {
        let b = b.clone();
        thread::spawn(move || b.ring(7))
    };
    b.wait(0);
    assert_eq!(b.read(), 7, "a CPU woke before the state it was rung for");
    t.join().unwrap();
}

/// `freeze` and `finish`: CPUs publish their parked bits under the machine lock and ring the host; the host rings their
/// bells and takes the machine back only when every CPU is parked. The bits and the hand-back flag share the lock's cell.
struct ParkedMachine {
    st: Mutex<u64>,
    host: Bell,
    cpus: [Bell; 2],
}
fn machine_parking(bo: BellOrders, all: bool) {
    const PARK: u64 = 1 << 2;
    const HANDED_BACK: u64 = 1 << 3;
    let m = Arc::new(ParkedMachine { st: Mutex::new(PARK), host: Bell::new(bo), cpus: std::array::from_fn(|_| Bell::new(bo)) });
    let host_thread = thread::current();
    let cpu = |i: usize| {
        let m = m.clone();
        let host_thread = host_thread.clone();
        thread::spawn(move || {
            let seen = m.cpus[i].now();
            let mut st = m.st.lock().unwrap();
            assert!(*st & PARK != 0, "a CPU parked without the host's request");
            *st |= 1 << i;
            drop(st);
            m.host.ring_count();
            host_thread.unpark();
            m.cpus[i].wait_park(seen);
            assert_eq!(m.cpus[i].read(), 100 + i as u64, "a CPU woke without its wake-up state");
            let st = m.st.lock().unwrap();
            assert!(*st & (1 << i) != 0, "a parked CPU lost its bit");
            drop(st);
        })
    };
    let a = cpu(0);
    let b = cpu(1);
    while m.host.now() < if all { 2 } else { 1 } {
        thread::park();
    }
    for (i, bell) in m.cpus.iter().enumerate() {
        bell.ring(100 + i as u64);
        if i == 0 {
            a.thread().unpark();
        } else {
            b.thread().unpark();
        }
    }
    let mut st = m.st.lock().unwrap();
    assert_eq!(*st & 0b11, 0b11, "the machine was handed back before every CPU parked");
    *st |= HANDED_BACK;
    drop(st);
    a.join().unwrap();
    b.join().unwrap();
    let st = m.st.lock().unwrap();
    assert_eq!(*st & (PARK | HANDED_BACK | 0b11), PARK | HANDED_BACK | 0b11);
    drop(st);
}

/// base-sched.rs: a slot is returned while another thread is joining the line for it. The two SeqCst fences are the
/// store-buffering barrier between the waiter's count and its last try_lock, and between the giver's unlock and its look at
/// that count. Loom's condvar supplies the same atomic sleep-and-release of `line` as the real one.
#[derive(Clone, Copy)]
struct SlotOrders {
    wait_fence: bool,
    drop_fence: bool,
}
impl SlotOrders {
    const NOW: SlotOrders = SlotOrders { wait_fence: true, drop_fence: true };
}
struct Slot {
    free: AtomicBool,
    line: Mutex<()>,
    freed: Condvar,
    waiting: AtomicUsize,
}
fn take_slot(s: &Slot) -> bool {
    s.free.compare_exchange(true, false, Acquire, Relaxed).is_ok()
}
fn slot_handoff(o: SlotOrders) {
    let s = Arc::new(Slot { free: AtomicBool::new(false), line: Mutex::new(()), freed: Condvar::new(), waiting: AtomicUsize::new(0) });
    let waiter = {
        let s = s.clone();
        thread::spawn(move || {
            // The fast path in `slot`, before the line is taken. The slot starts held, so it fails in the interesting runs.
            if s.waiting.load(Relaxed) == 0 && take_slot(&s) {
                return;
            }
            let mut line = s.line.lock().unwrap();
            s.waiting.fetch_add(1, Relaxed);
            if o.wait_fence {
                fence(SeqCst);
            }
            loop {
                if take_slot(&s) {
                    break;
                }
                line = s.freed.wait(line).unwrap();
            }
            s.waiting.fetch_sub(1, Relaxed);
            drop(line);
        })
    };
    // `SlotGuard::drop`: release the slot first, then look for a waiter and notify under `line`.
    s.free.store(true, Release);
    if o.drop_fence {
        fence(SeqCst);
    }
    if s.waiting.load(Relaxed) > 0 {
        drop(s.line.lock().unwrap());
        s.freed.notify_one();
    }
    waiter.join().unwrap();
}

/// flurry/src/watchdog.rs: `kick` claims an `end` with `act`, and the lane's `over` cannot finish while that claim is
/// ACTING. Two turns have the same end and different bells, so reading the bell before `act` can ring the previous turn.
#[derive(Clone, Copy)]
struct TurnOrders {
    lane_end: Ordering,
    kick_end: Ordering,
    act: Ordering,
    act_store: Ordering,
    over: Ordering,
    bell: Ordering,
}
impl TurnOrders {
    const NOW: TurnOrders = TurnOrders { lane_end: SeqCst, kick_end: SeqCst, act: SeqCst, act_store: SeqCst, over: AcqRel, bell: Acquire };
}
struct WatchTurn {
    o: TurnOrders,
    end: AtomicU64,
    bell: AtomicI32,
    end_bell: AtomicI32,
    missed: AtomicU64,
    rung: AtomicI32,
    state: UnsafeCell<u64>,
}
// SAFETY: `state` is the lane's turn data, published by `end` and read only while `act` owns that turn; loom checks it.
unsafe impl Sync for WatchTurn {}
unsafe impl Send for WatchTurn {}
impl WatchTurn {
    fn act(&self, end: u64, next: u64, f: impl FnOnce()) {
        if self.end.compare_exchange(end, ACTING, self.o.act, Relaxed).is_ok() {
            f();
            self.end.store(next, self.o.act_store);
        }
    }
    fn over(&self) {
        loop {
            let end = self.end.load(Relaxed);
            if end != ACTING && self.end.compare_exchange_weak(end, u64::MAX, self.o.over, Relaxed).is_ok() {
                return;
            }
            if end == ACTING {
                thread::yield_now();
            }
        }
    }
    fn kick(&self, early: bool) {
        let end = self.end.load(self.o.kick_end);
        let seen = early.then(|| self.bell.load(self.o.bell));
        // The pause in the real test between looking at `end` and claiming it with `act`.
        thread::yield_now();
        if 10 > end && self.bell.load(self.o.bell) >= 0 {
            self.act(end, 1_000_000, || {
                let bell = seen.unwrap_or_else(|| self.bell.load(self.o.bell));
                self.missed.fetch_add(1, Relaxed);
                self.rung.store(bell, Relaxed);
                // SAFETY: checked by loom; `act` owns this turn until `over` can finish.
                let state = self.state.with(|p| unsafe { *p });
                assert_eq!(bell as u64, state, "the watchdog rang the bell of another turn");
            });
        }
    }
    fn run_turn(&self, bell: i32) {
        // SAFETY: the lane owns its turn data until `over`.
        self.state.with_mut(|p| unsafe { *p = bell as u64 });
        self.bell.store(bell, Relaxed);
        self.end_bell.store(bell, Relaxed);
        self.missed.store(0, Relaxed);
        self.end.store(5, self.o.lane_end);
        self.over();
    }
}
const ACTING: u64 = u64::MAX - 1;
fn watchdog_turn(o: TurnOrders, early: bool) {
    let t = Arc::new(WatchTurn {
        o,
        end: AtomicU64::new(u64::MAX),
        bell: AtomicI32::new(-1),
        end_bell: AtomicI32::new(-1),
        missed: AtomicU64::new(0),
        rung: AtomicI32::new(-1),
        state: UnsafeCell::new(0),
    });
    let lane = {
        let t = t.clone();
        thread::spawn(move || {
            t.run_turn(100);
            t.run_turn(101);
        })
    };
    let dog = {
        let t = t.clone();
        thread::spawn(move || t.kick(early))
    };
    lane.join().unwrap();
    dog.join().unwrap();
    assert_eq!(t.end.load(SeqCst), u64::MAX, "a watchdog left a turn claimed");
}

/// `ASLEEP` and the end word form the other store-buffering pattern: the watchdog publishes its sleep before looking for
/// work, and the lane publishes work before looking at `ASLEEP`. SeqCst makes at least one look see the other's write.
#[derive(Clone, Copy)]
struct SleepOrders {
    asleep_store: Ordering,
    asleep_load: Ordering,
    asleep_clear: Ordering,
    watch_end: Ordering,
    lane_end: Ordering,
}
impl SleepOrders {
    const NOW: SleepOrders =
        SleepOrders { asleep_store: SeqCst, asleep_load: SeqCst, asleep_clear: SeqCst, watch_end: SeqCst, lane_end: SeqCst };
}
fn sleep_boundary(o: Ordering) {
    // Loom 0.7 does not fully model SeqCst accesses; the fence is the boundary those accesses have in the source.
    if o == SeqCst {
        fence(SeqCst);
    }
}
fn watchdog_sleep(o: SleepOrders) {
    let end = Arc::new(AtomicU64::new(u64::MAX));
    let asleep = Arc::new(AtomicU32::new(0));
    let dog = {
        let (end, asleep) = (end.clone(), asleep.clone());
        thread::spawn(move || {
            asleep.store(1, o.asleep_store);
            sleep_boundary(o.asleep_store);
            sleep_boundary(o.watch_end);
            if end.load(o.watch_end) == u64::MAX {
                // The futex wait in `watch`; the lane's unpark is its wake.
                thread::park();
            }
            asleep.store(0, o.asleep_store);
            sleep_boundary(o.asleep_store);
        })
    };
    // `Go::run`: publish the turn, then wake a watchdog that published its sleep.
    end.store(5, o.lane_end);
    sleep_boundary(o.lane_end);
    sleep_boundary(o.asleep_load);
    if asleep.load(o.asleep_load) == 1 {
        asleep.store(0, o.asleep_clear);
        sleep_boundary(o.asleep_clear);
        dog.thread().unpark();
    }
    dog.join().unwrap();
    assert_eq!(end.load(SeqCst), 5, "the turn was lost while the watchdog slept");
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
        ("smp.rs: the machine lock", Box::new(|| loom::model(|| machine_lock(LockOrders::NOW))), ""),
        (
            "machine lock: relaxed acquire",
            Box::new(|| loom::model(|| machine_lock(LockOrders { acquire: Relaxed, ..LockOrders::NOW }))),
            "Causality violation",
        ),
        (
            "machine lock: relaxed release",
            Box::new(|| loom::model(|| machine_lock(LockOrders { release: Relaxed, ..LockOrders::NOW }))),
            "Causality violation",
        ),
        ("smp.rs: Bell wakes with its state", Box::new(|| loom::model(|| bell_wakeup(BellOrders::NOW))), ""),
        (
            "Bell: relaxed ring",
            Box::new(|| loom::model(|| bell_wakeup(BellOrders { ring: Relaxed, ..BellOrders::NOW }))),
            "Causality violation",
        ),
        (
            "Bell: relaxed look",
            Box::new(|| loom::model(|| bell_wakeup(BellOrders { now: Relaxed, ..BellOrders::NOW }))),
            "Causality violation",
        ),
        ("smp.rs: every CPU parked before hand-back", Box::new(|| bounded(|| machine_parking(BellOrders::NOW, true))), ""),
        ("parking: hand back after one CPU", Box::new(|| bounded(|| machine_parking(BellOrders::NOW, false))), "before every CPU parked"),
        ("watchdog.rs: act, over and kick hold one turn", Box::new(|| bounded(|| watchdog_turn(TurnOrders::NOW, false))), ""),
        ("watchdog: the bell read before act", Box::new(|| bounded(|| watchdog_turn(TurnOrders::NOW, true))), "another turn"),
        (
            "watchdog: relaxed act",
            Box::new(|| bounded(|| watchdog_turn(TurnOrders { act: Relaxed, act_store: Relaxed, ..TurnOrders::NOW }, false))),
            "Causality violation",
        ),
        ("watchdog.rs: ASLEEP cannot lose a wake", Box::new(|| loom::model(|| watchdog_sleep(SleepOrders::NOW))), ""),
        (
            "ASLEEP: relaxed watchdog side",
            Box::new(|| loom::model(|| watchdog_sleep(SleepOrders { asleep_store: Relaxed, watch_end: Relaxed, ..SleepOrders::NOW }))),
            "deadlock",
        ),
        (
            "ASLEEP: relaxed lane side",
            Box::new(|| {
                loom::model(|| {
                    watchdog_sleep(SleepOrders { asleep_load: Relaxed, asleep_clear: Relaxed, lane_end: Relaxed, ..SleepOrders::NOW })
                })
            }),
            "deadlock",
        ),
        (
            "ASLEEP: all orderings relaxed",
            Box::new(|| {
                loom::model(|| {
                    watchdog_sleep(SleepOrders {
                        asleep_store: Relaxed,
                        asleep_load: Relaxed,
                        asleep_clear: Relaxed,
                        watch_end: Relaxed,
                        lane_end: Relaxed,
                    })
                })
            }),
            "deadlock",
        ),
        ("base-sched.rs: the slot hand-off", Box::new(|| loom::model(|| slot_handoff(SlotOrders::NOW))), ""),
        (
            "slot: no fence after joining the line",
            Box::new(|| loom::model(|| slot_handoff(SlotOrders { wait_fence: false, ..SlotOrders::NOW }))),
            "deadlock",
        ),
        (
            "slot: no fence after returning the slot",
            Box::new(|| loom::model(|| slot_handoff(SlotOrders { drop_fence: false, ..SlotOrders::NOW }))),
            "deadlock",
        ),
        (
            "slot: neither SeqCst fence",
            Box::new(|| loom::model(|| slot_handoff(SlotOrders { wait_fence: false, drop_fence: false }))),
            "deadlock",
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
