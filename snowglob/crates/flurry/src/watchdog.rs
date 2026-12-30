//! Time and those who look after it: the clock, the turn of a thread that runs a guest, and the thread that ends what takes too long.
use super::*;

/// Call it before other threads run: later ones need no right to start programs then.
pub fn start() {
    clock();
    skewed();
    fp_size();
    weigh::start();
}
/// Whether the cycle counters of the CPUs differ, so that a thread on one could read less than another one read just before on another.
/// Linux takes another clock then. Ours is the counter, so the guests then read the clock of our kernel (vdso/amd64.c), which never goes
/// back (`Smp::tick`). Looked at once, at start, for all CPUs that this process may run on: each pair takes turns. A CPU that we run on
/// later and did not look at (the mask grew) makes it true from then on (`here`). A look that could not be finished counts as a skew.
pub fn skewed() -> bool {
    *first() || SKEWED.load(Relaxed)
}
static SKEWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The CPUs looked at, one bit each.
static LOOKED: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
fn first() -> &'static bool {
    static S: OnceLock<bool> = OnceLock::new();
    S.get_or_init(|| {
        let (k, _) = knobs();
        let cpus = cpus();
        for c in cpus.iter().filter(|c| **c < 64 * LOOKED.len()) {
            LOOKED[c / 64].fetch_or(1 << (c % 64), Relaxed);
        }
        k.skew > 0 || cpus.len() > 64 * LOOKED.len() || differ(&cpus)
    })
}
/// Whether the counters may differ, as far as the CPU that this thread is on now can tell: also if it was never looked at.
pub(crate) fn here() -> bool {
    if skewed() {
        return true;
    }
    // SAFETY: plain call.
    let c = unsafe { libc::sched_getcpu() };
    let known = usize::try_from(c).is_ok_and(|c| c < 64 * LOOKED.len() && LOOKED[c / 64].load(Relaxed) & 1 << (c % 64) != 0);
    if !known {
        SKEWED.store(true, Relaxed);
    }
    !known
}
/// The CPUs that this process may run on.
fn cpus() -> Vec<usize> {
    // SAFETY: plain system call into memory of ours.
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    if unsafe { libc::sched_getaffinity(0, std::mem::size_of_val(&set), &mut set) } != 0 {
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
/// Two threads on `a` and `b` read the counter in turns, 2000 times each: whether one ever read less than the other's read before it.
/// A look that could not be finished, because a thread was refused, may not run on its CPU or got no time for 50 ms, says nothing: true.
fn behind(a: usize, b: usize) -> bool {
    let ordered = || {
        // SAFETY: amd64 always has both; the fence keeps the read after what came before it.
        unsafe {
            std::arch::x86_64::_mm_lfence();
            std::arch::x86_64::_rdtsc()
        }
    };
    const GAVE_UP: u64 = u64::MAX;
    let (turn, last, back) = (AtomicU64::new(0), AtomicU64::new(0), std::sync::atomic::AtomicBool::new(false));
    std::thread::scope(|s| {
        for (me, cpu) in [(0, a), (1, b)] {
            let (turn, last, back) = (&turn, &last, &back);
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
                for i in 0..2000u64 {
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
                    let (seen, now) = (last.load(Acquire), ordered());
                    if now < seen {
                        back.store(true, Relaxed);
                    }
                    last.store(now, Release);
                    turn.store(2 * i + me + 1, Release);
                }
            });
            if took.is_err() {
                turn.store(GAVE_UP, Release);
            }
        }
    });
    back.load(Relaxed) || turn.load(Relaxed) == GAVE_UP
}
/// For tests of the hostile set. PK_SKEW=ns: lane i's clock, and our kernel's on CPU i, are i times so many ns behind, as on a host whose
/// CPUs count differently; such a host is found skewed. PK_NOCLAMP=1, the control: the guests read the counter and our kernel takes the
/// time as it comes, as we once did. PK_CLAMP=1, in any build, for measurements: as if the host were skewed.
#[derive(Default)]
struct Knobs {
    skew: u64,
    noclamp: bool,
    clamp: bool,
}
fn knobs() -> (&'static Knobs, ()) {
    static K: OnceLock<Knobs> = OnceLock::new();
    let read = |v: Result<String, _>| v.ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let k = K.get_or_init(|| Knobs {
        skew: if cfg!(feature = "hostile") { read(snowglob_flake::switch("PK_SKEW")) } else { 0 },
        noclamp: cfg!(feature = "hostile") && read(snowglob_flake::switch("PK_NOCLAMP")) == 1,
        clamp: read(snowglob_flake::switch("PK_CLAMP")) == 1,
    });
    (k, ())
}
/// The control, PK_NOCLAMP=1.
pub(crate) fn noclamp() -> bool {
    knobs().0.noclamp
}
/// Whether the guests read our kernel's clock.
pub(crate) fn slow() -> bool {
    let (k, _) = knobs();
    !k.noclamp && (k.clamp || here())
}
/// How far the CPU that this thread is on is behind, for PK_SKEW.
pub(crate) fn lag() -> u64 {
    if knobs().0.skew == 0 {
        return 0;
    }
    // SAFETY: plain call.
    skew_of(usize::try_from(unsafe { libc::sched_getcpu() }).unwrap_or(0))
}
/// How far lane or CPU `lane` is behind, for PK_SKEW.
pub(super) fn skew_of(lane: usize) -> u64 {
    knobs().0.skew.wrapping_mul(lane as u64)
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
    // SAFETY: amd64 always has it.
    unsafe { std::arch::x86_64::_rdtsc() }
}
/// ns since the start, from the cycle counter: read several times per stop. vdso/vdso.c computes the same.
pub fn clock() -> u64 {
    let (t0, per) = scale();
    ((tsc().wrapping_sub(t0) as u128 * per as u128) >> 32) as u64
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
