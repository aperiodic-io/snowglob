//! Applies layer archives to a filesystem with OCI whiteout rules.
//!
//! All lookups go through [`Fs`], whose root is the image root, so neither `..` nor symlinks can
//! reach anything outside it.
use crate::error::{Error, Result};
use crate::tar::{self, Entry};
use snowglob_fs::{Cred, Errno, Fs, Ino, Kind, SetTime, ROOT};
use std::collections::{BTreeMap, HashSet};
use std::io::Read;
use std::sync::Arc;
use std::time::Instant;

use snowglob_flake::Frame;

const PAGE: usize = snowglob_flake::PAGE_SIZE;

/// Where contents go that are not to be in memory.
pub trait Spill: Send + Sync {
    /// Called before anything is fetched or unpacked: is there room for `fetch` bytes that are not in the cache yet, and for layers that
    /// have `compressed` bytes and will have more?
    fn begin(&self, fetch: u64, compressed: u64) -> std::result::Result<(), String>;
    /// Keep these whole pages, and return frames that read them when somebody looks.
    fn put(&self, pages: &[u8]) -> std::result::Result<Vec<Frame>, String>;
}

pub struct Unpacker {
    fs: Fs,
    /// Contents of files go here once the filesystem has more than so many bytes.
    spill: Option<(Arc<dyn Spill>, u64)>,
    cred: Cred,
    /// Directory times, restored last because adding entries changes them.
    dir_times: BTreeMap<Ino, i64>,
    /// Names created by the current layer: its whiteouts must not hide them.
    fresh: HashSet<(Ino, Vec<u8>)>,
    entries: u64,
    max_entries: u64,
    ignored_xattrs: usize,
    buf: Vec<u8>,
    /// Steps that may still be taken, see [`WORK`], and when to stop at the latest.
    work: u64,
    deadline: Option<Instant>,
}

/// Steps for each entry allowed. A step is a component of a path, those of the links on the way included, or something looked at
/// while a directory is emptied. Seven real images took 3 to 13 for an entry. A made one can have each entry look at all the
/// others, or go through 40 links with thousands of names each.
const WORK: u64 = 64;

/// Not after the deadline.
pub(crate) fn in_time(deadline: Option<Instant>) -> Result<()> {
    match deadline {
        Some(d) if Instant::now() >= d => Err(Error::Limit("the time for the pull is over".into())),
        _ => Ok(()),
    }
}

/// Where the contents of a file go, and what a failure there means: a full disk is not a limit of
/// the image, and the server has a message of its own for it.
fn spill_failed(why: String) -> Error {
    match why.contains("os error 28") {
        true => Error::Io(why),
        false => Error::Limit(why),
    }
}

fn show(p: &[u8]) -> String {
    crate::reference::clip(&String::from_utf8_lossy(p))
}

fn at<T>(path: &[u8], r: std::result::Result<T, Errno>) -> Result<T> {
    r.map_err(|e| match e {
        Errno::ENOSPC => Error::Limit(format!("unpacked image too large (at {})", show(path))),
        e => Error::Fs { path: show(path), errno: e.0 },
    })
}

/// Components of an archive path, `..` resolved lexically. Leaving the root is an error.
pub(crate) fn components(path: &[u8]) -> Result<Vec<&[u8]>> {
    let mut out: Vec<&[u8]> = Vec::new();
    for c in path.split(|&b| b == b'/') {
        match c {
            b"" | b"." => {}
            b".." => {
                out.pop().ok_or_else(|| Error::Layer(format!("path leaves the root: {}", show(path))))?;
            }
            c => out.push(c),
        }
    }
    Ok(out)
}

fn makedev(major: u32, minor: u32) -> u64 {
    let (a, b) = (major as u64, minor as u64);
    (a & 0xfff) << 8 | b & 0xff | (b & !0xff) << 12 | (a & !0xfff) << 32
}

impl Unpacker {
    /// Unpack on top of `fs`. Its limits, if any, bound the result.
    pub fn new(fs: Fs, max_entries: u64) -> Unpacker {
        Unpacker {
            fs,
            spill: None,
            cred: Cred::root(),
            dir_times: BTreeMap::from([(ROOT, 0)]),
            fresh: HashSet::new(),
            entries: 0,
            max_entries,
            ignored_xattrs: 0,
            buf: vec![0; 64 * PAGE],
            work: max_entries.saturating_mul(WORK).max(1 << 20),
            deadline: None,
        }
    }

