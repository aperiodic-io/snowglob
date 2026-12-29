//! What a confined process has mapped, as we remember it, and the plans of that made before it runs.
use super::*;
use crate::follow::Seen;

const W: u32 = 1 << 31;
pub(super) const X: u32 = 1 << 30;
const IDX: u32 = X - 1;
const PRESENT_ZERO: u32 = 0;

/// What a confined process maps: frame index, W and X per page. An address space owns one.
#[derive(Default)]
pub(crate) struct Shadow {
    pub(super) stub: Option<Arc<Stub>>,
    /// Those of the machine that this address space belongs to.
    pub(crate) used: Arc<Used>,
    pub(super) who: Option<Who>,
    pub(super) dirs: BTreeMap<u64, Arc<[u32; 512]>>,
    /// Pages that were mapped writable since the last `protect_all`.
    pub(super) written: Vec<u64>,
    pub(super) ops: Vec<Op>,
    /// Position in the log of replaced file pages.
    pub(crate) seen: Seen,
    pub(crate) mapped: usize,
    pub(super) hold: Hold,
    /// The plan of the template that `install` found.
    pub(super) root: Option<Arc<Plan>>,
    /// At least as many mappings as the host has for it, see `count`.
    pub(super) made: usize,
    /// Groups of 512 pieces of 2 MB in which there is one.
    pub(super) uppers: usize,
    /// Address of the pool of small mappings (stub/pool.h), while all of it is mapped writable. 0: none.
    pub(super) pool: u64,
}
/// The host allows 65,530 mappings in a process.
const MADE_MAX: usize = 60_000;
/// Who has more than this after a count starts again; the rest is room until the next count.
const KEEP_MAX: usize = 45_000;
pub(super) const MAP_SHARED_FIXED_POPULATE: u64 = 0x1 | 0x10 | 0x8000;
/// Longer runs are not populated: the host's own fault-around is cheaper than pages nobody reads.
const POPULATE_MAX: u64 = 16 << 12;

