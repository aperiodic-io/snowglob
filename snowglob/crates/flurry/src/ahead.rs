//! Mapping more than was asked for: what a process will probably touch next. Native engine only.
use std::sync::Arc;

use crate::{Access, HostPage, Mmu};
use snowglob_flake::{Frame, PAGE_SIZE};
use snowglob_fs::Fs;

use crate::mm::{Mm, Space, WR, X};

/// How many pages a process is known to write, at most.
const AHEAD_MAX: usize = 2048;
/// So many of its own pages right behind a write: the program writes in order, and shared pages ahead are copied too.
pub(crate) const IN_ORDER: u64 = 8;

impl Mm {
    pub(crate) fn note(&mut self, page: u64) {
        if self.wrote.len() < AHEAD_MAX {
            Arc::make_mut(&mut self.wrote).push(page);
        }
    }
    pub fn first_writes(&self) -> &[u64] {
        &self.wrote
    }
    /// What this process wrote, once each, in order.
    pub(crate) fn written(&self) -> Arc<Vec<u64>> {
        let mut v = (*self.wrote).clone();
        v.sort_unstable();
        v.dedup();
        Arc::new(v)
    }
    /// Every page that exists, with its frame: private ones, then those of the file behind.
    pub(crate) fn plan_from(&self, id: u32, fs: &Fs, gaps: &std::collections::BTreeMap<(u64, u64), Frame>) -> crate::native::Plan {
        // A page whose contents are elsewhere must be asked for, or the guest reads zeroes and nobody knows. 0: nor what lies behind it.
        let warm = |f: &Frame| if f.seems_cold() && !crate::slots::fault("PK_COLDMAP") { 0 } else { f.index() };
        let mut all = vec![];
        for v in self.vmas().iter().filter(|v| v.prot != 0) {
            let r = v.start >> 12..v.end >> 12;
            let (mut m, x) = (std::collections::BTreeMap::new(), v.prot & X != 0);
            if let Some(f) = fs.map_of(v.ino).filter(|_| v.ino != 0) {
                let off = v.off >> 12;
                f.for_each(off..off + (r.end - r.start), |i, f| _ = m.insert(i - off + r.start, warm(f)));
                gaps.range((v.ino, off)..(v.ino, off + (r.end - r.start)))
                    .for_each(|(&(_, i), f)| _ = m.insert(i - off + r.start, warm(f)));
            }
            if !v.shared() {
                if v.ino == 0 {
                    let key = 1 << 63 | id as u64;
                    gaps.range((key, r.start)..(key, r.end)).for_each(|(&(_, i), f)| _ = m.insert(i, warm(f)));
                }
                self.pages.for_each(r, |i, f| _ = m.insert(i, warm(f)));
            }
            all.extend(m.into_iter().filter(|x| x.1 != 0).map(|(i, f)| (i, f, x)));
        }
        crate::native::Plan::new(all.into_iter(), crate::follow::Seen::of(fs))
    }
}

