//! Address spaces: mappings, the software MMU's slow path, and layout policy.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};

use crate::{Access, HostPage, Mmu, VA_LIMIT};
use snowglob_flake::{Frame, PageMap, Unread, PAGE_SIZE};
use snowglob_fs::{Errno, Fs, Ino};

use crate::pagestate::{Pages, Write};
use crate::util::codec;

pub const PAGE: u64 = PAGE_SIZE as u64;
pub const R: u8 = 1;
pub const WR: u8 = 2;
pub const X: u8 = 4;

/// Mapping flags.
pub const SHARED: u8 = 1;
/// A shared file mapping whose descriptor was opened for writing.
pub const MAYWRITE: u8 = 2;
/// Marks for /proc/self/maps.
pub const HEAP: u8 = 4;
pub const STACK: u8 = 8;
pub const VDSO: u8 = 16;
/// Of a file on a mount without programs.
pub const NOEXEC: u8 = 32;
/// MADV_DONTFORK: a child does not get it.
pub(crate) const DONTFORK: u8 = 64;
/// mlock. We never write memory out, so this is only told and counted.
pub const LOCKED: u8 = 128;

/// Fixed layout. Equal programs get equal addresses, which lets machines share translated code.
pub const MIN_ADDR: u64 = 0x1_0000;
/// As on Linux everything lies near the top, or at 0x5555... for programs: AddressSanitizer keeps its shadow in between.
pub const VDSO_VA: u64 = VA_LIMIT - 2 * PAGE;
pub const VVAR_VA: u64 = VDSO_VA - PAGE;
/// The page that all processes of a machine share for their clock (vdso/amd64.c): the most that any of them read.
pub const CLOCK_VA: u64 = VVAR_VA - PAGE;
// vdso/amd64.c has it as a number.
const _: () = assert!(CLOCK_VA == 0x6fff_ffff_c000);
/// `__vdso_rt_sigreturn`.
#[cfg(not(feature = "native"))]
pub(crate) const SIGRETURN_VA: u64 = VDSO_VA + 0x340;
pub const STACK_TOP: u64 = VA_LIMIT - 5 * PAGE;
pub const MMAP_TOP: u64 = VA_LIMIT - (264 << 20);
#[cfg(feature = "native")]
pub const PIE_BASE: u64 = 0x5555_5555_4000 - (4 << 20);
#[cfg(not(feature = "native"))]
pub const PIE_BASE: u64 = 0x2a_aaaa_a000 - (4 << 20);
const _: () = assert!(PIE_BASE < MMAP_TOP);
pub(crate) const MAX_VMAS: usize = 65530;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vma {
    pub start: u64,
    pub end: u64,
    /// 0 for anonymous private memory.
    pub ino: Ino,
    /// File offset of `start`.
    pub off: u64,
    /// SysV segment id + 1, or 0.
    pub shm: u32,
    /// Of a file that was opened for writing: the id of the mount it was opened through, plus one, or 0. The mapping holds that
    /// file as Linux's does, and a read-only remount of the mount waits for it.
    pub mnt: u32,
    pub prot: u8,
    pub flags: u8,
}
codec!(struct Vma { start, end, ino, off, shm, mnt, prot, flags });
impl Vma {
    pub fn shared(&self) -> bool {
        self.flags & SHARED != 0
    }
    pub fn page_of(&self, va: u64) -> u64 {
        (va - self.start + self.off) >> 12
    }
    /// A range of whole pages below the limit, and one of a file that a file can have.
    fn is_sound(&self) -> bool {
        self.start < self.end
            && self.end <= VA_LIMIT
            && (self.start | self.end | self.off) & 0xfff == 0
            && (self.off <= i64::MAX as u64 - (self.end - self.start) || past_the_last_offset())
    }
    fn follows(&self, p: &Vma) -> bool {
        p.end == self.start
            && (p.ino, p.shm, p.mnt, p.prot, p.flags) == (self.ino, self.shm, self.mnt, self.prot, self.flags)
            && (self.ino == 0 || p.off + (p.end - p.start) == self.off)
    }
    /// Its size as programs know it: Linux maps the stack only as far down as it was used, at least 132 KB.
    pub fn told(&self) -> u64 {
        (self.end - self.start).min(if self.flags & STACK != 0 { 132 << 10 } else { u64::MAX })
    }
    fn cut(mut self, start: u64, end: u64) -> Vma {
        if self.ino != 0 {
            self.off += start - self.start;
        }
        (self.start, self.end) = (start, end);
        self
    }
}

/// The id under which engines cache an address space's code.
///
/// **An id names one immutable assignment of code bytes to executable addresses. Any step that could
/// let two holders of an id see different bytes at an address takes a fresh one** — also a step that
/// only makes a page executable, since what was in it until then may differ between clones.
///
/// Ids come from one counter per host process, so none is ever used twice, by any machine. They
/// are not encoded: a decoded machine gets new ones. Copies (clone, fork) keep the id, which is
/// right because at that moment they are equal.
fn fresh_code_space() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}
pub(crate) fn zero_page() -> &'static Frame {
    static Z: OnceLock<Frame> = OnceLock::new();
    Z.get_or_init(Frame::zeroed)
}

/// The name of one address space, by which its confined process is found: no two ever have the same.
pub(crate) struct Stamp {
    name: AtomicU64,
    /// The list that its process is on, see `Slots::bind`. 0: none.
    home: u64,
}
impl Stamp {
    pub(crate) fn at(home: u64) -> Stamp {
        Stamp { name: AtomicU64::new(crate::slots::fresh()), home }
    }
    #[inline]
    pub(crate) fn name(&self) -> u64 {
        self.name.load(Relaxed)
    }
    #[inline]
    pub(crate) fn home(&self) -> u64 {
        self.home
    }
}
/// After a copy of a machine both have the address space, and the first who changes it makes one of its own (`own` in util.rs). If that is the
/// machine that the process belongs to, the name goes with it, and what stays behind for the copy gets another. Otherwise the machine would
/// have to start in an empty process after each snapshot.
impl Clone for Stamp {
    fn clone(&self) -> Stamp {
        let new = Stamp::at(0);
        if self.home == 0 || self.home != crate::slots::at_home() {
            return new;
        }
        crate::trace!("c {} {}", self.name(), new.name());
        Stamp { name: AtomicU64::new(self.name.swap(new.name(), Relaxed)), home: self.home }
    }
}
/// Set by copying: then no page is alone any more, and the process that writes to one has to hear of it.
#[derive(Default)]
pub(crate) struct Copied(AtomicBool);
impl Clone for Copied {
    fn clone(&self) -> Copied {
        snowglob_flake::may_copy();
        self.0.store(true, Relaxed);
        // The new one has pages of others, too.
        Copied(AtomicBool::new(true))
    }
}
impl Copied {
    pub(crate) fn take(&mut self) -> bool {
        std::mem::take(self.0.get_mut())
    }
}

