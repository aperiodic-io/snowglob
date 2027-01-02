//! Keeping confined processes in step with the memory of our kernel. Native engine only.
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

use crate::Cpu;
use snowglob_fs::Fs;

use crate::guest::Memory;
use crate::mm::{Mm, Note, Space, Vma, WR, X};

/// How far somebody has followed what became of the pages of files.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Seen {
    at: u64,
    /// Which list that is a position of, see `Fs::log`.
    log: (u64, u64),
}
impl Seen {
    #[inline]
    pub(crate) fn of(fs: &Fs) -> Seen {
        Seen { at: fs.moved_len(), log: fs.log() }
    }
    /// Is it about the files that `fs` has?
    #[inline]
    pub(crate) fn same(&self, fs: &Fs) -> bool {
        self.log.0 == fs.log().0
    }
    /// Is this a position of the list that `fs` has?
    fn is_in(&self, fs: &Fs) -> bool {
        fs.knows(self.log.0, self.at)
    }
}

/// The CPU points at this address space now: what was prepared for it, and what it missed.
#[inline]
pub(crate) fn arrive<M: Memory>(m: &mut M, cpu: &mut Cpu, id: u32) {
    #[cfg(feature = "hostile")]
    let mut taken = false;
    let (mms, fs) = m.spaces();
    if let Some(mm) = mms.get_mut(id) {
        if mm.later.is_some() {
            mm.settle();
        }
        if let Some(p) = mm.plan.take().filter(|p| cpu.shadow.mapped == 0 && p.seen.is_in(fs)) {
            let t = crate::native::clock();
            #[cfg(feature = "hostile")]
            let before = cpu.shadow.live();
            cpu.shadow.install(&p);
            #[cfg(feature = "hostile")]
            {
                taken = !before && cpu.shadow.live();
            }
            // PK_UNCHANGED=1, the control of `pk returns`: what changed since the plan was made is not looked for.
            static BLIND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *BLIND.get_or_init(|| snowglob_flake::switch("PK_UNCHANGED").is_ok()) {
                mm.pages.take_told();
                cpu.shadow.seen = Seen::of(fs);
            }
            crate::native::add(&crate::native::STATS.ns_begin, crate::native::clock() - t);
        }
        if mm.ahead.is_some() {
            go_ahead(m, cpu, id);
        }
        let (mms, fs) = m.spaces();
        let Some(mm) = mms.get_mut(id) else { return };
        if mm.is_told() || cpu.shadow.behind(fs) {
            catch_up(mm, fs, cpu);
        }
        #[cfg(feature = "hostile")]
        if taken && snowglob_flake::book::on() {
            fits(mm, fs, cpu);
        }
    }
}
/// For `mem::book`, which can't see it: an address space took a process that was prepared in advance and heard what changed since. Is each page
/// that we have mapped there the one that it has now? It compares our own table, not the host's.
#[cfg(feature = "hostile")]
fn fits(mm: &Mm, fs: &Fs, cpu: &Cpu) {
    let (mut pages, mut bad) = (0, None);
    cpu.shadow.each(|i, frame, write| {
        pages += 1;
        let v = mm.vmas().get(mm.vmas().partition_point(|v| v.end <= i << 12)).filter(|v| v.start <= i << 12);
        let (is, may) = match v {
            None => (None, false),
            Some(v) if !v.shared() && mm.pages.get(i).is_some() => (mm.pages.get(i).map(|f| f.index()), mm.pages.still(i, frame, true)),
            Some(v) => match fs.map_of(v.ino).filter(|_| v.ino != 0).and_then(|m| m.get(v.page_of(i << 12))) {
                Some(f) => (Some(f.index()), v.shared()),
                None => (Some(crate::mm::zero_page().index()), false),
            },
        };
        if is != Some(frame) || write && !may {
            bad = bad.or(Some((i, frame, write, is)));
        }
    });
    snowglob_flake::book::fits(cpu.shadow.pid(), pages, bad);
}

