//! The confined processes of machines. Each holds the mappings of one address space, so switching between processes, and
//! calling `Cpus::run` again, need no new mappings.
//!
//! Everything here is a host-side cache: never encoded and never visible to the guest. It belongs to one machine and
//! rests in one table while the machine does, so it does not matter which worker runs the machine next.
//!
//! A slot is used only if its key matches:
//! * `stamp` names one address space at a time when all changes to it went through its slot.
//! * `epoch` is the state of the page cache the entries were made or checked against. If the
//!   filesystem replaced pages since, the slot is flushed.
//!
//! Sharing pages (clone, encode) leaves translations valid for reading only. As `Clone` has just
//! `&self`, it sets a mark, and the next `run` clears the write tags in all slots of the machine.
use crate::follow::Seen;
use crate::mm::{Mm, Stamp};
use crate::{native, Cpu};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Of one machine. A guest with more processes than this has some of them mapped anew.
const SLOTS: usize = 256;
/// Of all machines, where the host's limit for tasks is not known.
const UNKNOWN: u64 = 1024;
/// A machine that rests longer than this gives its processes back.
const REST: Duration = Duration::from_secs(10);
/// Free guest memory to keep, MiB.
const SPARE_MIB: usize = 64;
/// Fresh processes to have in store.
const FRESH: usize = 8;

