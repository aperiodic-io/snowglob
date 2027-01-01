//! Memory: how much there is for guests, and who may have more of it.
//!
//! Three limits. The host's: what Linux says is available, or what is left in the control groups that we are in, whichever is less,
//! without a reserve that stays free. That of this process (`--tenant-mib`). That of one key (`--key-memory-mib`).
//!
//! The first two are shared, so nobody may take all: whoever has more than `TIMES` times what is still left gets nothing more. Alone
//! one can have four fifths. The one who takes the most is the first to be refused, and there is always room left for one who has
//! little. Several processes need not know of each other for that: each sees what is left.
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::Thread;
use std::time::Duration;

use crate::lock;

/// Pages in use, and on whom they are counted: frames, and what the host spends on the processes that run guests. With the software
/// engine only all together, which counts everything on everybody.
#[cfg(feature = "native")]
pub fn held(number: u16) -> (usize, usize, usize) {
    let (f, c) = (snowglob_flake::held(number), snowglob_flake::costs(number));
    (f.0 + c.0, f.1 + c.1, f.2 + c.2)
}
/// What the host spends on those processes, KiB, by our count.
pub fn processes() -> usize {
    #[cfg(feature = "native")]
    return snowglob_flake::costs(0).0 * 4;
    #[cfg(not(feature = "native"))]
    0
}
#[cfg(feature = "native")]
pub use snowglob_flake::{count_on, net};
#[cfg(not(feature = "native"))]
pub fn held(_: u16) -> (usize, usize, usize) {
    let n = snowglob_flake::arena_stats().0;
    (n, n, 0)
}
#[cfg(not(feature = "native"))]
pub fn net() -> i64 {
    snowglob_flake::arena_stats().0 as i64
}
#[cfg(not(feature = "native"))]
pub fn count_on(_: u16) {}

/// Free frames that keep their memory for the next machine, for which `snowglob_flake::on_excess` sets the limit, and some that come before
/// they are given back. In no list above, and once for each server. KiB.
pub const SPARE: u64 = 72 << 10;

const TIMES: u64 = 4;
/// How old a look at the host may be. What we took since is added; what others took is what the reserve is for.
const FRESH: Duration = Duration::from_millis(20);
/// In KiB, like everything here.
const MIB: u64 = 1 << 10;