    /// Give up at this time.
    pub fn until(mut self, deadline: Option<Instant>) -> Unpacker {
        self.deadline = deadline;
        self
    }

    /// `resolve`, following links, and pays for all it passes.
    fn walk(&mut self, from: Ino, path: &[u8]) -> Result<std::result::Result<Ino, Errno>> {
        let mut steps = 0;
        let r = self.fs.resolve_counted(from, path, true, &self.cred, &mut steps);
        self.step(steps as usize)?;
        Ok(r)
    }

    fn step(&mut self, n: usize) -> Result<()> {
        self.work = self.work.checked_sub(n as u64).ok_or_else(|| Error::Limit("too much work to unpack the image".into()))?;
        in_time(self.deadline)
    }

    /// From `from` bytes on, contents go to `s` and not to memory.
    pub fn spill(&mut self, s: Arc<dyn Spill>, from: u64) {
        self.spill = Some((s, from));
    }

    /// Apply one uncompressed layer. After an error the filesystem is incomplete.
    pub fn layer(&mut self, r: impl Read) -> Result<()> {
        self.fresh.clear();
        let mut tar = tar::Reader::new(r);
        while let Some(e) = tar.next_entry()? {
            self.entries += 1;
            if self.entries > self.max_entries {
                return Err(Error::Limit(format!("more than {} files", self.max_entries)));
            }
            // Bytes of names count too, however little is left of them: 64 for a step, as in links.
            let bytes = e.path.len() as u64 + std::mem::take(&mut tar.header_bytes);
            self.step((bytes / 64) as usize)?;
            self.entry(e, &mut tar)?;
        }
        Ok(())
    }

    /// The finished filesystem, and how many extended attributes were dropped on the way.
    pub fn finish(mut self) -> Result<(Fs, usize)> {
        for (&ino, &t) in &self.dir_times {
            if self.fs.stat(ino).is_ok() {
                at(b"", self.fs.utimens(ino, SetTime::At(t), SetTime::At(t), &self.cred))?;
            }
        }
        Ok((self.fs, self.ignored_xattrs))
    }

    fn entry(&mut self, e: Entry, tar: &mut tar::Reader<impl Read>) -> Result<()> {
        let parts = components(&e.path)?;
        self.step(1 + parts.len())?;
        let Some((&name, dirs)) = parts.split_last() else {
            // The root itself.
            if e.kind != tar::Kind::Dir {
                return Err(Error::Layer("root is not a directory".into()));
            }
            return self.meta(ROOT, &e);
        };
        if let Some(hidden) = name.strip_prefix(b".wh.") {
            return self.whiteout(dirs, hidden, &e);
        }
        self.ignored_xattrs += e.xattrs.len();
        let dir = self.parent(dirs, true, &e.path)?.expect("created");
        let old = match self.fs.lookup(dir, name, &self.cred) {
            Ok(i) => Some(i),
            Err(Errno::ENOENT) => None,
            Err(err) => return at(&e.path, Err(err)),
        };

        if e.kind == tar::Kind::Hardlink {
            let target = self.link_target(&e)?;
            if old != Some(target) {
                self.replace(dir, name, old, &e.path)?;
                at(&e.path, self.fs.link(target, dir, name, &self.cred))?;
            }
            self.fresh.insert((dir, name.to_vec()));
            return Ok(());
        }
        if e.kind == tar::Kind::Dir {
            let ino = match old {
                Some(i) if at(&e.path, self.fs.stat(i))?.kind == Kind::Dir => i, // keep the contents
                _ => {
                    self.replace(dir, name, old, &e.path)?;
                    at(&e.path, self.fs.mkdir(dir, name, 0o755, &self.cred))?
                }
            };
            self.fresh.insert((dir, name.to_vec()));
            return self.meta(ino, &e);
        }
        self.replace(dir, name, old, &e.path)?;
        let c = &self.cred;
        let node = |fs: &mut Fs, k, rdev| fs.mknod(dir, name, k, 0o600, rdev, c);
        let ino = at(
            &e.path,
            match e.kind {
                tar::Kind::File => self.fs.create(dir, name, 0o600, c),
                tar::Kind::Symlink => self.fs.symlink(dir, name, &e.link, c),
                tar::Kind::Fifo => node(&mut self.fs, Kind::Fifo, 0),
                tar::Kind::Char { major, minor } => node(&mut self.fs, Kind::Char, makedev(major, minor)),
                tar::Kind::Block { major, minor } => node(&mut self.fs, Kind::Block, makedev(major, minor)),
                tar::Kind::Dir | tar::Kind::Hardlink => unreachable!("handled above"),
            },
        )?;
        self.fresh.insert((dir, name.to_vec()));
        if e.kind == tar::Kind::File {
            self.content(ino, &e, tar)?;
        }
        self.meta(ino, &e)
    }

