use std::sync::OnceLock;

#[cfg(not(feature = "native"))]
use crate::slab::Local;
use crate::slab::Slab;
use crate::PAGE_SIZE;

/// Address space reserved for guest frames, or less where the host limits it. Only touched pages cost host memory.
/// Files of large images have a frame for each page too, but no memory until somebody looks at them (`cold`).
pub const ARENA_BYTES: usize = if cfg!(feature = "native") { 512 << 30 } else { 64 << 30 };

fn frames() -> &'static Slab {
    static S: OnceLock<Slab> = OnceLock::new();
    // Indices 0 and 1 are never handed out: `PageMap` uses them as "inherit" and "hole".
    S.get_or_init(|| Slab::new(PAGE_SIZE, ARENA_BYTES / PAGE_SIZE, 2, true))
}
#[cfg(not(feature = "native"))]
thread_local!(static LOCAL: Local = Local::new(frames()));
#[cfg(not(feature = "native"))]
fn alloc() -> u32 {
    crate::held::note(PAGE_SIZE);
    frames().alloc(&LOCAL)
}
#[cfg(feature = "native")]
fn alloc() -> u32 {
    crate::held::note(PAGE_SIZE);
    frames().alloc_one()
}

/// Start of the arena. Every guest-reachable byte lives in `[base, base + ARENA_BYTES)`.
pub fn arena_base() -> *mut u8 {
    frames().base()
}
#[cfg(feature = "native")]
pub fn arena_fd() -> i32 {
    frames().fd
}
/// Index of the frame at `p`, which is also its page in `arena_fd`.
#[cfg(feature = "native")]
pub fn frame_of(p: *const u8) -> u32 {
    ((p as usize - arena_base() as usize) / PAGE_SIZE) as u32
}
/// Where frame `i` lies.
#[cfg(feature = "native")]
pub fn frame_ptr(i: u32) -> *mut u8 {
    frames().ptr(i)
}
/// Give memory of free frames back to the host, all but `keep` frames and about `most` bytes at a time. Returns bytes.
#[cfg(feature = "native")]
pub fn trim(keep: usize, most: usize) -> usize {
    frames().trim(keep, most)
}
/// `trim`, then free frames between others in use, one call to the host for each run of them. PK_NOSHRED=1, the control: none of those.
#[cfg(feature = "native")]
pub fn trim_all(keep: usize, most: usize) -> usize {
    static OFF: OnceLock<bool> = OnceLock::new();
    let n = frames().trim(keep, most);
    if n >= most || *OFF.get_or_init(|| crate::switch("PK_NOSHRED").is_ok()) {
        n
    } else {
        n + frames().shred(keep, most - n)
    }
}
/// `f` is called when much more than what is in use has memory. It should see to it that `trim` is called some time soon.
#[cfg(feature = "native")]
pub fn on_excess(f: fn()) {
    let _ = frames().excess.set(f);
}
/// Frames in use that have memory: all, those counted on `n`, and those counted on others, not on nobody.
#[cfg(feature = "native")]
pub fn held(n: u16) -> (usize, usize, usize) {
    let (all, own, others) = frames().held(n);
    // Cold ones are nobody's (`Frame::cold`), so they are only in the first.
    (all.saturating_sub(cold::stats().0), own, others)
}
#[cfg(feature = "native")]
pub fn torn() -> usize {
    frames().torn()
}
/// Free frames that have memory.
#[cfg(feature = "native")]
pub fn spare() -> usize {
    frames().spare()
}
/// `(live frames, frames ever touched)`.
pub fn arena_stats() -> (usize, usize) {
    frames().stats()
}
/// Frames in use that have memory: not those whose contents are still elsewhere.
pub fn resident() -> usize {
    #[cfg(feature = "native")]
    let cold = cold::stats().0;
    #[cfg(not(feature = "native"))]
    let cold = 0;
    arena_stats().0.saturating_sub(cold)
}
/// Touch `n` frames now so that later allocations do not take host page faults.
pub fn prefault(n: usize) {
    let v: Vec<Frame> = (0..n).map(|_| Frame::zeroed()).collect();
    drop(v);
}

/// A page whose contents are elsewhere could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;
impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a page of an image could not be read")
    }
}
impl std::error::Error for Unread {}

