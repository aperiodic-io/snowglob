//! Time and those who look after it: the clock, the turn of a thread that runs a guest, and the thread that ends what takes too long.
use super::*;

/// Call it before other threads run: later ones need no right to start programs then.
pub fn start() {
    // The scale is measured on whichever CPU: as all count alike from here on.
    skewed();
    clock();
    fp_size();
    weigh::start();
}
/// The clock of the guests is the cycle counter (vdso/amd64.c). Where the counters of the CPUs differ, a thread on one could read less
/// than another one read just before on another; Linux takes another clock then. We correct each CPU by its offset from the first one,
/// measured at start (`measure`), and the processes of a machine share the most that any of them read (`Smp::tick`), for what the offsets
/// leave. A CPU that was not measured, as when the mask grows, reads our kernel's clock until the watchdog has measured it (`relook`).
/// A look that could not be finished counts as a skew.
pub fn skewed() -> bool {
    looked();
    SKEWED.load(Relaxed)
}
static SKEWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How many CPUs the clock page has offsets for (vdso/amd64.c).
pub(crate) const CPUS: usize = 384;
/// Per CPU: its counter minus the first one's, in cycles; and whether it was measured, one bit each. Changed only by `measure`, and then
/// `TABLE` counts on.
static OFF: [std::sync::atomic::AtomicI64; CPUS] = [const { std::sync::atomic::AtomicI64::new(0) }; CPUS];
static KNOWN: [AtomicU64; CPUS / 64] = [const { AtomicU64::new(0) }; CPUS / 64];
static TABLE: AtomicU64 = AtomicU64::new(1);
/// The CPU whose counter the others are measured against.
static FIRST: AtomicU64 = AtomicU64::new(u64::MAX);
fn looked() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let (k, _) = knobs();
        let mut cpus = cpus(0);
        // PK_GROW=1: as if the mask held the first CPU only at start, and the others came later.
        if k.grow {
            cpus.truncate(1);
        }
        measure(&cpus, true);
    })
}
/// A look for CPUs that this process may now run on, and that were not measured. For the watchdog, about every second.
pub(crate) fn relook() {
    looked();
    // SAFETY: plain call.
    let new: Vec<usize> = cpus(unsafe { libc::getpid() }).into_iter().filter(|c| !known(*c)).collect();
    if !new.is_empty() {
        measure(&new, false);
    }
}
fn known(c: usize) -> bool {
    // Acquire: whoever finds the bit reads `OFF[c]` next. Pairs with the Release in `measure`.
    c < CPUS && KNOWN[c / 64].load(Acquire) & 1 << (c % 64) != 0
}
/// Measure `cpus` against the first CPU, and at start each pair of them too. What is found holds from then on: the table, and whether
/// the host is skewed, change together, before the next `TABLE`. A bit is set after its offset and after `SKEWED`, if that is to be set:
/// read the bits first (`table`, `known`) and `skewed` after them.
fn measure(cpus: &[usize], all_pairs: bool) {
    let (k, _) = knobs();
    let first = match FIRST.load(Relaxed) {
        u64::MAX => match cpus.first() {
            Some(c) => {
                FIRST.store(*c as u64, Relaxed);
                *c
            }
            None => return SKEWED.store(true, Relaxed),
        },
        f => f as usize,
    };
    let mut skew = k.clamp || (all_pairs && differ(cpus));
    for c in cpus.iter().copied() {
        if c >= CPUS {
            // Not in the table: read by a system call.
            skew = true;
            continue;
        }
        let off = if c == first { Some(0) } else { offset(first, c) };
        let Some(off) = off else {
            skew = true;
            continue;
        };
        let off = off.wrapping_add(fake(c));
        skew |= off != 0;
        OFF[c].store(off, Relaxed);
        // Skewed before the bit that brings an offset: whoever finds the bit and then asks `skewed` must not take the counter as it is.
        if skew {
            SKEWED.store(true, Relaxed);
        }
        // Release: the offset, and that the host is skewed, before the bit. Pairs with the Acquire in `known` and `table`.
        KNOWN[c / 64].fetch_or(1 << (c % 64), Release);
    }
    if skew {
        SKEWED.store(true, Relaxed);
    }
    TABLE.fetch_add(1, Release);
}
/// The CPUs that thread `tid` may run on; 0: this one.
fn cpus(tid: i32) -> Vec<usize> {
    // SAFETY: plain system call into memory of ours.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::sched_getaffinity(tid, std::mem::size_of_val(&set), &mut set) } != 0 {
        return vec![];
    }
    (0..libc::CPU_SETSIZE as usize).filter(|c| unsafe { libc::CPU_ISSET(*c, &set) }).collect()
}
/// Whether any pair of `cpus` has counters that differ. All pairs, in rounds in which each CPU is in one pair: n - 1 rounds for n CPUs.
fn differ(cpus: &[usize]) -> bool {
    let mut c: Vec<Option<usize>> = cpus.iter().copied().map(Some).collect();
    if c.len() % 2 == 1 {
        c.push(None);
    }
    let n = c.len();
    for _ in 1..n {
        let pairs: Vec<(usize, usize)> = (0..n / 2).filter_map(|k| Some((c[k]?, c[n - 1 - k]?))).collect();
        let bad = std::thread::scope(|s| {
            // A thread that Linux refuses is a look not taken: as if skewed.
            let each: Vec<_> = pairs.iter().map(|(a, b)| std::thread::Builder::new().spawn_scoped(s, move || behind(*a, *b))).collect();
            each.into_iter().any(|t| t.map_or(true, |t| t.join().unwrap_or(true)))
        });
        if bad {
            return true;
        }
        // The next round: all but the first move one place on.
        c[1..].rotate_right(1);
    }
    false
}
fn ordered() -> u64 {
    // SAFETY: amd64 always has both; the fence keeps the read after what came before it.
    unsafe {
        std::arch::x86_64::_mm_lfence();
        std::arch::x86_64::_rdtsc()
    }
}
/// Two threads on `a` and `b` take turns, 2000 times each. Each reads the counter on its turn and hands it on, and `seen` gets the
/// last two of `a` and the read of `b` in between, in the order in which they were taken. `None`: the look could not be finished,
/// because a thread was refused, may not run on its CPU or got no time for 50 ms.
fn turns(a: usize, b: usize, seen: &mut dyn FnMut(u64, u64, u64)) -> Option<()> {
    const GAVE_UP: u64 = u64::MAX;
    const N: u64 = 2000;
    let (turn, reads) = (AtomicU64::new(0), [const { AtomicU64::new(0) }; 3]);
    let rows = Mutex::new(Vec::with_capacity(N as usize));
    std::thread::scope(|s| {
        for (me, cpu) in [(0, a), (1, b)] {
            let (turn, reads, rows) = (&turn, &reads, &rows);
            let took = std::thread::Builder::new().spawn_scoped(s, move || {
                // SAFETY: plain system call into memory of ours.
                let pinned = unsafe {
                    let mut c: libc::cpu_set_t = std::mem::zeroed();
                    libc::CPU_SET(cpu, &mut c);
                    libc::sched_setaffinity(0, std::mem::size_of_val(&c), &c) == 0
                };
                if !pinned {
                    turn.store(GAVE_UP, Release);
                    return;
                }
                let mut mine = Vec::new();
                for i in 0..N {
                    let t = Instant::now();
                    loop {
                        match turn.load(Acquire) {
                            GAVE_UP => return,
                            n if n == 2 * i + me => break,
                            _ if t.elapsed() > std::time::Duration::from_millis(50) => {
                                turn.store(GAVE_UP, Release);
                                return;
                            }
                            _ => std::hint::spin_loop(),
                        }
                    }
                    let now = ordered();
                    if me == 0 {
                        // a's read before b's, b's, and this one after it.
                        if i > 0 {
                            mine.push((reads[0].load(Acquire), reads[1].load(Acquire), now));
                        }
                        reads[0].store(now, Release);
                    } else {
                        reads[1].store(now, Release);
                    }
                    turn.store(2 * i + me + 1, Release);
                }
                rows.lock().unwrap().extend(mine);
            });
            if took.is_err() {
                turn.store(GAVE_UP, Release);
            }
        }
    });
    if turn.load(Relaxed) == GAVE_UP {
        return None;
    }
    rows.into_inner().unwrap().into_iter().for_each(|(x, y, z)| seen(x, y, z));
    Some(())
}
/// Whether one of `a` and `b` ever read less than the other read before it, or the look could not be finished.
fn behind(a: usize, b: usize) -> bool {
    let mut back = false;
    turns(a, b, &mut |x, y, z| back |= y < x || z < y).is_none() || back
}
/// The counter of `b` minus that of `a`, in cycles, as far as their turns tell: `b` read between two reads of `a`, so the true offset
/// lies between `y - z` and `y - x`; the narrowest of those, and 0 if 0 lies in it. `None`: not finished, or the reads contradict
/// each other (a counter that runs at another rate).
fn offset(a: usize, b: usize) -> Option<i64> {
    let (mut lo, mut hi) = (i64::MIN, i64::MAX);
    turns(a, b, &mut |x, y, z| {
        lo = lo.max(y.wrapping_sub(z) as i64);
        hi = hi.min(y.wrapping_sub(x) as i64);
    })?;
    if lo > hi {
        return None;
    }
    Some(if lo <= 0 && 0 <= hi { 0 } else { lo + (hi - lo) / 2 })
}
/// What the clock page says of the CPUs, in the words of vdso/amd64.c: the mode, then the table.
/// 0: the counter as it is, on any CPU; 1: a measured CPU as it is, else a system call; 2: a measured CPU less its offset, and the most
/// that a process of the machine read; 3: always a system call.
pub(crate) fn mode() -> u64 {
    static RDTSCP: OnceLock<bool> = OnceLock::new();
    let (k, _) = knobs();
    let tscp = *RDTSCP.get_or_init(|| {
        // RDTSCP: the extended leaf, EDX bit 27.
        std::arch::x86_64::__cpuid(0x8000_0000).eax >= 0x8000_0001 && std::arch::x86_64::__cpuid(0x8000_0001).edx & 1 << 27 != 0
    });
    match (tscp, skewed() && !k.noclamp) {
        (true, false) => 1,
        (true, true) => 2,
        (false, false) => 0,
        (false, true) => 3,
    }
}
/// The table as it is now, and its number: which CPUs were measured, and their offsets (0 where the host is not skewed).
pub(crate) fn table() -> (u64, [u64; CPUS / 64], &'static [std::sync::atomic::AtomicI64; CPUS]) {
    // The first look before the table, as `skewed` does it: else a table read before `mode` would be the empty one of the start.
    looked();
    let n = TABLE.load(Acquire);
    let (k, _) = knobs();
    // Acquire: a bit may be newer than `n`, and its offset is read after it. Pairs with the Release in `measure`.
    let mut known: [u64; CPUS / 64] = std::array::from_fn(|i| KNOWN[i].load(Acquire));
    // PK_UNGATED=1, the control of PK_GROW: CPUs that were not measured read as if they were.
    if k.ungated {
        known = [u64::MAX; CPUS / 64];
    }
    (n, known, &OFF)
}
/// The host's counter on this CPU, less its offset: as if all CPUs counted alike.
pub(crate) fn counter() -> u64 {
    if cfg!(miri) || mode() != 2 {
        return tsc();
    }
    let mut c = 0u32;
    // SAFETY: only where `mode` found it.
    let t = unsafe { std::arch::x86_64::__rdtscp(&mut c) };
    let c = (c & 0xfff) as usize;
    if c < CPUS && known(c) {
        // PK_SKEW is in the guests' counters only, not in ours.
        t.wrapping_sub(OFF[c].load(Relaxed).wrapping_sub(fake(c)) as u64)
    } else {
        t
    }
}
/// The most that a process of the machine read may be ahead of what this CPU's counter says by so much, in ns, and no more: a process
/// that wrote more there harms nobody but itself, and our kernel takes the word back.
pub(crate) const AHEAD: u64 = 1_000_000;
/// For tests of the hostile set. PK_SKEW=ns: the counter of CPU c is c times so many ns behind as the guests see it, as on a host whose
/// CPUs count differently, for CPUs below 56; the look finds it so. PK_NOCLAMP=1, the control: the counter as it is, and no most, as we
/// once did. PK_GROW=1: the mask grows after the start, see `looked`; PK_UNGATED=1 is its control. PK_CLAMP=1, in any build, for
/// measurements: as if the host were skewed.
#[derive(Default)]
struct Knobs {
    skew: u64,
    noclamp: bool,
    clamp: bool,
    grow: bool,
    ungated: bool,
}
fn knobs() -> (&'static Knobs, ()) {
    static K: OnceLock<Knobs> = OnceLock::new();
    let read = |v: Result<String, _>| v.ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let h = cfg!(feature = "hostile");
    let k = K.get_or_init(|| Knobs {
        skew: if h { read(snowglob_flake::switch("PK_SKEW")) } else { 0 },
        noclamp: h && read(snowglob_flake::switch("PK_NOCLAMP")) == 1,
        clamp: read(snowglob_flake::switch("PK_CLAMP")) == 1,
        grow: h && read(snowglob_flake::switch("PK_GROW")) == 1,
        ungated: h && read(snowglob_flake::switch("PK_UNGATED")) == 1,
    });
    (k, ())
}
/// PK_NOCLAMP=1.
pub(crate) fn noclamp() -> bool {
    knobs().0.noclamp
}
/// How far CPU `c`'s counter is behind as the guests see it, in cycles, for PK_SKEW.
pub(super) fn lags(c: usize) -> u64 {
    let ns = knobs().0.skew.wrapping_mul(c as u64);
    if ns == 0 || c >= 56 {
        return 0;
    }
    (((ns as u128) << 32) / scale().1.max(1) as u128) as u64
}
/// What the look finds for CPU `c` with PK_SKEW: the same, as an offset.
fn fake(c: usize) -> i64 {
    (lags(c) as i64).wrapping_neg()
}
/// Start a thread that we cannot do without. The host may have none for a moment; if that lasts, the server ends: what was
/// acknowledged is on disk, and whoever started it will do so again.
pub(crate) fn thread(name: &str, f: Box<dyn FnOnce() + Send>) -> std::thread::JoinHandle<()> {
    let f = Arc::new(Mutex::new(Some(f)));
    for _ in 0..500 {
        let g = f.clone();
        let run = move || g.lock().unwrap().take().unwrap()();
        if let Ok(t) = std::thread::Builder::new().name(name.into()).spawn(run) {
            return t;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    eprintln!("snowglob: the host gives no thread for {name}; ending");
    // SAFETY: ends the process.
    unsafe { libc::_exit(70) }
}
/// Whether the watchdog is in its long sleep (1).
pub(super) static ASLEEP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub(super) static RELIEF: OnceLock<fn() -> bool> = OnceLock::new();
/// What our own threads give up before they work for guests.
static CONFINE: OnceLock<fn()> = OnceLock::new();
pub(crate) fn confine() {
    CONFINE.get().iter().for_each(|f| f());
}
/// Start the watchdog, once. `confine` is called on its thread first.
/// `sweep` is called about every second while something runs or it says that it wants to be.
/// `relief` ends processes of a machine that rests, when there are too few. `false`: there is none.
pub(crate) fn watch(confine: fn(), sweep: fn() -> bool, relief: fn() -> bool) {
    let _ = RELIEF.set(relief);
    let _ = CONFINE.set(confine);
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let f = move || {
            confine();
            let (mut quiet, mut swept) = (0, Instant::now());
            loop {
                if swept.elapsed().as_secs() >= 1 {
                    swept = Instant::now();
                    relook();
                    sweep();
                }
                if quiet < 200 {
                    std::thread::sleep(std::time::Duration::from_micros(500));
                    quiet = if look() { 0 } else { quiet + 1 };
                    continue;
                }
                ASLEEP.store(1, SeqCst);
                quiet = 0;
                if !look() {
                    if plant().0 > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(plant().0));
                    }
                    let t = libc::timespec { tv_sec: 1, tv_nsec: 0 };
                    let t = if sweep() { &t as *const _ } else { std::ptr::null() };
                    swept = Instant::now();
                    // SAFETY: private wait on a static.
                    let r = unsafe { libc::syscall(libc::SYS_futex, ASLEEP.as_ptr(), 128, 1, t) };
                    if r < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ETIMEDOUT) {
                        quiet = 200;
                    }
                }
                ASLEEP.store(0, SeqCst);
            }
        };
        thread("watch", Box::new(f));
        emptier();
        // Now, as the threads that will want something of them may start none: the server's filter ends it for that.
        readier();
        armer();
    });
}
/// For `pk grip`. PK_DOZE: the watchdog takes so many ms to fall asleep. PK_LOSTWAKE=1, the control: whoever wakes it leaves the
/// word it sleeps on as it is, as we once did.
pub(super) fn plant() -> (u64, u64) {
    static ALL: OnceLock<(u64, u64)> = OnceLock::new();
    let read = |v: Result<String, _>| v.ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    *ALL.get_or_init(|| (read(snowglob_flake::switch("PK_DOZE")), read(snowglob_flake::switch("PK_LOSTWAKE"))))
}
/// Interrupt the lanes whose time is up. Whether any runs.
pub(super) fn look() -> bool {
    let (now, mut any) = (clock(), false);
    TURNS.lock().unwrap().retain(|t| {
        let Some(r) = t.upgrade() else { return false };
        any |= kick(&r, now, false, &|| {}, &mut ring);
        true
    });
    any
}
/// Interrupt the lane of `r` if its time is up at `now`. Whether a turn runs. The bell is read only while the turn is held
/// (`act`): one read before may be of the turn before, which had the same end, and its number another lane's by now (outside
/// review N3). `early`, the control of a test: read it before, as we did. `pause`: between the look at the end and `act`.
pub(super) fn kick(r: &Turn, now: u64, early: bool, pause: &dyn Fn(), ring: &mut dyn FnMut(RawFd)) -> bool {
    let end = r.end.load(SeqCst);
    let seen = early.then(|| r.bell.load(Acquire));
    pause();
    if now > end && r.bell.load(Acquire) >= 0 {
        r.act(end, now + 1_000_000, || {
            let bell = seen.unwrap_or_else(|| r.bell.load(Acquire));
            // A guest can block the signal in its lane, and then only the end of the process helps. The
            // time is long, as a busy host may not have run the lane at all.
            if r.missed.fetch_add(1, Relaxed) < MISSED_MAX {
                ring(bell);
            } else {
                add(&STATS.killed, 1);
                ring(r.end_bell.load(Acquire));
            }
        });
    }
    end != u64::MAX
}
/// What the watchdog interrupts, and when (ns on `clock`): one per broker thread, so several machines can run at once.
pub(crate) struct Turn {
    pub(super) bell: AtomicI32,
    pub(super) end_bell: AtomicI32,
    /// Kicks since the lane was let go that did not bring it back.
    pub(super) missed: AtomicU64,
    pub(super) end: AtomicU64,
}
/// In `Turn::end`: later than any time that comes, and not `u64::MAX`, which is "nothing runs".
pub(super) const ACTING: u64 = u64::MAX - 1;
/// About ms.
const MISSED_MAX: u64 = 300;
static TURNS: Mutex<Vec<std::sync::Weak<Turn>>> = Mutex::new(Vec::new());
impl Turn {
    pub fn new() -> Arc<Turn> {
        let t = Arc::new(Turn {
            bell: AtomicI32::new(-1),
            end_bell: AtomicI32::new(-1),
            missed: AtomicU64::new(0),
            end: AtomicU64::new(u64::MAX),
        });
        TURNS.lock().unwrap().push(Arc::downgrade(&t));
        t
    }
    /// The watchdog: do `f` if the turn that was to stop at `end` still goes on, and only while it does. Its numbers are those
    /// of descriptors that may mean something else a moment later.
    pub(super) fn act(&self, end: u64, next: u64, f: impl FnOnce()) {
        if self.end.compare_exchange(end, ACTING, SeqCst, Relaxed).is_ok() {
            f();
            self.end.store(next, SeqCst);
        }
    }
    /// The lane stopped. Waits for a watchdog that is at it just now: about as long as a signal takes to send.
    pub(super) fn over(&self) {
        loop {
            let end = self.end.load(Relaxed);
            if end != ACTING && self.end.compare_exchange_weak(end, u64::MAX, AcqRel, Relaxed).is_ok() {
                return;
            }
            if end == ACTING {
                std::thread::yield_now();
            }
        }
    }
}