    fn content(&mut self, ino: Ino, e: &Entry, tar: &mut tar::Reader<impl Read>) -> Result<()> {
        // Fail before reading gigabytes that cannot fit.
        let (lim, used) = (self.fs.limits(), self.fs.usage());
        if e.size > lim.bytes.saturating_sub(used.bytes) {
            return at(&e.path, Err(Errno::ENOSPC));
        }
        let spill = self.spill.as_ref().filter(|s| used.bytes + e.size > s.1).map(|s| s.0.clone());
        let mut off = 0u64;
        let mut hole = false;
        while off < e.size {
            in_time(self.deadline)?;
            let mut n = 0;
            while n < self.buf.len() {
                match tar.read(&mut self.buf[n..])? {
                    0 => break,
                    k => n += k,
                }
            }
            // Zero pages stay holes; write the runs between them.
            let mut run = 0;
            let put = |fs: &mut Fs, off: u64, d: &[u8], whole: &[u8]| match &spill {
                Some(s) if !d.is_empty() => {
                    let frames = s.put(whole).map_err(spill_failed)?;
                    at(&e.path, fs.add_frames(ino, off / PAGE as u64, frames, off + d.len() as u64))
                }
                _ => write_all(fs, ino, off, d, &e.path),
            };
            // The last page has zeroes behind its end.
            let full = n.next_multiple_of(PAGE);
            self.buf[n..full].fill(0);
            for p in (0..n).step_by(PAGE) {
                let end = (p + PAGE).min(n);
                hole = self.buf[p..end].iter().all(|&b| b == 0);
                if hole {
                    put(&mut self.fs, off + run as u64, &self.buf[run..p], &self.buf[run..p])?;
                    run = end;
                }
            }
            if run < n {
                put(&mut self.fs, off + run as u64, &self.buf[run..n], &self.buf[run..full])?;
            }
            off += n as u64;
        }
        if hole {
            at(&e.path, self.fs.truncate(ino, e.size))?;
        }
        Ok(())
    }

    fn meta(&mut self, ino: Ino, e: &Entry) -> Result<()> {
        at(&e.path, self.fs.chown(ino, Some(e.uid), Some(e.gid), &self.cred))?;
        if e.kind != tar::Kind::Symlink {
            // After chown, which clears set-id bits.
            at(&e.path, self.fs.chmod(ino, e.mode, &self.cred))?;
        }
        if e.kind == tar::Kind::Dir {
            self.dir_times.insert(ino, e.mtime_ns);
        } else {
            let t = SetTime::At(e.mtime_ns);
            at(&e.path, self.fs.utimens(ino, t, t, &self.cred))?;
        }
        Ok(())
    }

    /// Resolve a parent directory, following symlinks inside the image. Missing directories are
    /// created (0755, root) if `create`, else give `None`.
    fn parent(&mut self, dirs: &[&[u8]], create: bool, path: &[u8]) -> Result<Option<Ino>> {
        let mut full = vec![b'/'];
        full.extend(dirs.join(&b'/'));
        let ino = match self.walk(ROOT, &full)? {
            Err(Errno::ENOENT | Errno::ENOTDIR) if !create => return Ok(None),
            Err(Errno::ENOENT) => {
                let mut cur = ROOT;
                for d in dirs {
                    // Relative to the resolved parent, so ".." in link targets works out right.
                    cur = match self.walk(cur, d)? {
                        Err(Errno::ENOENT) => {
                            // EEXIST here means a dangling symlink, which is refused.
                            let i = at(path, self.fs.mkdir(cur, d, 0o755, &self.cred))?;
                            self.dir_times.insert(i, 0);
                            i
                        }
                        r => at(path, r)?,
                    };
                }
                cur
            }
            r => at(path, r)?,
        };
        if at(path, self.fs.stat(ino))?.kind != Kind::Dir {
            return if create { at(path, Err(Errno::ENOTDIR)) } else { Ok(None) };
        }
        Ok(Some(ino))
    }

