//! Preparing a template so that clones start fast. Native engine only.
use std::sync::Arc;

use crate::{follow::Seen, guest::Memory, slots, smp::apart};

/// For every machine at rest: whoever is inside one, in a turn or `Smp::with`, can't use what moves pages, see `apart`. Nobody writes these anew: they come with `Memory`.
impl<M: Memory> Layout for M {}
pub trait Layout: Memory {
    /// The frames that nobody but this machine has, for a machine at rest. What maps its pages by number, or will, is thrown away: a page may lose its contents next.
    #[doc(hidden)]
    fn only_mine(&mut self, held: &[u32]) -> Vec<u32> {
        apart();
        self.tlb().forget();
        let (mms, _) = self.spaces();
        for id in mms.iter().map(|m| m.0).collect::<Vec<_>>() {
            if let Some(mm) = mms.get_mut(id) {
                mm.plan = None;
            }
        }
        self.mine(held)
    }
    #[doc(hidden)]
    fn mine(&self, held: &[u32]) -> Vec<u32> {
        let (mms, fs) = self.spaces_ref();
        snowglob_flake::only_in(mms.own().map(|m| &*m.pages).chain(fs.own_files()), held)
    }
    /// The pages that nobody else has go to a file in `dir`, for a machine that does not run and will not soon. It stays usable: whoever looks at a page
    /// reads it back. After an error some may have gone, and nothing is lost. `held`: pages the caller has one more reference to each, and which it keeps
    /// everybody from until this is over.
    ///
    /// # Safety
    /// No guest may run or begin, and `let_go` gives up every confined process that maps these pages before they are sent.
    unsafe fn send_away(&mut self, dir: &std::path::Path, held: &[u32]) -> (crate::away::Away, std::io::Result<()>) {
        self.tlb().let_go();
        let mut v = self.only_mine(held);
        // Some may be in a file already: in one of its own, or in that of a machine it was copied from.
        v.retain(|&i| !snowglob_flake::cold::seems(i));
        // SAFETY: the caller keeps the machine at rest; `let_go` and `only_mine` leave these frames exclusive and unmapped.
        unsafe { crate::away::Away::put(dir, v) }
    }
    /// All of them back at once, which is faster than one by one.
    fn fetch_back(&mut self, a: crate::away::Away, held: &[u32]) {
        apart();
        let v = self.mine(held);
        a.back(&v)
    }
    /// Every page, some more than once: 0 private memory, 2 shared memory without a name, 3 files.
    fn each_frame(&self, mut f: impl FnMut(usize, &snowglob_flake::Frame)) {
        let (mms, fs) = self.spaces_ref();
        for (_, mm) in mms.iter() {
            mm.pages.for_each(0..snowglob_flake::MAX_PAGES, |_, p| f(0, p));
        }
        for i in fs.all_inodes() {
            let kind = if fs.stat(i).is_ok_and(|s| s.nlink == 0) { 2 } else { 3 };
            if let Some(m) = fs.map_of(i) {
                m.for_each(0..snowglob_flake::MAX_PAGES, |_, p| f(kind, p));
            }
        }
    }
    /// Processes of clones will probably write what those of `trial`, a clone, wrote: copy that before they run.
    /// Returns what the ones that ran map at the start.
    fn learn(&mut self, trial: &Self) -> Vec<(u32, Arc<crate::native::Plan>)> {
        let mut ran = vec![];
        let (mms, _) = self.spaces();
        for id in mms.iter().map(|m| m.0).collect::<Vec<_>>() {
            if let (Some(mm), Some(t)) = (mms.get_mut(id), trial.spaces_ref().0.get(id)) {
                mm.ahead = Some(t.written());
                ran.extend(mm.plan.clone().filter(|_| !t.wrote.is_empty()).map(|p| (id, p)));
            }
        }
        ran
    }
    /// `seal`, and give the pages of every mapping consecutive frames, and prepare the mappings of each process,
    /// so that a clone starts with a few large mappings. Returns pages moved, pages and mappings planned.
    fn lay_out(&mut self) -> [usize; 3] {
        apart();
        // Those stay as they are: somebody else may write to them.
        let (mms, fs) = self.spaces();
        let shared =
            mms.iter().flat_map(|m| m.1.vmas().iter().filter(|v| v.ino != 0 && v.shared()).map(|v| v.ino).collect::<Vec<_>>()).collect();
        // Merges equal pages and drops empty ones, so it must come first.
        fs.freeze_except(&shared);
        let mut moved = std::collections::BTreeMap::<u32, snowglob_flake::Frame>::new();
        let mut files = std::collections::BTreeSet::new();
        // A small hole in anonymous memory gets a page of zeroes in the mapping, not in the machine: it would cost
        // two mappings. `gaps` and through it the plan keep these pages.
        let mut gaps = std::collections::BTreeMap::<(u64, u64), snowglob_flake::Frame>::new();
        let mut run = |old: Vec<(u64, snowglob_flake::Frame)>, fill: Option<u64>| -> Vec<(u64, snowglob_flake::Frame)> {
            let (mut all, mut last) = (vec![], u64::MAX - 100);
            for (i, f) in old {
                if fill.is_some() && i > last && i - last <= 33 {
                    all.extend((last + 1..i).map(|i| (i, None)));
                }
                last = i;
                all.push((i, Some(f)));
            }
            let n = all.iter().filter(|(_, f)| f.as_ref().is_none_or(|f| !moved.contains_key(&f.index()))).count();
            // SAFETY: every returned frame is zeroed for a gap or filled by a full-page copy below before it is shared.
            let mut new = unsafe { snowglob_flake::Frame::extent(n) };
            let mut out = vec![];
            for (i, f) in all {
                let Some(f) = f else {
                    let g = new.next().expect("counted");
                    // SAFETY: new and ours alone.
                    unsafe { std::ptr::write_bytes(g.ptr(), 0, snowglob_flake::PAGE_SIZE) };
                    gaps.insert((fill.expect("only then"), i), g);
                    continue;
                };
                let g = moved.entry(f.index()).or_insert_with(|| {
                    let g = new.next().expect("counted");
                    // SAFETY: two live frames, the new one ours alone.
                    unsafe { std::ptr::copy_nonoverlapping(f.ptr(), g.ptr(), snowglob_flake::PAGE_SIZE) };
                    g
                });
                out.push((i, g.clone()));
            }
            out
        };
        let ids: Vec<u32> = mms.iter().map(|m| m.0).collect();
        for &id in &ids {
            let Some(mm) = mms.get_mut(id) else { continue };
            for v in mm.vmas().to_vec() {
                if v.ino != 0 && files.insert(v.ino) {
                    let mut old = vec![];
                    if let Some(p) = fs.map_of(v.ino) {
                        p.for_each(0..u64::MAX >> 13, |i, f| old.push((i, f.clone())));
                    }
                    let new = run(old, v.shared().then_some(v.ino));
                    if let Some(p) = fs.pages_mut(v.ino) {
                        new.into_iter().for_each(|(i, f)| p.insert(i, f));
                    }
                }
                if !v.shared() {
                    let mut old = vec![];
                    mm.pages.for_each(v.start >> 12..v.end >> 12, |i, f| old.push((i, f.clone())));
                    run(old, (v.ino == 0).then_some(1 << 63 | id as u64)).into_iter().for_each(|(i, f)| mm.pages.place(i, f));
                }
            }
        }
        // Nothing mapped so far is right any more.
        *self.tlb() = slots::TlbState::new();
        let mut n = [moved.len(), 0, 0];
        drop(moved);
        self.seal_all_but(&shared);
        let (mms, fs) = self.spaces();
        fs.forget_moves();
        let gaps = Arc::new(gaps);
        for id in ids {
            let Some(mm) = mms.get_mut(id) else { continue };
            mm.pages.take_told();
            mm.wrote = Default::default();
            let p = mm.plan_from(id, fs, &gaps);
            (n[1], n[2]) = (n[1] + p.size().0, n[2] + p.size().1);
            mm.later = None;
            mm.plan = p.fits().then(|| Arc::new(p.keep(gaps.clone())));
        }
        n
    }
    /// The opposite: gives up what was prepared.
    fn forget_return(&mut self) {
        let (mms, _) = self.spaces();
        for id in mms.iter().map(|m| m.0).collect::<Vec<_>>() {
            mms.get_mut(id).into_iter().for_each(|mm| mm.later = None);
        }
    }
    /// For a snapshot that a machine will go back to: plan the mappings of each process and prepare one that has them. On a thread
    /// of its own, from a copy, as this may take milliseconds and somebody waits. Until it is done, a return is only slower.
    /// The plan stays right as long as the snapshot does not run, and the process that a return takes is replaced: `Mm::settle`.
    fn expect_return(&mut self)
    where
        Self: Clone + Send + 'static,
    {
        let copy = self.clone();
        // The copy stays as it is, and what it has the snapshot has at this place of its own list.
        let seen = Seen::of(self.spaces_ref().1);
        let mut all = vec![];
        let (mms, _) = self.spaces();
        for id in mms.iter().map(|m| m.0).take(32).collect::<Vec<_>>() {
            let Some(mm) = mms.get_mut(id) else { continue };
            all.push((id, Arc::downgrade(mm.later.get_or_insert_with(Default::default))));
        }
        crate::native::arm_later(Box::new(move || {
            let mut plans = vec![];
            for (id, l) in all {
                // Otherwise the snapshot is gone.
                let (Some(l), Some(mm)) = (l.upgrade(), copy.spaces_ref().0.get(id)) else { continue };
                if l.get().is_none() {
                    let mut p = mm.plan_from(id, copy.spaces_ref().1, &Default::default());
                    p.seen = seen;
                    if p.fits() {
                        let _ = l.set(Arc::new(p));
                    }
                }
                plans.extend(l.get().map(Arc::downgrade));
            }
            plans
        }));
    }
}
