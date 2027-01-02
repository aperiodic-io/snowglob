//! Persistent in-memory POSIX filesystem.
//!
//! An [`Fs`] is a value: `clone` is O(1) and is a snapshot. Inodes live in two layers. The *base*
//! is a flat immutable table shared by everything cloned from a template; looking something up in
//! it touches no reference count. The *delta* is a persistent radix tree holding what changed.
//! File contents are `PageMap`s, so mappings share frames with the file.
//!
//! The caller is trusted, its arguments are not: they come from a hostile guest. No argument value
//! may panic.
mod codec;
mod dir;
mod ns;
mod radix;
mod types;

pub use codec::{decode_page_map, encode_page_map, hash, PageSink, PageSource};
pub use ns::{DirEntry, ReadDir, Target};
pub use types::*;

use dir::Dir;
use radix::Radix;
use snowglob_flake::{held::Held, Frame, PageMap, Unread, MAX_PAGES, PAGE_SIZE};
use std::collections::hash_map::{Entry as MapEntry, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

const PAGE: u64 = PAGE_SIZE as u64;
/// Largest file size.
pub const MAX_SIZE: u64 = MAX_PAGES * PAGE;
/// Symlinks at least this long are charged one page.
const LONG_LINK: usize = 128;

#[derive(Clone)]
enum Body {
    File(PageMap),
    Dir(Dir),
    Link(Arc<[u8]>),
    Special,
}
/// What an inode takes: itself, its place in the table and the text of a link, whose copies share it but count again.
fn weight(b: &Body) -> Held {
    Held::new(size_of::<Inode>() + 40 + if let Body::Link(t) = b { t.len() } else { 0 })
}
#[derive(Clone)]
struct Inode {
    stat: Stat,
    /// Directory holding (one of) the names of this inode, and the key of that name. Exact for
    /// directories; for files it may be stale and is checked on use.
    parent: Ino,
    key: u64,
    body: Body,
    /// Only its coming and going counts.
    #[allow(dead_code)]
    held: Held,
}
impl Inode {
    fn dir(&self) -> Result<&Dir, Errno> {
        match &self.body {
            Body::Dir(d) => Ok(d),
            _ => Err(Errno::ENOTDIR),
        }
    }
    fn file(&self) -> Option<&PageMap> {
        match &self.body {
            Body::File(m) => Some(m),
            _ => None,
        }
    }
    fn not_file(&self) -> Errno {
        if self.stat.kind == Kind::Dir {
            Errno::EISDIR
        } else {
            Errno::EINVAL
        }
    }
}

/// Frozen inode table.
#[derive(Default)]
struct Base {
    /// Sorted by inode number.
    inodes: Vec<Inode>,
    /// Position + 1 in `inodes` by inode number, or 0. Covers the dense low numbers only.
    index: Vec<u32>,
    /// Fingerprint, so that a delta is not applied to the wrong template.
    tag: u64,
}
impl Base {
    fn new(inodes: Vec<Inode>) -> Base {
        let max = inodes.last().map_or(0, |i| i.stat.ino);
        let mut index = vec![0; max.saturating_add(1).min(8 * inodes.len() as u64 + 1024) as usize];
        let mut tag = 0;
        for (p, i) in inodes.iter().enumerate() {
            if let Some(e) = index.get_mut(i.stat.ino as usize) {
                *e = p as u32 + 1;
            }
            tag = mix(tag, i);
        }
        Base { inodes, index, tag }
    }
    fn get(&self, ino: Ino) -> Option<&Inode> {
        match self.index.get(ino as usize) {
            Some(&p) => self.inodes.get((p as usize).wrapping_sub(1)),
            None => self.inodes.binary_search_by_key(&ino, |i| i.stat.ino).ok().map(|p| &self.inodes[p]),
        }
    }
}
fn mix(h: u64, i: &Inode) -> u64 {
    let s = &i.stat;
    let len = i.dir().map_or(0, Dir::len) as u64;
    [s.ino, s.st_mode() as u64, s.uid as u64, s.gid as u64, s.nlink as u64, s.size, s.pages, s.mtime as u64, s.ctime as u64, len]
        .iter()
        .fold(h, |h, x| codec::fold(h ^ x, 0x9E37_79B9_7F4A_7C15))
}

#[derive(Clone)]
enum Slot {
    /// Present in the base, deleted since.
    Gone,
    Live(Arc<Inode>),
}

/// See the crate documentation.
#[derive(Clone)]
pub struct Fs {
    base: Option<Arc<Base>>,
    delta: Radix<Slot>,
    /// Open-file and mapping references, kept apart so that opening a file does not copy its inode.
    /// A zero stays until the inode is deleted: reopening a file then allocates nothing.
    refs: Radix<u32>,
    /// How many live inodes name each one as their parent. A parent stays while one does, as on
    /// Linux, where a dentry holds its parent: ".." out of a deleted directory stays open while a
    /// descriptor holds it. Counted from the parent fields, not stored itself: rebuilt when a whole
    /// stored machine is read back, moved by what changed when a delta is read back on its base.
    children: Radix<u32>,
    next: Ino,
    now: i64,
    limits: Limits,
    usage: Usage,
    /// Bytes that files in memory may have. Not part of a snapshot: the owner knows what else is in memory.
    memory: u64,
    epoch: u64,
    moved: Moved,
    unread: Lost,
}
/// A page of this machine could not be read. A copy finds out by itself: it may be there again.
#[derive(Default)]
struct Lost(AtomicBool);
impl Clone for Lost {
    fn clone(&self) -> Lost {
        Lost::default()
    }
}

impl Default for Fs {
    fn default() -> Fs {
        Fs::new()
    }
}

/// Which list of moves this is: positions in one say nothing about another. Whoever maps pages of files remembers `Fs::log` beside his position.
struct Line {
    id: u64,
    /// How often it was copied: then no page is ours alone any more.
    copies: AtomicU64,
    /// The lists it was copied from, the nearest first, and how long each was then.
    from: [(u64, u64); 4],
}
impl Default for Line {
    fn default() -> Line {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Line { id: NEXT.fetch_add(1, Relaxed), copies: AtomicU64::new(0), from: [(0, 0); 4] }
    }
}
/// Pages replaced or removed so far, for whoever maps pages of files. Positions go on across a `freeze`. In pieces, which copies
/// share: a session keeps up to 64 earlier states, and each would otherwise have the whole list, 256 KiB that nobody counts.
#[derive(Default)]
struct Moved {
    line: Line,
    start: u64,
    full: Vec<Arc<Vec<(Ino, u64)>>>,
    last: Arc<Vec<(Ino, u64)>>,
}
impl Clone for Moved {
    fn clone(&self) -> Moved {
        snowglob_flake::may_copy();
        self.line.copies.fetch_add(1, Relaxed);
        let [a, b, c, _] = self.line.from;
        let line = Line { from: [(self.line.id, self.len()), a, b, c], ..Line::default() };
        Moved { line, start: self.start, full: self.full.clone(), last: self.last.clone() }
    }
}
impl Moved {
    /// A guest makes entries for nothing, by growing and cutting a file, so there is an end to them.
    const MAX: usize = 1 << 14;
    const PIECE: usize = 128;
    /// Who follows closely never notices that old entries go; who is behind them has to start afresh.
    fn note(&mut self, new: impl IntoIterator<Item = (Ino, u64)>) {
        for e in new {
            if self.last.len() == Moved::PIECE {
                self.full.push(std::mem::take(&mut self.last));
                if self.full.len() == Moved::MAX / Moved::PIECE {
                    self.full.drain(..Moved::MAX / Moved::PIECE / 2);
                    self.start += Moved::MAX as u64 / 2;
                }
            }
            Arc::make_mut(&mut self.last).push(e);
        }
    }
    fn len(&self) -> u64 {
        self.start + (self.full.len() * Moved::PIECE + self.last.len()) as u64
    }
    fn since(&self, at: u64) -> Option<impl Iterator<Item = (Ino, u64)> + '_> {
        let at = at.checked_sub(self.start).filter(|_| at <= self.len())? as usize;
        let pieces = self.full.iter().skip(at / Moved::PIECE).chain([&self.last]);
        // Beyond the full ones there is only the last.
        let skip = at - (at / Moved::PIECE).min(self.full.len()) * Moved::PIECE;
        Some(pieces.flat_map(|p| p.iter().copied()).skip(skip))
    }
}
impl Fs {
    fn note_moved(&mut self, ino: Ino, page: u64) {
        // Only the native engine maps pages elsewhere and has to follow them one by one.
        if cfg!(feature = "native") {
            self.moved.note([(ino, page)]);
        }
    }
    /// Pages replaced or removed since position `at`, as runs of pages of a file: see `moved_pages`.
    /// `None` if that is no longer known: any page of any file.
    pub fn moved_since(&self, at: u64) -> Option<impl Iterator<Item = (Ino, u64)> + '_> {
        self.moved.since(at)
    }
    pub fn moved_len(&self) -> u64 {
        self.moved.len()
    }
    /// Which list of moves it has, and how often it was copied. Another list: what is remembered of pages of files is good for nothing, but see
    /// `knows`. More copies: no right to write to such a page is left.
    #[inline]
    pub fn log(&self) -> (u64, u64) {
        (self.moved.line.id, self.moved.line.copies.load(Relaxed))
    }
    /// Does our list hold all that the list `id` held up to position `at`?
    pub fn knows(&self, id: u64, at: u64) -> bool {
        id == self.moved.line.id || self.moved.line.from.iter().any(|f| id != 0 && f.0 == id && at <= f.1)
    }
    /// Just "/" (ino 1, mode 0755, root).
    pub fn new() -> Fs {
        let mut fs = Fs {
            base: None,
            delta: Radix::default(),
            refs: Radix::default(),
            children: Radix::default(),
            next: 0,
            now: 0,
            limits: Limits::default(),
            usage: Usage::default(),
            memory: u64::MAX,
            epoch: 0,
            moved: Moved::default(),
            unread: Lost::default(),
        };
        let root = fs.alloc(false, Kind::Dir, 0o755, (0, 0), 0, Body::Dir(Dir::default()));
        debug_assert_eq!(root, Ok(ROOT));
        if let Some(r) = fs.inode_mut(ROOT) {
            r.stat.nlink = 2;
            r.parent = ROOT;
        }
        fs
    }

    fn inode(&self, ino: Ino) -> Option<&Inode> {
        match self.delta.get(ino) {
            Some(Slot::Live(i)) => Some(i),
            Some(Slot::Gone) => None,
            None => self.base.as_ref()?.get(ino),
        }
    }
    fn node(&self, ino: Ino) -> Result<&Inode, Errno> {
        self.inode(ino).ok_or(Errno::ENOENT)
    }
    fn inode_mut(&mut self, ino: Ino) -> Option<&mut Inode> {
        Fs::writable(&self.base, &mut self.delta, ino)
    }
    /// `inode_mut` that leaves the other fields free to use.
    fn writable<'a>(base: &Option<Arc<Base>>, delta: &'a mut Radix<Slot>, ino: Ino) -> Option<&'a mut Inode> {
        let copy = || Some(Slot::Live(Arc::new(base.as_ref()?.get(ino)?.clone())));
        match delta.get_mut_or(ino, copy)? {
            Slot::Live(i) => Some(Arc::make_mut(i)),
            Slot::Gone => None,
        }
    }
    /// Contents of the files that no copy of this file system has too. The maps may still share pages with others.
    pub fn own_files(&self) -> Vec<&PageMap> {
        let mut v = vec![];
        self.delta.for_each_own(&mut |s| {
            if let Slot::Live(i) = s {
                v.extend(i.file().filter(|_| Arc::strong_count(i) == 1));
            }
        });
        v
    }
    pub fn all_inodes(&self) -> Vec<Ino> {
        self.inodes().into_iter().map(|i| i.stat.ino).collect()
    }
    /// All live inodes in ascending order.
    fn inodes(&self) -> Vec<&Inode> {
        let mut changed = Vec::new();
        self.delta.for_each(&mut |k, s| changed.push((k, s)));
        let base = self.base.as_ref().map_or(&[][..], |b| &b.inodes);
        let mut out = Vec::with_capacity(base.len() + changed.len());
        let mut b = base.iter().peekable();
        for (k, s) in changed {
            while let Some(i) = b.next_if(|i| i.stat.ino < k) {
                out.push(i);
            }
            b.next_if(|i| i.stat.ino == k);
            if let Slot::Live(i) = s {
                out.push(i);
            }
        }
        out.extend(b);
        out
    }

    fn alloc(&mut self, memory: bool, kind: Kind, mode: u32, (uid, gid): (u32, u32), rdev: u64, body: Body) -> Result<Ino, Errno> {
        let ino = self.next + !memory as u64;
        let (size, pages) = match &body {
            Body::Link(t) => (t.len() as u64, (t.len() >= LONG_LINK) as u64),
            Body::Dir(_) => (PAGE, 0),
            _ => (0, 0),
        };
        if self.usage.inodes >= self.limits.inodes || ino >= i64::MAX as u64 || self.room(ino) < pages {
            return Err(Errno::ENOSPC);
        }
        self.next += 2;
        self.usage.inodes += 1;
        self.charge(ino, pages, 0);
        let t = self.now;
        let stat = Stat { ino, kind, mode, nlink: 1, uid, gid, rdev, size, pages, atime: t, mtime: t, ctime: t };
        self.delta.insert(ino, Slot::Live(Arc::new(Inode { stat, parent: 0, key: 0, held: weight(&body), body })));
        Ok(ino)
    }
    /// Release the inode if neither a name, a reference nor a live inode that names it as parent keeps it.
    /// Freeing one can leave its parent free too, and that up the tree: iteratively, for a deep tree.
    fn reap(&mut self, ino: Ino) {
        let (mut work, mut next) = (Vec::new(), Some(ino));
        while let Some(x) = next.take().or_else(|| work.pop()) {
            let Some(i) = self.inode(x) else { continue };
            if i.stat.nlink > 0 || self.refs.get(x).is_some_and(|&n| n > 0) || self.children.get(x).is_some_and(|&n| n > 0) {
                continue;
            }
            let (pages, parent) = (i.stat.pages, i.parent);
            self.charge(x, 0, pages);
            self.usage.inodes = self.usage.inodes.saturating_sub(1);
            self.refs.remove(x);
            if self.base.as_ref().is_some_and(|b| b.get(x).is_some()) {
                self.delta.insert(x, Slot::Gone);
            } else {
                self.delta.remove(x);
            }
            if self.unpin_parent(x, parent) {
                work.push(parent);
            }
        }
    }
    /// One more live inode names `parent` as its own. An inode that is its own parent pins nothing: see `linkable`.
    fn pin_parent(&mut self, child: Ino, parent: Ino) {
        if parent != 0 && parent != child {
            if let Some(n) = self.children.get_mut_or(parent, || Some(0)) {
                *n = n.saturating_add(1);
            }
        }
    }
    /// `child` names `new` as its parent from now on, no longer `old`, which goes if nothing else keeps it.
    fn repin_parent(&mut self, child: Ino, old: Ino, new: Ino) {
        if old == new {
            return;
        }
        self.pin_parent(child, new);
        if self.unpin_parent(child, old) {
            self.reap(old);
        }
    }
    /// One fewer live inode names `parent`; true when none does any more, so it may be free too.
    fn unpin_parent(&mut self, child: Ino, parent: Ino) -> bool {
        if parent == 0 || parent == child {
            return false;
        }
        let Some(n) = self.children.get_mut(parent) else { return false };
        *n = n.saturating_sub(1);
        if *n > 0 {
            return false;
        }
        self.children.remove(parent);
        true
    }
    /// Count afresh which live inodes name each one as parent, from their parent fields: after a whole stored machine is
    /// read back. A delta read back on its base moves the base's counts by what changed instead.
    pub(crate) fn rebuild_children(&mut self) {
        let parents: Vec<(Ino, Ino)> = self.inodes().iter().map(|i| (i.stat.ino, i.parent)).collect();
        self.children = Radix::default();
        for (ino, parent) in parents {
            self.pin_parent(ino, parent);
        }
    }
    /// Pages that a file like this may still get.
    pub fn room(&self, ino: Ino) -> u64 {
        let (used, most) = if in_memory(ino) { (self.usage.memory, self.memory) } else { (self.usage.bytes, self.limits.bytes) };
        most.saturating_sub(used) / PAGE
    }
    fn charge(&mut self, ino: Ino, more: u64, less: u64) {
        let u = if in_memory(ino) { &mut self.usage.memory } else { &mut self.usage.bytes };
        *u = u.saturating_add(more.saturating_mul(PAGE)).saturating_sub(less.saturating_mul(PAGE));
    }
    /// Bytes that files in memory may have from now on. They may have more already.
    pub fn set_memory(&mut self, bytes: u64) {
        self.memory = bytes;
    }

    // ---- metadata ----

    pub fn stat(&self, ino: Ino) -> Result<&Stat, Errno> {
        Ok(&self.node(ino)?.stat)
    }
    pub fn readlink(&self, ino: Ino) -> Result<&[u8], Errno> {
        match &self.node(ino)?.body {
            Body::Link(t) => Ok(t),
            _ => Err(Errno::EINVAL),
        }
    }
    /// `mask` of `R_OK`/`W_OK`/`X_OK`.
    pub fn access(&self, ino: Ino, mask: u32, cred: &Cred) -> Result<(), Errno> {
        perm(self.node(ino)?, mask, cred)
    }
    pub fn chmod(&mut self, ino: Ino, mode: u32, cred: &Cred) -> Result<(), Errno> {
        let s = self.stat(ino)?;
        if s.kind == Kind::Symlink {
            return Err(Errno::ENOTSUP);
        }
        if !cred.owns(s) {
            return Err(Errno::EPERM);
        }
        let mut mode = mode & 0o7777;
        if !cred.has_over(cap::FSETID, s) && !cred.in_group(s.gid) {
            mode &= !0o2000;
        }
        self.touch(ino, |s| s.mode = mode)
    }
    pub fn chown(&mut self, ino: Ino, uid: Option<u32>, gid: Option<u32>, cred: &Cred) -> Result<(), Errno> {
        let s = self.stat(ino)?;
        let owner = cred.uid == s.uid;
        let any = cred.has_over(cap::CHOWN, s);
        let uid_ok = any || uid.is_none_or(|u| owner && u == s.uid);
        let gid_ok = any || gid.is_none_or(|g| owner && (g == s.gid || cred.in_group(g)));
        let mode = if s.kind == Kind::Dir { s.mode } else { without_suid(s, cred) };
        // Dropping setuid counts as a chmod even if no id changes.
        if !(uid_ok && gid_ok && (cred.owns(s) || mode == s.mode)) {
            return Err(Errno::EPERM);
        }
        self.touch(ino, |s| {
            s.uid = uid.unwrap_or(s.uid);
            s.gid = gid.unwrap_or(s.gid);
            s.mode = mode;
        })
    }
    /// Clear setuid/setgid as Linux does when a process without CAP_FSETID writes to a file.
    pub fn drop_suid(&mut self, ino: Ino, cred: &Cred) {
        if let Ok(s) = self.stat(ino) {
            let mode = without_suid(s, cred);
            if !cred.has_over(cap::FSETID, s) && s.kind == Kind::File && mode != s.mode {
                let _ = self.touch(ino, |s| s.mode = mode);
            }
        }
    }
    pub fn utimens(&mut self, ino: Ino, atime: SetTime, mtime: SetTime, cred: &Cred) -> Result<(), Errno> {
        let i = self.node(ino)?;
        if (atime, mtime) == (SetTime::Omit, SetTime::Omit) {
            return Ok(());
        }
        if !cred.owns(&i.stat) {
            if (atime, mtime) != (SetTime::Now, SetTime::Now) {
                return Err(Errno::EPERM);
            }
            perm(i, W_OK, cred)?;
        }
        let now = self.now;
        let pick = |t: SetTime, old: i64| match t {
            SetTime::Omit => old,
            SetTime::Now => now,
            SetTime::At(t) => t,
        };
        self.touch(ino, |s| (s.atime, s.mtime) = (pick(atime, s.atime), pick(mtime, s.mtime)))
    }
    /// Apply `f` and set ctime.
    fn touch(&mut self, ino: Ino, f: impl FnOnce(&mut Stat)) -> Result<(), Errno> {
        let now = self.now;
        let i = self.inode_mut(ino).ok_or(Errno::ENOENT)?;
        f(&mut i.stat);
        i.stat.ctime = now;
        Ok(())
    }
    /// Set atime to now, as a read does under relatime; ctime stays, as on Linux.
    pub fn touch_atime(&mut self, ino: Ino) -> Result<(), Errno> {
        let now = self.now;
        let i = self.inode_mut(ino).ok_or(Errno::ENOENT)?;
        i.stat.atime = now;
        Ok(())
    }

    // ---- data; permissions are checked at open, by the caller ----

    /// Whoever looked at a page of the machine that these files belong to tells here what became of it. If it could not be read, `is_unread` says
    /// so from now on, whatever is done with the error: the machine must not go on. A copy of it tries by itself.
    pub fn seen<T>(&self, r: Result<T, Unread>) -> Result<T, Errno> {
        r.map_err(|_| {
            self.unread.0.store(true, Relaxed);
            Errno::EIO
        })
    }
    pub fn is_unread(&self) -> bool {
        self.unread.0.load(Relaxed)
    }
    /// Bytes read; 0 at end of file and for anything but a regular file. `EIO`: see `seen`.
    pub fn read_at(&self, ino: Ino, off: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        // SAFETY: `buf` is a valid slice of `buf.len()` writable bytes.
        unsafe { self.read_raw(ino, off, buf.as_mut_ptr(), buf.len()) }
    }

    /// `read_at` to a raw destination. Each byte is written exactly once with `raw::copy` /
    /// `raw::clear`, so `dst` may be guest memory a sibling CPU touches concurrently without forming a
    /// `&mut [u8]` over it; the file's frames are the source, never read from `dst`.
    ///
    /// # Safety
    /// `dst` points to at least `len` writable bytes, disjoint from the file's own frames (a
    /// self-mapped file) -- callers that cannot guarantee that must stage through a buffer.
    pub unsafe fn read_raw(&self, ino: Ino, off: u64, dst: *mut u8, len: usize) -> Result<usize, Errno> {
        let Some((i, m)) = self.inode(ino).and_then(|i| Some((i, i.file()?))) else { return Ok(0) };
        let n = (len as u64).min(i.stat.size.saturating_sub(off)) as usize;
        let mut done = 0;
        while done < n {
            let at = off + done as u64;
            let o = (at % PAGE) as usize;
            let take = (n - done).min(PAGE_SIZE - o);
            let d = dst.add(done);
            match m.get(at / PAGE) {
                Some(f) => {
                    let s = self.seen(f.ready())?.add(o);
                    apart(s, d, take);
                    snowglob_flake::raw::copy(s, d, take)
                }
                None => snowglob_flake::raw::clear(d, take),
            }
            done += take;
        }
        Ok(n)
    }

    /// Writes past the end extend the file. A short count means the byte limit was reached.
    pub fn write_at(&mut self, ino: Ino, off: u64, data: &[u8]) -> Result<usize, Errno> {
        // SAFETY: `data` is a valid slice of `data.len()` readable bytes.
        unsafe { self.write_raw(ino, off, data.as_ptr(), data.len()) }
    }

    /// `write_at` from a raw source. Each source byte is read exactly once with `Frame::from_raw` (whole
    /// pages) or a single `raw::copy` (partial pages), so `src` may be guest memory a sibling CPU
    /// writes concurrently without forming a `&[u8]` over it; a race yields mixed bytes in the guest's own
    /// data, as on Linux, never a torn file or a second read.
    ///
    /// # Safety
    /// `src` points to at least `len` readable bytes, disjoint from the file's own frames (a
    /// self-mapped file) -- callers that cannot guarantee that must stage through a buffer and call
    /// `write_at`, so the single `raw::copy` is never overlapping.
    pub unsafe fn write_raw(&mut self, ino: Ino, off: u64, src: *const u8, len: usize) -> Result<usize, Errno> {
        let i = self.node(ino)?;
        if i.file().is_none() {
            return Err(i.not_file());
        }
        if len == 0 {
            return Ok(0);
        }
        if off >= MAX_SIZE {
            return Err(Errno::EFBIG);
        }
        let len = (MAX_SIZE - off).min(len as u64) as usize;
        let old = i.stat.size;
        let mut epoch = self.epoch;
        let mut moves = vec![];
        let mut room = self.room(ino);
        let now = self.now;
        let Some(i) = self.inode_mut(ino) else { return Err(Errno::ENOENT) };
        let Body::File(m) = &mut i.body else { return Err(Errno::EINVAL) };
        if off > old {
            match clear_tail(m, old) {
                Ok(moved) => epoch += moved as u64,
                Err(e) => return self.seen(Err(e)),
            }
            moves.push(old / PAGE);
        }
        let (mut done, mut added, mut unread) = (0, 0, None);
        while done < len {
            let at = off + done as u64;
            let (idx, o) = (at / PAGE, (at % PAGE) as usize);
            let take = (len - done).min(PAGE_SIZE - o);
            let sp = src.add(done);
            let mappable = idx * PAGE < old;
            let was = m.get(idx).map(|f| (f.index(), f.is_unique() && !f.seems_cold()));
            if was.is_none() {
                if room == 0 {
                    break;
                }
                room -= 1;
                added += 1;
            }
            // Filling a hole below the old end also counts: a reader may have the zero page mapped.
            let moved = if take == PAGE_SIZE && !was.is_some_and(|w| w.1) {
                m.insert(idx, Frame::from_raw(sp, take));
                was.is_some() || mappable
            } else {
                let p = match m.own_ptr(idx) {
                    Ok(p) => p,
                    Err(e) => {
                        unread = Some(e);
                        break;
                    }
                };
                apart(sp, p.add(o), take);
                // SAFETY: `take` bytes within one page; `sp` from the caller; non-overlapping per contract.
                snowglob_flake::raw::copy(sp, p.add(o), take);
                was.map_or(mappable, |w| m.get(idx).is_some_and(|f| f.index() != w.0))
            };
            epoch += moved as u64;
            if moved {
                moves.push(idx);
            }
            done += take;
        }
        if done > 0 {
            i.stat.size = old.max(off + done as u64);
            i.stat.pages += added;
            (i.stat.mtime, i.stat.ctime) = (now, now);
        }
        self.charge(ino, added, 0);
        self.epoch = epoch;
        moves.into_iter().for_each(|p| self.note_moved(ino, p));
        self.seen(unread.map_or(Ok(()), Err))?;
        if done > 0 {
            Ok(done)
        } else {
            Err(Errno::ENOSPC)
        }
    }

    pub fn truncate(&mut self, ino: Ino, size: u64) -> Result<(), Errno> {
        if size > MAX_SIZE {
            return Err(Errno::EFBIG);
        }
        let now = self.now;
        self.edit_pages(ino, |i, m| {
            let mut moved = Moves::default();
            if size == 0 {
                if i.pages > 0 {
                    moved.any();
                }
                *m = PageMap::new();
                i.pages = 0;
            } else if size <= i.size {
                // To the size it has too: pages past the end, reserved by `fallocate`, go, as on Linux.
                moved.edge(m, size, size.next_multiple_of(PAGE))?;
                drop_pages(i, m, size.div_ceil(PAGE)..MAX_PAGES, &mut moved);
            } else {
                moved.edge(m, i.size, i.size.next_multiple_of(PAGE))?;
            }
            // Past the end even a hole that was mapped, as zeroes, is wrong now: whoever maps the file looks again. A cut
            // says so also where it had no page to drop: the hole may be filled past the end, where nobody is told.
            if size < i.size || !moved.runs.is_empty() {
                moved.any();
            }
            i.size = size;
            (i.mtime, i.ctime) = (now, now);
            Ok(moved)
        })
    }

    /// Deallocate a byte range; it then reads as zeroes. The size does not change.
    pub fn punch_hole(&mut self, ino: Ino, off: u64, len: u64) -> Result<(), Errno> {
        let now = self.now;
        self.edit_pages(ino, |i, m| {
            let end = off.saturating_add(len).min(MAX_SIZE);
            let off = off.min(end);
            let (first, last) = (off.div_ceil(PAGE), end / PAGE);
            let mut moved = Moves::default();
            if off / PAGE == last {
                moved.edge(m, off, end)?;
            } else {
                moved.edge(m, off, first * PAGE)?;
                moved.edge(m, last * PAGE, end)?;
                drop_pages(i, m, first..last, &mut moved);
            }
            (i.mtime, i.ctime) = (now, now);
            Ok(moved)
        })
    }

    /// Reserve pages for a byte range, as `fallocate` does: pages that are not there are allocated
    /// as zeroes, so `st_blocks` counts them. The size does not change. `ENOSPC` before anything
    /// is allocated if the room does not suffice.
    pub fn reserve(&mut self, ino: Ino, off: u64, len: u64) -> Result<(), Errno> {
        let end = off.checked_add(len).filter(|&e| e <= MAX_SIZE).ok_or(Errno::EFBIG)?;
        let first = off / PAGE;
        let last = end.div_ceil(PAGE);
        // Of the pages in the range at most `there` exist: one that can't fit is refused before anyone looks at each page.
        let i = self.node(ino)?;
        let (size, there) = (i.stat.size, i.stat.pages);
        if last - first > self.room(ino).saturating_add(there) {
            return Err(Errno::ENOSPC);
        }
        let missing = (first..last).filter(|&idx| !self.has_page(ino, idx)).count() as u64;
        if missing > self.room(ino) {
            return Err(Errno::ENOSPC);
        }
        let now = self.now;
        let mut added = 0u64;
        // A hole below the end may be mapped, as the page of zeroes: whoever maps it has to look again, as in `write_raw`.
        let mut filled = vec![];
        let mut unread = None;
        let Some(i) = self.inode_mut(ino) else { return Err(Errno::ENOENT) };
        let Body::File(m) = &mut i.body else { return Err(Errno::EINVAL) };
        for idx in first..last {
            if m.get(idx).is_none() {
                match m.own_ptr(idx) {
                    Ok(_) => {
                        added += 1;
                        if idx * PAGE < size {
                            filled.push(idx);
                        }
                    }
                    Err(e) => {
                        unread = Some(e);
                        break;
                    }
                }
            }
        }
        if added > 0 {
            i.stat.pages += added;
            (i.stat.mtime, i.stat.ctime) = (now, now);
        }
        self.charge(ino, added, 0);
        self.epoch += filled.len() as u64;
        filled.into_iter().for_each(|p| self.note_moved(ino, p));
        self.seen(unread.map_or(Ok(()), Err))
    }
    /// Run `f`, which reports which pages moved or vanished, and settle the accounts. After an error any may have moved.
    fn edit_pages(&mut self, ino: Ino, f: impl FnOnce(&mut Stat, &mut PageMap) -> Result<Moves, Unread>) -> Result<(), Errno> {
        let i = self.node(ino)?;
        if i.file().is_none() {
            return Err(i.not_file());
        }
        let Some(i) = self.inode_mut(ino) else { return Err(Errno::ENOENT) };
        let Body::File(m) = &mut i.body else { return Err(Errno::EINVAL) };
        let was = i.stat.pages;
        let (moved, r) = match f(&mut i.stat, m) {
            Ok(m) => (m, Ok(())),
            Err(e) => (Moves { runs: vec![u64::MAX] }, Err(e)),
        };
        let freed = was - i.stat.pages;
        self.charge(ino, 0, freed);
        self.epoch += !moved.runs.is_empty() as u64;
        // Those pages alone: whoever maps the rest of the file keeps it. A hole punched into a few pages of a big shared mapping
        // took every page of it from every process that had it mapped, and each one asked for its pages again.
        // The control of `holes` (crystal's tests/abi.rs): PK_HOLEQUIET=1 leaves the last page of each run out, as if nobody had to hear of it.
        static QUIET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let quiet = *QUIET.get_or_init(|| snowglob_flake::switch("PK_HOLEQUIET").is_ok());
        let said = |e: u64| if quiet && e != u64::MAX { (e >= 1 << RUN_SHIFT).then(|| e - (1 << RUN_SHIFT)) } else { Some(e) };
        moved.runs.into_iter().filter_map(said).for_each(|e| self.note_moved(ino, e));
        self.seen(r)
    }

    /// Contents of a regular file. Bytes after the end of file in the last page may be non-zero if
    /// a mapping wrote them.
    /// Whoever has the map can copy it, so from here on no page of files counts as this machine's alone.
    pub fn pages(&self, ino: Ino) -> Option<&PageMap> {
        self.moved.line.copies.fetch_add(1, Relaxed);
        self.map_of(ino)
    }
    /// The same for the engine, which gives nobody a page. `scripts/surface.py` keeps it from Linux.
    #[doc(hidden)]
    pub fn map_of(&self, ino: Ino) -> Option<&PageMap> {
        self.inode(ino)?.file()
    }
    /// Is this page there, and not a hole?
    pub fn has_page(&self, ino: Ino, idx: u64) -> bool {
        self.map_of(ino).is_some_and(|m| m.get(idx).is_some())
    }
    /// How many pages of files no layer below has.
    pub fn own_frames(&self) -> usize {
        self.own_files().iter().map(|m| m.own_frames()).sum()
    }
    /// Would `page_mut` give the page that is there now, because no copy of this file system has it as well? The map of the file alone
    /// can't tell: a copy shares the whole file at first.
    #[cfg(feature = "native")]
    pub fn page_alone(&self, ino: Ino, idx: u64) -> bool {
        matches!(self.delta.alone(ino), Some(Slot::Live(i)) if Arc::strong_count(i) == 1 && i.file().is_some_and(|m| m.is_owned(idx)))
    }
    /// Raw access. Pages added this way are not charged against the limits: prefer
    /// [`Fs::page_mut`]. Any page may be another one afterwards, so all of them count as moved.
    pub fn pages_mut(&mut self, ino: Ino) -> Option<&mut PageMap> {
        self.map_of(ino)?;
        self.epoch += 1;
        self.note_moved(ino, u64::MAX);
        match &mut self.inode_mut(ino)?.body {
            Body::File(m) => Some(m),
            _ => None,
        }
    }
    /// Frames as consecutive pages from `first` on, for a file that has none there yet and is then `size` bytes long, or longer if it was.
    /// `ENOSPC` changes nothing.
    pub fn add_frames(&mut self, ino: Ino, first: u64, frames: Vec<Frame>, size: u64) -> Result<(), Errno> {
        let n = frames.len() as u64;
        if size > MAX_SIZE || first.saturating_add(n) > MAX_PAGES {
            return Err(Errno::EFBIG);
        }
        if n > self.room(ino) {
            return Err(Errno::ENOSPC);
        }
        if (first..first + n).any(|i| self.map_of(ino).is_none_or(|m| m.get(i).is_some())) {
            return Err(Errno::EINVAL);
        }
        let now = self.now;
        let i = self.inode_mut(ino).ok_or(Errno::ENOENT)?;
        let Body::File(m) = &mut i.body else { return Err(Errno::EINVAL) };
        frames.into_iter().zip(first..).for_each(|(f, i)| m.insert(i, f));
        i.stat.size = i.stat.size.max(size);
        i.stat.pages += n;
        (i.stat.mtime, i.stat.ctime) = (now, now);
        self.charge(ino, n, 0);
        self.epoch += 1;
        self.note_moved(ino, u64::MAX);
        Ok(())
    }
    /// Writable page for a `MAP_SHARED` write fault, allocated and charged if it was a hole.
    /// `ENXIO` beyond the end of file and `ENOSPC` at the limit; Linux raises SIGBUS for both.
    pub fn page_ptr(&mut self, ino: Ino, idx: u64) -> Result<*mut u8, Errno> {
        let i = self.node(ino)?;
        let was = match i.file() {
            None => return Err(i.not_file()),
            Some(_) if idx >= i.stat.size.div_ceil(PAGE) => return Err(Errno::ENXIO),
            Some(m) => m.get(idx).map(Frame::index),
        };
        if was.is_none() && self.room(ino) == 0 {
            return Err(Errno::ENOSPC);
        }
        let i = Fs::writable(&self.base, &mut self.delta, ino).ok_or(Errno::ENOENT)?;
        let Body::File(m) = &mut i.body else { return Err(Errno::EINVAL) };
        let page = match m.own_ptr(idx) {
            Ok(p) => p,
            Err(e) => return self.seen(Err(e)),
        };
        let now = m.get(idx).map(Frame::index);
        i.stat.mtime = self.now;
        if was.is_none() {
            i.stat.pages += 1;
            self.charge(ino, 1, 0);
        }
        if now != was {
            self.epoch += 1;
            self.note_moved(ino, idx);
        }
        Ok(page)
    }
    /// The same, for files that no guest has mapped.
    ///
    /// # Safety
    /// No guest or other thread may read or write the page while the returned slice is in use.
    pub unsafe fn page_mut(&mut self, ino: Ino, idx: u64) -> Result<&mut [u8; PAGE_SIZE], Errno> {
        // SAFETY: a live page of this file system alone, and `self` stays borrowed; the caller keeps other readers and writers away.
        self.page_ptr(ino, idx).map(|p| unsafe { &mut *p.cast() })
    }
    /// Nobody is interested in earlier moves any more.
    pub fn forget_moves(&mut self) {
        let line = std::mem::take(&mut self.moved.line);
        self.moved = Moved { line, start: self.moved_len(), ..Moved::default() };
    }
    /// Moves whenever an operation replaced or removed a page that might be mapped. If it moved
    /// across a call on a file that is mapped, drop TLB entries of that file. Not guest visible.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    // ---- lifetime ----

    /// Unlinked regular file with mode 0600 and no references. It lives until a `decref` leaves
    /// none. `memory`: not on disk.
    pub fn anon_inode(&mut self, memory: bool) -> Result<Ino, Errno> {
        let ino = self.alloc(memory, Kind::File, 0o600, (0, 0), 0, Body::File(PageMap::new()))?;
        if let Some(i) = self.inode_mut(ino) {
            i.stat.nlink = 0;
        }
        Ok(ino)
    }
    /// Forget the counts that are zero: about 150 bytes for each file or directory ever opened. For a machine that rests.
    pub fn tidy(&mut self) {
        let (mut zeros, mut live) = (0, Vec::new());
        self.refs.for_each(&mut |k, n| if *n > 0 { live.push((k, *n)) } else { zeros += 1 });
        if zeros > 64 {
            self.refs = Radix::default();
            live.into_iter().for_each(|(k, n)| _ = self.refs.insert(k, n));
        }
    }
    /// This file without a name may get one by `link` (`O_TMPFILE`). The mark is being its own parent; the name replaces it.
    pub fn linkable(&mut self, ino: Ino) {
        let old = self.inode(ino).map_or(0, |i| i.parent);
        if let Some(i) = self.inode_mut(ino) {
            i.parent = ino;
        }
        self.repin_parent(ino, old, ino);
    }
    /// Every open file, mapping, cwd and root directory should hold a reference.
    /// An empty directory with no name anywhere, the root of a tree of its own. It has one reference, and ".." leads to itself.
    pub fn new_root(&mut self, mode: u32, uid: u32, gid: u32) -> Result<Ino, Errno> {
        let ino = self.alloc(true, Kind::Dir, mode & 0o7777, (uid, gid), 0, Body::Dir(Dir::default()))?;
        if let Some(i) = self.inode_mut(ino) {
            i.stat.nlink = 2;
            i.parent = ino;
        }
        self.incref(ino);
        Ok(ino)
    }
    /// Remove a tree that `new_root` began. What is still open stays until it is closed.
    pub fn drop_root(&mut self, root: Ino) {
        let mut dirs = vec![root];
        while let Some(&d) = dirs.last() {
            let next = self.readdir(d, 2).ok().and_then(|mut r| r.next().map(|e| (e.name.to_vec(), e.ino, e.kind)));
            match next {
                Some((_, ino, Kind::Dir)) if self.readdir(ino, 2).is_ok_and(|mut r| r.next().is_some()) => dirs.push(ino),
                Some((name, ino, _)) => self.forget_name(d, &name, ino),
                None => drop(dirs.pop()),
            }
        }
        self.forget_root(root);
        self.decref(root);
    }
    pub fn incref(&mut self, ino: Ino) {
        if let Some(n) = self.refs.get_mut(ino) {
            *n = n.saturating_add(1);
        } else if self.inode(ino).is_some() {
            self.refs.insert(ino, 1);
        }
    }
    /// How often `incref` holds it.
    pub fn holds(&self, ino: Ino) -> u32 {
        self.refs.get(ino).copied().unwrap_or(0)
    }
    pub fn decref(&mut self, ino: Ino) {
        match self.refs.get_mut(ino) {
            Some(n) if *n > 1 => *n -= 1,
            Some(n) => {
                *n = 0;
                self.reap(ino);
            }
            None => self.reap(ino),
        }
    }
    /// Time used for all timestamps from here on.
    pub fn set_time(&mut self, ns: i64) {
        self.now = ns;
    }
    pub fn set_limits(&mut self, l: Limits) {
        self.limits = l;
    }
    pub fn limits(&self) -> Limits {
        self.limits
    }
    pub fn usage(&self) -> Usage {
        self.usage
    }

    // ---- values ----

    /// Inodes that differ from the shared base layer. The cost follows their number.
    pub fn changed(&self) -> usize {
        let mut n = 0;
        self.delta.for_each(&mut |_, _| n += 1);
        n
    }
    /// Seal as a template: fold everything into the shared base layer, store identical pages once
    /// and turn zero pages into holes. Clone the result to boot from it.
    /// The caller must have declared the machine at rest; otherwise `may_copy` refuses the read.
    pub fn freeze(&mut self) {
        self.freeze_except(&Default::default());
    }
    /// `freeze`, but the pages of the files in `keep` stay the frames they are, zero pages too. Database pages are in shared memory and
    /// in a file: merging them would scatter memory that was just laid out.
    /// The caller must have declared the machine at rest; otherwise `may_copy` refuses the read.
    pub fn freeze_except(&mut self, keep: &std::collections::BTreeSet<Ino>) {
        snowglob_flake::may_copy();
        let first = self.base.is_none();
        let mut seen: HashMap<u64, Frame> = HashMap::new();
        let mut freed = vec![];
        let mut gone = vec![];
        let mut inodes: Vec<Inode> = Vec::new();
        for i in self.inodes() {
            let mut i = i.clone();
            // Files still in the base were deduplicated when it was made, and nothing in them has changed since: they go into the new base
            // as they are. Walking their pages only to feed the table read every page of the image on each fork point that is sealed whole:
            // a fork took 180 ms instead of 12 with a Debian image of 1 GB (p50, issue #174, scripts/fork-cost.py). A page written since that
            // equals one of theirs stays a frame of its own.
            let fresh = self.delta.get(i.stat.ino).is_some();
            if !fresh {
                inodes.push(i);
                continue;
            }
            let merge = !keep.contains(&i.stat.ino);
            if let Body::File(m) = &mut i.body {
                let mut edits = Vec::new();
                m.for_each(0..MAX_PAGES, |idx, f| {
                    // Files that are folded now have to be read: whether a page is a hole counts in `Fs::tag`, and must be the same after
                    // every start. Not those of an image that is being made: this happens once, and what comes of it is stored. A large one
                    // would not fit.
                    if first && f.seems_cold() {
                        return;
                    }
                    // SAFETY: `may_copy` above refuses a machine whose guests may write these pages.
                    let h = unsafe { codec::hash(f.bytes()) };
                    if merge && h == codec::ZERO_PAGE && unsafe { f.bytes() } == &[0; PAGE_SIZE] {
                        edits.push((idx, None));
                        return;
                    }
                    if !merge {
                        return;
                    }
                    match seen.entry(h) {
                        MapEntry::Vacant(e) => {
                            e.insert(f.clone());
                        }
                        MapEntry::Occupied(e) => {
                            if e.get().index() != f.index() && unsafe { e.get().bytes() } == unsafe { f.bytes() } {
                                edits.push((idx, Some(e.get().clone())));
                            }
                        }
                    }
                });
                if !edits.is_empty() {
                    gone.push((i.stat.ino, u64::MAX));
                }
                for (idx, f) in edits {
                    match f {
                        Some(f) => m.insert(idx, f),
                        None => {
                            m.remove(idx);
                            i.stat.pages = i.stat.pages.saturating_sub(1);
                            freed.push(i.stat.ino);
                        }
                    }
                }
                *m = m.freeze();
            }
            inodes.push(i);
        }
        freed.into_iter().for_each(|ino| self.charge(ino, 0, 1));
        self.base = Some(Arc::new(Base::new(inodes)));
        self.delta = Radix::default();
        self.epoch += 1;
        if cfg!(feature = "native") {
            self.moved.note(gone);
        }
    }

    /// Inodes that differ from the older snapshot `old`, ascending. The cost follows the amount of
    /// change if both come from the same template.
    pub fn changes_since(&self, old: &Fs) -> Vec<(Ino, Change)> {
        let inos = if self.same_base(old) {
            self.delta.diff(&old.delta)
        } else {
            let mut v: Vec<Ino> = self.inodes().iter().chain(&old.inodes()).map(|i| i.stat.ino).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut out = Vec::new();
        for ino in inos {
            match (self.inode(ino), old.inode(ino)) {
                (None, None) => {}
                (Some(_), None) => out.push((ino, Change::Created)),
                (None, Some(_)) => out.push((ino, Change::Removed)),
                (Some(a), Some(b)) => {
                    let mut pages = Vec::new();
                    let same_body = match (&a.body, &b.body) {
                        _ if std::ptr::eq(a, b) => continue,
                        (Body::File(x), Body::File(y)) => {
                            pages = x.diff(y).unwrap_or_else(|| {
                                let mut all = Vec::new();
                                x.for_each(0..MAX_PAGES, |i, _| all.push(i));
                                y.for_each(0..MAX_PAGES, |i, _| all.push(i));
                                all.sort_unstable();
                                all.dedup();
                                all
                            });
                            pages.is_empty()
                        }
                        (Body::Dir(x), Body::Dir(y)) => x.same(y),
                        _ => true,
                    };
                    if !same_body || a.stat != b.stat || (a.parent, a.key) != (b.parent, b.key) {
                        out.push((ino, Change::Modified { pages }));
                    }
                }
            }
        }
        out
    }
    /// Every inode that differs from `old`, an earlier state of the same lineage, with the pages that differ.
    /// `None`: another lineage.
    pub fn changed_since(&self, old: &Fs) -> Option<Vec<(Ino, Vec<u64>)>> {
        if !self.same_base(old) {
            return None;
        }
        let mut out = vec![];
        for ino in self.delta.diff(&old.delta) {
            let (new, was) = (self.inode(ino), old.inode(ino));
            if new.map(std::ptr::from_ref) == was.map(std::ptr::from_ref) {
                continue;
            }
            let none = PageMap::new();
            let (n, w) = (new.and_then(Inode::file).unwrap_or(&none), was.and_then(Inode::file).unwrap_or(&none));
            out.push((ino, n.diff(w).unwrap_or_else(|| all_of(n, w))));
        }
        Some(out)
    }
    fn same_base(&self, o: &Fs) -> bool {
        match (&self.base, &o.base) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

fn perm(i: &Inode, mask: u32, cred: &Cred) -> Result<(), Errno> {
    let m = i.stat.mode;
    let bits = if cred.uid == i.stat.uid {
        m >> 6
    } else if cred.in_group(i.stat.gid) {
        m >> 3
    } else {
        m
    };
    let dir = i.stat.kind == Kind::Dir;
    let ok = mask & 7 & !bits == 0
        || (cred.has_over(cap::DAC_OVERRIDE, &i.stat) && (mask & X_OK == 0 || dir || m & 0o111 != 0))
        || (cred.has_over(cap::DAC_READ_SEARCH, &i.stat) && if dir { mask & W_OK == 0 } else { mask & 7 == R_OK });
    if ok {
        Ok(())
    } else {
        Err(Errno::EACCES)
    }
}
fn without_suid(s: &Stat, cred: &Cred) -> u32 {
    let sgid = s.mode & 0o10 != 0 || (!cred.has_over(cap::FSETID, s) && !cred.in_group(s.gid));
    s.mode & !0o4000 & !(if sgid { 0o2000 } else { 0 })
}
/// Differences of two maps that share nothing.
pub fn all_of(new: &PageMap, old: &PageMap) -> Vec<u64> {
    let mut v = std::collections::BTreeSet::new();
    old.for_each(0..MAX_PAGES, |i, _| _ = v.insert(i));
    new.for_each(0..MAX_PAGES, |i, f| {
        if old.get(i).map(Frame::index) == Some(f.index()) {
            v.remove(&i);
        } else {
            v.insert(i);
        }
    });
    v.into_iter().collect()
}
/// A copy of `n` bytes between a file's page and `other` stops if they overlap: the caller of `read_raw` or `write_raw` let a
/// page of the file itself through, where it should have staged the bytes in a buffer. A test of the caller in crystal
/// (`with_the_buffer_left_out_a_copy_onto_the_files_own_page_is_noticed`, control `PK_ALIASDIRECT`) and
/// `a_read_into_the_files_own_page_stops` and `a_write_from_the_files_own_page_stops` here make sure it does.
#[inline(always)]
fn apart(page: *const u8, other: *const u8, n: usize) {
    if (page as usize).abs_diff(other as usize) < n {
        overlap(n)
    }
}
#[cold]
#[inline(never)]
fn overlap(n: usize) -> ! {
    panic!("a copy of {n} bytes overlaps the page of the file it is copied with")
}
/// Zero `[from, to)`, which lies within one page. True if that page moved.
fn clear(m: &mut PageMap, from: u64, to: u64) -> Result<bool, Unread> {
    let (idx, a) = (from / PAGE, (from % PAGE) as usize);
    let n = to.saturating_sub(from) as usize;
    // Past the page lies a page of somebody else. Checked, not believed: `a_piece_across_a_page_is_not_cleared`, and the random
    // sequences of tests/props.rs run into it with every cut and hole.
    assert!(a + n <= PAGE_SIZE, "clear: {n} bytes from {a} leave the page");
    let Some(f) = m.get(idx) else { return Ok(false) };
    let mut b = [0u8; PAGE_SIZE];
    // The file may be mapped. SAFETY: within one page.
    unsafe { snowglob_flake::raw::copy(f.ready()?.add(a), b.as_mut_ptr(), n) };
    if b[..n].iter().all(|&b| b == 0) {
        return Ok(false);
    }
    let was = f.index();
    let p = m.own_ptr(idx)?;
    // SAFETY: as above, and the page belongs to this map alone.
    unsafe { snowglob_flake::raw::clear(p.add(a), n) };
    Ok(m.get(idx).is_some_and(|f| f.index() != was))
}
/// Zero the rest of the page after the end of file, so that growing the file exposes zeroes.
fn clear_tail(m: &mut PageMap, size: u64) -> Result<bool, Unread> {
    if size.is_multiple_of(PAGE) {
        return Ok(false);
    }
    clear(m, size, size.next_multiple_of(PAGE))
}
fn drop_pages(i: &mut Stat, m: &mut PageMap, r: std::ops::Range<u64>, moved: &mut Moves) {
    let mut n = 0;
    if i.pages > 0 {
        m.for_each(r.clone(), |p, _| {
            n += 1;
            moved.page(p);
        });
    }
    if n > 0 {
        m.remove_range(r);
        i.pages = i.pages.saturating_sub(n);
    }
}
/// The pages of a file that a change moved or took away, for `Fs::note_moved`: runs, see `moved_pages`. Past `Moves::MAX` runs, any
/// page of the file.
#[derive(Default)]
struct Moves {
    runs: Vec<u64>,
}
impl Moves {
    /// A small part of what the list of moves keeps (`Moved::MAX`): one change doesn't push the others out of it.
    const MAX: usize = 64;
    fn page(&mut self, p: u64) {
        let n = self.runs.len();
        match self.runs.last_mut() {
            Some(&mut u64::MAX) => {}
            // The next page of the last run.
            Some(e) if moved_pages(*e).is_some_and(|r| r.end == p && r.end - r.start < RUN_MAX) => *e += 1 << RUN_SHIFT,
            _ if n < Moves::MAX => self.runs.push(p),
            _ => self.any(),
        }
    }
    fn any(&mut self) {
        self.runs = vec![u64::MAX];
    }
    /// Zero bytes `[from, to)` within one page, which then moved if it was copied for it.
    fn edge(&mut self, m: &mut PageMap, from: u64, to: u64) -> Result<(), Unread> {
        if clear(m, from, to)? {
            self.page(from / PAGE);
        }
        Ok(())
    }
}
/// Where the length of a run begins in an entry of `Fs::moved_since`; below it, its first page.
const RUN_SHIFT: u32 = MAX_PAGES.trailing_zeros();
/// The longest run in one entry, well short of what would make `u64::MAX`.
const RUN_MAX: u64 = 1 << (63 - RUN_SHIFT);
/// The pages that an entry of `Fs::moved_since` names, or `None`: any page of the file. A page number alone is a run of one.
pub fn moved_pages(e: u64) -> Option<std::ops::Range<u64>> {
    (e != u64::MAX).then(|| {
        let first = e & (MAX_PAGES - 1);
        first..first + (e >> RUN_SHIFT) + 1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of two pages, 1 to 8192, and where its first page lies.
    fn two_pages() -> (Fs, Ino, *mut u8) {
        let mut fs = Fs::new();
        let f = fs.create(ROOT, b"f", 0o644, &Cred::root()).unwrap();
        let data: Vec<u8> = (0..2 * PAGE_SIZE).map(|i| (i % 251) as u8).collect();
        assert_eq!(fs.write_at(f, 0, &data), Ok(data.len()));
        let p = fs.page_ptr(f, 0).unwrap();
        (fs, f, p)
    }
    /// The bytes of the file's first page read into that page itself, one byte further on: the copy would read what it has just
    /// written. Without the check in `read_raw` it goes through, and the file is changed by a read.
    #[test]
    #[should_panic(expected = "overlaps the page of the file")]
    fn a_read_into_the_files_own_page_stops() {
        let (fs, f, p) = two_pages();
        // SAFETY: 100 bytes of the file's own page, which is live while `fs` is; the call is to stop before it writes.
        let _ = unsafe { fs.read_raw(f, 0, p.add(1), 100) };
    }
    /// The other way: bytes of the first page written to the file from that page, one byte further on.
    #[test]
    #[should_panic(expected = "overlaps the page of the file")]
    fn a_write_from_the_files_own_page_stops() {
        let (mut fs, f, p) = two_pages();
        // SAFETY: as above.
        let _ = unsafe { fs.write_raw(f, 1, p, 100) };
    }
    /// Beside the pages that overlap, the check lets the others through: a page of the file read into its other page, and written
    /// back from there, are copies between two pages.
    #[test]
    fn another_page_of_the_same_file_is_no_overlap() {
        let (mut fs, f, p) = two_pages();
        let q = fs.page_ptr(f, 1).unwrap();
        assert_ne!(p, q);
        // SAFETY: the file's pages, live while `fs` is; each copy is between two different pages.
        assert_eq!(unsafe { fs.read_raw(f, 0, q, PAGE_SIZE) }, Ok(PAGE_SIZE));
        assert_eq!(unsafe { fs.write_raw(f, 0, q.add(1), 100) }, Ok(100));
        let mut b = [0u8; 101];
        assert_eq!(fs.read_at(f, 0, &mut b), Ok(101));
        let want: Vec<u8> = (1..101).chain([100]).map(|i| (i % 251) as u8).collect();
        assert_eq!(b[..], want[..]);
    }
    /// `clear` of a piece that leaves its page stops before it reads or writes the page behind.
    #[test]
    #[should_panic(expected = "leave the page")]
    fn a_piece_across_a_page_is_not_cleared() {
        let mut m = PageMap::new();
        m.own_ptr(0).unwrap();
        let _ = clear(&mut m, 4000, 4200);
    }

    #[test]
    fn moves_are_known_for_a_while_and_never_pile_up() {
        let mut m = Moved::default();
        let mut near = 0;
        for i in 0..5 * Moved::MAX as u64 {
            m.note([(7, i)]);
            assert_eq!(m.len(), i + 1);
            if i % 100 == 99 {
                assert_eq!(m.since(near).map(|x| x.collect::<Vec<_>>()), Some((near..=i).map(|p| (7, p)).collect()));
                near = i + 1;
            }
        }
        assert!(m.full.len() * Moved::PIECE <= Moved::MAX, "{}", m.full.len());
        assert!(m.since(0).is_none(), "what was dropped must not look like nothing happened");
        assert_eq!(m.since(m.len()).map(|x| x.count()), Some(0));
        assert!(m.since(m.len() + 1).is_none());
    }
    /// From every position, around the ends of the pieces above all.
    #[test]
    fn moves_since_any_position() {
        let mut m = Moved::default();
        for i in 0..3 * Moved::PIECE as u64 {
            m.note([(7, i)]);
            for at in 0..=i + 1 {
                assert!(m.since(at).unwrap().eq((at..=i).map(|p| (7, p))), "{at} of {i}");
            }
        }
    }
    /// Each earlier state of a session is a copy.
    #[test]
    fn copies_share_the_list_of_moves() {
        let mut m = Moved::default();
        let mut kept = vec![];
        for i in 0..4 * Moved::MAX as u64 {
            m.note([(7, i)]);
            if i % 100 == 0 {
                kept.push(unsafe { snowglob_flake::at_rest(|| m.clone()) });
                kept.drain(..kept.len().saturating_sub(64));
            }
        }
        let own: std::collections::HashSet<_> =
            kept.iter().flat_map(|k| k.full.iter().chain([&k.last]).map(|p| (Arc::as_ptr(p), p.capacity()))).collect();
        let bytes = own.iter().map(|p| p.1 * 16).sum::<usize>() + kept.iter().map(|k| k.full.capacity() * 8).sum::<usize>();
        assert!(bytes < 1 << 20, "{bytes} bytes for 64 states");
    }
    /// A hole in a few pages of a big file moves those pages alone, as runs; around it and in it the file still reads. As "any page", it took
    /// a shared mapping of the whole file from every process, which asked for each page again: a slab that gives cells back by MADV_REMOVE
    /// ran 88 times slower than on Linux.
    #[test]
    fn a_hole_moves_only_its_pages() {
        let mut fs = Fs::new();
        let f = fs.create(ROOT, b"f", 0o600, &Cred::root()).unwrap();
        fs.write_at(f, 0, &vec![1; 2 << 20]).unwrap();
        let moved = |fs: &mut Fs, edit: &mut dyn FnMut(&mut Fs)| {
            let at = fs.moved_len();
            edit(fs);
            fs.moved_since(at).unwrap().map(|(i, e)| (i == f).then(|| moved_pages(e))).collect::<Vec<_>>()
        };
        let p = PAGE;
        assert_eq!(moved(&mut fs, &mut |fs| fs.punch_hole(f, 3 * p, 2 * p).unwrap()), [Some(Some(3..5))], "whole pages");
        assert_eq!(moved(&mut fs, &mut |fs| fs.punch_hole(f, 3 * p, 2 * p).unwrap()), [], "a hole again");
        // Within a page: zeroed where it is, and nobody needs to hear of it.
        assert_eq!(moved(&mut fs, &mut |fs| fs.punch_hole(f, 10 * p + 7, 9).unwrap()), [], "part of a page");
        let mut b = [7; 16];
        assert_eq!((fs.read_at(f, 10 * p, &mut b).unwrap(), b), (16, [1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        // Past the end even holes are gone.
        assert_eq!(moved(&mut fs, &mut |fs| fs.truncate(f, 500 * p).unwrap()), [Some(None)], "the end");
        assert_eq!(
            moved(&mut fs, &mut |fs| fs.punch_hole(f, 2 * p, 300 * p).unwrap()),
            [Some(Some(2..3)), Some(Some(5..302))],
            "around a hole"
        );
        // Too many to name, as before.
        let mut every_other = |fs: &mut Fs| (310..500).step_by(2).for_each(|i| fs.punch_hole(f, i * p, p).unwrap());
        assert_eq!(moved(&mut fs, &mut every_other).len(), 95);
        assert_eq!(moved(&mut fs, &mut |fs| fs.punch_hole(f, 300 * p, 200 * p).unwrap()), [Some(None)], "many runs");
        assert_eq!((fs.read_at(f, 0, &mut b).unwrap(), b), (16, [1; 16]));
        assert_eq!((fs.read_at(f, 3 * p, &mut b).unwrap(), b), (16, [0; 16]));
    }
    /// A deleted folder stays while a live inode names it as parent, as on Linux, where a dentry holds its
    /// parent: ".." out of a deleted directory stays open while a descriptor holds it, and closing the
    /// descriptor lets the whole chain of deleted folders go, however deep, without spending the stack.
    #[test]
    fn a_deleted_folder_stays_while_its_child_lives() {
        let mut fs = Fs::new();
        let c = Cred::root();
        let (mut dir, mut inos) = (ROOT, vec![ROOT]);
        for _ in 0..100_000 {
            dir = fs.mkdir(dir, b"d", 0o700, &c).unwrap();
            inos.push(dir);
        }
        let deep = dir;
        fs.incref(deep);
        for w in inos.windows(2).rev() {
            fs.rmdir(w[0], b"d", &c).unwrap();
        }
        let left = inos[1..].iter().filter(|&&i| fs.stat(i).is_ok()).count();
        assert_eq!(left, inos.len() - 1, "each deleted folder is held by the one below it");
        // ".." out of each reaches the one above, though all are deleted.
        let mut at = deep;
        for w in inos.windows(2).rev() {
            at = fs.lookup(at, b"..", &c).unwrap();
            assert_eq!(at, w[0]);
        }
        // Closing the descriptor lets the whole chain go at once, iteratively.
        fs.decref(deep);
        let left = inos[1..].iter().filter(|&&i| fs.stat(i).is_ok()).count();
        assert_eq!(left, 0, "the whole chain goes with the last reference");
        assert_eq!(fs.usage().inodes, 1, "only the root is left");
    }
    /// A file of two names keeps, as parent, the folder of its latest name. When that name and its folder are deleted
    /// and the file then moves on to another name, nothing holds the folder any more: it goes then, not never. Else each
    /// such move would keep one inode counted for good, until the limit refuses new files.
    #[test]
    fn a_folder_no_inode_names_any_more_goes() {
        let mut fs = Fs::new();
        let c = Cred::root();
        let a = fs.mkdir(ROOT, b"a", 0o700, &c).unwrap();
        let before = fs.usage().inodes;
        let f = fs.create(a, b"f", 0o600, &c).unwrap();
        let b = fs.mkdir(ROOT, b"b", 0o700, &c).unwrap();
        fs.link(f, b, b"g", &c).unwrap();
        fs.unlink(b, b"g", &c).unwrap();
        fs.rmdir(ROOT, b"b", &c).unwrap();
        fs.rename(a, b"f", a, b"h", 0, &c).unwrap();
        assert!(fs.stat(b).is_err(), "the deleted folder goes when no inode names it any more");
        fs.unlink(a, b"h", &c).unwrap();
        assert_eq!(fs.usage().inodes, before, "nothing is left counted");
    }
}