/// The cycle counter at the start, and ns per cycle times 2^32.
pub(super) fn scale() -> (u64, u64) {
    static T: OnceLock<(u64, u64)> = OnceLock::new();
    *T.get_or_init(|| {
        // Both clocks at one moment: the closest of many pairs. One pair with a pause in it made guests lose 0.1 ms per second.
        let both = || {
            (0..200)
                .map(|_| {
                    let (a, i, b) = (tsc(), Instant::now(), tsc());
                    (b - a, a + (b - a) / 2, i)
                })
                .min_by_key(|x| x.0)
                .unwrap()
        };
        let (_, t, i) = both();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (_, t1, i1) = both();
        let (n, d) = ((i1 - i).as_nanos(), (t1 - t) as u128);
        (t, ((n << 32) / d) as u64)
    })
}
fn tsc() -> u64 {
    if cfg!(miri) {
        // Miri has no cycle counter: nanoseconds since the first look count as well.
        static START: OnceLock<Instant> = OnceLock::new();
        return START.get_or_init(Instant::now).elapsed().as_nanos() as u64;
    }
    // SAFETY: amd64 always has it.
    unsafe { std::arch::x86_64::_rdtsc() }
}
/// ns since the start, from the cycle counter: read several times per stop. vdso/vdso.c computes the same.
pub fn clock() -> u64 {
    let (t0, per) = scale();
    ((counter().wrapping_sub(t0) as u128 * per as u128) >> 32) as u64
}

#[cfg(test)]
mod tests {
    /// A look at two CPUs that could not be finished (one of them may not be used, or gave no time for 50 ms, as on a busy host) says
    /// nothing of their counters: it must count as skewed, else the guests' clock takes the fast path on the very host that may be skewed.
    #[test]
    fn a_look_that_was_not_finished_counts_as_skewed() {
        // No process may run on this CPU, so the second thread never takes its turn.
        let none = libc::CPU_SETSIZE as usize - 1;
        assert!(super::behind(0, none), "a look at CPU 0 and {none} that never took place found the counters alike");
    }
}