/// Who uses how much at this moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Use {
    /// This process, all in all.
    pub all: u64,
    /// The key that wants more, and the other keys together.
    pub own: u64,
    pub others: u64,
    /// No other key has anything, and no other process of ours wants some.
    pub alone: bool,
    /// What the host has left beyond the reserve. None: not limited, or not known.
    pub host: Option<u64>,
    /// The reserve, and what is left of it: all of it as long as `host` is not 0.
    pub reserve: (u64, u64),
}
/// Why somebody can't have more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Full {
    Host,
    All,
    Key,
}
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub all: u64,
    /// 0: no limit.
    pub key: u64,
}
/// Who uses how much, from what was counted: `held` the frames of all, of the key and of the other keys, `seen` what `Room::now`
/// says of the host (left beyond the reserve, what is left of the reserve, our memory in no frame), `sockets` the buffers of the
/// host's kernel that our connections may take, and `reserve` what stays free. Behind the front other processes of ours want memory
/// too, so nobody is alone. KiB.
pub fn usage(held: (u64, u64, u64), seen: (Option<u64>, u64, u64), sockets: u64, behind_front: bool, reserve: u64) -> Use {
    let ((all, own, others), (host, rest, heap)) = (held, seen);
    Use { all: all + heap + sockets + SPARE, own, others, alone: others == 0 && !behind_front, host, reserve: (reserve, rest) }
}
/// Whether a new machine may come, as far as memory goes, with `judged` what `judge` said. If only memory is short that others may
/// give back (`waits`: they can be stopped and written to the disk), it comes and waits with its first request instead; not at the
/// limit of its own key, which only it can end, and not when there is not even room for a machine that does nothing (`bottom`, which
/// is only asked when it decides).
pub fn may_come(judged: Result<(), Full>, waits: bool, bottom: impl FnOnce() -> bool) -> Result<(), Full> {
    match judged {
        Err(f) if f == Full::Key || !waits || bottom() => Err(f),
        _ => Ok(()),
    }
}
/// Whether whoever uses `own` may have more of what `left` is left of.
fn fair(own: u64, left: u64) -> bool {
    left > 0 && own / TIMES <= left
}
pub fn judge(u: &Use, l: &Limits) -> Result<(), Full> {
    if l.key > 0 && u.own >= l.key {
        return Err(Full::Key);
    }
    let left = l.all.saturating_sub(u.all);
    // Who is alone may have all that the operator gave this process.
    if left == 0 || (u.others > 0 && !fair(u.own, left)) {
        return Err(Full::All);
    }
    if u.host.is_some_and(|h| h == 0 || !u.alone && !fair(u.own, h)) {
        return Err(Full::Host);
    }
    Ok(())
}
/// The same for a machine that is there and takes more. While the reserve is being used up, whoever has less than what is left of it
/// goes on, down to its last quarter: they are not the reason, and their programs would be ended for others.
pub fn judge_running(u: &Use, l: &Limits) -> Result<(), Full> {
    let small = u.own <= u.reserve.1.saturating_sub(u.reserve.0 / 4);
    judge(u, l).or_else(|f| if f == Full::Host && small { Ok(()) } else { Err(f) })
}
/// Whether one with `kib` on the disk may come back, `u` counted for its key as things are: there is room for it and some for the others
/// (`Level::fits`), and once back and grown by what `fits` leaves the others, `judge_running` still lets it have more. Without the second
/// one that came back stood still again at once: at the rule for keys (4 times what is left while another key has anything), with
/// nobody of its key left in memory to make room. `gone`: so many KiB go to the disk first, of its own key (true) or of others.
pub fn comes_back(u: &Use, l: &Limits, kib: u64, alone: bool, gone: Option<(bool, u64)>) -> bool {
    let mut u = *u;
    if let Some((own, g)) = gone {
        u.all = u.all.saturating_sub(g);
        let of = if own { &mut u.own } else { &mut u.others };
        *of = of.saturating_sub(g);
        u.host = u.host.map(|h| h.saturating_add(g));
    }
    if !level(&u, l).fits(kib, alone) {
        return false;
    }
    let more = kib + if alone { 0 } else { l.all / 16 };
    let back = Use { all: u.all + more, own: u.own + more, host: u.host.map(|h| h.saturating_sub(more)), ..u };
    judge_running(&back, l).is_ok()
}
/// Who has to give something back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blame {
    /// Only sessions of the key that wants more: it has too much. Otherwise all is used up, by whomever.
    pub key: bool,
    /// So little is left that nobody can be waited for.
    pub now: bool,
    /// Others may give back what is missing, so it can wait for that. Not at a limit that the operator gave to this key, and not if the host's
    /// kernel chooses soon. Being beyond the limit for all is no danger to anybody: who waits takes no more.
    pub waits: bool,
}
impl Full {
    pub fn blame(self, u: &Use, l: &Limits) -> Blame {
        let beyond = |used: u64, most: u64| used >= most / 8 * 9;
        let (left, now) = match self {
            Full::Key => (true, beyond(u.own, l.key)),
            Full::All => (u.all < l.all, beyond(u.all, l.all)),
            // Half of what is kept free is gone, or the host's kernel chooses soon.
            Full::Host => (u.host != Some(0), u.reserve.1 < u.reserve.0 / 2),
        };
        Blame { key: left, now, waits: self == Full::All || self == Full::Host && !now }
    }
    /// The host's limit passes without anybody deleting something: another tenant may be the reason.
    pub fn status(self) -> u16 {
        if self == Full::Host {
            503
        } else {
            507
        }
    }
    pub fn text(self, u: &Use, l: &Limits) -> String {
        let own = u.own / MIB;
        match self {
            Full::Key => format!("the machines of this key use {own} MiB of memory and may use {} MiB", l.key / MIB),
            Full::All if u.all >= l.all => format!("the memory limit of {} MiB for all sessions is reached", l.all / MIB),
            Full::All => {
                format!(
                    "the memory limit of {} MiB for all sessions is near, and the machines of this key use {own} MiB of it",
                    l.all / MIB
                )
            }
            Full::Host if u.host == Some(0) => "the server is short of memory at the moment".into(),
            Full::Host => format!("the server is short of memory, and the machines of this key use {own} MiB of it"),
        }
    }
}