/// An address space: its mappings and its private pages. What the pages are and who has them mapped is the engine's:
/// ```compile_fail,E0616
/// fn f(m: &mut snowglob_flurry::mm::Mm) { m.pages.is_told(); }
/// ```
/// ```compile_fail,E0616
/// fn f(m: &mut snowglob_flurry::mm::Mm) { m.stamp = 1; }
/// ```
/// ```compile_fail,E0616
/// fn f(m: &mut snowglob_flurry::mm::Mm) { m.plan = None; }
/// ```
/// ```
/// fn f(m: &mut snowglob_flurry::mm::Mm) { m.brk = 1; m.drop_pages(0..1); }
/// ```
#[derive(Clone)]
pub struct Mm {
    vmas: Arc<Vec<Vma>>,
    pub(crate) pages: Pages,
    /// A copy of all this was made, not by `fork`: see `Copied`.
    pub(crate) copied: Copied,
    /// See `Engine::run`. A cache key, so not part of the encoded state.
    code_space: u64,
    /// Names it for the confined process that it has, and says on which list that is: see `slots`.
    pub(crate) stamp: Stamp,
    pub brk0: u64,
    pub brk: u64,
    /// Processes using this address space (more than one between vfork and exec).
    pub users: u32,
    /// Address space of the sealed template this one descends from, plus one. Delta encoding.
    pub origin: u32,
    /// Mappings to start with, until it first runs.
    #[cfg(feature = "native")]
    pub(crate) plan: Option<Arc<crate::native::Plan>>,
    /// The same, better, in a snapshot that will be returned to: another thread fills it in. Lasts as long as `plan`.
    #[cfg(feature = "native")]
    pub(crate) later: Option<Arc<std::sync::OnceLock<Arc<crate::native::Plan>>>>,
    /// Pages written so far: what a similar process will write as well.
    #[cfg(feature = "native")]
    pub(crate) wrote: Arc<Vec<u64>>,
    /// What the program did at the start of earlier runs, and what this run does.
    #[cfg(feature = "native")]
    pub guess: crate::guess::Guess,
    /// Pages to make writable before it first runs.
    #[cfg(feature = "native")]
    pub(crate) ahead: Option<Arc<Vec<u64>>>,
    /// What the last child that ended wrote, and the same of the parent, to be told at the end.
    #[cfg(feature = "native")]
    pub(crate) children: Arc<std::sync::Mutex<Arc<Vec<u64>>>>,
    #[cfg(feature = "native")]
    pub(crate) parent: Option<Arc<std::sync::Mutex<Arc<Vec<u64>>>>>,
    /// Where small mappings come from without a call to us, see stub/pool.h; 0: nowhere yet.
    #[cfg(feature = "native")]
    pub pool: u64,
    /// Small mappings asked of us since then, and the call at which we last made the pool usable.
    #[cfg(feature = "native")]
    pub small: u32,
    #[cfg(feature = "native")]
    pub pool_try: u64,
    /// A thread here has filters on its calls, so none may be answered without us: no pool, for good.
    pub filtered: bool,
    /// Requests the present pool had no room for, and pools given up for that reason.
    #[cfg(feature = "native")]
    pub full: (u32, u32),
    /// Pools given up because the program changed something in them.
    #[cfg(feature = "native")]
    pub claimed: u32,
    /// Pages charged to the machine so far.
    pub charged: usize,
    /// The most private pages there were before pages went. Starts anew with a snapshot.
    pub(crate) peak: usize,
    /// Pages given back during this system call; see `PAGE_COST`.
    pub freed: u64,
    /// Index of the last mapping hit.
    hint: usize,
}

/// The word that the processes of a machine share for their clock (vdso/amd64.c, `native::mode`): in the page at `CLOCK_VA` of the
/// first process that maps one of the vDSO's kind. The engine finds it itself, so that Linux hands it no page. The page is made the
/// machine's own first, as a write of one of its processes would make it (`Fs::page_ptr`): whoever writes the word changes this machine,
/// never a copy or a template that has the page too. No reference is kept: dropped on a CPU in limbo it would count until the CPUs
/// settle, and a process that wrote the page meanwhile would find it shared and move it. None: no process maps it, or it has no page.
pub fn clock_word(mms: &crate::util::Table<Mm>, fs: &mut Fs) -> Option<*mut u64> {
    let is = |v: &&Vma| v.flags & VDSO != 0 && v.start == CLOCK_VA && v.ino != 0;
    let ino = mms.iter().find_map(|(_, mm)| mm.find(CLOCK_VA).filter(is).map(|v| v.ino))?;
    // PK_CLOCKSHARED=1, the control of `a_copy_keeps_its_clock_page_while_the_original_goes_on`: the page as it is, shared or not.
    if snowglob_flake::switch("PK_CLOCKSHARED").is_ok_and(|v| v == "1") {
        return fs.map_of(ino)?.get(0).and_then(|f| f.ready().ok()).map(|p| p.cast());
    }
    fs.page_ptr(ino, 0).ok().map(|p| p.cast())
}