pub(crate) fn foresee<M: Memory>(m: &mut M, cpu: &mut Cpu, id: u32) {
    let max_own = m.may_own(id).unwrap_or(0);
    let (mms, fs) = m.spaces();
    let Some(mm) = mms.get_mut(id) else { return };
    let mut got = vec![];
    Space { mm, fs, max_own, note: Note::Segv }.foresee(&mut |i, p, n| got.push((i, p, n)));
    cpu.map_guess(got);
    m.charge(id);
}
#[cold]
fn go_ahead<M: Memory>(m: &mut M, cpu: &mut Cpu, id: u32) {
    let t = crate::native::clock();
    let max_own = m.may_own(id).unwrap_or(0);
    let (mms, fs) = m.spaces();
    let Some(mm) = mms.get_mut(id) else { return };
    let Some(list) = mm.ahead.take().filter(|_| crate::native::PLAN_FORK.load(Relaxed) > 1) else { return };
    // Only pages that are there. A program can ask which are (mincore), and would hear what was written after the
    // checkpoint it went back to, or by a process it was not copied from.
    let list: Vec<u64> = list.iter().copied().filter(|&i| mm.is_there(i, fs)).collect();
    let shadow = &mut cpu.shadow;
    Space { mm, fs, max_own, note: Note::Segv }.write_ahead(&list, &mut |i, p| shadow.put(i, &p));
    crate::native::add(&crate::native::STATS.ns_ahead, crate::native::clock() - t);
    m.charge(id);
}
impl Mm {
    /// Before it first runs: what another thread prepared, if it is ready. As long as a snapshot waits for a return with the same
    /// plan, the next process is prepared.
    fn settle(&mut self) {
        let Some(l) = self.later.take() else { return };
        let Some(p) = l.get() else { return };
        self.plan = Some(p.clone());
        if Arc::strong_count(&l) > 1 {
            let p = Arc::downgrade(p);
            crate::native::arm_later(Box::new(|| vec![p]));
        }
    }
}