/// What an address space can map before it runs: read-only, each run of consecutive frames as one mapping.
type Hold = Option<Arc<dyn std::any::Any + Send + Sync>>;
#[derive(Default)]
pub struct Plan {
    dirs: BTreeMap<u64, Arc<[u32; 512]>>,
    pub(super) ops: Vec<Op>,
    pub(super) pages: usize,
    pub(crate) seen: Seen,
    hold: Hold,
    /// The template's plan that this one started from.
    root: Option<Arc<Plan>>,
    pub(super) tag: Tag,
    uppers: usize,
    /// What this list itself costs us.
    weight: Weight,
}
/// What the host needs for so many mappings in these pieces, and we for their list.
fn mapped(pieces: usize, uppers: usize, mappings: usize) -> u64 {
    // One more level for each 512 groups, of which there are 256.
    pieces as u64 * weigh::PIECE + (uppers + uppers.min(256)) as u64 * weigh::UPPER + mappings as u64 * weigh::MAPPING
}
/// What a plan costs.
fn listed(pieces: usize, mappings: usize) -> u64 {
    pieces as u64 * (weigh::PIECE - 4096) + mappings as u64 * weigh::COMMAND
}
fn uppers(dirs: &BTreeMap<u64, Arc<[u32; 512]>>) -> usize {
    let (mut n, mut last) = (0, u64::MAX);
    for k in dirs.keys() {
        n += (k >> 9 != last) as usize;
        last = k >> 9;
    }
    n
}
impl Plan {
    /// How many pages it maps.
    pub fn pages(&self) -> usize {
        self.pages
    }
    /// Pages in ascending order.
    pub(crate) fn new(pages: impl Iterator<Item = (u64, u32, bool)>, seen: Seen) -> Plan {
        let mut p = Plan { seen, ..Plan::default() };
        let mut dir = (u64::MAX, [0u32; 512]);
        for (page, idx, exec) in pages {
            if page >> 9 != dir.0 {
                if dir.0 != u64::MAX {
                    p.dirs.insert(dir.0, Arc::new(dir.1));
                }
                dir = (page >> 9, [0; 512]);
            }
            dir.1[page as usize & 511] = idx | if exec { X } else { 0 };
            p.pages += 1;
            let (va, off, prot) = (page << 12, idx as u64 * 4096, 1 | (exec as u64) << 2);
            match p.ops.last_mut() {
                Some(Op([_, a, n, pr, _, _, o, _])) if *a + *n == va && *o + *n == off && *pr == prot => *n += 4096,
                _ => p.ops.push(Op([9, va, 4096, prot, 0x11, 3, off, 0])),
            }
        }
        if dir.0 != u64::MAX {
            p.dirs.insert(dir.0, Arc::new(dir.1));
        }
        p.uppers = uppers(&p.dirs);
        let n = listed(p.dirs.len(), p.ops.len());
        p.weight.set(n, n);
        p
    }
    /// What it costs to have all of it mapped.
    pub(super) fn mapped(&self) -> u64 {
        mapped(self.dirs.len(), self.uppers, self.ops.len())
    }
    /// Whether there is room for it. Without it a process starts empty, which is only slower.
    pub(crate) fn fits(&self) -> bool {
        !weigh::nobody().over(0)
    }
    /// Keep pages alive that no machine owns.
    pub(crate) fn keep(self, a: Arc<dyn std::any::Any + Send + Sync>) -> Plan {
        Plan { hold: Some(a), ..self }
    }
    pub(crate) fn size(&self) -> (usize, usize) {
        (self.pages, self.ops.len())
    }
}
impl Shadow {
    /// The pool, if the confined process may use it now.
    pub fn pool(&self) -> u64 {
        self.pool
    }
    /// Offer the pool at `va`. `false`: not all of it is mapped writable.
    pub(crate) fn offer_pool(&mut self, va: u64) -> bool {
        let Some(w) = self.stub.as_ref().and_then(|s| s.pool_open()) else { return false };
        if !(va >> 12..(va >> 12) + POOL_PAGES).all(|p| self.get(p) & W != 0) {
            return false;
        }
        self.pool = va;
        let old = w.load(SeqCst);
        if old & !4095 != va {
            w.store(va | (old + 1) & 4095, SeqCst);
        }
        true
    }
    /// To be said before the books are touched: whoever is at work in the pool, or still knows its address, finds out, if we `say` so.
    pub fn close_pool(&mut self, say: bool) {
        self.pool = 0;
        if let (true, Some(w)) = (say, self.stub.as_ref().and_then(|s| s.pool_open())) {
            w.fetch_and(4095, SeqCst);
        }
    }
    /// What is mapped there: the number of the frame, and whether it may be written and run.
    pub(crate) fn entry(&self, page: u64) -> Option<(u32, bool, bool)> {
        let e = self.get(page);
        (e != PRESENT_ZERO).then_some((e & IDX, e & W != 0, e & X != 0))
    }
    pub fn get(&self, page: u64) -> u32 {
        self.dirs.get(&(page >> 9)).map_or(PRESENT_ZERO, |d| d[page as usize & 511])
    }
    /// Start from `p`. Nothing may be mapped yet.
    pub(crate) fn install(&mut self, p: &Arc<Plan>) {
        debug_assert_eq!(self.mapped, 0);
        if self.used.account.over(p.mapped()) {
            self.used.empty_idle();
            if self.used.account.over(p.mapped()) {
                return;
            }
        }
        (self.made, self.uppers) = (p.ops.len(), p.uppers);
        (self.dirs, self.mapped, self.seen, self.hold) = (p.dirs.clone(), p.pages, p.seen, p.hold.clone());
        let root = p.root.as_ref().unwrap_or(p);
        self.root = Some(root.clone());
        let armed = if self.stub.is_none() { root.tag.0.get().and_then(|id| hosts()?.armed.get_mut(id).and_then(Vec::pop)) } else { None };
        match armed {
            Some(s) => {
                add(&STATS.armed, 1);
                s.queue.lock().unwrap().weight.give(&self.used.account);
                self.made = root.ops.len();
                #[cfg(feature = "hostile")]
                snowglob_flake::book::taken(s.pid);
                self.stub = Some(s);
                if !Arc::ptr_eq(root, p) {
                    self.differ(&root.dirs);
                }
            }
            None => self.ops.extend_from_slice(&p.ops),
        }
    }
    /// The same pages for a copy of this address space.
    /// Operations that lead from `old` to what this address space maps.
    fn differ(&mut self, old: &BTreeMap<u64, Arc<[u32; 512]>>) {
        static NONE: [u32; 512] = [0; 512];
        let keys: std::collections::BTreeSet<u64> = old.keys().chain(self.dirs.keys()).copied().collect();
        for k in keys {
            let (a, b) = (old.get(&k), self.dirs.get(&k));
            if let (Some(a), Some(b)) = (a, b) {
                if Arc::ptr_eq(a, b) {
                    continue;
                }
            }
            let (a, b) = (a.map_or(&NONE, |a| &**a), b.map_or(&NONE, |b| &**b));
            for i in (0..512).filter(|&i| a[i] != b[i]) {
                let (va, e) = ((k << 9 | i as u64) << 12, b[i]);
                let (off, prot) = ((e & IDX) as u64 * 4096, 1 | ((e & X != 0) as u64) << 2);
                self.made += 2;
                match self.ops.last_mut() {
                    Some(Op([11, a, n, ..])) if e == 0 && *a + *n == va => *n += 4096,
                    Some(Op([9, a, n, pr, _, _, o, _])) if e != 0 && *a + *n == va && *o + *n == off && *pr == prot => *n += 4096,
                    _ if e == 0 => self.ops.push(Op([11, va, 4096, 0, 0, 0, 0, 0])),
                    _ => self.ops.push(Op([9, va, 4096, prot, 0x11, 3, off, 0])),
                }
            }
        }
    }
    /// `None`: there is no room for it.
    pub(crate) fn plan(&self) -> Option<Plan> {
        if self.used.account.over(listed(self.dirs.len(), self.made)) {
            return None;
        }
        let all = self
            .dirs
            .iter()
            .flat_map(|(k, d)| d.iter().enumerate().filter(|e| *e.1 != 0).map(move |(i, e)| (k << 9 | i as u64, e & IDX, e & X != 0)));
        let mut p = Plan { hold: self.hold.clone(), root: self.root.clone(), ..Plan::new(all, self.seen) };
        p.weight.give(&self.used.account);
        Some(p)
    }
    /// What the host spends on the mappings, and we on their list.
    pub(super) fn weight(&self) -> u64 {
        mapped(self.dirs.len(), self.uppers, self.made) + self.written.len() as u64 * 8
    }
    /// Count the mappings: neighbours of the same rights with neighbouring frames are one for the host. `made` only grows
    /// otherwise, and `written` keeps what was unmapped.
    pub(super) fn count(&mut self) {
        let mut end = (u64::MAX, 0);
        self.made = 0;
        self.dirs.retain(|_, d| d.iter().any(|e| *e != 0));
        self.uppers = uppers(&self.dirs);
        for (k, d) in &self.dirs {
            for (i, &e) in d.iter().enumerate().filter(|e| *e.1 != 0) {
                let page = k << 9 | i as u64;
                self.made += (end != (page, e)) as usize;
                end = (page + 1, e + 1);
            }
        }
        let mut w = std::mem::take(&mut self.written);
        w.sort_unstable();
        w.dedup();
        w.retain(|p| self.get(*p) & W != 0);
        self.written = w;
    }
    /// Whether nothing is in the group of 512 pieces to which `k` belongs.
    fn alone(&self, k: u64) -> bool {
        let first = k & !511;
        self.dirs.range(first..first + 512).next().is_none()
    }
    /// The list of the piece in which `page` lies.
    fn piece(&mut self, page: u64) -> &mut [u32; 512] {
        let k = page >> 9;
        if !self.dirs.contains_key(&k) {
            self.uppers += self.alone(k) as usize;
            self.dirs.insert(k, Arc::new([0; 512]));
        }
        Arc::make_mut(self.dirs.get_mut(&k).unwrap())
    }
    /// Pages of files may have moved since this process last heard of it.
    #[inline]
    pub(crate) fn behind(&self, fs: &snowglob_fs::Fs) -> bool {
        self.seen != Seen::of(fs)
    }
    pub fn live(&self) -> bool {
        self.stub.is_some()
    }
    #[cfg(any(test, feature = "hostile"))]
    pub(crate) fn pid(&self) -> i32 {
        self.stub.as_ref().map_or(0, |s| s.pid)
    }
    /// The frame behind `page` is now `p`: forget an older translation.
    pub(crate) fn check(&mut self, page: u64, p: &HostPage) {
        let e = self.get(page);
        if e != 0 && e & IDX != snowglob_flake::frame_of(p.ptr) {
            self.unmap(page, page + 1);
        }
    }
    pub(crate) fn put(&mut self, page: u64, p: &HostPage) {
        let e = snowglob_flake::frame_of(p.ptr) | if p.writable { W } else { 0 } | if p.exec { X } else { 0 };
        let d = self.piece(page);
        let old = std::mem::replace(&mut d[page as usize & 511], e);
        trace!("P {:p} {page} {} {}", self, e & IDX, p.writable as u8);
        if old == e {
            return;
        }
        self.mapped += (old == 0) as usize;
        if p.writable {
            self.written.push(page);
        }
        let prot = 1 | (p.writable as u64) << 1 | (p.exec as u64) << 2;
        add(&STATS.pages, 1);
        // The same frame, now writable: a change of rights joins over any frames, a new mapping does not.
        if old != 0 && old | W == e && !p.exec {
            if let Some(Op([10, a, n, pr, ..])) = self.ops.last_mut() {
                if *a + *n == page << 12 && *pr == prot {
                    *n += 4096;
                    return;
                }
            }
            // One became up to three.
            self.made += 2;
            self.ops.push(Op([10, page << 12, 4096, prot, 0, 0, 0, 0]));
            return;
        }
        let (va, off) = (page << 12, (e & IDX) as u64 * 4096);
        if let Some(Op([9, a, n, pr, MAP_SHARED_FIXED_POPULATE, 3, o, _])) = self.ops.last_mut() {
            if *a + *n == va && *pr == prot && *o + *n == off {
                *n += 4096;
                return;
            }
        }
        self.made += if old == 0 { 1 } else { 2 };
        self.ops.push(Op([9, va, 4096, prot, MAP_SHARED_FIXED_POPULATE, 3, off, 0]));
    }
    /// Map `n` pages from `page` on to the frames from `p` on, except those that are mapped already.
    pub fn fill(&mut self, page: u64, p: &HostPage, n: u64) {
        let first = snowglob_flake::frame_of(p.ptr);
        let rights = if p.writable { W } else { 0 } | if p.exec { X } else { 0 };
        let prot = 1 | (p.writable as u64) << 1 | (p.exec as u64) << 2;
        let mut at = page;
        while at < page + n {
            let end = ((at | 511) + 1).min(page + n);
            self.piece(at);
            while at < end {
                let s = at;
                let d = self.piece(at);
                while at < end && d[at as usize & 511] == 0 {
                    d[at as usize & 511] = (first + (at - page) as u32) | rights;
                    at += 1;
                }
                if at == s {
                    at += 1;
                    continue;
                }
                let len = at - s;
                self.mapped += len as usize;
                (s..at).for_each(|_i| trace!("P {:p} {_i} {} {}", self, first + (_i - page) as u32, p.writable as u8));
                add(&STATS.pages, len);
                if p.writable {
                    self.written.extend(s..at);
                }
                let (va, off) = (s << 12, (first as u64 + s - page) * 4096);
                if let Some(Op([9, a, m, pr, MAP_SHARED_FIXED_POPULATE, 3, o, _])) = self.ops.last_mut() {
                    if *a + *m == va && *pr == prot && *o + *m == off {
                        *m += len << 12;
                        continue;
                    }
                }
                self.made += 1;
                self.ops.push(Op([9, va, len << 12, prot, MAP_SHARED_FIXED_POPULATE, 3, off, 0]));
            }
        }
    }
    /// It is a cache: when the host's limit comes near, or the machine has more than it may and this process more than its
    /// share, start again.
    pub(super) fn make_room(&mut self) {
        if self.made > MADE_MAX || self.written.len() > 4096 + 2 * self.mapped {
            self.count();
            if self.made > KEEP_MAX {
                self.empty();
            }
        }
        if self.used.account.over(0) {
            self.used.empty_idle();
            if self.used.account.over(0) && self.weight() > self.used.account.share() {
                self.empty();
                // What was mapped may still weigh, and then this machine waits for it.
                if self.used.account.late() {
                    self.used.empty_idle();
                }
            }
        }
    }
    pub(super) fn empty(&mut self) {
        add(&STATS.emptied, 1);
        if self.weight() > HEAVY && !self.busy() {
            // Another process instead, and nobody waits until this one is empty.
            let seen = self.seen;
            self.recycle();
            self.seen = seen;
            return;
        }
        trace!("E {:p}", self);
        self.dirs.clear();
        self.written.clear();
        self.ops.clear();
        (self.mapped, self.made, self.uppers, self.pool) = (0, 0, 0, 0);
        self.ops.push(Op([11, 0x10000, VA_LIMIT - 0x10000, 0, 0, 0, 0, 0]));
    }
    /// Forget a page that is about to be mapped again. `unmap_missing` must follow.
    pub(crate) fn unmap_quietly(&mut self, page: u64) {
        trace!("U {:p} {page} {}", self, page + 1);
        self.pool = 0;
        self.made += 2;
        if let Some(e) = self.dirs.get_mut(&(page >> 9)).map(|d| &mut Arc::make_mut(d)[page as usize & 511]) {
            self.mapped -= (*e != 0) as usize;
            *e = 0;
        }
    }
    pub(crate) fn unmap_missing(&mut self, pages: &[u64]) {
        for &p in pages.iter().filter(|&&p| self.get(p) == 0).collect::<Vec<_>>() {
            self.ops.push(Op([11, p << 12, 4096, 0, 0, 0, 0, 0]));
        }
    }
    /// Forget pages `[s, e)`.
    pub(crate) fn unmap(&mut self, s: u64, e: u64) {
        if s < (self.pool >> 12) + POOL_PAGES && e > self.pool >> 12 {
            self.pool = 0;
        }
        let (mut lo, mut hi, mut n) = (u64::MAX, 0, 0);
        for (k, d) in self.dirs.range_mut(s >> 9..=(e - 1) >> 9) {
            for (i, x) in Arc::make_mut(d).iter_mut().enumerate() {
                let p = k << 9 | i as u64;
                if *x != 0 && p >= s && p < e {
                    *x = 0;
                    n += 1;
                    (lo, hi) = (lo.min(p), p + 1);
                }
            }
        }
        if n > 0 {
            trace!("U {:p} {s} {e}", self);
            self.mapped -= n;
            self.made += (self.get(hi) != 0) as usize;
            // Whole pieces: the host has given their tables back.
            let (a, b) = ((s + 511) >> 9, e >> 9);
            if a < b {
                let gone: Vec<u64> = self.dirs.range(a..b).map(|d| *d.0).collect();
                for k in gone {
                    self.dirs.remove(&k);
                    self.uppers -= self.alone(k) as usize;
                }
            }
            self.ops.push(Op([11, lo << 12, (hi - lo) << 12, 0, 0, 0, 0, 0]));
        }
    }
    /// Pages became shared with a snapshot or a child: the next write to each must fault.
    pub(crate) fn protect_all(&mut self) {
        trace!("A {:p}", self);
        self.pool = 0;
        let mut w = std::mem::take(&mut self.written);
        w.sort_unstable();
        w.dedup();
        let mut run: Option<(u64, u64, u32)> = None;
        for p in w {
            let Some(e) = self.dirs.get_mut(&(p >> 9)).map(|d| &mut Arc::make_mut(d)[p as usize & 511]) else { continue };
            if *e & W == 0 {
                continue;
            }
            *e &= !W;
            let x = *e & X;
            match &mut run {
                Some((_, end, f)) if *end == p && *f == x => *end += 1,
                _ => {
                    self.made += 2;
                    self.ops.extend(run.take().map(protect));
                    run = Some((p, p + 1, x));
                }
            }
        }
        self.ops.extend(run.take().map(protect));
        fn protect((s, e, x): (u64, u64, u32)) -> Op {
            Op([10, s << 12, (e - s) << 12, 1 | if x != 0 { 4 } else { 0 }, 0, 0, 0, 0])
        }
    }
    /// Every mapped page with its frame, for revalidation.
    pub(crate) fn each(&self, mut f: impl FnMut(u64, u32, bool)) {
        for (k, d) in &self.dirs {
            for (i, e) in d.iter().enumerate().filter(|e| *e.1 != 0) {
                f(k << 9 | i as u64, e & IDX, e & W != 0);
            }
        }
    }
    /// Empty the confined process and keep it for another address space of this machine with the same rights.
    pub(crate) fn recycle(&mut self) {
        trace!("X {:p} {}", self, self.pid());
        if let Some(s) = self.stub.take() {
            // Lanes may still run here, for threads that another one just ended. This takes everything from them; if
            // none runs, it can wait until the process is used again, because the order of commands is kept.
            s.push(&mut vec![Op([11, 0x10000, VA_LIMIT - 0x10000, 0, 0, 0, 0, 0])], 0);
            if s.broken.load(Relaxed) {
                // Dropped, and with it the process.
            } else if s.running.load(Relaxed) == 0 {
                reuse(s);
            } else {
                s.retired.store(true, Relaxed);
                (0..s.lanes.len()).for_each(|i| s.kick(i));
            }
        }
        *self = Shadow { used: std::mem::take(&mut self.used), ..Default::default() };
    }
    /// Its confined process `s` died while no guest code ran in it. The next one starts empty.
    pub fn lost(&mut self, s: &Arc<Stub>) {
        s.broken.store(true, Relaxed);
        if self.stub.as_ref().is_some_and(|t| Arc::ptr_eq(s, t)) {
            self.recycle();
        }
    }
    /// Guest code is about to run for `who`.
    #[inline]
    pub(crate) fn run_as(&mut self, who: Who) {
        // Not only when a page is missing: `munmap` alone cuts mappings in pieces, and the host ends a process that needs too many.
        self.make_room();
        if self.who.as_ref() != Some(&who) {
            self.who = Some(who);
            self.stub();
            self.ran_for();
        }
    }
    fn ran_for(&self) {
        let (Some(s), Some(w)) = (&self.stub, &self.who) else { return };
        let mut r = s.ran_for.lock().unwrap();
        *r = match std::mem::take(&mut *r) {
            RanFor::Nobody => RanFor::One(w.clone()),
            RanFor::One(o) if o == *w => RanFor::One(o),
            _ => RanFor::Several,
        };
        if s.home.set(Arc::downgrade(&self.used)).is_ok() {
            self.used.count(1);
            s.cost.lock().unwrap_or_else(|e| e.into_inner()).give(snowglob_flake::counted_on());
        }
    }
    pub(super) fn stub(&mut self) -> &Arc<Stub> {
        self.stub.get_or_insert_with(|| {
            if host().is_none() {
                // No process to be had, now or later. That ends the guest's process, and nobody else's.
                add(&STATS.refused, 1);
                return Arc::new(Stub::none());
            }
            assert!(may_run_guests(), "a worker reached no Landlock and --allow-no-landlock was not set; refusing to run guest code");
            let mut used = self.used.idle.lock().unwrap();
            let mine = |s: &Arc<Stub>| dirty() || matches!((&*s.ran_for.lock().unwrap(), &self.who), (RanFor::One(a), Some(b)) if a == b);
            // Not one that is still being emptied: a new one is faster.
            let ready = |s: &Arc<Stub>| s.weight() <= HEAVY || s.behind().is_none();
            if let Some(i) = used.iter().rposition(|s| mine(s) && ready(s)) {
                add(&STATS.reused, 1);
                let s = used.swap_remove(i);
                s.pool_open().iter().for_each(|w| w.store(0, SeqCst));
                return s;
            }
            drop(used);
            let t = Instant::now();
            if self.used.tight() {
                self.used.clear();
                disarm();
            }
            let mut s = None;
            // Others need a moment to give some back, and ended ones to be gone.
            for _ in 0..300 {
                s = fresh();
                if s.is_some() {
                    break;
                }
                self.used.clear();
                disarm();
                WANTED.store(clock() + 20_000_000, Relaxed);
                if !RELIEF.get().is_some_and(|f| f()) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
            let Some(s) = s else {
                // None to be had. That ends the guest's process, and nobody else's.
                add(&STATS.refused, 1);
                return Arc::new(Stub::none());
            };
            add(&STATS.ns_stub, t.elapsed().as_nanos() as u64);
            s.queue.lock().unwrap().weight.give(&self.used.account);
            s
        })
    }
    /// PK_SPILL=1, a control: bytes that a guest may only have for now are left in the page of commands, behind all but the longest lists.
    #[cfg(feature = "hostile")]
    pub fn spill(&self, b: &[u8]) {
        if let Some(p) = self.stub.as_ref().and_then(|s| s.place.as_ref()) {
            p.commands().write(abi::CMD_SIZE as usize - 512, &b[..b.len().min(512)]);
        }
    }
    pub(crate) fn busy(&self) -> bool {
        self.stub.as_ref().is_some_and(|s| s.running.load(Relaxed) > 0)
    }
    pub(crate) fn pending(&self) -> bool {
        !self.ops.is_empty()
    }
    /// Give our commands to the confined process, to be carried out when somebody calls `catch_up` with the result.
    pub(crate) fn publish(&mut self) -> (Arc<Stub>, u64) {
        for o in &mut self.ops {
            if o.0[0] == 9 && o.0[2] > POPULATE_MAX {
                o.0[4] &= !0x8000;
            }
        }
        let (s, then) = (self.stub().clone(), self.weight());
        let n = s.push(&mut self.ops, then);
        (s, n)
    }
    /// The same and wait for it, under the kernel lock.
    pub(crate) fn sync(&mut self) -> bool {
        let (s, n) = self.publish();
        s.catch_up(n)
    }
}
/// For `pk plans`: two processes are prepared for a plan, which goes; a later plan comes
/// to lie at the same address. How many there were, how many were given back, and how many the later plan finds.
pub fn plan_twice() -> (usize, usize, Option<usize>) {
    prepare(1);
    let plan = || Arc::new(Plan::new([(0x400u64, 1u32, false)].into_iter(), Seen::default()));
    let p = plan();
    arm(&p, 2);
    let (at, had, before) = (Arc::as_ptr(&p), armed(&p), spare());
    drop(p);
    let back = spare() - before;
    let again = (0..1000).map(|_| plan()).find(|q| Arc::as_ptr(q) == at);
    (had, back, again.as_ref().map(|q| armed(q)))
}