impl Mm {
    pub fn new() -> Mm {
        Mm {
            vmas: Arc::new(Vec::with_capacity(32)),
            pages: Pages::default(),
            code_space: fresh_code_space(),
            stamp: Stamp::at(0),
            copied: Default::default(),
            brk0: 0,
            brk: 0,
            users: 1,
            origin: 0,
            charged: 0,
            #[cfg(feature = "native")]
            plan: None,
            #[cfg(feature = "native")]
            later: None,
            #[cfg(feature = "native")]
            wrote: Default::default(),
            #[cfg(feature = "native")]
            ahead: None,
            #[cfg(feature = "native")]
            guess: Default::default(),
            #[cfg(feature = "native")]
            children: Default::default(),
            #[cfg(feature = "native")]
            parent: None,
            #[cfg(feature = "native")]
            pool: 0,
            #[cfg(feature = "native")]
            small: 0,
            #[cfg(feature = "native")]
            claimed: 0,
            #[cfg(feature = "native")]
            pool_try: 0,
            filtered: false,
            #[cfg(feature = "native")]
            full: (0, 0),
            peak: 0,
            freed: 0,
            hint: 0,
        }
    }
    #[cfg(test)]
    fn code_space(&self) -> u64 {
        self.code_space
    }
    /// What some address executes may be different from now on. See `fresh_code_space`.
    pub fn code_changed(&mut self) {
        self.code_space = fresh_code_space();
    }
    pub fn vmas(&self) -> &[Vma] {
        &self.vmas
    }
    #[inline(always)]
    pub fn find(&self, va: u64) -> Option<&Vma> {
        let i = self.vmas.partition_point(|v| v.end <= va);
        self.vmas.get(i).filter(|v| v.start <= va)
    }
    /// Is this page there in such a way that making it writable shows in no answer: mincore, smaps, statm?
    #[cfg(feature = "native")]
    pub(crate) fn is_there(&self, page: u64, fs: &Fs) -> bool {
        self.find(page << 12).is_some_and(|v| match v.shared() {
            true => fs.map_of(v.ino).is_some_and(|m| m.get(v.page_of(page << 12)).is_some()),
            false => self.pages.get(page).is_some(),
        })
    }
    #[inline(always)]
    pub(crate) fn find_hint(&mut self, va: u64) -> Option<Vma> {
        if let Some(v) = self.vmas.get(self.hint) {
            if v.start <= va && va < v.end {
                return Some(*v);
            }
        }
        let i = self.vmas.partition_point(|v| v.end <= va);
        let v = self.vmas.get(i).filter(|v| v.start <= va)?;
        self.hint = i;
        Some(*v)
    }
    /// Mappings overlapping `[s, e)`.
    pub fn overlapping(&self, s: u64, e: u64) -> &[Vma] {
        let i = self.vmas.partition_point(|v| v.end <= s);
        let j = self.vmas.partition_point(|v| v.start < e);
        &self.vmas[i..j.max(i)]
    }
    /// Does this space map `ino` executable, or shared and writable?
    pub fn maps_as(&self, ino: Ino) -> (bool, bool) {
        self.vmas
            .iter()
            .filter(|v| v.ino == ino)
            .fold((false, false), |(x, w), v| (x || v.prot & X != 0, w || (v.shared() && v.prot & WR != 0)))
    }
    pub fn maps_ino(&self, ino: Ino) -> bool {
        self.vmas.iter().any(|v| v.ino == ino)
    }
    /// Distinct inodes mapped; the address space holds one reference to each.
    pub fn inodes(&self) -> Vec<Ino> {
        let mut v: Vec<Ino> = self.vmas.iter().map(|v| v.ino).filter(|&i| i != 0).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
    pub fn mapped_bytes(&self) -> u64 {
        self.vmas.iter().map(|v| v.end - v.start).sum()
    }
    /// Pages that our list of mappings takes: an entry has 48 bytes, and a list may have grown to twice its length.
    pub fn list_frames(&self) -> usize {
        self.vmas.len() / 42
    }
    /// What this address space costs the machine's memory limit.
    pub fn cost(&self) -> usize {
        self.pages.own_frames() + self.list_frames()
    }
    /// Highest free range of `len` bytes below the mmap ceiling.
    pub fn find_gap(&self, len: u64) -> Option<u64> {
        self.find_gap_below(len, MMAP_TOP)
    }
    pub fn find_gap_below(&self, len: u64, mut top: u64) -> Option<u64> {
        let n = self.vmas.partition_point(|v| v.start < top);
        for v in self.vmas[..n].iter().rev() {
            if v.end <= top && top - v.end >= len {
                return Some(top - len);
            }
            top = top.min(v.start);
        }
        top.checked_sub(len).filter(|&a| a >= MIN_ADDR)
    }
    /// Add a mapping over free address space. `EINVAL`: it is no range of whole pages, or not free.
    pub fn insert(&mut self, v: Vma, fs: &mut Fs) -> Result<(), Errno> {
        // Above the limit lies our own code in the confined process.
        if !v.is_sound() || !self.overlapping(v.start, v.end).is_empty() {
            return Err(Errno::EINVAL);
        }
        // As Linux: refused once there are more than the limit, so it may be passed by one.
        if self.vmas.len() > MAX_VMAS {
            return Err(Errno::ENOMEM);
        }
        if v.ino != 0 && !self.maps_ino(v.ino) {
            fs.incref(v.ino);
        }
        if v.prot & X != 0 {
            self.code_changed();
        }
        #[cfg(feature = "native")]
        {
            self.guess.news = true;
        }
        let i = self.vmas.partition_point(|x| x.end <= v.start);
        let vs = Arc::make_mut(&mut self.vmas);
        if i > 0 && v.follows(&vs[i - 1]) {
            vs[i - 1].end = v.end;
            if i < vs.len() && vs[i].follows(&vs[i - 1]) {
                vs[i - 1].end = vs[i].end;
                vs.remove(i);
            }
        } else if i < vs.len() && vs[i].follows(&v) {
            (vs[i].start, vs[i].off) = (v.start, v.off);
        } else {
            vs.insert(i, v);
        }
        Ok(())
    }
    /// Whether a mapping may move (`mremap`): as Linux, not with fewer than four to spare, so that what moves always finds its
    /// old place unmapped afterwards. The control of a test (PK_MOVEFULL=1) lets it move anyway, as before.
    pub fn may_move(&self) -> bool {
        self.vmas.len() < MAX_VMAS - 3 || snowglob_flake::switch("PK_MOVEFULL").is_ok()
    }
    /// Split mappings so that `s` and `e` are boundaries; returns the index range between them. As Linux: at the limit no mapping
    /// is split, each split by itself, so that the first may stay; to unmap (`gone`), only a hole in the middle of one is refused,
    /// as only that leaves more than there were. A mapping that goes whole is never refused: a copy must lose its marked ones.
    fn split(&mut self, s: u64, e: u64, gone: bool) -> Result<std::ops::Range<usize>, Errno> {
        let full = self.vmas.len() >= MAX_VMAS;
        // The control of a test (PK_SPLITFULL=1): at the limit nothing is split or unmapped, a whole one neither, as before.
        if full && snowglob_flake::switch("PK_SPLITFULL").is_ok() {
            return Err(Errno::ENOMEM);
        }
        let i = self.vmas.partition_point(|v| v.end <= s);
        if gone && full && self.vmas.get(i).is_some_and(|v| v.start < s && e < v.end) {
            return Err(Errno::ENOMEM);
        }
        for at in [s, e] {
            let i = self.vmas.partition_point(|v| v.end <= at);
            if let Some(&v) = self.vmas.get(i).filter(|v| v.start < at) {
                if !gone && self.vmas.len() >= MAX_VMAS {
                    return Err(Errno::ENOMEM);
                }
                let vs = Arc::make_mut(&mut self.vmas);
                vs[i] = v.cut(v.start, at);
                vs.insert(i + 1, v.cut(at, v.end));
            }
        }
        let i = self.vmas.partition_point(|v| v.end <= s);
        let j = self.vmas.partition_point(|v| v.start < e);
        Ok(i..j.max(i))
    }
    pub(crate) fn is_told(&self) -> bool {
        self.pages.is_told() || self.copied.0.load(Relaxed)
    }
    /// Its private pages, for comparing. Whoever has the map can copy it, so from here on no page is taken for this space's alone.
    pub fn pages(&self) -> &PageMap {
        self.copied.0.store(true, Relaxed);
        &self.pages
    }
    pub fn has_page(&self, idx: u64) -> bool {
        self.pages.get(idx).is_some()
    }
    /// The first private page in `r`.
    pub fn first_page(&self, r: std::ops::Range<u64>) -> Option<u64> {
        let mut first = None;
        self.pages.for_each(r, |i, _| _ = first.get_or_insert(i));
        first
    }
    pub fn count_pages(&self, r: std::ops::Range<u64>) -> u64 {
        let mut n = 0;
        self.pages.for_each(r, |_, _| n += 1);
        n
    }
    pub fn own_frames(&self) -> usize {
        self.pages.own_frames()
    }
    /// How many of them there are, whoever shares them.
    pub fn present(&self) -> usize {
        self.pages.present()
    }
    /// `f` becomes the page `idx`. The program sees it when it runs next.
    pub fn show(&mut self, idx: u64, f: Frame) {
        self.pages.place(idx, f);
    }
    /// The pages go into a layer that all copies share.
    pub fn freeze(&mut self) {
        self.pages.freeze();
    }
    /// Unmap `[s, e)`. The files that it maps no more at all.
    pub fn remove(&mut self, s: u64, e: u64, fs: &mut Fs) -> Result<Vec<Ino>, Errno> {
        if self.overlapping(s, e).is_empty() {
            return Ok(Vec::new());
        }
        let r = self.split(s, e, true)?;
        let gone: Vec<Vma> = Arc::make_mut(&mut self.vmas).drain(r).collect();
        if gone.iter().any(|v| v.prot & X != 0) {
            self.code_changed();
        }
        self.drop_pages(s >> 12..e >> 12);
        // Pages of files too.
        self.pages.tell(s >> 12, e >> 12);
        let mut inos: Vec<Ino> = gone.iter().map(|v| v.ino).filter(|&i| i != 0).collect();
        inos.sort_unstable();
        inos.dedup();
        inos.retain(|&i| !self.maps_ino(i));
        for &i in &inos {
            fs.decref(i);
        }
        Ok(inos)
    }
    pub fn set_dontfork(&mut self, s: u64, e: u64, on: bool) -> Result<(), Errno> {
        if self.overlapping(s, e).iter().all(|v| (v.flags & DONTFORK != 0) == on) {
            return Ok(());
        }
        let r = self.split(s, e, false)?;
        for v in &mut Arc::make_mut(&mut self.vmas)[r.clone()] {
            v.flags = if on { v.flags | DONTFORK } else { v.flags & !DONTFORK };
        }
        self.merge(r);
        Ok(())
    }
    /// A child just made loses what is marked. True if there was something.
    pub(crate) fn drop_marked(&mut self, fs: &mut Fs) -> Result<bool, Errno> {
        let v: Vec<(u64, u64)> = self.vmas.iter().filter(|v| v.flags & DONTFORK != 0).map(|v| (v.start, v.end)).collect();
        for &(s, e) in &v {
            self.remove(s, e, fs)?;
        }
        Ok(!v.is_empty())
    }
    pub fn drop_pages(&mut self, r: std::ops::Range<u64>) {
        crate::trace!("M {} {} {}", self.stamp.name(), r.start, r.end);
        self.peak = self.peak.max(self.pages.present());
        self.freed += self.pages.unmap(r.start, r.end) as u64;
    }
    /// For tests, which build address spaces that no program could.
    #[cfg(any(test, feature = "tests"))]
    pub fn vmas_mut(&mut self) -> &mut Vec<Vma> {
        Arc::make_mut(&mut self.vmas)
    }
    #[cfg(any(test, feature = "tests"))]
    pub fn add_page(&mut self, idx: u64, f: Frame) {
        self.pages.place(idx, f);
    }
    /// Change protection of `[s, e)`, which must be fully mapped.
    pub fn protect(&mut self, s: u64, e: u64, prot: u8) -> Result<(), Errno> {
        let mut at = s;
        let mut fail = None;
        for v in self.overlapping(s, e) {
            if v.start > at {
                break;
            }
            if prot & WR != 0 && v.flags & (SHARED | MAYWRITE) == SHARED {
                fail = Some(Errno::EACCES);
                break;
            }
            if prot & X != 0 && v.flags & NOEXEC != 0 {
                return Err(Errno::EACCES);
            }
            at = v.end;
        }
        if at < e {
            // Up to there it is done.
            if at > s {
                self.protect(s, at, prot)?;
            }
            return Err(fail.unwrap_or(Errno::ENOMEM));
        }
        if self.overlapping(s, e).iter().all(|v| v.prot == prot) {
            return Ok(());
        }
        let r = self.split(s, e, false)?;
        if prot & X != 0 || self.vmas[r.clone()].iter().any(|v| v.prot & X != 0) {
            self.code_changed();
        }
        let vs = Arc::make_mut(&mut self.vmas);
        for v in &mut vs[r.clone()] {
            v.prot = prot;
        }
        self.pages.tell(s >> 12, e >> 12);
        self.merge(r);
        Ok(())
    }
    /// Merge across the edges so that repeated calls do not fragment the list.
    fn merge(&mut self, r: std::ops::Range<usize>) {
        let vs = Arc::make_mut(&mut self.vmas);
        let mut i = r.end.min(vs.len() - 1);
        while i > 0 && i + 1 > r.start {
            if vs[i].follows(&vs[i - 1]) {
                vs[i - 1].end = vs[i].end;
                vs.remove(i);
            }
            i -= 1;
        }
    }
    /// Mark `[s, e)` as locked, or not.
    pub fn lock(&mut self, s: u64, e: u64, on: bool) -> Result<(), Errno> {
        if self.overlapping(s, e).iter().all(|v| (v.flags & LOCKED != 0) == on) {
            return Ok(());
        }
        let r = self.split(s, e, false)?;
        for v in &mut Arc::make_mut(&mut self.vmas)[r] {
            v.flags = if on { v.flags | LOCKED } else { v.flags & !LOCKED };
        }
        Ok(())
    }
    /// The most private pages there ever were.
    pub fn most(&self) -> usize {
        self.peak.max(self.pages.present())
    }
    /// Pages of files, and of memory that belongs to none, that lie in these mappings and are there. Whether this
    /// process has looked at them already is not known.
    pub fn file_pages<'a>(&self, fs: &Fs, v: impl Iterator<Item = &'a Vma>) -> (u64, u64) {
        let (mut files, mut memory) = (0, 0);
        for v in v.filter(|v| v.ino != 0) {
            let Some(p) = fs.map_of(v.ino) else { continue };
            let mut n = 0;
            p.for_each(v.off >> 12..(v.off + v.end - v.start) >> 12, |_, _| n += 1);
            if !v.shared() {
                // Its own copies stand in their place.
                self.pages.for_each(v.start >> 12..v.end >> 12, |i, _| n -= p.get(((i << 12) - v.start + v.off) >> 12).is_some() as u64);
            }
            *(if snowglob_fs::in_memory(v.ino) { &mut memory } else { &mut files }) += n;
        }
        (files, memory)
    }
    pub fn locked(&self) -> u64 {
        self.vmas.iter().filter(|v| v.flags & LOCKED != 0).map(Vma::told).sum()
    }
    /// Move or duplicate the private pages of `[from, from+len)` to `to` (disjoint ranges).
    pub fn move_pages(&mut self, from: u64, to: u64, len: u64) {
        let mut v = Vec::new();
        self.pages.for_each(from >> 12..(from + len) >> 12, |i, f| v.push((i, f.clone())));
        crate::trace!("V {} {} {} {}", self.stamp.name(), from >> 12, to >> 12, len >> 12);
        self.pages.unmap(from >> 12, (from + len) >> 12);
        for (i, f) in v {
            self.pages.place(i - (from >> 12) + (to >> 12), f);
        }
    }
    /// A copy for fork, see `Hands::fork`.
    pub(crate) fn fork(&mut self, fs: &mut Fs) -> Mm {
        for i in self.inodes() {
            fs.incref(i);
        }
        let stamp = Stamp::at(0);
        crate::trace!("K {} {}", self.stamp.name(), stamp.name());
        // This copy is one that `Hands::fork` sees to.
        // SAFETY: `Hands::fork` tells the process about every shared page before it runs again.
        let copied = self.copied.0.load(Relaxed);
        // It keeps its name.
        let nowhere = crate::slots::At::nowhere();
        let child = Mm {
            pages: self.pages.share_all(),
            users: 1,
            charged: 0,
            peak: 0,
            stamp,
            #[cfg(feature = "native")]
            plan: None,
            #[cfg(feature = "native")]
            later: None,
            #[cfg(feature = "native")]
            wrote: Default::default(),
            #[cfg(feature = "native")]
            ahead: Some(self.children.lock().unwrap_or_else(|e| e.into_inner()).clone()),
            #[cfg(feature = "native")]
            guess: Default::default(),
            #[cfg(feature = "native")]
            children: Default::default(),
            #[cfg(feature = "native")]
            parent: Some(self.children.clone()),
            ..unsafe { snowglob_flake::seen_to(|| self.clone()) }
        };
        drop(nowhere);
        self.copied.0.store(copied, Relaxed);
        child.copied.0.store(false, Relaxed);
        child
    }
    /// It is gone: its files and its process are given back.
    pub fn release(self, fs: &mut Fs) {
        crate::trace!("Z {}", self.stamp.name());
        crate::slots::dead(self.stamp.name());
        #[cfg(feature = "native")]
        if let Some(p) = &self.parent {
            *p.lock().unwrap_or_else(|e| e.into_inner()) = self.written();
        }
        for i in self.inodes() {
            fs.decref(i);
        }
    }
    /// Write into private memory before the address space ever ran (exec image setup).
    pub fn poke(&mut self, mut va: u64, mut data: &[u8], fs: &Fs) -> Result<(), Errno> {
        while !data.is_empty() {
            let (idx, o) = (va >> 12, (va & 0xfff) as usize);
            let n = data.len().min(PAGE_SIZE - o);
            let p = match fs.seen(self.pages.write(idx, usize::MAX))? {
                Write::Own(p) | Write::Moved(p) => p,
                Write::Missing | Write::Full => {
                    let below = self.find(va).filter(|v| v.ino != 0).and_then(|v| fs.map_of(v.ino)?.get(v.page_of(va)));
                    let f = below.map_or_else(|| Ok(Frame::zeroed()), Frame::copy);
                    self.pages.put(idx, fs.seen(f)?)
                }
            };
            // Of a kind that the model leaves out: as if a file were behind it.
            crate::trace!("x {} {idx} {}", self.stamp.name(), idx + 1);
            // SAFETY: within one page, which belongs to this map alone.
            unsafe { snowglob_flake::raw::copy(data.as_ptr(), p.add(o), n) };
            va += n as u64;
            data = &data[n..];
        }
        Ok(())
    }
    pub fn enc(&self, base: Option<&Mm>, w: &mut crate::util::W) {
        use crate::util::Codec;
        self.vmas.enc(w);
        (self.brk0, self.brk, self.filtered).enc(w);
        (self.users, self.origin).enc(w);
        #[cfg(feature = "native")]
        self.pool.enc(w);
        snowglob_fs::encode_page_map(&self.pages, base.map(|b| &*b.pages), w.out, w.sink);
    }
    pub fn dec(base: impl Fn(u32) -> Option<Mm>, r: &mut crate::util::R) -> Option<Mm> {
        use crate::util::Codec;
        let vmas: Arc<Vec<Vma>> = Codec::dec(r)?;
        let ok = vmas.iter().all(Vma::is_sound)
            && vmas.windows(2).all(|p| p[0].end <= p[1].start)
            // Anonymous shared memory has an inode as well.
            && vmas.iter().all(|v| v.start >= MIN_ADDR && v.prot <= 7 && (v.ino != 0 || !v.shared()))
            && (cfg!(feature = "native") || vmas.iter().all(|v| v.prot & (WR | X) != WR | X || !v.shared()));
        if !ok || vmas.len() > MAX_VMAS + 2 {
            return None;
        }
        let (brk0, brk, filtered): (u64, u64, bool) = Codec::dec(r)?;
        if brk0 > brk || brk > VA_LIMIT {
            return None;
        }
        let (users, origin) = Codec::dec(r)?;
        #[cfg(feature = "native")]
        let pool: u64 = Codec::dec(r)?;
        #[cfg(feature = "native")]
        if pool != 0 {
            // It lies in memory of its own that the program can write, and nobody asks a filter about it.
            let end = pool.checked_add(crate::native::POOL_PAGES << 12).filter(|&e| pool & 0xfff == 0 && !filtered && e <= MMAP_TOP)?;
            let (mut at, mut all) = (pool, true);
            for v in vmas.iter().filter(|v| v.end > pool && v.start < end) {
                all &= v.start <= at && v.ino == 0 && !v.shared() && v.prot & (R | WR) == R | WR;
                at = v.end;
            }
            if !all || at < end {
                return None;
            }
        }
        let b = base(origin);
        let pages = snowglob_fs::decode_page_map(b.as_ref().map(|b| &*b.pages), &mut r.inp, r.src)?;
        // Pages belong to private mappings; others would never be freed.
        let mut stray = false;
        let mut at = 0;
        for v in vmas.iter().filter(|v| !v.shared()) {
            pages.for_each(at..v.start >> 12, |_, _| stray = true);
            at = v.end >> 12;
        }
        pages.for_each(at..u64::MAX, |_, _| stray = true);
        if stray {
            return None;
        }
        let mm = Mm {
            vmas,
            pages: Pages::of(pages),
            brk0,
            brk,
            filtered,
            users,
            origin,
            #[cfg(feature = "native")]
            pool,
            ..Mm::new()
        };
        Some(Mm { charged: mm.cost(), ..mm })
    }
}