thread_local! {
    static DEAD: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// The address space with this stamp is gone.
pub(crate) fn dead(id: u64) {
    let _ = DEAD.try_with(|d| {
        let mut d = d.borrow_mut();
        // A thread that runs machines empties it all the time; one that only takes them away never does. A stamp that is forgotten costs
        // its machine a process that it uses again later.
        if d.len() >= 4096 {
            d.clear();
        }
        d.push(id);
    });
}

/// This thread's list is of no use: there are no CPUs that could hold translations.
pub(crate) fn none_dead() {
    DEAD.with_borrow_mut(Vec::clear);
}
thread_local! {
    static HOME: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// While there is one, this thread works for the machine with these processes. See `Stamp`.
pub(crate) struct At(u64);
impl At {
    pub(crate) fn of(p: &Procs) -> At {
        At(HOME.replace(p.id))
    }
    pub(crate) fn nowhere() -> At {
        At(HOME.replace(0))
    }
}
impl Drop for At {
    fn drop(&mut self) {
        HOME.set(self.0);
    }
}
pub(crate) fn at_home() -> u64 {
    HOME.get()
}
pub(crate) fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

#[derive(Clone, Copy, Default)]
struct Key {
    stamp: u64,
    epoch: u64,
    used: u64,
}

/// The confined processes of one machine.
pub(crate) struct Procs {
    keys: Vec<Key>,
    tick: u64,
    /// In boxes, so that they stay where they are when the list grows.
    #[allow(clippy::vec_box)]
    cpus: Vec<Box<Cpu>>,
    /// Confined processes that can be used again.
    used: std::sync::Arc<native::Used>,
    /// Names this list: an address space has a process in one of them at most, see `Slots::bind`.
    id: u64,
    /// A CPU left an address space whose unmaps are not made known yet.
    look: bool,
    /// Whose they are: the files of that machine, see `Fs::log`. A guest had all of its process, and none of another machine may run there. 0: nobody's yet.
    files: u64,
}
impl Procs {
    pub fn new() -> Procs {
        Procs { keys: Vec::new(), tick: 0, cpus: Vec::new(), used: native::used(), id: fresh(), look: false, files: 0 }
    }
    fn add(&mut self) {
        let mut c = Cpu::new();
        c.shadow.used = self.used.clone();
        self.keys.push(Key::default());
        self.cpus.push(c);
    }
    /// How many confined processes exist: one for each address space that ran and was not given up.
    pub fn made(&self) -> usize {
        self.cpus.iter().filter(|c| c.shadow.live()).count()
    }
    /// Let go of every confined process; the next CPUs of the machine start with new ones. None may be running.
    pub(crate) fn retire(mut self) {
        self.cpus.iter_mut().for_each(|c| c.shadow.recycle());
    }
    /// Whether there is a confined process.
    pub fn live(&self) -> bool {
        self.cpus.iter().any(|c| c.shadow.live())
    }
    /// `new` takes the place of `old`, a machine with the same history up to some snapshot, while neither runs and `self` belongs to `old`: its processes go on
    /// in the confined processes of `old`, remapped where they differ, if PK_KEEP=1, and in new ones otherwise. Returns pages
    /// looked at and pages changed.
    pub fn adopt<M: crate::guest::Memory>(&mut self, old: &mut M, new: &mut M) -> [usize; 2] {
        let mut n = [0, 0];
        std::mem::swap(old.tlb(), new.tlb());
        new.tlb().shared = AtomicBool::new(false);
        // What ran after the snapshot must not reach later processes of the one that goes back.
        self.used.clear();
        // Nor may the processes themselves go on: a guest that turned hostile after the snapshot left its marks in them.
        // PK_KEEP=1 keeps them, which is faster: for guests that are trusted, and for the control of `pk relapse`.
        static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let keep_all = *KEEP.get_or_init(|| snowglob_flake::switch("PK_KEEP").is_ok_and(|v| v == "1"));
        let (old, _) = old.spaces();
        let (new, fs) = new.spaces();
        self.files = fs.log().0;
        for i in 0..self.keys.len() {
            if self.keys[i].stamp == 0 {
                continue;
            }
            let id = old.iter().find(|m| m.1.stamp.name() == self.keys[i].stamp).map(|m| m.0);
            let c = &mut self.cpus[i];
            c.flush_tlb();
            let max_own = usize::MAX;
            // What the abandoned step wrote, the next one will probably write too.
            let wrote =
                id.and_then(|id| old.get(id)).map(|m| m.written()).filter(|w| w.len() <= 512 && native::PLAN_FORK.load(Relaxed) > 1);
            let Some(mm) = id.and_then(|id| new.get_mut(id)) else {
                self.keys[i] = Key::default();
                c.shadow.recycle();
                continue;
            };
            if !keep_all && (mm.plan.is_some() || mm.later.is_some()) {
                // `Machine::expect_return` prepared for this.
                mm.ahead = wrote;
                mm.wrote = Default::default();
                self.keys[i] = Key::default();
                c.shadow.recycle();
                continue;
            }
            let mut change = vec![];
            let mut s = crate::mm::Space { mm, fs: &mut *fs, max_own, note: crate::mm::Note::Segv };
            c.shadow.each(|page, frame, _| {
                n[0] += 1;
                match crate::Mmu::translate(&mut s, page << 12, crate::Access::Read) {
                    Some(p) if snowglob_flake::frame_of(p.ptr) == frame => {}
                    p => change.push((page, p)),
                }
            });
            n[1] += change.len();
            // Writable before, shared with the snapshot now.
            c.shadow.protect_all();
            for (page, p) in change {
                if keep_all && wrote.as_ref().is_some_and(|w| w.binary_search(&page).is_ok()) {
                    continue;
                }
                match p {
                    Some(p) => c.shadow.put(page, &crate::HostPage { writable: false, ..p }),
                    None => c.shadow.unmap(page, page + 1),
                }
            }
            s.mm.wrote = Default::default();
            if !keep_all {
                // As for a child: a new process gets all of it at once when it first runs.
                c.shadow.seen = Seen::of(s.fs);
                s.mm.plan = c.shadow.plan().map(std::sync::Arc::new);
                s.mm.ahead = wrote;
                s.mm.pages.take_told();
                self.keys[i] = Key::default();
                c.shadow.recycle();
                continue;
            }
            if let Some(w) = wrote {
                // First back to the snapshot, in case the copy is refused.
                w.iter().for_each(|&p| c.shadow.unmap_quietly(p));
                s.write_ahead(&w, &mut |i, p| c.shadow.put(i, &p));
                c.shadow.unmap_missing(&w);
            }
            c.shadow.seen = Seen::of(s.fs);
            s.mm.pages.take_told();
            s.mm.stamp = Stamp::at(self.id);
            c.stamp = s.mm.stamp.name();
            self.keys[i] = Key { stamp: c.stamp, epoch: 0, ..self.keys[i] };
        }
        if !keep_all {
            self.used.clear();
        }
        n
    }
}

/// Those of machines that do not run now, by the machine's `inst`.
static REST_OF: Mutex<BTreeMap<u64, (Instant, Procs)>> = Mutex::new(BTreeMap::new());
fn table() -> std::sync::MutexGuard<'static, BTreeMap<u64, (Instant, Procs)>> {
    REST_OF.lock().unwrap_or_else(|e| e.into_inner())
}
/// The machine begins to run.
pub(crate) fn take<M: crate::guest::Memory>(m: &mut M) -> Procs {
    let files = m.spaces().1.log().0;
    let t = m.tlb();
    if t.inst == 0 {
        t.inst = fresh();
        *t.shared.get_mut() = false;
    }
    let mut g = table();
    let own = g.remove(&t.inst);
    drop(g);
    // Above three quarters of what the host allows now (open files, tasks, places), those of machines that rest go, the longest rest first; the rest is for
    // machines that run. No fixed number below it: machines that wake in turn always find the next to wake the one that rested
    // longest, so beyond such a number every turn started all of a machine's processes anew, and with about 550 machines that each
    // start a process every second nobody got a turn any more (issue 175, tests/resting.rs of crystal).
    // Where the limit for tasks is not known (`native::know_tasks` was not called, or a limit can't be read), as before: 1,024.
    let most = if native::tasks_known() { native::places() / 4 * 3 } else { UNKNOWN.min(native::places() / 4 * 3) };
    while native::live() > most && relief() {}
    // Whoever swaps two machines' marks gets none of the other's processes.
    own.map(|p| p.1).filter(|p| p.files == files).unwrap_or_else(|| Procs { files, ..Procs::new() })
}
/// End those of the machine that has rested longest. `false`: none rests.
pub(crate) fn relief() -> bool {
    let mut g = table();
    let Some(k) = g.iter().min_by_key(|(_, p)| p.0).map(|(k, _)| *k) else { return false };
    let old = g.remove(&k);
    drop(g);
    drop(old);
    true
}
/// The machine rests.
pub(crate) fn keep(t: &mut TlbState, p: Procs) {
    if t.inst == 0 {
        t.inst = fresh();
    }
    table().insert(t.inst, (Instant::now(), p));
}
/// The watchdog calls this now and then. Whether it should come again.
pub fn sweep() -> bool {
    let more = tidy();
    native::prepare(FRESH);
    (snowglob_flake::trim_all(SPARE_MIB * 256, 256 << 20) > 0) | more
}
/// The same for a program whose machines live in `Smp`: it gives memory back by itself, and starts nothing ahead.
pub(crate) fn tidy() -> bool {
    let mut g = table();
    let old: Vec<u64> = g.iter().filter(|(_, p)| p.0.elapsed() > REST).map(|(k, _)| *k).collect();
    let old: Vec<_> = old.iter().filter_map(|k| g.remove(k)).collect();
    let more = !g.is_empty();
    drop(g);
    drop(old);
    more
}

/// The machine's side.
pub struct TlbState {
    /// Names one machine value. It comes from a counter and is never reused. 0: it has no confined processes.
    inst: u64,
    shared: AtomicBool,
    /// The machine, for `flake::book`, which names it by the place of its `Used`. Held, so that no other machine gets that place as long as
    /// this one goes by it: it may rest, without confined processes, and be copied then.
    #[cfg(feature = "hostile")]
    book: Option<std::sync::Weak<native::Used>>,
}
impl TlbState {
    pub const fn new() -> TlbState {
        TlbState {
            inst: 0,
            shared: AtomicBool::new(false),
            #[cfg(feature = "hostile")]
            book: None,
        }
    }
    /// Pages of this machine may have become shared.
    pub fn share(&self) {
        self.shared.store(true, Relaxed);
    }
    pub fn is_shared(&self) -> bool {
        self.shared.load(Relaxed)
    }
    /// Memory may have changed behind the TLBs.
    pub fn forget(&mut self) {
        // Changes to memory are found through the list in `Pages` and the log of moved file pages.
        self.share();
    }
}
impl TlbState {
    /// Bytes that the host spends on the page tables of a machine that doesn't run at this moment.
    pub fn tables(&self) -> u64 {
        table().get(&self.inst).map_or(0, |p| p.1.used.account.now())
    }
    /// Gives the confined processes of the machine back, which must not run: they map its pages, for reading too. PK_KEEPMAPS=1 leaves them, the control.
    pub(crate) fn let_go(&mut self) {
        if self.inst != 0 && snowglob_flake::switch("PK_KEEPMAPS").is_err() {
            let p = table().remove(&std::mem::take(&mut self.inst));
            drop(p);
        }
    }
}
impl Default for Procs {
    fn default() -> Procs {
        Procs::new()
    }
}
impl Drop for TlbState {
    fn drop(&mut self) {
        if self.inst != 0 {
            let p = table().remove(&self.inst);
            drop(p);
        }
    }
}
impl Clone for TlbState {
    fn clone(&self) -> TlbState {
        #[cfg(feature = "hostile")]
        snowglob_flake::book::copied(self.book.as_ref().map_or(0, |u| u.as_ptr() as usize));
        self.share();
        TlbState::new()
    }
}

/// Mistakes that a control asks for by name, in builds for tests only. Inlined into other crates, or the product would have the names.
#[inline(always)]
pub fn fault(name: &str) -> bool {
    snowglob_flake::switch(name).is_ok()
}

/// The slots while one CPU holds the kernel lock: the current one, and the others.
pub(crate) struct Slots<'a> {
    pub cur: usize,
    all: *mut Procs,
    _all: std::marker::PhantomData<&'a mut Procs>,
}
impl<'a> Slots<'a> {
    pub fn all(c: &'a mut Procs, t: &mut TlbState, cur: usize) -> (&'a mut Cpu, Slots<'a>) {
        if c.cpus.is_empty() {
            c.add();
        }
        // `cur` may be from another machine: any slot will do to begin with.
        let cur = cur.min(c.cpus.len() - 1);
        #[cfg(feature = "hostile")]
        (t.book = Some(std::sync::Arc::downgrade(&c.used)));
        if std::mem::take(t.shared.get_mut()) && !fault("PK_NOSHARE") {
            c.cpus.iter_mut().for_each(|c| c.drop_writable());
        }
        let all: *mut Procs = c;
        // SAFETY: `K` holds the reference to the CPU of slot `cur`, `Slots` reaches the others only.
        (unsafe { &mut (&mut (*all).cpus)[cur] }, Slots { cur, all, _all: std::marker::PhantomData })
    }
    fn keys(&mut self) -> &mut Vec<Key> {
        // SAFETY: nothing else refers to the keys.
        unsafe { &mut (*self.all).keys }
    }
    /// The CPU of slot `i`, `cpu` being the current one.
    pub(crate) fn at<'b>(&'b mut self, i: usize, cpu: &'b mut Cpu) -> &'b mut Cpu {
        if i == self.cur {
            // Planted for the control of the Miri step (scripts/miri.sh): a second reference to the current CPU, written through while
            // `cpu` is live. Miri must refuse it.
            #[cfg(snowglob_miri_control)]
            {
                // SAFETY: none; this is the fault.
                let again: &mut Cpu = unsafe { &mut (&mut (*self.all).cpus)[i] };
                again.stamp = again.stamp.wrapping_add(0);
            }
            cpu
        } else {
            // SAFETY: not the current one.
            unsafe { &mut (&mut (*self.all).cpus)[i] }
        }
    }
    /// `mm` is about to run here. If it had its process on another list, that one doesn't know what became of it since: it gets another name, and
    /// with that a new process.
    pub(crate) fn bind(&mut self, mm: &mut Mm, files: u64, cpu: &mut Cpu) {
        // SAFETY: nothing else refers to it.
        let (id, whose) = unsafe { ((*self.all).id, std::mem::replace(&mut (*self.all).files, files)) };
        if whose != files {
            self.evict(cpu);
        }
        if mm.stamp.home() != id {
            let new = Stamp::at(id);
            crate::trace!("n {} {}", mm.stamp.name(), new.name());
            mm.stamp = new;
        }
    }
    /// Another machine is here than the one whose processes these are.
    #[cold]
    fn evict(&mut self, cpu: &mut Cpu) {
        for i in 0..self.keys().len() {
            self.keys()[i] = Key::default();
            let c = self.at(i, cpu);
            c.flush_tlb();
            c.shadow.recycle();
        }
        cpu.shadow.used.clear();
    }
    pub(crate) fn look(&mut self) {
        // SAFETY: nothing else refers to it.
        unsafe { (*self.all).look = true };
    }
    pub(crate) fn looks(&mut self) -> bool {
        // SAFETY: nothing else refers to it.
        unsafe { std::mem::take(&mut (*self.all).look) }
    }
    /// Take everything from the process of the address space `stamp`, if it still has one.
    pub fn end(&mut self, stamp: u64, cpu: &mut Cpu) {
        if let Some(i) = self.keys().iter().position(|k| k.stamp == stamp) {
            self.keys()[i] = Key::default();
            let c = self.at(i, cpu);
            c.flush_tlb();
            c.shadow.recycle();
        }
    }
    /// Free the confined processes of address spaces that no longer exist.
    #[inline]
    pub(crate) fn reap(&mut self, cpu: &mut Cpu) {
        let d = DEAD.with_borrow_mut(std::mem::take);
        for id in d {
            self.end(id, cpu);
        }
        if native::wanted() && cpu.shadow.used.greedy() {
            self.give_back(cpu);
        }
        if cpu.shadow.used.account.over(0) {
            self.lighten(cpu);
        }
    }
    /// The machine's mappings cost more than they may: unmap everything in the processes used longest ago, and a quarter
    /// more than need be, as otherwise the next page would bring us here again.
    #[cold]
    fn lighten(&mut self, cpu: &mut Cpu) {
        let (cur, account) = (self.cur, cpu.shadow.used.account.clone());
        cpu.shadow.used.empty_idle();
        let spare = account.soon() / 4;
        let mut old: Vec<(u64, usize)> =
            self.keys().iter().enumerate().map(|(i, k)| (k.used, i)).filter(|k| k.0 != 0 && k.1 != cur).collect();
        old.sort_unstable();
        for (_, i) in old {
            if !account.over(spare) {
                return;
            }
            if self.at(i, cpu).shadow.busy() || !self.at(i, cpu).shadow.live() {
                continue;
            }
            self.keys()[i] = Key::default();
            let c = self.at(i, cpu);
            c.flush_tlb();
            c.shadow.recycle();
            native::add(&native::STATS.emptied, 1);
            cpu.shadow.used.empty_idle();
        }
    }
    /// Another machine has none, and this one has more than its share: give back those used longest ago.
    #[cold]
    fn give_back(&mut self, cpu: &mut Cpu) {
        let cur = self.cur;
        let mut idle: Vec<(u64, usize)> =
            self.keys().iter().enumerate().map(|(i, k)| (k.used, i)).filter(|k| k.0 != 0 && k.1 != cur).collect();
        idle.sort_unstable();
        for (_, i) in idle {
            cpu.shadow.used.clear();
            if !cpu.shadow.used.greedy() {
                return;
            }
            if !self.at(i, cpu).shadow.busy() {
                self.keys()[i] = Key::default();
                let c = self.at(i, cpu);
                c.flush_tlb();
                c.shadow.recycle();
            }
        }
        cpu.shadow.used.clear();
    }
    /// Make `cpu` the one for an address space.
    #[inline]
    pub(crate) fn select(&mut self, cpu: &mut &'a mut Cpu, stamp: u64, epoch: u64) {
        let cur = self.cur;
        crate::trace!("C {stamp}");
        let k = &self.keys()[cur];
        if (k.stamp, k.epoch) != (stamp, epoch) {
            self.switch(cpu, stamp, epoch);
        }
    }
    fn switch(&mut self, cpu: &mut &'a mut Cpu, stamp: u64, epoch: u64) {
        let cur = self.cur;
        let hit = self.keys().iter().position(|k| k.stamp == stamp);
        let i = hit.unwrap_or_else(|| {
            // A slot whose process runs on some CPU stays.
            let used: Vec<u64> = self.keys().iter().map(|k| k.used).collect();
            let n = used.len();
            match (0..n).filter(|&i| !self.at(i, cpu).shadow.busy()).min_by_key(|&i| used[i]) {
                Some(i) if used[i] == 0 || n >= SLOTS || cpu.shadow.used.tight() => i,
                _ => {
                    // SAFETY: the CPUs themselves stay where they are.
                    unsafe { (*self.all).add() };
                    n
                }
            }
        });
        if i != cur {
            // SAFETY: `cpu` moves from slot `cur` to slot `i`, and nobody else holds either.
            let new = unsafe { &mut (&mut (*self.all).cpus)[i] };
            *cpu = new;
            self.cur = i;
        }
        if hit.is_none() {
            cpu.shadow.recycle();
        }
        if hit.is_none() || self.keys()[i].epoch != epoch {
            cpu.flush_tlb();
        }
        // SAFETY: nothing else refers to it.
        let used = unsafe {
            (*self.all).tick += 1;
            (*self.all).tick
        };
        cpu.stamp = stamp;
        self.keys()[i] = Key { stamp, epoch, used };
        crate::trace!("B {stamp} {:p}", &cpu.shadow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::bare::Machine;
    /// A guest has had all of its process. Safe code can swap the marks of two machines, or their files, and no guest may then run in what another
    /// one left behind.
    #[test]
    fn nobody_gets_the_processes_of_another_machine() {
        let rests = |m: &mut Machine| {
            let p = take(m);
            let id = p.id;
            keep(&mut m.tlb, p);
            id
        };
        let (mut a, mut b) = (Machine::default(), Machine::default());
        let (had, other) = (rests(&mut a), rests(&mut b));
        assert_eq!(rests(&mut a), had, "control: a machine finds its own again");
        std::mem::swap(&mut a.tlb, &mut b.tlb);
        assert_ne!(take(&mut a).id, other, "the marks were swapped");
        // And while it runs: other files in its place.
        let mut p = take(&mut a);
        let mut slot = 0;
        for (now, stays) in [(a.fs.log().0, true), (b.fs.log().0, false)] {
            let (cpu, mut s) = Slots::all(&mut p, &mut a.tlb, slot);
            s.keys()[0] = Key { stamp: 7, epoch: 0, used: 1 };
            s.bind(&mut Mm::new(), now, cpu);
            assert_eq!(s.keys()[0].stamp == 7, stays);
            slot = s.cur;
        }
    }
    /// After a snapshot the machine goes on in the process that it has: on 27 December 2026 it began in an empty one each time, which no test said.
    /// The snapshot, and a machine made from it, never have the name of that process, whoever writes first.
    #[test]
    fn a_machine_keeps_its_process_after_a_copy_and_the_copy_does_not_get_it() {
        for copy_first in [false, true] {
            let (mut p, mut q, mut m) = (Procs::new(), Procs::new(), Machine::default());
            let id = m.mms.insert(Mm::new());
            // Points a CPU at the address space, as `Hands::point` does, and gives its name.
            let run = |p: &mut Procs, m: &mut Machine| {
                let _at = At::of(p);
                let (mut cpu, mut s) = Slots::all(p, &mut m.tlb, 0);
                let mm = m.mms.get_mut(id).unwrap();
                s.bind(mm, m.fs.log().0, cpu);
                s.select(&mut cpu, mm.stamp.name(), m.fs.epoch());
                mm.stamp.name()
            };
            let had = run(&mut p, &mut m);
            assert_eq!(run(&mut p, &mut m), had, "control: nothing was copied");
            let (mut c, kept) = (unsafe { snowglob_flake::at_rest(|| m.clone()) }, unsafe { snowglob_flake::at_rest(|| m.clone()) });
            let other = if copy_first { run(&mut q, &mut c) } else { 0 };
            assert_eq!(run(&mut p, &mut m), had, "the machine lost its process");
            let other = if copy_first { other } else { run(&mut q, &mut c) };
            let left = kept.mms.get(id).unwrap().stamp.name();
            assert!(other != had && left != had && left != other, "{had}, {other}, {left}: two have one name");
        }
    }
    /// `Slots` hands out the current slot's CPU as a `&mut` and reaches the other slots through a raw pointer to the whole
    /// `Procs`: `&mut (*all).cpus` and an index into it, which makes a `&mut` to the list while the one to the current CPU is live
    /// (`at`, `switch`, and `add`, which may move the list). That is sound only because the CPUs are boxed: the reference to the
    /// list covers the boxes' pointers, not the CPUs behind them. Under Miri, with Stacked Borrows and with Tree Borrows
    /// (scripts/miri.sh), this catches a change that lets the two overlap; its control is `cfg(snowglob_miri_control)` in `at`.
    #[test]
    fn the_current_cpu_stays_valid_while_the_others_are_reached() {
        let (mut p, mut t) = (Procs::new(), TlbState::new());
        let (mut cpu, mut s) = Slots::all(&mut p, &mut t, 0);
        // Each new address space takes a new slot: the list grows, may move, and `cpu` moves to the new CPU.
        for stamp in 1..=20u64 {
            s.select(&mut cpu, stamp, 0);
            assert_eq!(cpu.stamp, stamp);
            // While `cpu` is live, write every other CPU through `at`, then `cpu` again.
            for i in 0..s.keys().len() {
                let before = cpu.stamp;
                let c = s.at(i, cpu);
                c.stamp = c.stamp.wrapping_add(0);
                c.flush_tlb();
                cpu.stamp = before;
            }
            cpu.flush_tlb();
        }
        // Back to an address space that has its slot: `cpu` moves to an older CPU.
        s.select(&mut cpu, 3, 0);
        let cur = s.cur;
        assert_eq!((cpu.stamp, s.keys()[cur].stamp), (3, 3));
        // Take another's process, and all of them (another machine's files), with `cpu` live across both.
        s.end(7, cpu);
        assert_eq!(s.keys().iter().filter(|k| k.stamp == 7).count(), 0);
        s.bind(&mut Mm::new(), 1, cpu);
        cpu.stamp = 0;
        assert!(s.keys().iter().all(|k| k.stamp == 0));
        assert_eq!(p.cpus.len(), 20, "one CPU for each address space");
    }
    /// A thread that only takes machines away never runs one, and nobody asks for its list.
    #[test]
    fn the_list_of_the_dead_ends_somewhere() {
        (0..100_000).for_each(dead);
        let n = DEAD.with_borrow(Vec::len);
        assert!(n <= 4096, "{n} are kept");
        assert!(DEAD.with_borrow(|d| d.contains(&99_999)), "the last one is still told");
    }
}