/// How much is left for all, for whoever decides who waits. KiB.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    /// Beyond the reserve, and up to `--tenant-mib`.
    host: u64,
    all: u64,
    /// Beyond `--tenant-mib` by so much.
    over: u64,
    most: u64,
    reserve: (u64, u64),
}
pub fn level(u: &Use, l: &Limits) -> Level {
    Level {
        host: u.host.unwrap_or(u64::MAX),
        all: l.all.saturating_sub(u.all),
        over: u.all.saturating_sub(l.all),
        most: l.all,
        reserve: u.reserve,
    }
}
impl Level {
    /// Nobody gets more.
    pub fn none(&self) -> bool {
        self.host == 0 || self.all == 0
    }
    /// What is only kept for convenience goes.
    pub fn little(&self) -> bool {
        self.host < self.reserve.0 / 2
    }
    /// Whether one that needs so much can come back and leaves enough for the others to go on for a while. `alone`: there are none.
    pub fn fits(&self, kib: u64, alone: bool) -> bool {
        let (host, all) = if alone { (self.reserve.0 / 8, 0) } else { (self.reserve.0 / 4 * 3, self.most / 16) };
        self.host >= kib + host && self.all > kib + all
    }
    /// Whether so much more can be taken without coming near the end.
    pub fn takes(&self, kib: u64) -> bool {
        self.host >= kib.saturating_add(self.reserve.0 / 2) && self.all >= kib
    }
    /// Not even room for a machine that does nothing: each new one takes a little, whoever waits.
    pub fn bottom(&self) -> bool {
        self.host == 0 && self.reserve.1 < self.reserve.0 / 2 || self.over > self.most / 8
    }
    /// Clearly more than `--tenant-mib`. Whoever waits takes no more pages, so this is our own memory for somebody's files.
    pub fn beyond(&self) -> bool {
        self.over > self.most / 16
    }
    /// The shortage is ours: nothing outside of us can end it.
    pub fn ours(&self) -> bool {
        self.all == 0
    }
    /// The host has room for so much, only `--tenant-mib` has not. Waiting won't change that.
    pub fn ours_with(&self, kib: u64) -> bool {
        self.all <= kib && self.host >= kib
    }
    pub fn why(&self) -> String {
        if self.ours() {
            format!("the memory limit of {} MiB for all sessions is reached", self.most / MIB)
        } else {
            "the host has no more memory".into()
        }
    }
}