/// Why a translation failed, when it was not a plain protection error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    Segv,
    /// Beyond the end of a mapped file, or the filesystem is full.
    Bus,
    /// The machine's memory limit is reached.
    Oom,
    /// A frame that other TLB entries may alias was replaced: flush and retry.
    Flush,
}

#[inline]
fn host(ptr: *mut u8, writable: bool, _v: &Vma) -> HostPage {
    #[cfg(feature = "hostile")]
    if _v.shared() {
        snowglob_flake::book::shared(ptr);
    }
    HostPage {
        ptr,
        writable,
        #[cfg(feature = "native")]
        exec: _v.prot & X != 0,
    }
}

/// The running address space, as the engines see it.
///
/// Whoever could make one, or had what `translate` gives, could map frames that no machine has:
/// ```compile_fail,E0603
/// use snowglob_flurry::mm::Space;
/// ```
/// ```
/// use snowglob_flurry::mm::Note;
/// ```
pub(crate) struct Space<'a> {
    pub(crate) mm: &'a mut Mm,
    pub(crate) fs: &'a mut Fs,
    /// `mm` may own at most this many pages.
    pub(crate) max_own: usize,
    pub(crate) note: Note,
}

impl Space<'_> {
    #[inline(never)]
    fn shared_write(&mut self, v: &Vma, va: u64) -> Option<HostPage> {
        let p = v.page_of(va);
        let st = self.fs.stat(v.ino).ok()?;
        if p << 12 >= st.size {
            self.note = Note::Bus;
            return None;
        }
        // Which writes fault depends on the TLB, so a fault must not touch the file's times;
        // msync and munmap update them.
        self.fs.set_time(st.mtime);
        let old = self.fs.map_of(v.ino)?.get(p).map(Frame::index);
        let Ok(ptr) = self.fs.page_ptr(v.ino, p) else {
            self.note = Note::Bus;
            return None;
        };
        let new = self.fs.map_of(v.ino)?.get(p).map(Frame::index);
        if old != new {
            // Another mapping of this page may be cached under a different address.
            let alias = self.mm.vmas.iter().filter(|w| w.ino == v.ino).any(|w| {
                let at = (p << 12).wrapping_sub(w.off).wrapping_add(w.start);
                at >= w.start && at < w.end && at != va & !0xfff
            });
            if alias {
                self.note = Note::Flush;
                return None;
            }
        }
        Some(host(ptr, true, v))
    }
    /// Where a page is that was asked for. `None`: it could not be read, and the machine ends for it.
    fn there<T>(&mut self, r: Result<T, Unread>) -> Option<T> {
        self.fs.seen(r).map_err(|_| self.note = Note::Bus).ok()
    }
    /// The file page behind an untouched page, or zeroes for a hole.
    fn file_page(&mut self, v: &Vma, va: u64) -> Option<&Frame> {
        let p = v.page_of(va);
        match self.fs.map_of(v.ino).and_then(|m| m.get(p)) {
            Some(f) => Some(f),
            None => {
                if p << 12 >= self.fs.stat(v.ino).map_or(0, |s| s.size) {
                    self.note = Note::Bus;
                    return None;
                }
                Some(zero_page())
            }
        }
    }
}