/// Does the mapping give these rights?
fn keep_stale() -> bool {
    static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KEEP.get_or_init(|| crate::slots::fault("PK_KEEPSTALE"))
}
fn allows(v: &Vma, write: bool, run: bool) -> bool {
    (!write || v.prot & WR != 0) && (!run || v.prot & X != 0)
}
/// Forget translations of pages that were replaced behind the back of an address space, and rights that are gone since: the same
/// frame may belong to a copy as well by now, or the mapping allows less.
pub(crate) fn catch_up(mm: &mut Mm, fs: &Fs, cpu: &mut Cpu) {
    let told = mm.pages.take_told();
    let (was, now) = (cpu.shadow.seen, Seen::of(fs));
    // The files are others than those that were mapped: nothing is known of them.
    let other = cpu.shadow.mapped != 0 && !was.is_in(fs);
    if told.all || other {
        // Too many to know which: everything of this address space is looked up again.
        cpu.flush_tlb();
        cpu.shadow.unmap(0, crate::VA_LIMIT >> 12);
    }
    // A copy of the files, or of the address space alone, was made: no page is ours alone.
    // PK_NOSHARE takes this away together with what `Slots::all` does: one of them alone is enough.
    let copied = (mm.copied.take() | (was.log != now.log)) && !crate::slots::fault("PK_NOSHARE");
    if copied || told.rights {
        cpu.drop_writable();
    }
    // To ask page by page takes long for many.
    let (few, many): (Vec<_>, Vec<_>) = told.pages.into_iter().partition(|p| p.1 - p.0 <= 1024);
    for (s, e) in many {
        cpu.flush_tlb();
        cpu.shadow.unmap(s, e);
    }
    // The control of `guest/reads.c`: in December 2026 `write_ahead` replaced pages, and our own translations of them stayed.
    let old = crate::slots::fault("PK_OLDREAD");
    for p in few.into_iter().flat_map(|p| p.0..p.1) {
        if !old {
            cpu.invalidate_page(p << 12);
        }
        let v = mm.vmas().get(mm.vmas().partition_point(|v| v.end <= p << 12)).filter(|v| v.start <= p << 12);
        let right = |(f, w, x)| v.is_some_and(|v| allows(v, w, x)) && mm.pages.still(p, f, w);
        // The control of the book's `kept` (verify/book): PK_KEEPSTALE=1 keeps every page that was told, right or not, and so below for pages
        // of files that moved.
        if cpu.shadow.entry(p).is_some_and(|e| !right(e)) && !keep_stale() {
            cpu.shadow.unmap(p, p + 1);
        }
        // Kept, for the book: the frame our kernel holds there counts as mapped from now on, if it is the one that was mapped. That frame
        // is read here, not taken from `right`, so a page kept wrongly stays a page the book looks at.
        #[cfg(feature = "hostile")]
        if cpu.shadow.entry(p).is_some() {
            if let Some(f) = mm.pages.get(p) {
                snowglob_flake::book::kept(cpu.shadow.pid(), p, f.index());
            }
        }
    }
    let new = fs.moved_since(was.at);
    cpu.shadow.seen = now;
    if cpu.shadow.mapped == 0 {
        return;
    }
    // The control of `guest/behind.c`: being too far behind is taken for "nothing happened".
    static DEAF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if new.is_none() && !DEAF.get_or_init(|| snowglob_flake::switch("PK_DEAF").is_ok()) {
        // Too far behind to know which: all pages of files are looked up again.
        for v in mm.vmas().iter().filter(|v| v.ino != 0) {
            cpu.shadow.unmap(v.start >> 12, v.end >> 12);
        }
        return;
    }
    for (ino, e) in new.into_iter().flatten() {
        let run = snowglob_fs::moved_pages(e);
        for v in mm.vmas().iter().filter(|v| v.ino == ino) {
            let Some(run) = run.clone() else {
                cpu.shadow.unmap(v.start >> 12, v.end >> 12);
                continue;
            };
            if run.end - run.start > 1 {
                // A run, mostly of pages that are gone: where this mapping has them, they are looked up again.
                let first = v.off >> 12;
                let (a, b) = (run.start.max(first), run.end.min(first + ((v.end - v.start) >> 12)));
                if a < b {
                    cpu.shadow.unmap((v.start >> 12) + a - first, (v.start >> 12) + b - first);
                }
                continue;
            }
            let page = run.start;
            let at = (page << 12).wrapping_sub(v.off).wrapping_add(v.start);
            if at < v.start || at >= v.end || !v.shared() && mm.pages.get(at >> 12).is_some() {
                continue;
            }
            // To write there is a right only to a shared mapping, and only while no copy of the machine has the page as well.
            let right = |(f, w, x)| {
                let there = fs.map_of(ino).and_then(|m| m.get(page)).is_some_and(|g| g.index() == f);
                there && allows(v, w, x) && (!w || v.shared() && fs.page_alone(ino, page))
            };
            if cpu.shadow.entry(at >> 12).is_some_and(|e| !right(e)) && !keep_stale() {
                cpu.shadow.unmap(at >> 12, (at >> 12) + 1);
            }
            // As above: the frame of the file that our kernel holds there, read apart from `right`.
            #[cfg(feature = "hostile")]
            if cpu.shadow.entry(at >> 12).is_some() {
                if let Some(f) = fs.map_of(ino).and_then(|m| m.get(page)) {
                    snowglob_flake::book::kept(cpu.shadow.pid(), at >> 12, f.index());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mm::{R, SHARED};
    use crate::pagestate::TOLD_MAX;
    use crate::HostPage;
    use snowglob_flake::Frame;

    const VA: u64 = 0x10_0000;
    const PAGE: u64 = VA >> 12;
    fn mm(prot: u8) -> (Fs, Mm) {
        let (mut fs, mut mm) = (Fs::new(), Mm::new());
        mm.insert(Vma { start: VA, end: VA + 4096, ino: 0, off: 0, shm: 0, mnt: 0, prot, flags: 0 }, &mut fs).unwrap();
        (fs, mm)
    }
    /// What `catch_up` leaves of a mapping to `ptr`, when the page is on the list.
    fn left(mm: &mut Mm, fs: &Fs, ptr: *mut u8, writable: bool, exec: bool) -> Option<(u32, bool, bool)> {
        let mut cpu = Cpu::new();
        cpu.shadow.seen = Seen::of(fs);
        cpu.shadow.put(PAGE, &HostPage { ptr, writable, exec });
        // The same frame again: it is on the list, and nothing changed.
        let same = mm.pages.get(PAGE).cloned().unwrap();
        mm.pages.place(PAGE, same);
        catch_up(mm, fs, &mut cpu);
        cpu.shadow.entry(PAGE)
    }
    /// A copy was made and nobody told this process: it still has the frame, and the right to write to it. With that it would
    /// write into the copy. The number of the frame alone doesn't show it.
    #[test]
    fn a_right_to_write_goes_when_the_page_is_shared() {
        let (fs, mut mm) = mm(R | WR);
        let p = mm.pages.put(PAGE, Frame::zeroed());
        let is = snowglob_flake::frame_of(p);
        assert_eq!(left(&mut mm, &fs, p, true, false), Some((is, true, false)), "control: nobody else has it, so it stays");
        let _copy = mm.pages.share_all();
        // The page is asked for itself, also if all rights are said to be taken already.
        mm.pages.all_know_rights();
        assert_eq!(left(&mut mm, &fs, p, true, false), None, "the copy has it too");
        assert_eq!(left(&mut mm, &fs, p, false, false), Some((is, false, false)), "to read it is no harm");
    }
    /// The same for a page that became part of a template: with the right to write, a machine would write into all that come from it.
    #[test]
    fn a_right_to_write_goes_when_the_page_is_in_a_template() {
        let (fs, mut mm) = mm(R | WR);
        let p = mm.pages.put(PAGE, Frame::zeroed());
        let _copy = {
            mm.pages.freeze();
            mm.pages.clone()
        };
        mm.pages.all_know_rights();
        assert_eq!(left(&mut mm, &fs, p, true, false), None, "to write");
        assert_eq!(left(&mut mm, &fs, p, false, false), Some((snowglob_flake::frame_of(p), false, false)), "to read it is no harm");
    }
    /// The same for rights that the mapping itself no longer gives.
    #[test]
    fn a_right_goes_that_the_mapping_does_not_give() {
        let (fs, mut mm) = mm(R);
        let p = mm.pages.put(PAGE, Frame::zeroed());
        assert_eq!(left(&mut mm, &fs, p, true, false), None, "to write");
        assert_eq!(left(&mut mm, &fs, p, false, true), None, "to run");
        assert!(left(&mut mm, &fs, p, false, false).is_some());
    }
    /// The same for a page of a file that is mapped shared: a copy of the machine has it as well.
    #[test]
    fn a_right_to_write_to_a_file_goes_when_the_file_is_copied() {
        let (mut fs, mut mm) = (Fs::new(), Mm::new());
        let ino = fs.create(1, b"f", 0o644, &snowglob_fs::Cred::root()).unwrap();
        fs.write_at(ino, 0, &[1; 4096]).unwrap();
        mm.insert(Vma { start: VA, end: VA + 4096, ino, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: SHARED }, &mut fs).unwrap();
        let mut check = |fs: &Fs, p: *mut u8, seen: Seen| {
            let mut cpu = Cpu::new();
            cpu.shadow.seen = seen;
            cpu.shadow.put(PAGE, &HostPage { ptr: p, writable: true, exec: false });
            catch_up(&mut mm, fs, &mut cpu);
            // It may stay to be read.
            cpu.shadow.entry(PAGE).is_some_and(|e| e.1)
        };
        // A copy that is gone again: this makes the page move, which is written down.
        drop(unsafe { snowglob_flake::at_rest(|| fs.clone()) });
        let old = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
        let seen = Seen::of(&fs);
        let p = unsafe { fs.page_mut(ino, 0) }.unwrap().as_mut_ptr();
        drop(old);
        assert!(fs.moved_len() > seen.at, "control: it moved");
        assert!(check(&fs, p, seen), "control: nobody else has it, so it stays");
        let _copy = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
        assert!(!check(&fs, p, seen), "the copy has it too");
    }
    /// A process that sleeps has two pages of a file mapped. The frame of the first is given back and taken by another file, and the page
    /// gets a new one; the second is written while a copy of the machine has it, so it moves and the copy keeps the old frame. Before the
    /// process runs again, `catch_up` takes both from it: it would read another file's page, or the copy's.
    #[test]
    fn a_frame_that_is_somebody_elses_now_is_unmapped() {
        // Other tests take frames from the same arena meanwhile: until the other file has the one given back, from the start.
        let attempt = || {
            let (mut fs, mut mm) = (Fs::new(), Mm::new());
            let root = snowglob_fs::Cred::root();
            let (ino, other) = (fs.create(1, b"f", 0o644, &root).unwrap(), fs.create(1, b"g", 0o644, &root).unwrap());
            fs.write_at(ino, 0, &[1; 2 * 4096]).unwrap();
            mm.insert(Vma { start: VA, end: VA + 2 * 4096, ino, off: 0, shm: 0, mnt: 0, prot: R, flags: SHARED }, &mut fs).unwrap();
            let mut cpu = Cpu::new();
            cpu.shadow.seen = Seen::of(&fs);
            for i in 0..2 {
                cpu.shadow.put(PAGE + i, &HostPage { ptr: fs.page_ptr(ino, i).unwrap(), writable: false, exec: false });
            }
            let frame = |fs: &Fs, ino, i| fs.map_of(ino).and_then(|m| m.get(i)).map(|f| f.index());
            let was = cpu.shadow.entry(PAGE).unwrap().0;
            fs.punch_hole(ino, 0, 4096).unwrap();
            fs.write_at(other, 0, &[2; 4096]).unwrap();
            if frame(&fs, other, 0) != Some(was) {
                return None;
            }
            fs.write_at(ino, 0, &[3; 4096]).unwrap();
            let was = cpu.shadow.entry(PAGE + 1).unwrap().0;
            let copy = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
            fs.write_at(ino, 4096, &[4; 4096]).unwrap();
            assert_eq!(frame(&copy, ino, 1), Some(was), "control: the copy has the old frame");
            catch_up(&mut mm, &fs, &mut cpu);
            Some([PAGE, PAGE + 1].map(|p| cpu.shadow.entry(p).is_some()))
        };
        let left = (0..100).find_map(|_| attempt()).expect("control: in 100 tries the other file never had the frame given back");
        assert_eq!(left, [false; 2], "still mapped, at the other file's frame and at the copy's: {left:?}");
    }
    /// The control of the test above: with every page kept (PK_KEEPSTALE=1), it notices both.
    #[test]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn a_frame_kept_that_is_somebody_elses_now_is_noticed() {
        let run = |fault: bool| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if fault {
                c.env("PK_KEEPSTALE", "1");
            }
            let out = c.args(["--exact", "follow::tests::a_frame_that_is_somebody_elses_now_is_unmapped"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            (out.status.success() && text.contains("1 passed"), text.contains("and at the copy's: [true, true]"))
        };
        assert_eq!(run(false), (true, false), "without the fault");
        assert_eq!(run(true), (false, true), "with it");
    }
    /// A hole takes its own pages from a process that maps the file, and leaves the others mapped. With more runs than `Fs` names in one
    /// change, every page of the file goes, as before. A page of a hole that stayed would read what was there.
    #[test]
    fn a_hole_takes_its_pages_and_leaves_the_others() {
        const N: u64 = 200;
        let setup = || {
            let (mut fs, mut mm) = (Fs::new(), Mm::new());
            let ino = fs.create(1, b"f", 0o644, &snowglob_fs::Cred::root()).unwrap();
            fs.write_at(ino, 0, &vec![1; N as usize * 4096]).unwrap();
            mm.insert(Vma { start: VA, end: VA + N * 4096, ino, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: SHARED }, &mut fs).unwrap();
            let mut cpu = Cpu::new();
            for i in 0..N {
                let ptr = fs.page_ptr(ino, i).unwrap();
                cpu.shadow.put(PAGE + i, &HostPage { ptr, writable: false, exec: false });
            }
            cpu.shadow.seen = Seen::of(&fs);
            (fs, mm, cpu, ino)
        };
        let mapped = |cpu: &Cpu| (0..N).filter(|&i| cpu.shadow.entry(PAGE + i).is_some()).collect::<Vec<_>>();
        let (mut fs, mut mm, mut cpu, ino) = setup();
        fs.punch_hole(ino, 3 * 4096, 2 * 4096).unwrap();
        fs.punch_hole(ino, 7 * 4096, 4096).unwrap();
        catch_up(&mut mm, &fs, &mut cpu);
        assert_eq!(mapped(&cpu), (0..N).filter(|i| ![3, 4, 7].contains(i)).collect::<Vec<_>>(), "a run and a page");
        // Every other page first, then one hole over all of them: too many runs to name.
        let (mut fs, mut mm, mut cpu, ino) = setup();
        (61..N).step_by(2).for_each(|i| fs.punch_hole(ino, i * 4096, 4096).unwrap());
        catch_up(&mut mm, &fs, &mut cpu);
        assert_eq!(mapped(&cpu).len(), N as usize - 70, "control: one at a time, each goes alone");
        fs.punch_hole(ino, 50 * 4096, (N - 50) * 4096).unwrap();
        catch_up(&mut mm, &fs, &mut cpu);
        assert_eq!(mapped(&cpu), [], "any page of the file");
    }
    /// Another process can make our kernel write into one that sleeps as often as it likes. The list of those pages takes room that nobody is
    /// charged for, so it ends, and then everything is forgotten.
    #[test]
    fn a_list_that_is_full_means_all_pages() {
        for n in [TOLD_MAX, TOLD_MAX + 1, 10 * TOLD_MAX] {
            let (fs, mut mm) = mm(R | WR);
            let p = mm.pages.put(PAGE, Frame::zeroed());
            let mut cpu = Cpu::new();
            cpu.shadow.seen = Seen::of(&fs);
            let page = HostPage { ptr: p, writable: true, exec: false };
            cpu.shadow.put(PAGE, &page);
            cpu.fill_tlb(VA, page);
            mm.pages.all_know(PAGE, PAGE + 1);
            // Not one after the other, which would be one piece.
            let f = Frame::zeroed();
            (1..=n as u64).for_each(|i| mm.pages.place(PAGE + 2 * i, f.clone()));
            let (mut copy, old) = (mm.pages.clone(), mm.pages.clone());
            copy.freeze();
            catch_up(&mut mm, &fs, &mut cpu);
            let ours = cpu.tlb.iter().any(|e| e.read_tag == VA || e.write_tag == VA);
            assert_eq!((cpu.shadow.entry(PAGE).is_some(), ours), (n <= TOLD_MAX, n <= TOLD_MAX), "the process's mapping and ours, {n}");
            assert!(!mm.pages.is_told() && old.is_told(), "{n}");
            let told = copy.take_told();
            assert_eq!((told.pages.len(), told.all), (TOLD_MAX, n > TOLD_MAX), "a copy has to forget the same");
        }
    }
    /// Whatever changes a page, nobody needs to say so: who remembers the old place forgets it before the address space runs. In December 2026
    /// `write_ahead` and `try_pool` replaced pages, and our kernel went on reading the old ones.
    #[test]
    fn an_old_place_is_forgotten_although_nobody_says_a_word() {
        type Change = fn(&mut Mm);
        let all: [(&str, Change); 6] = [
            ("write", |mm| {
                let copy = mm.pages.share_all();
                mm.pages.all_know_rights();
                assert!(matches!(mm.pages.write(PAGE, 9), Ok(crate::pagestate::Write::Moved(_))));
                drop(copy);
            }),
            ("put", |mm| _ = mm.pages.put(PAGE, Frame::zeroed())),
            ("renew", |mm| _ = mm.pages.renew(PAGE, Frame::zeroed(), None)),
            ("unmap", |mm| _ = mm.pages.unmap(PAGE - 1, PAGE + 500)),
            ("freeze", |mm| mm.pages.freeze()),
            ("share_all", |mm| _ = std::mem::ManuallyDrop::new(mm.pages.share_all())),
        ];
        for (what, change) in all {
            let (fs, mut mm) = mm(R | WR);
            let page = HostPage { ptr: mm.pages.put(PAGE, Frame::zeroed()), writable: true, exec: false };
            let mut cpu = Cpu::new();
            cpu.shadow.seen = Seen::of(&fs);
            cpu.shadow.put(PAGE, &page);
            cpu.fill_tlb(VA, page);
            mm.pages.all_know(PAGE, PAGE + 1);
            assert!(!mm.pages.is_told(), "{what}: control: all is as it is remembered");
            change(&mut mm);
            assert!(mm.pages.is_told(), "{what}");
            catch_up(&mut mm, &fs, &mut cpu);
            let write = cpu.tlb.iter().any(|e| e.write_tag == VA) || cpu.shadow.entry(PAGE).is_some_and(|e| e.1);
            let read = cpu.tlb.iter().any(|e| e.read_tag == VA) || cpu.shadow.entry(PAGE).is_some();
            assert_eq!(
                (write, read),
                (false, ["share_all", "freeze"].contains(&what)),
                "{what}: only the right goes if the page stays where it is"
            );
            assert!(!mm.pages.is_told(), "{what}");
        }
    }
    /// PAGE is mapped and may be written, and all is settled. `share` gives it to somebody else, then ANOTHER page changes. May PAGE still be written,
    /// though it isn't ours alone? The first specification let both faults pass that these two tests are for; a second reviewer found them.
    fn still_writable(share: fn(&mut Mm)) -> bool {
        let (fs, mut mm) = mm(R | WR);
        let page = HostPage { ptr: mm.pages.put(PAGE, Frame::zeroed()), writable: true, exec: false };
        let mut cpu = Cpu::new();
        cpu.shadow.seen = Seen::of(&fs);
        cpu.shadow.put(PAGE, &page);
        mm.pages.all_know(PAGE, PAGE + 1);
        assert!(!mm.pages.is_told() && mm.pages.is_owned(PAGE), "control");
        share(&mut mm);
        mm.pages.place(PAGE + 9, Frame::zeroed());
        let alone = mm.pages.is_owned(PAGE);
        catch_up(&mut mm, &fs, &mut cpu);
        let w = cpu.shadow.entry(PAGE).is_some_and(|e| e.1);
        w && !alone
    }
    #[test]
    fn a_right_that_is_gone_stays_gone_when_another_page_changes() {
        assert!(!still_writable(|mm| _ = std::mem::ManuallyDrop::new(mm.pages.share_all())), "it writes into the copy");
    }
    #[test]
    fn a_change_of_one_page_shares_no_other() {
        assert!(!still_writable(|_| ()), "it writes into what somebody else has");
    }
    /// Pages written one after the other are one piece, and whoever settles the last ones leaves those before.
    #[test]
    fn who_settles_takes_only_his_own_off_the_list() {
        let (_, mut mm) = mm(R | WR);
        (0..5000).for_each(|i| _ = mm.pages.put(PAGE + i, Frame::zeroed()));
        mm.pages.all_know(PAGE + 4990, PAGE + 5000);
        mm.pages.all_know(PAGE, PAGE + 10);
        mm.pages.put(PAGE + 9000, Frame::zeroed());
        mm.pages.all_know(PAGE + 8999, PAGE + 9001);
        let told = mm.pages.take_told();
        assert_eq!((told.pages, told.all, told.rights), (vec![(PAGE, PAGE + 4990), (PAGE + 9000, PAGE + 9001)], false, false));
    }
    /// `Pages::renew` fills the new frame. The proof in verify/pagestate doesn't look at how.
    #[test]
    fn a_renewed_page_holds_all_of_the_old_one() {
        let (_, mut mm) = mm(R | WR);
        let old: Vec<u8> = (0..4096).map(|i| (i % 251 + 1) as u8).collect();
        // SAFETY: 4096 bytes of a page that nobody runs in.
        let held = |p: *mut u8| unsafe { std::slice::from_raw_parts(p, 4096) }.to_vec();
        mm.pages.put(PAGE, Frame::from_slice(&old));
        let dirty = || Frame::from_slice(&[0xaa; 4096]);
        assert!(held(mm.pages.renew(PAGE, dirty(), None).unwrap()) == old, "a page that was there");
        assert!(held(mm.pages.renew(PAGE + 1, dirty(), Some(&Frame::from_slice(&old))).unwrap()) == old, "a page of a file");
        assert!(held(mm.pages.renew(PAGE + 2, dirty(), None).unwrap()) == [0; 4096], "nothing");
    }
}