/// A limit that applies to us: the host's or that of a control group.
struct Source {
    /// The limit, if it stands in a file, how much is used, and what of it is only a copy of files.
    max: Option<File>,
    now: File,
    stat: Option<File>,
}
fn text(f: &File) -> Option<String> {
    let mut b = [0; 8192];
    let n = f.read_at(&mut b, 0).ok()?;
    std::str::from_utf8(&b[..n]).ok().map(String::from)
}
fn field(t: &str, name: &str) -> Option<u64> {
    t.lines().find_map(|l| l.strip_prefix(name)?.split_whitespace().next()?.parse().ok())
}
impl Source {
    /// (all, left), KiB. None: no limit here.
    fn look(&self) -> Option<(u64, u64)> {
        let Some(max) = &self.max else {
            let t = text(&self.now)?;
            return Some((field(&t, "MemTotal:")?, field(&t, "MemAvailable:")?));
        };
        // "max", or with version 1 a number larger than any host, is no limit.
        let max = text(max)?.trim().parse::<u64>().ok().filter(|&n| n < 1 << 53)?;
        let now = text(&self.now)?.trim().parse::<u64>().ok()?;
        // Linux takes back copies of files before it ends anybody. Half of those used lately, or the programs on the host start to crawl.
        let files = self.stat.as_ref().and_then(text).map_or(0, |t| {
            let of = |k: &str| field(&t, &format!("total_{k} ")).or_else(|| field(&t, &format!("{k} "))).unwrap_or(0);
            of("inactive_file") + of("active_file") / 2
        });
        Some((max >> 10, max.saturating_sub(now.saturating_sub(files)) >> 10))
    }
}
/// The files of the control groups at and above ours. `at` is /proc/self/cgroup, `mounts` where they are mounted.
fn groups(at: &str, mounts: &Path) -> Vec<Source> {
    let mut found = vec![];
    for l in at.lines() {
        let mut p = l.splitn(3, ':');
        let (Some(_), Some(kinds), Some(path)) = (p.next(), p.next(), p.next()) else { continue };
        let (root, names) = match kinds {
            "" => (mounts.to_path_buf(), ["memory.max", "memory.current"]),
            k if k.split(',').any(|k| k == "memory") => (mounts.join("memory"), ["memory.limit_in_bytes", "memory.usage_in_bytes"]),
            _ => continue,
        };
        // In a container the path can be the host's, and what is mounted our own group.
        let own = Path::new(path.trim_start_matches('/'));
        let dirs = own.ancestors().map(|a| root.join(a)).filter(|d: &PathBuf| !d.components().any(|c| c.as_os_str() == ".."));
        for d in dirs {
            let open = |n: &str| File::open(d.join(n)).ok();
            if let (Some(max), Some(now)) = (open(names[0]), open(names[1])) {
                found.push(Source { max: Some(max), now, stat: open("memory.stat") });
            }
        }
    }
    found
}