impl Mmu for Space<'_> {
    #[cfg(feature = "native")]
    fn guess(&mut self, va: u64, acc: Access, out: &mut dyn FnMut(u64, HostPage, u64)) {
        self.mm.guess.saw(va >> 12, acc);
        self.foresee(out);
    }
    fn translate(&mut self, va: u64, acc: Access) -> Option<HostPage> {
        self.note = Note::Segv;
        let v = self.mm.find_hint(va)?;
        let idx = va >> 12;
        match acc {
            Access::Write => {
                if v.prot & WR == 0 {
                    return None;
                }
                #[cfg(feature = "native")]
                self.mm.note(idx);
                if v.shared() {
                    return self.shared_write(&v, va);
                }
                let r = self.mm.pages.write(idx, self.max_own);
                let ptr = match self.there(r)? {
                    Write::Moved(p) | Write::Own(p) => p,
                    Write::Missing => {
                        let r = if v.ino == 0 { Ok(Frame::zeroed()) } else { self.file_page(&v, va)?.copy() };
                        let f = self.there(r)?;
                        self.mm.pages.put(idx, f)
                    }
                    Write::Full => {
                        self.note = Note::Oom;
                        return None;
                    }
                };
                // The kind: `p`, private memory, or `f`, a copy of a file's page.
                crate::trace!("W {} {idx} {} {}", self.mm.stamp.name(), snowglob_flake::frame_of(ptr), if v.ino == 0 { 'p' } else { 'f' });
                Some(host(ptr, true, &v))
            }
            Access::Read | Access::Exec => {
                // As on hardware, writable implies readable.
                if v.prot & if acc == Access::Read { R | WR } else { X } == 0 {
                    return None;
                }
                if !v.shared() {
                    // Writable at once saves the next fault. The engine that translates code would have to forget more on `share`.
                    let r = self.mm.pages.read(idx, v.prot & WR != 0);
                    if let Some((p, writable)) = self.there(r)? {
                        return Some(host(p, writable, &v));
                    }
                }
                let r = if v.ino == 0 { zero_page() } else { self.file_page(&v, va)? }.ready();
                let p = self.there(r)?;
                if v.ino != 0 {
                    crate::trace!("x {} {idx} {}", self.mm.stamp.name(), idx + 1);
                } else {
                    crate::trace!("0 {}", zero_page().index());
                }
                Some(host(p, false, &v))
            }
        }
    }

    #[cfg(feature = "native")]
    fn entered(&mut self, va: u64) {
        self.mm.pages.all_know(va >> 12, (va >> 12) + 1);
    }
    #[cfg(feature = "native")]
    fn around(&mut self, va: u64, acc: Access, n: u64, out: &mut dyn FnMut(u64, HostPage)) {
        self.near(va, acc, n, out)
    }
    #[cfg(feature = "native")]
    fn runs(&mut self, va: u64, n: u64, out: &mut dyn FnMut(u64, HostPage, u64)) {
        self.all_runs(va, n, out)
    }
}

