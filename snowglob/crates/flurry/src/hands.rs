//! What Linux has in its hands while it answers a guest: the confined processes of its machine, one of them pointed at an address space. It says
//! which address space, and what the guest asked for; what is mapped where, and who has to hear of a change, is decided here.
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use crate::follow::{self, catch_up, Seen};
use crate::guest::Memory;
use crate::mm::{Mm, Note, Space};
use crate::native;
use crate::slots::{Procs, Slots, TlbState};
use crate::smp::{old_plan, Behind, Running, System, EARLY};
use crate::{Cpu, Exit};
use snowglob_fs::Errno;

pub use crate::native::{clock, FS, GS};
pub use crate::native::{Stop, Who, POOL_MOST, POOL_PAGES};

/// Lent to `System::turn`, and to nobody else: only the engine makes one, for one machine and one turn.
///
/// The CPU in it, what that has mapped and the kernel's own translations are the engine's:
/// ```compile_fail,E0616
/// fn f(h: &mut snowglob_flurry::hands::Hands) { h.cpu.flush_tlb(); }
/// ```
/// ```
/// fn f(h: &mut snowglob_flurry::hands::Hands) { h.flush_tlb(); }
/// ```
pub struct Hands<'a> {
    cpu: &'a mut Cpu,
    slots: Slots<'a>,
    /// Where the slot is remembered until the next turn.
    slot: &'a mut usize,
    behind: &'a mut Behind,
    /// `cpu` was compared with its address space in this turn. Before that its translations may be of pages that are somebody else's by now.
    ready: bool,
    /// Nanoseconds that the machine has run.
    pub icount: u64,
    /// The machine's monotonic clock when `icount` was zero.
    pub time_base: u64,
}
impl<'a> Hands<'a> {
    pub(crate) fn new(procs: &'a mut Procs, t: &mut TlbState, slot: &'a mut usize, behind: &'a mut Behind) -> Hands<'a> {
        let (cpu, slots) = Slots::all(procs, t, *slot);
        *slot = slots.cur;
        Hands { cpu, slots, slot, behind, ready: false, icount: 0, time_base: 0 }
    }
    /// The CPU, for translations of the address space that it points at.
    #[inline]
    pub fn lend(&mut self) -> Lent<'_> {
        Lent::of(self.cpu())
    }
    #[inline]
    fn cpu(&mut self) -> &mut Cpu {
        if !self.ready {
            self.cpu.flush_tlb();
            self.ready = true;
        }
        self.cpu
    }
    /// The machine has so many pages of memory: what its mappings may cost follows from that.
    pub fn allow(&mut self, pages: usize) {
        self.cpu.shadow.used.account.allow(pages as u64 * 4096);
    }
    /// Give up the processes of address spaces that are gone.
    pub(crate) fn reap(&mut self) {
        self.slots.reap(self.cpu);
    }
    /// Point at an address space.
    #[inline]
    pub fn use_mm<M: Memory>(&mut self, m: &mut M, id: u32) {
        self.reap();
        self.point(m, id);
    }
    fn point<M: Memory>(&mut self, m: &mut M, id: u32) {
        // Leaving an address space with unmaps still to be made known.
        if self.cpu.shadow.pending() {
            self.slots.look();
        }
        let (mms, fs) = m.spaces();
        let Some(mm) = mms.get_mut(id) else { return };
        self.slots.bind(mm, fs.log().0, self.cpu);
        self.slots.select(&mut self.cpu, mm.stamp.name(), fs.epoch());
        *self.slot = self.slots.cur;
        follow::arrive(m, self.cpu, id);
        self.ready = true;
    }
    /// The address space `id`, if it is the one that the CPU points at.
    fn here<'m, M: Memory>(&self, m: &'m mut M, id: u32) -> Option<(&'m mut Mm, &'m mut snowglob_fs::Fs)> {
        let (mms, fs) = m.spaces();
        mms.get_mut(id).filter(|mm| self.ready && self.cpu.is_of(mm, fs)).map(|mm| (mm, fs))
    }
    /// The program is new: map what earlier runs of it needed first.
    pub fn foresee<M: Memory>(&mut self, m: &mut M, id: u32) {
        if self.here(m, id).is_some() {
            follow::foresee(m, self.cpu, id);
        }
    }
    /// Forget all translations of our own.
    pub fn flush_tlb(&mut self) {
        self.cpu.flush_tlb();
    }
    /// What lay from `s` to before `e` is gone or may be used otherwise: take it from the process now. Whatever changes a mapping writes that
    /// down by itself, so without this it only happens later.
    pub fn forget<M: Memory>(&mut self, m: &mut M, id: u32, s: u64, e: u64) {
        let (s, e) = (s >> 12, e.min(crate::VA_LIMIT) >> 12);
        let Some((mm, _)) = self.here(m, id).filter(|_| s < e) else { return };
        self.cpu.shadow.unmap(s, e);
        if e - s >= 64 {
            self.cpu.flush_tlb();
        } else {
            (s..e).for_each(|p| self.cpu.invalidate_page(p << 12));
        }
        mm.pages.all_know(s, e);
    }
    /// A copy of the address space for a child, without what is marked for that. Nobody writes to a page that both have.
    pub fn fork<M: Memory>(&mut self, m: &mut M, id: u32) -> Result<Mm, Errno> {
        let at = self.here(m, id).is_some();
        let (mms, fs) = m.spaces();
        let mm = mms.get_mut(id).ok_or(Errno::ENOMEM)?;
        let mut c = mm.fork(fs);
        // What the parent had mapped is no plan for a child that lacks some of it.
        let less = match c.drop_marked(fs) {
            Ok(l) => l,
            Err(e) => {
                c.release(fs);
                return Err(e);
            }
        };
        if !at {
            return Ok(c);
        }
        // The child holds every frame of its page map from now on, though it maps them only at its first faults.
        #[cfg(feature = "hostile")]
        if snowglob_flake::book::on() {
            let mut held = Vec::new();
            c.pages.for_each(0..crate::VA_LIMIT >> 12, |_, f| held.push(f.index()));
            snowglob_flake::book::forked(self.cpu.shadow.pid(), held);
        }
        if less {
            c.ahead = None;
        } else if native::PLAN_FORK.load(Relaxed) > 0 {
            let t = native::clock();
            c.plan = self.cpu.shadow.plan().map(Arc::new);
            native::add(&native::STATS.ns_begin, native::clock() - t);
        }
        // The page map is shared from here on, so writable translations must go.
        if !crate::slots::fault("PK_NOCOW") {
            self.cpu.drop_writable();
        }
        mm.pages.all_know_rights();
        // Other threads may run: what they still write must not come after a page of ours was copied.
        if self.cpu.shadow.busy() && !self.cpu.shadow.sync() {
            c.release(fs);
            return Err(Errno::ENOMEM);
        }
        crate::trace!("k {}", c.stamp.name());
        Ok(c)
    }
    /// A thread of this address space stopped: map the page it lacked (`None`), or say what it wants, and why there is no page.
    pub fn handle<M: Memory>(&mut self, m: &mut M, id: u32, stop: &Stop) -> (Option<Exit>, Note) {
        let max_own = m.may_own(id).unwrap_or(0);
        let Some((mm, fs)) = self.here(m, id) else { return (None, Note::Segv) };
        let mut space = Space { mm, fs, max_own, note: Note::Segv };
        let exit = stop.handle(self.cpu, &mut space);
        let note = space.note;
        m.charge(id);
        (exit, note)
    }
    /// Nothing runs, but a thread of this space, `who`, wakes soon: a process for it, as if we had just switched away from it. With more than
    /// `most` pages it starts without its mappings.
    pub fn prepare<M: Memory>(&mut self, m: &mut M, id: u32, who: Who, most: u64) {
        let (mms, fs) = m.spaces();
        let small = |m: &Mm| {
            let size = |ino| fs.stat(ino).map_or(0, |s| s.size);
            let files = m.vmas().iter().filter(|v| v.ino != 0).map(|v| (v.end - v.start).min(size(v.ino)) >> 12).sum::<u64>();
            m.pages.present() as u64 + files <= most
        };
        if let Some(mm) = mms.get_mut(id).filter(|m| m.plan.is_none() && m.ahead.is_none() && small(m)) {
            let p = mm.plan_from(id, fs, &Default::default());
            if p.fits() {
                let p = Arc::new(p);
                mm.plan = Some(old_plan(id, &p).unwrap_or(p));
            }
        }
        self.use_mm(m, id);
        if self.here(m, id).is_some() {
            self.cpu.shadow.run_as(who);
            EARLY.fetch_add(1, Relaxed);
            self.behind.push(self.cpu.shadow.publish());
        }
    }
    /// The pool of small mappings, if the confined process may use it now.
    pub fn pool(&self) -> u64 {
        self.cpu.shadow.pool()
    }
    /// To be said before the books are touched: whoever is at work in the pool, or still knows its address, finds out, if we `say` so.
    pub fn close_pool(&mut self, say: bool) {
        native::add(&native::STATS.pools, 1);
        self.cpu.shadow.close_pool(say);
    }
    /// Make the pool at `p` usable, all pages at once. `false`: not all of it can be written.
    pub fn open_pool<M: Memory>(&mut self, m: &mut M, id: u32, p: u64) -> bool {
        let max_own = m.may_own(id).unwrap_or(0);
        let Some((mm, fs)) = self.here(m, id).filter(|_| p & 4095 == 0 && p < crate::VA_LIMIT - (POOL_PAGES << 12)) else { return false };
        let all: Vec<u64> = (p >> 12..(p >> 12) + POOL_PAGES).collect();
        Space { mm, fs, max_own, note: Note::Segv }.write_into(&all, &mut self.cpu.shadow);
        m.charge(id);
        self.cpu.shadow.offer_pool(p)
    }
    #[cfg(feature = "hostile")]
    pub fn spill(&self, b: &[u8]) {
        self.cpu.shadow.spill(b);
    }
    /// What Linux chose to run: from here on it is a guest that runs in the process of its address space. `None`: that space is not there.
    pub(crate) fn enter<M: Memory>(
        &mut self,
        m: &mut M,
        (tid, id): (u32, u32),
        who: Who,
        lane: usize,
        zero: (u64, u64),
    ) -> Option<Running> {
        // Our own kernel may have changed a page of this one since it stopped.
        self.point(m, id);
        let stamp = self.here(m, id)?.0.stamp.name();
        self.cpu.shadow.run_as(who);
        let (go, upto) = native::Go::new(&mut self.cpu.shadow, lane, zero);
        Some(Running { tid, mm: id, stamp, slot: self.slots.cur, go, upto })
    }
    /// The process of `r` died before the thread ran: the next one starts empty.
    pub(crate) fn lost(&mut self, r: &Running) {
        let c = self.slots.at(r.slot, self.cpu);
        c.flush_tlb();
        c.shadow.lost(&r.go.stub);
    }
    /// Before others may take the lock: what changed is queued for every process that runs guest code. `asked`: Linux has a reason to look.
    pub(crate) fn flush<M: System>(&mut self, m: &mut M, run: &[Option<Arc<Running>>], seen: &mut Seen, asked: bool) {
        let now = Seen::of(m.spaces().1);
        if !asked & !self.slots.looks() & (now == *seen) & !snowglob_flake::in_limbo() & !self.cpu.shadow.pending() {
            return;
        }
        *seen = now;
        for (i, r) in run.iter().enumerate() {
            let Some(r) = r else { continue };
            if m.must_stop(r.tid, i) {
                r.go.kick();
            }
            let mut mine = false;
            let (mms, fs) = m.spaces();
            match mms.get_mut(r.mm).filter(|mm| mm.stamp.name() == r.stamp) {
                Some(mm) => {
                    let c = self.slots.at(r.slot, self.cpu);
                    // Another CPU, or our own kernel, moved a page under a program that runs. `told` is the test, PK_UNTOLD its control.
                    if mm.is_told() && !crate::slots::fault("PK_UNTOLD") || c.shadow.behind(fs) {
                        catch_up(mm, fs, c);
                    }
                    mine = c.shadow.pending();
                    if mine {
                        c.shadow.publish();
                    }
                }
                // It is gone, or another one is in its place, and the thread may still run: everything is taken from it.
                None => self.slots.end(r.stamp, self.cpu),
            }
            if mine || snowglob_flake::in_limbo() {
                self.behind.extend(r.go.stub.behind().map(|n| (r.go.stub.clone(), n)));
            }
        }
    }
}
/// The CPU for one access to the memory of a guest: nothing can be done with it, but to hand it to `Reach`.
/// It stays on its thread: pages that another one gives up while guests run would be somebody else's at once.
/// ```compile_fail,E0277
/// fn f<T: Send>() {}
/// f::<snowglob_flurry::hands::Lent>();
/// ```
pub struct Lent<'a>(pub(crate) &'a mut Cpu, std::marker::PhantomData<*mut ()>);
impl<'a> Lent<'a> {
    #[inline]
    pub(crate) fn of(cpu: &'a mut Cpu) -> Lent<'a> {
        Lent(cpu, std::marker::PhantomData)
    }
}