/// Owned reference to one page. `Clone` shares the page; the contents are only mutable while the
/// reference is unique.
#[repr(transparent)]
pub struct Frame(u32);

impl Frame {
    pub fn zeroed() -> Frame {
        let f = Frame(alloc());
        // SAFETY: freshly allocated, so unique.
        unsafe { std::ptr::write_bytes(f.ptr(), 0, PAGE_SIZE) };
        f
    }
    /// `n` zeroed pages with ascending numbers, consecutive where possible. Neighbours in a
    /// host mapping are worth more than the frame used last.
    #[cfg(feature = "native")]
    pub fn run(n: usize) -> Vec<Frame> {
        crate::held::note(n * PAGE_SIZE);
        let v: Vec<Frame> = frames().alloc_run(n).into_iter().map(Frame).collect();
        #[cfg(feature = "hostile")]
        if crate::switch("PK_NOWIPE").is_ok_and(|v| v == "1") {
            return v;
        }
        for f in &v {
            // SAFETY: a newly allocated frame, unique to this call.
            unsafe { std::ptr::write_bytes(frames().ptr(f.0), 0, PAGE_SIZE) };
        }
        v
    }
    /// `n` consecutive pages with unspecified contents.
    ///
    /// # Safety
    /// Overwrite every returned page before sharing it or mapping it for a guest.
    #[cfg(feature = "native")]
    pub unsafe fn extent(n: usize) -> impl Iterator<Item = Frame> {
        crate::held::note(n * PAGE_SIZE);
        frames().alloc_extent(n).map(Frame)
    }
    /// A new page holding `data`, zero-padded. A recycled frame never exposes old contents.
    pub fn from_slice(data: &[u8]) -> Frame {
        // SAFETY: `data` is a valid slice of `data.len()` readable bytes.
        unsafe { Frame::from_raw(data.as_ptr(), data.len()) }
    }
    /// A new page holding the `len` bytes at `src`, zero-padded. Reads each source byte exactly once with a
    /// single `raw::copy`, so `src` may be guest memory a sibling CPU writes concurrently: the
    /// race yields mixed bytes in the new frame (the guest's own data), never a second read or torn state.
    ///
    /// # Safety
    /// `src` points to at least `len` readable bytes and `len <= PAGE_SIZE`.
    pub unsafe fn from_raw(src: *const u8, len: usize) -> Frame {
        assert!(len <= PAGE_SIZE);
        let f = Frame(alloc());
        // SAFETY: freshly allocated, so unique; the length was checked; the caller vouches for `src`.
        crate::raw::copy(src, f.ptr(), len);
        std::ptr::write_bytes(f.ptr().add(len), 0, PAGE_SIZE - len);
        f
    }
    /// Count it on `n` from now on, if it is nobody's and has memory: what is read from the file of an image later stays nobody's.
    #[cfg(feature = "native")]
    pub fn assign(&self, n: u16) {
        if cold::is(self.0) {
            return;
        }
        frames().assign(self.0, n)
    }
    pub fn index(&self) -> u32 {
        self.0
    }
    /// Where the page is. It is read in first if its contents are elsewhere.
    #[inline]
    pub fn ready(&self) -> Result<*mut u8, Unread> {
        #[cfg(feature = "native")]
        if cold::is(self.0) {
            cold::warm(self.0)?;
        }
        Ok(frames().ptr(self.0))
    }
    /// The same for pages that are in memory: new ones, and those of machines that never were elsewhere. A panic if one can't be read, never
    /// something that isn't in it.
    #[inline]
    pub fn ptr(&self) -> *mut u8 {
        self.ready().expect("a page in memory")
    }
    /// As `bytes`, for whoever can say that a page could not be read.
    ///
    /// # Safety
    /// Nobody may write the page while the returned slice is in use.
    #[inline]
    pub unsafe fn read(&self) -> Result<&[u8; PAGE_SIZE], Unread> {
        // SAFETY: a live frame; the caller keeps it unchanged.
        self.ready().map(|p| unsafe { &*p.cast() })
    }
    /// A new page with what is in this one, which a guest may be writing.
    pub fn copy(&self) -> Result<Frame, Unread> {
        // SAFETY: a live page.
        self.ready().map(|p| unsafe { Frame::from_raw(p, PAGE_SIZE) })
    }
    /// Only for pages that nobody writes meanwhile: of a machine at rest, of a snapshot, or in nobody's page map. Else `copy`, or `raw::copy` from `ready`. As `ptr`, only for pages in memory.
    ///
    /// # Safety
    /// The page is in memory and nobody writes it while the returned slice is in use.
    pub unsafe fn bytes(&self) -> &[u8; PAGE_SIZE] {
        // SAFETY: a live frame; the caller keeps it in memory and unchanged.
        unsafe { &*self.ptr().cast() }
    }
    /// The contents, without giving memory to a page that is elsewhere. `false`: it could not be read.
    #[must_use]
    pub fn peek(&self, to: &mut [u8; PAGE_SIZE]) -> bool {
        #[cfg(feature = "native")]
        if let Some((from, key)) = self.is_cold() {
            return from.read(key, to);
        }
        let Ok(p) = self.ready() else { return false };
        // SAFETY: both pages are live and readable and writable for one page each; a guest may write the source.
        unsafe { crate::raw::copy(p, to.as_mut_ptr(), PAGE_SIZE) };
        true
    }
    #[cfg(not(feature = "native"))]
    pub fn seems_cold(&self) -> bool {
        false
    }
    pub fn is_unique(&self) -> bool {
        frames().unique(self.0)
    }
    /// Where to write it, copying first if the page is shared. A guest that has it mapped may write too.
    pub fn own_ptr(&mut self) -> Result<*mut u8, Unread> {
        if !self.is_unique() {
            *self = self.copy()?;
        }
        self.ready()
    }
    /// The same, only for pages that nobody else reads or writes meanwhile: see `bytes`.
    ///
    /// # Safety
    /// The page is in memory and nobody else reads or writes it while the returned slice is in use.
    pub unsafe fn make_mut(&mut self) -> &mut [u8; PAGE_SIZE] {
        // SAFETY: unique; the caller keeps other readers and writers away.
        unsafe { &mut *self.own_ptr().expect("a page in memory").cast() }
    }
    pub(crate) fn into_raw(self) -> u32 {
        let i = self.0;
        std::mem::forget(self);
        i
    }
}
impl Clone for Frame {
    fn clone(&self) -> Frame {
        retain_raw(self.0);
        Frame(self.0)
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        release_raw(self.0);
    }
}
#[cfg(feature = "hostile")]
pub(crate) fn is_cold(i: u32) -> bool {
    cold::is(i)
}
#[cfg(feature = "hostile")]
pub(crate) fn is_free(i: u32) -> bool {
    frames().is_free(i)
}
#[cfg(feature = "native")]
pub(crate) fn is_unique_raw(i: u32) -> bool {
    frames().unique(i)
}
#[cfg(feature = "native")]
pub(crate) fn count_raw(i: u32) -> u32 {
    frames().count(i)
}
pub(crate) fn retain_raw(i: u32) {
    frames().incref(i);
}
#[cfg(not(feature = "native"))]
pub(crate) fn release_raw(i: u32) {
    if frames().decref(i) {
        frames().free(&LOCAL, i);
    }
}
#[cfg(feature = "native")]
pub(crate) use limbo::release_raw;
#[cfg(feature = "native")]
#[path = "limbo.rs"]
pub mod limbo;
#[cfg(feature = "native")]
fn free(i: u32) {
    #[cfg(feature = "hostile")]
    crate::book::free(i);
    if cold::is(i) {
        cold::forget(i);
    }
    frames().free_bit(i);
}
#[cfg(feature = "native")]
#[path = "cold.rs"]
pub mod cold;

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn recycled_frames_are_wiped() {
        let old = Frame::run(64);
        for f in &old {
            unsafe { std::ptr::write_bytes(f.ptr(), 0x5a, PAGE_SIZE) };
        }
        drop(old);
        for f in Frame::run(64) {
            assert_eq!(unsafe { f.bytes() }, &[0; PAGE_SIZE], "frame {} was not wiped", f.index());
        }
    }

    #[test]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn recycled_frames_are_wiped_control() {
        let run = |fault: bool| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if fault {
                c.env("PK_NOWIPE", "1");
            }
            let out = c.args(["--exact", "arena::tests::recycled_frames_are_wiped"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            (out.status.success() && text.contains("1 passed"), text.contains("was not wiped"))
        };
        assert_eq!(run(false), (true, false), "without the fault");
        assert_eq!(run(true), (false, true), "with it");
    }
}