/// The control of a test (PK_MREMAPPAST=1): a mapping may reach past offset 2^63, as before `mremap` and `insert` looked.
fn past_the_last_offset() -> bool {
    static PAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PAST.get_or_init(|| snowglob_flake::switch("PK_MREMAPPAST").is_ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::ahead::IN_ORDER;
    use crate::util::Table;
    use std::panic::{catch_unwind, AssertUnwindSafe};
    fn busy_token() -> snowglob_flake::Said {
        // SAFETY: `false` marks this thread busy and claims no rest state.
        unsafe { snowglob_flake::working(false) }
    }
    /// While Linux has its turn, other threads of the guest may run and write to pages that are the machine's alone. A copy made then would go on
    /// changing. `Hands::fork` stops them first, so it may.
    #[test]
    fn no_copy_is_made_in_the_middle_of_a_turn() {
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        let mut in_turn = |f: &mut dyn FnMut(&mut Mm, &mut Fs)| {
            let busy = busy_token();
            let r = catch_unwind(AssertUnwindSafe(|| f(&mut mm, &mut fs)));
            drop(busy);
            unsafe { snowglob_flake::at_rest(|| f(&mut mm, &mut fs)) };
            r.is_ok()
        };
        assert!(!in_turn(&mut |mm, _| drop(mm.clone())), "an address space");
        assert!(!in_turn(&mut |_, fs| drop(fs.clone())), "files");
        assert!(in_turn(&mut |mm, fs| mm.fork(fs).release(fs)), "a fork that the engine sees to");
    }
    /// All address spaces at once are no way around it. But a machine that was copied at rest gets its own ones later, in its turns.
    #[test]
    fn a_table_is_copied_at_rest_and_divided_in_a_turn() {
        let mut t = Table::default();
        let id = t.insert(Mm::new());
        let busy = busy_token();
        assert!(catch_unwind(AssertUnwindSafe(|| drop(t.clone()))).is_err(), "a copy in the middle of a turn");
        assert!(
            catch_unwind(AssertUnwindSafe(|| unsafe { snowglob_flake::at_rest(|| drop(t.clone())) })).is_err(),
            "the host may say what it likes"
        );
        drop(busy);
        let copy = unsafe { snowglob_flake::at_rest(|| t.clone()) };
        let busy = busy_token();
        t.get_mut(id).unwrap().brk = 7;
        assert!(catch_unwind(snowglob_flake::may_copy).is_err(), "the turn goes on");
        drop(busy);
        assert_eq!((t.get(id).unwrap().brk, copy.get(id).unwrap().brk), (7, 0));
    }
    /// A program ends in a turn, and a snapshot still has its address space. Taken out of the table it is divided like one that is
    /// changed, and that is no copy to refuse: the refusal is a panic under the lock, which ends all machines of the tenant.
    #[test]
    fn what_a_copy_has_too_can_be_taken_out_in_a_turn() {
        let mut t = Table::default();
        let id = t.insert(Mm::new());
        t.get_mut(id).unwrap().brk = 7;
        let copy = unsafe { snowglob_flake::at_rest(|| t.clone()) };
        let busy = busy_token();
        assert_eq!(t.remove(id).map(|m| m.brk), Some(7));
        assert!(catch_unwind(AssertUnwindSafe(|| drop(copy.clone()))).is_err(), "the turn goes on");
        drop(busy);
        assert!(t.get(id).is_none() && t.remove(id).is_none());
        assert_eq!(copy.get(id).unwrap().brk, 7, "the copy keeps it");
    }
    /// A review, 27 December 2026: the rule held only on the thread of the turn, and only in the turn. Where nobody has said that the machine
    /// is at rest, there is no copy: not beside a turn, not on a thread that somebody starts for it, not of a table or of what lies in it.
    #[test]
    fn who_says_nothing_gets_no_copy() {
        let (mut t, fs) = (Table::default(), Fs::new());
        let id = t.insert(Mm::new());
        let refused = || {
            catch_unwind(AssertUnwindSafe(|| drop(t.clone()))).is_err()
                && catch_unwind(AssertUnwindSafe(|| drop(t.get(id).unwrap().clone()))).is_err()
                && catch_unwind(AssertUnwindSafe(|| drop(fs.clone()))).is_err()
        };
        assert!(refused(), "on a thread that nobody has said anything on");
        let on_another = || std::thread::scope(|s| s.spawn(refused).join().unwrap());
        assert!(on_another(), "on another one");
        // At rest is who says it, not whom he starts.
        assert!(unsafe { snowglob_flake::at_rest(on_another) }, "on one started at rest");
        assert!(
            unsafe { snowglob_flake::at_rest(|| catch_unwind(AssertUnwindSafe(|| drop((t.clone(), fs.clone())))).is_ok()) },
            "the control"
        );
        assert!(refused(), "afterwards");
    }
    /// Whoever sees the map of its pages can keep a page. The process with the right to write to it is told, at the latest when it runs next.
    #[test]
    fn who_shows_a_page_tells_that() {
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        assert!(!mm.is_told());
        mm.fork(&mut fs).release(&mut fs);
        mm.pages.take_told();
        assert!(!mm.is_told(), "a fork is told in its own way");
        mm.pages();
        assert!(mm.is_told());
        let f = fs.create(1, b"f", 0o644, &snowglob_fs::Cred::root()).unwrap();
        let before = fs.log();
        assert!(fs.map_of(f).is_some() && fs.log() == before, "control");
        fs.pages(f);
        assert_ne!(fs.log(), before);
    }
    /// Our own code in the confined process lies above the limit, and two mappings of one place would have two owners.
    #[test]
    fn a_mapping_that_can_not_be_is_refused() {
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        let v = |start, end| Vma { start, end, ino: 0, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: 0 };
        mm.insert(v(0x10_0000, 0x10_4000), &mut fs).unwrap();
        for (s, e) in
            [(0x10_1000, 0x10_2000), (0x10_3000, 0x10_5000), (0x20_0800, 0x20_2000), (0x20_2000, 0x20_2000), (0x20_2000, 0x20_1000)]
        {
            assert_eq!(mm.insert(v(s, e), &mut fs), Err(Errno::EINVAL), "{s:#x}..{e:#x}");
        }
        assert_eq!(mm.insert(v(VA_LIMIT - 4096, VA_LIMIT + 4096), &mut fs), Err(Errno::EINVAL));
        assert_eq!(mm.vmas().len(), 1);
        mm.insert(v(0x10_4000, 0x10_5000), &mut fs).unwrap();
    }
    /// A process made ready ahead of a timer must not be shown a page whose contents are still on disk: the guest would read zeroes, and
    /// nobody would know. Nor the page of the file behind it.
    #[test]
    #[cfg(feature = "native")]
    fn a_plan_leaves_cold_pages_out() {
        #[cfg(feature = "native")]
        struct Disk;
        impl snowglob_flake::cold::Source for Disk {
            fn read(&self, _: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
                to.fill(7);
                true
            }
        }
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        let ino = fs.create(snowglob_fs::ROOT, b"f", 0o644, &snowglob_fs::Cred::root()).unwrap();
        fs.write_at(ino, 0, &[1; 8 * PAGE_SIZE]).unwrap();
        mm.insert(Vma { start: 16 << 12, end: 24 << 12, ino, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: 0 }, &mut fs).unwrap();
        let from: Arc<dyn snowglob_flake::cold::Source> = Arc::new(Disk);
        for (i, f) in Frame::cold(&from, &[0, 1, 2]).into_iter().enumerate() {
            mm.add_page(18 + i as u64, f);
        }
        mm.pages.get(19).unwrap().ptr();
        assert_eq!(mm.plan_from(1, &fs, &Default::default()).pages(), 6, "two of the eight are cold");
        [18, 20].iter().for_each(|&i| _ = mm.pages.get(i).unwrap().ptr());
        assert_eq!(mm.plan_from(1, &fs, &Default::default()).pages(), 8);
    }
    /// A mapping that is moved takes its pages along, and none of them is read for that.
    #[test]
    #[cfg(feature = "native")]
    fn moving_reads_no_cold_page() {
        struct Disk;
        impl snowglob_flake::cold::Source for Disk {
            fn read(&self, _: u64, _: &mut [u8; PAGE_SIZE]) -> bool {
                panic!("nobody asked for it")
            }
        }
        let mut mm = Mm::new();
        let from: Arc<dyn snowglob_flake::cold::Source> = Arc::new(Disk);
        mm.pages.place(16, Frame::cold(&from, &[0]).remove(0));
        mm.move_pages(16 << 12, 32 << 12, 4096);
        assert!(mm.pages.get(16).is_none() && mm.pages.get(32).unwrap().seems_cold());
    }
    /// A page that can't be read is never shown, and never counts as a fault of the guest's alone: the machine ends. If we go ahead of the
    /// guest it is left out, and nobody ends for a page that he may never want.
    #[test]
    #[cfg(feature = "native")]
    fn a_page_that_cannot_be_read_is_not_shown() {
        struct Bad;
        impl snowglob_flake::cold::Source for Bad {
            fn read(&self, key: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
                to.fill(7);
                key != 1
            }
        }
        let from: Arc<dyn snowglob_flake::cold::Source> = Arc::new(Bad);
        for (file, acc) in [(false, Access::Read), (true, Access::Read), (false, Access::Write), (true, Access::Write)] {
            for shared in [false, true] {
                let (mut mm, mut fs) = (Mm::new(), Fs::new());
                let mut ino = 0;
                if file {
                    ino = fs.create(snowglob_fs::ROOT, b"f", 0o644, &snowglob_fs::Cred::root()).unwrap();
                    fs.add_frames(ino, 0, Frame::cold(&from, &[0, 1, 2]), 3 * PAGE_SIZE as u64).unwrap();
                }
                let flags = if shared && file { SHARED } else { 0 };
                mm.insert(Vma { start: 16 << 12, end: 19 << 12, ino, off: 0, shm: 0, mnt: 0, prot: R | WR, flags }, &mut fs).unwrap();
                if !file {
                    Frame::cold(&from, &[0, 1, 2]).into_iter().zip(16..).for_each(|(f, i)| mm.pages.place(i, f));
                }
                // As after a snapshot: whoever writes needs a copy.
                let _other = mm.pages.clone();
                let (own, present) = (mm.pages.own_frames(), mm.pages.present() + (acc == Access::Write && file && flags == 0) as usize);
                let mut s = Space { mm: &mut mm, fs: &mut fs, max_own: 1000, note: Note::Segv };
                let mut got = vec![];
                s.write_ahead(&[17], &mut |i, _| got.push(i));
                if flags == 0 {
                    assert!(got.is_empty() && !s.fs.is_unread() && s.mm.pages.own_frames() == own, "{file} {acc:?}");
                }
                assert!(s.translate(16 << 12, acc).is_some());
                let alone = |s: &Space| [16, 17, 18].map(|i| s.mm.pages.is_owned(i));
                let before = alone(&s);
                assert!(s.translate(17 << 12, acc).is_none() && matches!(s.note, Note::Bus), "{file} {acc:?} {shared}");
                assert!(s.fs.is_unread(), "{file} {acc:?} {shared}: the machine would go on");
                // Nobody has to be told anything, so nothing may have changed.
                assert!(alone(&s) == before && s.mm.pages.present() == present, "{file} {acc:?} {shared}");
                assert!(s.translate(18 << 12, acc).is_some());
            }
        }
    }
    /// Our own calls refuse it, but a stored machine could have a mapping that begins at page 0.
    #[test]
    #[cfg(feature = "native")]
    fn going_ahead_at_the_first_page() {
        #[cfg(feature = "native")]
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        mm.insert(Vma { start: 0, end: 64 << 12, ino: 0, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: 0 }, &mut fs).unwrap();
        let mut s = Space { mm: &mut mm, fs: &mut fs, max_own: 1000, note: Note::Segv };
        for i in 0..3 {
            assert!(s.translate(i << 12, Access::Write).is_some());
        }
        let mut got = vec![];
        s.near(2 << 12, Access::Write, 32, &mut |i, _| got.push(i));
        // Two in a row so far: go ahead by four.
        assert_eq!(got, [3, 4, 5, 6]);
    }
    /// After a snapshot every page is shared. A write to one of them copies that page, and only that: copies of its neighbours would
    /// be new frames that nobody wrote, and a durable commit would store each of them (in December 2026, 51 of the 74.7 pages of a
    /// commit of one write). Fresh memory ahead of the write is still taken, since it would fault anyway.
    #[test]
    #[cfg(feature = "native")]
    fn writing_ahead_copies_no_shared_page() {
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        mm.insert(Vma { start: 0, end: 64 << 12, ino: 0, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: 0 }, &mut fs).unwrap();
        let mut s = Space { mm: &mut mm, fs: &mut fs, max_own: 1000, note: Note::Segv };
        for i in 0..8 {
            assert!(s.translate(i << 12, Access::Write).is_some());
        }
        // As after a snapshot: none of the eight is ours alone.
        let _snapshot = s.mm.pages.clone();
        assert!((0..8).all(|i| !s.mm.pages.is_owned(i)));
        assert!(s.translate(2 << 12, Access::Write).is_some());
        let own = s.mm.pages.own_frames();
        let mut got = vec![];
        s.near(2 << 12, Access::Write, 32, &mut |i, _| got.push(i));
        assert_eq!(got, [] as [u64; 0], "shared pages were copied ahead of a write");
        assert_eq!(s.mm.pages.own_frames(), own);
        // At the end of what is there, fresh memory is taken as before.
        assert!(s.translate(7 << 12, Access::Write).is_some());
        s.near(7 << 12, Access::Write, 32, &mut |i, _| got.push(i));
        assert_eq!(got, [8, 9, 10, 11]);
    }
    /// But a program that writes its memory in order, after a snapshot, writes the shared pages ahead too: a fault for each was so slow
    /// that the guest of tests/moment.rs made 0 rounds where it had made 63 thousand (30 December 2026). After a long enough run
    /// of its own pages behind the write, the shared ones ahead are copied as before.
    #[test]
    #[cfg(feature = "native")]
    fn writing_in_order_copies_shared_pages_ahead() {
        let (mut mm, mut fs) = (Mm::new(), Fs::new());
        mm.insert(Vma { start: 0, end: 64 << 12, ino: 0, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: 0 }, &mut fs).unwrap();
        let mut s = Space { mm: &mut mm, fs: &mut fs, max_own: 1000, note: Note::Segv };
        for i in 0..64 {
            assert!(s.translate(i << 12, Access::Write).is_some());
        }
        let _snapshot = s.mm.pages.clone();
        assert!((0..64).all(|i| !s.mm.pages.is_owned(i)));
        // Written in order, one by one, as far as a run that is long enough.
        for i in 0..=IN_ORDER {
            assert!(s.translate(i << 12, Access::Write).is_some());
        }
        let mut got = vec![];
        s.near(IN_ORDER << 12, Access::Write, 32, &mut |i, _| got.push(i));
        assert_eq!(got, (IN_ORDER + 1..3 * IN_ORDER + 1).collect::<Vec<_>>(), "a writer in order faults for every shared page");
    }
    /// The control of the test above: with the old way back, it finds the copies.
    #[test]
    #[cfg(feature = "native")]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn the_control_of_writing_ahead() {
        let o = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mm::tests::writing_ahead_copies_no_shared_page", "--nocapture"])
            .env("PK_AHEADSHARED", "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned();
        assert!(!o.status.success() && said.contains("shared pages were copied ahead"), "the control noticed nothing: {said}");
    }
    /// Two machines restored from one snapshot go different ways, so they must not share an id with
    /// each other nor with anything that ran before.
    #[test]
    fn restored_spaces_get_their_own_ids() {
        #[cfg(feature = "native")]
        struct None_;
        impl snowglob_fs::PageSink for None_ {
            fn page(&mut self, _: &Frame) -> u64 {
                0
            }
        }
        impl snowglob_fs::PageSource for None_ {
            fn page(&mut self, _: u64) -> Option<Frame> {
                None
            }
        }
        let (m, mut v) = (Mm::new(), vec![]);
        m.enc(None, &mut crate::util::W { out: &mut v, sink: &mut None_ });
        let mut locked = Mm::new();
        locked.vmas = Arc::new(vec![Vma {
            start: MIN_ADDR,
            end: MIN_ADDR + PAGE,
            ino: 0,
            off: 0,
            shm: 0,
            mnt: 0,
            prot: R,
            flags: LOCKED | DONTFORK | NOEXEC,
        }]);
        let mut w = vec![];
        locked.enc(None, &mut crate::util::W { out: &mut w, sink: &mut None_ });
        assert!(Mm::dec(|_| None, &mut crate::util::R { inp: &w, src: &mut None_ }).is_some_and(|m| m.vmas()[0].flags & LOCKED != 0));
        let dec = || Mm::dec(|_| None, &mut crate::util::R { inp: &v, src: &mut None_ }).unwrap().code_space();
        let (a, b) = (dec(), dec());
        assert!(a != b && a != m.code_space() && b != m.code_space());
    }
    /// After a return to a checkpoint a process is given at once its own copies of the pages it wrote last time, most of which are
    /// there already (`write_ahead`). Counted again each time, the resident size of statm, status and ru_maxrss grew with every return.
    #[test]
    fn a_page_put_over_another_is_counted_once() {
        #[cfg(feature = "native")]
        let mut m = Mm::new();
        for _ in 0..3 {
            m.add_page(16, Frame::zeroed());
            m.add_page(17, Frame::zeroed());
        }
        assert_eq!((m.pages.present(), m.most()), (2, 2));
        m.drop_pages(0..32);
        assert_eq!((m.pages.present(), m.most()), (0, 2));
    }
}