    fn link_target(&mut self, e: &Entry) -> Result<Ino> {
        let parts = components(&e.link)?;
        self.step(parts.len())?;
        let missing = || Error::Layer(format!("hard link {} to missing {}", show(&e.path), show(&e.link)));
        let (&name, dirs) = parts.split_last().ok_or_else(missing)?;
        let dir = self.parent(dirs, false, &e.link)?.ok_or_else(missing)?;
        self.fs.lookup(dir, name, &self.cred).map_err(|_| missing())
    }

    fn whiteout(&mut self, dirs: &[&[u8]], hidden: &[u8], e: &Entry) -> Result<()> {
        if hidden.is_empty() || hidden == b"." || hidden == b".." {
            return Err(Error::Layer(format!("bad whiteout {}", show(&e.path))));
        }
        let Some(dir) = self.parent(dirs, false, &e.path)? else { return Ok(()) };
        if hidden == b".wh..opq" {
            self.prune(dir, &e.path)?;
        } else if hidden.starts_with(b".wh.") {
            // Other aufs bookkeeping (.wh..wh.plnk, ...) has no meaning in an image.
        } else if let Ok(ino) = self.fs.lookup(dir, hidden, &self.cred) {
            let is_dir = at(&e.path, self.fs.stat(ino))?.kind == Kind::Dir;
            if is_dir {
                self.prune(ino, &e.path)?;
            }
            if !self.fresh.contains(&(dir, hidden.to_vec())) {
                let r = if is_dir { self.fs.rmdir(dir, hidden, &self.cred) } else { self.fs.unlink(dir, hidden, &self.cred) };
                // Not empty: this layer already put something in there.
                if r != Err(Errno::ENOTEMPTY) {
                    at(&e.path, r)?;
                }
            }
        }
        Ok(())
    }

    /// Remove whatever is at `name` to make room.
    fn replace(&mut self, dir: Ino, name: &[u8], old: Option<Ino>, path: &[u8]) -> Result<()> {
        let Some(ino) = old else { return Ok(()) };
        self.fresh.remove(&(dir, name.to_vec()));
        if at(path, self.fs.stat(ino))?.kind == Kind::Dir {
            self.clear(ino, false, path)?;
            at(path, self.fs.rmdir(dir, name, &self.cred))
        } else {
            at(path, self.fs.unlink(dir, name, &self.cred))
        }
    }

    /// Delete everything below `dir` that this layer did not create.
    fn prune(&mut self, dir: Ino, path: &[u8]) -> Result<()> {
        self.clear(dir, true, path)
    }

    /// Depth-first without recursion: archives can nest arbitrarily deep.
    fn clear(&mut self, top: Ino, keep_fresh: bool, path: &[u8]) -> Result<()> {
        let mut stack = vec![(top, None::<(Ino, Vec<u8>)>, false)];
        while let Some((dir, slot, visited)) = stack.pop() {
            if !visited {
                stack.push((dir, slot, true));
                let list: Vec<(Vec<u8>, Ino, Kind)> = at(path, self.fs.readdir(dir, 0))?
                    .filter(|d| d.name != b"." && d.name != b"..")
                    .map(|d| (d.name.to_vec(), d.ino, d.kind))
                    .collect();
                self.step(1 + list.len())?;
                for (name, ino, kind) in list {
                    let key = (dir, name);
                    if kind == Kind::Dir {
                        stack.push((ino, Some(key), false));
                    } else if !(keep_fresh && self.fresh.contains(&key)) {
                        at(path, self.fs.unlink(dir, &key.1, &self.cred))?;
                        self.fresh.remove(&key);
                    }
                }
            } else if let Some(key) = slot {
                if keep_fresh && self.fresh.contains(&key) {
                    continue;
                }
                match self.fs.rmdir(key.0, &key.1, &self.cred) {
                    Err(Errno::ENOTEMPTY) if keep_fresh => {}
                    r => at(path, r)?,
                }
                self.fresh.remove(&key);
            }
        }
        Ok(())
    }
}

fn write_all(fs: &mut Fs, ino: Ino, mut off: u64, mut d: &[u8], path: &[u8]) -> Result<()> {
    while !d.is_empty() {
        let n = at(path, fs.write_at(ino, off, d))?;
        if n == 0 {
            return at(path, Err(Errno::EIO));
        }
        off += n as u64;
        d = &d[n..];
    }
    Ok(())
}