impl Space<'_> {
    /// Make `pages` writable, in one go, and give them to the process that this address space runs in. What is remembered of what it wrote stays as it was: these are
    /// not what a similar process would write.
    pub(crate) fn write_into(&mut self, pages: &[u64], shadow: &mut crate::native::Shadow) {
        let wrote = self.mm.wrote.clone();
        self.write_ahead(pages, &mut |i, h| {
            shadow.check(i, &h);
            shadow.put(i, &h)
        });
        self.mm.wrote = wrote;
    }
    /// Make `pages` writable, in one go. They stay on the list, so whoever remembers older ones hears of it.
    pub(crate) fn write_ahead(&mut self, pages: &[u64], out: &mut dyn FnMut(u64, HostPage)) {
        let mut own = vec![];
        for &i in pages {
            let Some(v) = self.mm.find_hint(i << 12).filter(|v| v.prot & WR != 0) else { continue };
            if v.shared() || self.mm.pages.is_owned(i) {
                if let Some(p) = self.translate(i << 12, Access::Write) {
                    out(i, p);
                }
            } else if self.mm.pages.own_frames() + own.len() < self.max_own {
                own.push((i, v));
            }
        }
        // SAFETY: `renew` fills each frame with a copy or with zeroes before it gives out its place; one it refuses is dropped unread.
        for ((i, v), f) in own.iter().zip(unsafe { Frame::run(own.len()) }) {
            let file = if v.ino != 0 { self.fs.map_of(v.ino) } else { None };
            // The end of a file is left to `translate`.
            if v.ino != 0 && v.page_of(i << 12) << 12 >= self.fs.stat(v.ino).map_or(0, |s| s.size) {
                continue;
            }
            // Nobody has asked for it yet: whoever does is told if it can't be read.
            let Ok(ptr) = self.mm.pages.renew(*i, f, file.and_then(|m| m.get(v.page_of(i << 12)))) else { continue };
            crate::trace!("W {} {i} {} {}", self.mm.stamp.name(), snowglob_flake::frame_of(ptr), if v.ino == 0 { 'p' } else { 'f' });
            self.mm.note(*i);
            out(*i, HostPage { ptr, writable: true, exec: v.prot & X != 0 });
        }
    }
    /// `out` makes them known to the process, and to our own translations those to write to, before either is used.
    pub(crate) fn near(&mut self, va: u64, acc: Access, n: u64, out: &mut dyn FnMut(u64, HostPage)) {
        let Some(v) = self.mm.find_hint(va) else { return };
        let (idx, exec) = (va >> 12, v.prot & X != 0);
        if acc == Access::Write {
            // Memory is mostly first written upwards: go ahead by twice the length of the run so far.
            if v.shared() || self.mm.pages.own_frames() + n as usize >= self.max_own {
                return;
            }
            let run = (1..=(n / 2).min(idx - (v.start >> 12))).take_while(|d| self.mm.pages.is_owned(idx - d)).count() as u64;
            let most = (2 * run).max(if v.ino == 0 { 4 } else { 0 }).min(n);
            let end = (idx + 1 + most).min(v.end >> 12);
            let file = if v.ino != 0 { self.fs.map_of(v.ino) } else { None };
            // The end of a file is left to `translate`.
            let end = if v.ino != 0 {
                end.min((v.start >> 12) + (self.fs.stat(v.ino).map_or(0, |s| s.size) >> 12).saturating_sub(v.off >> 12))
            } else {
                end
            };
            // Only memory that has no frame yet. A page that is there is shared since the last snapshot, and a copy nobody writes
            // would be stored by every durable commit. PK_AHEADSHARED=1 copies them too, the control of
            // `writing_ahead_copies_no_shared_page`. But behind a long run of its own pages the program writes in order: it writes
            // those ahead too, and a fault for each would cost it more than the copies (`writing_in_order_copies_shared_pages_ahead`).
            let shared_too = ahead_shared() || run >= IN_ORDER;
            let fresh = |i: u64| shared_too || matches!(self.mm.pages.read(i, false), Ok(None));
            let count = (idx + 1..end).take_while(|&i| !self.mm.pages.is_owned(i) && fresh(i)).count();
            let pages = &mut self.mm.pages;
            if self.mm.wrote.len() < AHEAD_MAX {
                Arc::make_mut(&mut self.mm.wrote).extend(idx + 1..idx + 1 + count as u64);
            }
            // SAFETY: as in `write_ahead`, `renew` fills every frame before anybody sees it.
            for (i, f) in (idx + 1..).zip(unsafe { Frame::run(count) }) {
                let Ok(ptr) = pages.renew(i, f, file.and_then(|m| m.get(v.page_of(i << 12)))) else { break };
                crate::trace!("W {} {i} {} {}", self.mm.stamp.name(), snowglob_flake::frame_of(ptr), if v.ino == 0 { 'p' } else { 'f' });
                out(i, HostPage { ptr, writable: true, exec });
                pages.all_know(i, i + 1);
            }
            return;
        }
        self.all_runs(va, n, &mut |i, p, n| {
            (0..n).filter(|d| i + d != idx).for_each(|d| {
                // SAFETY: a run lies in the arena.
                out(i + d, HostPage { ptr: unsafe { p.ptr.add(d as usize * PAGE_SIZE) }, ..p })
            })
        });
    }
    pub(crate) fn all_runs(&mut self, va: u64, n: u64, out: &mut dyn FnMut(u64, HostPage, u64)) {
        const CHUNK: u64 = 64;
        /// The page is this process's own and may be written: in the numbers below, beside the frame.
        const OWN: u32 = 1 << 31;
        let Some(v) = self.mm.find_hint(va) else { return };
        let (idx, exec) = (va >> 12, v.prot & X != 0);
        let file = if v.ino != 0 { self.fs.map_of(v.ino) } else { None };
        let (first, last) = (v.start >> 12, v.end >> 12);
        if v.ino != 0 {
            crate::trace!("x {} {first} {last}", self.mm.stamp.name());
        }
        // Frames of 64 pages at a time, 0 for none. Reading a cold page that nobody asked for would cost more than the fault.
        let warm = |f: &Frame| if f.seems_cold() && !crate::slots::fault("PK_COLDMAP") { 0 } else { f.index() };
        let load = |c: u64| {
            let mut a = [0u32; CHUNK as usize];
            let r = (c * CHUNK).max(first)..((c + 1) * CHUNK).min(last);
            if let Some(m) = file {
                let off = v.page_of(r.start << 12);
                m.for_each(off..off + (r.end - r.start), |i, f| a[((i - off + r.start) % CHUNK) as usize] = warm(f));
            }
            if !v.shared() {
                self.mm.pages.for_each(r, |i, f| {
                    let f = warm(f);
                    a[(i % CHUNK) as usize] = f | if f != 0 && v.prot & WR != 0 && self.mm.pages.is_owned(i) { OWN } else { 0 };
                });
            }
            a
        };
        let (s, e) = ((idx & !(n - 1)).max(first), ((idx | (n - 1)) + 1).min(last));
        let mut give = |at: u64, a: &[u32]| {
            let mut i = 0;
            while i < a.len() {
                let mut j = i + 1;
                while j < a.len() && a[j] == a[j - 1] + 1 {
                    j += 1;
                }
                if a[i] != 0 {
                    out(
                        at + i as u64,
                        HostPage { ptr: snowglob_flake::frame_ptr(a[i] & !OWN), writable: a[i] & OWN != 0, exec },
                        (j - i) as u64,
                    );
                }
                i = j;
            }
        };
        // The window, then further in both directions while the frames go on: one more page of a run costs the host nothing.
        let (lo, hi) = (s / CHUNK, (e - 1) / CHUNK);
        let mut mid: Vec<u32> = vec![];
        (lo..=hi).for_each(|c| mid.extend(load(c)));
        let at = |i: u64| mid[(i - lo * CHUNK) as usize];
        let (mut head, mut tail) = (vec![], vec![]);
        let mut c = hi;
        let (mut end, mut f) = (e, at(e - 1));
        let mut a: [u32; CHUNK as usize] = mid[mid.len() - CHUNK as usize..].try_into().expect("a chunk");
        while f != 0 && end < last && end < idx + 2048 {
            if end / CHUNK != c {
                c += 1;
                a = load(c);
            }
            if a[(end % CHUNK) as usize] != f + 1 {
                break;
            }
            (end, f) = (end + 1, f + 1);
            tail.push(f);
        }
        let mut c = lo;
        let (mut start, mut f) = (s, at(s));
        let mut a: [u32; CHUNK as usize] = mid[..CHUNK as usize].try_into().expect("a chunk");
        while f & !OWN > 1 && start > first && start + 2048 > idx {
            if (start - 1) / CHUNK != c {
                c -= 1;
                a = load(c);
            }
            if a[((start - 1) % CHUNK) as usize] != f - 1 {
                break;
            }
            (start, f) = (start - 1, f - 1);
            head.push(f);
        }
        head.reverse();
        head.extend((s..e).map(at));
        head.append(&mut tail);
        give(start, &head);
    }
    /// Map what earlier runs of the program touched, as far as this one has the mappings for it. A wrong guess costs time
    /// and at most `guess::MOST` pages, never a wrong answer: each page is what a fault there would have given.
    pub fn foresee(&mut self, out: &mut dyn FnMut(u64, HostPage, u64)) {
        let Some((writes, reads)) = self.mm.guess.due() else { return };
        let (note, mut later) = (self.note, vec![]);
        let mut own = vec![];
        let room = self.max_own.saturating_sub(self.mm.pages.own_frames()) / 2;
        for i in writes {
            match self.mm.find_hint(i << 12) {
                Some(v) if v.prot & WR != 0 && v.prot & X == 0 && !v.shared() => {
                    if own.len() < room {
                        own.push(i);
                    }
                }
                // Perhaps the program replaces this mapping: loaders first reserve room for a library with its own first part.
                _ => later.push(i),
            }
        }
        self.write_ahead(&own, &mut |i, p| out(i, p, 1));
        let (mut left, mut done) = (vec![], Vec::<(u64, u64)>::new());
        for i in reads {
            let Some(v) = self.mm.find_hint(i << 12) else {
                left.push(i);
                continue;
            };
            if done.iter().any(|d| d.0 <= i && i < d.1) {
                continue;
            }
            let acc = if v.prot & X != 0 { Access::Exec } else { Access::Read };
            let Some(p) = self.translate(i << 12, acc) else { continue };
            let (mut s, mut e) = (i, i + 1);
            out(i, p, 1);
            self.all_runs(i << 12, 64, &mut |i, p, n| {
                (s, e) = (s.min(i), e.max(i + n));
                out(i, p, n);
            });
            done.push((s, e));
        }
        self.mm.guess.keep(later, left);
        self.note = note;
    }
}

fn ahead_shared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| snowglob_flake::switch("PK_AHEADSHARED").is_ok_and(|v| v == "1"))
}