#[derive(Clone, Copy, Default)]
struct Seen {
    left: Option<u64>,
    /// What this process had in frames then.
    frames: u64,
    /// Memory of our own that is in no frame.
    heap: u64,
}
pub struct Room {
    sources: Vec<Source>,
    statm: Option<File>,
    /// KiB that stay free.
    pub reserve: u64,
    /// The smallest of all limits at the start.
    pub total: Option<u64>,
    seen: Mutex<Seen>,
    /// Somebody asked since the last look.
    asked: AtomicBool,
    looker: OnceLock<Thread>,
}
impl Room {
    /// Opens what is read later. `reserve` in MiB; none: a tenth of what there is, at least 128 MiB, at most 2 GiB. 0: the host is
    /// not looked at.
    pub fn new(reserve: Option<u64>) -> Room {
        let mut sources = vec![];
        if reserve != Some(0) {
            sources.extend(File::open("/proc/meminfo").ok().map(|now| Source { max: None, now, stat: None }));
            sources.extend(groups(&std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default(), Path::new("/sys/fs/cgroup")));
        }
        let total = sources.iter().filter_map(|s| Some(s.look()?.0)).min();
        let tenth = total.map_or(0, |t| (t / 10).clamp(128 * MIB, 2048 * MIB));
        let reserve = reserve.map_or(tenth, |m| m.saturating_mul(MIB));
        let statm = File::open("/proc/self/statm").ok();
        let r = Room { sources, statm, reserve, total, seen: Mutex::default(), asked: AtomicBool::new(false), looker: OnceLock::new() };
        r.look(0);
        r
    }
    fn look(&self, frames: u64) {
        // Size, resident, and of that shared: files and frames.
        let pages = self.statm.as_ref().and_then(text).and_then(|t| {
            let mut w = t.split_whitespace().skip(1).map(|w| w.parse::<u64>().ok());
            w.next()??.checked_sub(w.next()??)
        });
        let left = self.sources.iter().filter_map(|x| Some(x.look()?.1)).min();
        *lock(&self.seen) = Seen { left, frames, heap: pages.unwrap_or(0) * 4 };
    }
    /// Threads that run guests or serve clients may not read files, so this one looks: often while somebody asks, else once a second.
    /// `most`: when this process has so many KiB, files of large images are not read any more. Asked each time, as a front changes it.
    pub fn start(self: &Arc<Room>, most: impl Fn() -> u64 + Send + 'static) -> std::io::Result<()> {
        let r = self.clone();
        let t = std::thread::Builder::new().name("room".into()).spawn(move || loop {
            let frames = held(0).0 as u64 * 4;
            r.look(frames);
            #[cfg(feature = "native")]
            snowglob_flake::cold::set_most((r.may_read(most(), snowglob_flake::resident() as u64 * 4, processes() as u64) / 4) as usize);
            let often = r.asked.swap(false, Relaxed);
            std::thread::park_timeout(if often { FRESH } else { Duration::from_secs(1) });
        })?;
        let _ = self.looker.set(t.thread().clone());
        Ok(())
    }
    /// Up to how many KiB in frames the files of large images may be read, with `frames` there now, if all that this process has may come
    /// to `most`: counted as in `Hub::may_grow`, or one that reads would stop the others at the limit. These pages are on nobody's account
    /// and stay as long as the image does, so whoever reads them can't be made to give them back: it ends where the smallest machine is
    /// stopped too (`judge_running`), at the last quarter of the reserve.
    fn may_read(&self, most: u64, frames: u64, processes: u64) -> u64 {
        let s = *lock(&self.seen);
        let most = most.saturating_sub(s.heap + processes + SPARE);
        s.left.map_or(most, |l| most.min(frames + l.saturating_sub(self.reserve / 4)))
    }
    /// What the host has left beyond the reserve, what is left of that, and what of our own memory is in no frame, if frames take
    /// `frames`.
    pub fn now(&self, frames: u64) -> (Option<u64>, u64, u64) {
        if !self.asked.swap(true, Relaxed) {
            self.looker.get().into_iter().for_each(Thread::unpark);
        }
        let s = *lock(&self.seen);
        let left = s.left.map(|l| l.saturating_sub(frames.saturating_sub(s.frames)));
        (left.map(|l| l.saturating_sub(self.reserve)), left.map_or(self.reserve, |l| l.min(self.reserve)), s.heap)
    }
    /// Look now, for a thread that may read files and has just changed much.
    pub fn again(&self) {
        self.look(held(0).0 as u64 * 4);
    }
    /// Look now, for a process that holds no frames: a front.
    pub fn look_host(&self) {
        self.look(0);
    }
    /// The same as last seen, for the statistics.
    pub fn left(&self) -> Option<u64> {
        Some(lock(&self.seen).left?.saturating_sub(self.reserve))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const L: Limits = Limits { all: 8000, key: 0 };

    /// One that waits on the disk comes back at last, however small the limit is.
    #[test]
    fn who_is_alone_fits() {
        for most in (100..20_000).step_by(100).map(|m| m * MIB) {
            for host in [None, Some(most * 2)] {
                let l = level(&Use { host, reserve: (most / 10, most / 10), ..Use::default() }, &Limits { all: most, key: 0 });
                assert!(l.fits(most / 5 * 4, false) && l.fits(most - MIB, true) && !l.fits(most, false), "{} MiB", most / MIB);
                assert!(!l.none() && !l.ours());
            }
        }
    }
    #[test]
    fn whoever_has_most_is_refused_first() {
        let u = |own, others, host| Use { all: own + others, own, others, alone: false, host, reserve: (400, 400) };
        assert_eq!(judge(&u(3000, 10, Some(700)), &L), Err(Full::Host));
        assert_eq!(judge(&u(10, 3000, Some(700)), &L), Ok(()), "the same moment, seen by the one who has little");
        assert_eq!(judge(&u(0, 3000, Some(0)), &L), Err(Full::Host), "the reserve is nobody's");
        assert_eq!(judge(&u(7000, 1, None), &L), Err(Full::All));
        assert_eq!(judge(&u(1, 7000, None), &L), Ok(()));
        assert_eq!(judge(&u(7999, 0, None), &L), Ok(()), "alone one may have all of --tenant-mib");
        assert_eq!(judge(&u(8000, 0, None), &L), Err(Full::All));
        assert_eq!(judge(&Use { alone: true, ..u(3000, 0, Some(1)) }, &L), Ok(()), "and all that the host has");
        assert_eq!(judge(&Use { alone: true, ..u(3000, 0, Some(0)) }, &L), Err(Full::Host), "but for the reserve");
        let low = |own, rest| judge_running(&Use { reserve: (400, rest), ..u(own, 3000, Some(0)) }, &L);
        assert_eq!((low(50, 200), low(3000, 200), low(50, 120)), (Ok(()), Err(Full::Host), Err(Full::Host)), "in the reserve");
        let key = Limits { key: 100, ..L };
        assert_eq!((judge(&u(100, 0, None), &key), judge(&u(99, 0, None), &key)), (Err(Full::Key), Ok(())));
    }
    /// Greedy ones that take whenever they are let never leave a small one without room, however many they are.
    #[test]
    fn there_is_always_room_for_one_who_has_little() {
        for n in 1..40 {
            let (total, mut have) = (100_000u64, vec![0u64; n]);
            loop {
                let mut more = false;
                for i in 0..n {
                    let left = total - have.iter().sum::<u64>();
                    if judge(
                        &Use { own: have[i], all: have[i], others: 0, alone: false, host: Some(left), reserve: (0, 0) },
                        &Limits { all: u64::MAX, key: 0 },
                    )
                    .is_ok()
                    {
                        have[i] += 1;
                        more = true;
                    }
                }
                if !more {
                    break;
                }
            }
            let left = total - have.iter().sum::<u64>();
            assert!(left >= total / (TIMES * n as u64 + 2), "{n} of them leave {left}");
            let (min, max) = (have.iter().min().unwrap(), have.iter().max().unwrap());
            assert!(max - min <= 8, "{have:?}");
        }
    }
    /// Numbers of the review of #238 (KiB, `--tenant-mib 700`): three machines of key A of 416 MiB each, of which two fit, and one of key B
    /// of 88 MiB, all on the disk but for their last few pages. The memory for all had room for one of A, and it came back; then the rule
    /// for keys held it at once, because B had 24 KiB, and nobody of A could make room. Now it stays on the disk, and one of A that
    /// goes doesn't make room for another of A either. B's small one may come back for one of A, and one of A when it is alone.
    #[test]
    fn one_that_would_stand_still_at_once_stays_on_the_disk() {
        let l = Limits { all: 700 * MIB, key: 0 };
        let u = |all, own, others| Use { all, own, others, alone: false, host: None, reserve: (2 * MIB * MIB, 2 * MIB * MIB) };
        let a = 416_485;
        assert!(level(&u(194_312, 60, 24), &l).fits(a, false), "the memory for all has room for it");
        assert!(!comes_back(&u(194_312, 60, 24), &l, a, false, None), "but its key would be held at once");
        assert!(comes_back(&u(194_312, 60, 0), &l, a, false, None), "alone it may come back");
        assert!(comes_back(&u(194_312, 60, 0), &l, a, true, None), "the same with nobody who counts");
        // One of A in memory goes for another of A: no use. For B's small one: that fits.
        let with_a = u(613_968, 416_100, 24);
        assert!(!comes_back(&with_a, &l, a, false, Some((true, 416_000))));
        assert!(comes_back(&u(613_968, 24, 416_100), &l, 90_112, false, Some((false, 416_000))));
        assert!(!comes_back(&u(613_968, 24, 416_100), &l, 90_112, false, None), "not while A's is in memory");
        // The host's reserve counts as before.
        let short = Use { host: Some(100), ..u(194_312, 60, 0) };
        assert!(!comes_back(&short, &l, a, false, None));
    }
    /// What `Hub::memory` added up before it became a function, and who is alone.
    #[test]
    fn usage_adds_what_nobody_counts_on_a_key() {
        let u = usage((1000, 600, 400), (Some(5000), 300, 70), 192 << 10, false, 400);
        assert_eq!(
            u,
            Use { all: 1000 + 70 + (192 << 10) + SPARE, own: 600, others: 400, alone: false, host: Some(5000), reserve: (400, 300) }
        );
        assert!(usage((10, 10, 0), (None, 400, 0), 0, false, 400).alone, "no other key");
        assert!(!usage((10, 10, 0), (None, 400, 0), 0, true, 400).alone, "behind the front there are other processes of ours");
    }
    #[test]
    fn a_new_machine_waits_only_for_what_others_give_back() {
        use Full::*;
        assert_eq!(may_come(Ok(()), false, || true), Ok(()));
        for f in [Host, All] {
            assert_eq!(may_come(Err(f), true, || false), Ok(()), "{f:?}: it waits with its first request");
            assert_eq!(may_come(Err(f), false, || false), Err(f), "{f:?}: nobody can be stopped for it");
            assert_eq!(may_come(Err(f), true, || true), Err(f), "{f:?}: not even room for one that does nothing");
        }
        assert_eq!(may_come(Err(Key), true, || false), Err(Key), "only the key itself can end that");
    }
    #[test]
    fn the_smallest_group_above_us_counts() {
        let d = std::env::temp_dir().join(format!("snowglob-room-{}", std::process::id()));
        let put = |g: &str, max: &str, now: u64, stat: &str| {
            std::fs::create_dir_all(d.join(g)).unwrap();
            for (n, t) in [("memory.max", max), ("memory.current", &now.to_string()), ("memory.stat", stat)] {
                std::fs::write(d.join(g).join(n), t).unwrap();
            }
        };
        put("a", &(1000 << 20).to_string(), 600 << 20, &format!("anon 5\ninactive_file {}\nactive_file {}\n", 100 << 20, 50 << 20));
        put("a/b", "max\n", 1, "");
        let s = groups("1:name=systemd:/x\n0::/a/b\n", &d);
        assert_eq!(s.iter().filter_map(Source::look).collect::<Vec<_>>(), [(1000 << 10, 525 << 10)]);
        // A path from outside of the container: what is mounted is ours.
        put("", &(300 << 20).to_string(), 400 << 20, "");
        assert_eq!(groups("0::/../../elsewhere\n", &d).iter().filter_map(Source::look).collect::<Vec<_>>(), [(300 << 10, 0)]);
        // Version 1.
        std::fs::create_dir_all(d.join("memory/m")).unwrap();
        for (n, t) in [("limit_in_bytes", 200u64 << 20), ("usage_in_bytes", 50 << 20)] {
            std::fs::write(d.join("memory/m").join(format!("memory.{n}")), t.to_string()).unwrap();
        }
        std::fs::write(d.join("memory/memory.limit_in_bytes"), "9223372036854771712").unwrap();
        std::fs::write(d.join("memory/memory.usage_in_bytes"), "1").unwrap();
        assert_eq!(groups("4:cpu,memory:/m\n", &d).iter().filter_map(Source::look).collect::<Vec<_>>(), [(200 << 10, 150 << 10)]);
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Pages of large images can be taken from nobody, so reading them ends while the host still has some.
    #[test]
    fn reading_images_ends_before_the_host_is_full() {
        let mut r = Room::new(Some(0));
        r.reserve = 400;
        let read = |left, frames| {
            *lock(&r.seen) = Seen { left, frames: 0, heap: 300 };
            r.may_read(8000 + SPARE + 500, frames, 200)
        };
        assert_eq!(read(Some(9000), 1000), 8000, "enough on the host: --tenant-mib is the limit, for all that this process has");
        assert_eq!(read(Some(1100), 1000), 2000, "what is there and what is left, without a quarter of the reserve");
        assert_eq!((read(Some(100), 1000), read(Some(0), 1000)), (1000, 1000), "nothing more");
        assert_eq!(read(None, 1000), 8000, "a host that is not looked at");
    }
    #[test]
    fn what_we_took_since_the_last_look_is_counted() {
        let r = Room::new(None);
        r.look(1000);
        let (Some(a), _, heap) = r.now(1000) else { panic!("nothing known of this host") };
        assert!(heap > 0 && r.reserve >= 128 << 10);
        assert_eq!(r.now(1000 + 512).0, Some(a.saturating_sub(512)));
        assert_eq!(Room::new(Some(0)).now(0).0, None, "the control");
    }
}
