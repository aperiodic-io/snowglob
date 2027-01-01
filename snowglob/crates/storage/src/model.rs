//! What a disk holds after a loss of power, from the notes of fail/disk.c. As on Linux: what was written is in the page cache, a flush
//! that succeeds puts it on the disk, and one that fails makes the kernel forget what it could not write, so that a later flush says
//! nothing about it. A name is on the disk when its directory was flushed.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(test)]
thread_local! {
    static LOST_RENAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub const PG: u64 = 4096;
const ROOM: u64 = 1 << 30;

/// In the order of the list in disk.c.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fault {
    /// Of a write, a flush, a new file, a name.
    Io = 1,
    NoSpace,
    /// A write does half of what it was asked to, and says so.
    Short,
    /// It does half, and fails.
    Torn,
    /// A read returns what was there before the last write.
    Stale,
    ReadFails,
}
#[derive(Clone, Copy)]
pub enum Call {
    Any = 0,
    Flush = 2,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lost {
    /// Everything that no flush covered.
    All,
    /// Contents, but no name: file systems write names down after some seconds by themselves, deletions among them.
    Contents,
    /// Nothing: the server was killed, or the disk was quick.
    Nothing,
    /// Any part of it.
    Some(u64),
    /// The kernel wrote everything back at this moment, the second number, and since then little of what nobody flushed.
    #[allow(dead_code)]
    Back(u64, u64),
}
#[derive(Default)]
pub struct One {
    base: Option<PathBuf>,
    cache: BTreeMap<u64, Vec<u8>>,
    disk: BTreeMap<u64, Vec<u8>>,
    dirty: BTreeSet<u64>,
    /// In the cache and on the disk.
    size: (u64, u64),
    /// Everything that a page ever had.
    pub was: BTreeMap<u64, Vec<Version>>,
}
/// What a page had after a write, when that was, and when a flush covered it.
pub struct Version {
    pub wrote: u64,
    pub flushed: Option<u64>,
    pub is: Vec<u8>,
}
impl One {
    fn note(&mut self, pages: &BTreeSet<u64>, wrote: u64) {
        for p in pages {
            let is = self.cache[p].clone();
            let v = self.was.entry(*p).or_default();
            // The same again tells nothing new.
            if v.last().is_none_or(|v| v.is != is) {
                v.push(Version { wrote, flushed: None, is });
            }
        }
    }
    fn page(&mut self, no: u64) -> &mut Vec<u8> {
        let base = &self.base;
        self.cache.entry(no).or_insert_with(|| {
            let mut b = vec![0; PG as usize];
            if let Some(f) = base {
                let f = File::open(f).unwrap();
                let mut n = 0;
                while let Ok(k @ 1..) = f.read_at(&mut b[n..], no * PG + n as u64) {
                    n += k;
                }
            }
            b
        })
    }
    fn write(&mut self, at: u64, d: &[u8]) -> BTreeSet<u64> {
        let mut pages = BTreeSet::new();
        for (i, c) in d.iter().enumerate() {
            let o = at + i as u64;
            if i == 0 || o.is_multiple_of(PG) {
                pages.insert(o / PG);
                let n = (PG - o % PG).min((d.len() - i) as u64) as usize;
                if !self.was.contains_key(&(o / PG)) {
                    // Older than all times here.
                    let is = self.page(o / PG).clone();
                    self.was.insert(o / PG, vec![Version { wrote: 0, flushed: Some(0), is }]);
                }
                self.page(o / PG)[(o % PG) as usize..][..n].copy_from_slice(&d[i..i + n]);
            }
            let _ = c;
        }
        self.size.0 = self.size.0.max(at + d.len() as u64);
        pages
    }
    fn flushed(&mut self, pages: &BTreeSet<u64>, now: u64) {
        for p in pages {
            self.was.get_mut(p).into_iter().flatten().for_each(|v| v.flushed = v.flushed.or(Some(now)));
            self.disk.insert(*p, self.cache[p].clone());
            self.dirty.remove(p);
        }
        self.size.1 = self.size.0;
    }
    fn resize(&mut self, n: u64) {
        if n < self.size.0 {
            // Later growth shows zeros.
            for no in n / PG..self.size.0.div_ceil(PG) {
                let from = if no == n / PG { n % PG } else { 0 };
                self.page(no)[from as usize..].fill(0);
                self.dirty.insert(no);
            }
        }
        self.size.0 = n;
    }
}
enum Name {
    New(String, usize),
    Moved(String, String),
    Gone(String),
}
pub struct Model {
    root: String,
    pub files: Vec<One>,
    names: BTreeMap<String, usize>,
    /// And whether a flush covered it.
    later: Vec<(Name, bool)>,
}
fn walk(dir: &Path, f: &mut impl FnMut(&Path)) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            walk(&e.path(), f)
        } else {
            f(&e.path())
        }
    }
}
fn dir_of(p: &str) -> &str {
    p.rsplit_once('/').unwrap().0
}

/// The library, its notes and the fault it is told to make.
pub struct Disk {
    lib: PathBuf,
    notes: PathBuf,
    f: File,
    /// The directory that the server uses, and a copy of how it was at first.
    dir: PathBuf,
    base: PathBuf,
    inodes: BTreeMap<u64, String>,
}
impl Disk {
    pub fn library(at: &Path) -> PathBuf {
        let lib = at.with_extension("disk.so");
        let mut c = Command::new("gcc");
        c.args(["-O2", "-shared", "-fPIC", "-o"]).arg(&lib).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fail/disk.c")).arg("-ldl");
        let o = c.output().expect("this test needs gcc");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        lib
    }
    /// `dir`: filled from `base`, and nobody uses it yet.
    pub fn new(lib: &Path, dir: &Path, base: &Path) -> Disk {
        let notes = dir.with_extension("notes");
        let f = File::options().create(true).truncate(true).read(true).write(true).open(&notes).unwrap();
        f.set_len(ROOM).unwrap();
        let mut inodes = BTreeMap::new();
        walk(dir, &mut |p| drop(inodes.insert(fs::metadata(p).unwrap().ino(), p.to_str().unwrap().into())));
        Disk { lib: lib.into(), notes, f, dir: dir.into(), base: base.into(), inodes }
    }
    pub fn command(&self, c: &mut Command) {
        c.env("LD_PRELOAD", &self.lib).env("SNOWGLOB_NOTES", &self.notes).env("SNOWGLOB_DISK", &self.dir);
    }
    /// Of the calls from now on for which that is possible, these fail: from number `first` (1: the next one), `count` of them.
    pub fn fault(&self, how: Option<Fault>, first: u64, count: u64) {
        self.only(Call::Any, "");
        for (i, v) in [(5, 0), (1, 0), (2, 0), (3, first), (4, count), (5, how.map_or(0, |h| h as u64))] {
            self.f.write_all_at(&u64::to_le_bytes(v), i * 8).unwrap();
        }
    }
    /// After `fault`: only these calls, and only on files that had `name` in their name when they were opened.
    pub fn only(&self, what: Call, name: &str) {
        let mut b = [0; 16];
        b[..name.len()].copy_from_slice(name.as_bytes());
        self.f.write_all_at(&(what as u64).to_le_bytes(), 48).unwrap();
        self.f.write_all_at(&b, 56).unwrap();
    }
    fn number(&self, i: u64) -> u64 {
        let mut b = [0; 8];
        self.f.read_exact_at(&mut b, i * 8).unwrap();
        u64::from_le_bytes(b)
    }
    /// Calls since then that could have failed, and how many did.
    pub fn counted(&self) -> (u64, u64) {
        (self.number(1), self.number(2))
    }
    /// The server was killed: what was under way is decided by what is in the files, since the next one sees that. False: killed while
    /// it wrote a note, so nothing can be said of this run.
    pub fn killed(&self) -> bool {
        let mut b = vec![0; self.number(0) as usize];
        self.f.read_exact_at(&mut b, PG).unwrap();
        let mut now = BTreeMap::new();
        walk(&self.dir, &mut |p| drop(now.insert(fs::metadata(p).unwrap().ino(), p.to_path_buf())));
        let mut i = 0;
        // Those that are there and no note speaks of.
        let mut more: BTreeSet<u64> = now.keys().copied().filter(|n| !self.inodes.contains_key(n)).collect();
        while i < b.len() {
            let n = |k: usize| u64::from_le_bytes(b[i + k..i + k + 8].try_into().unwrap());
            let (kind, how, ino, pos, len, all) = (n(0) as u32, n(0) >> 32, n(8), n(16), n(24) as usize, n(32) as usize);
            if kind == 0 || all == 0 {
                return false;
            }
            let body = &b[i + 40..i + all];
            // The kind was written, and the name not yet.
            if let 3..=6 = kind & 255 {
                if body[..len + if kind == 5 { pos as usize } else { 0 }].contains(&0) {
                    return false;
                }
            }
            let mut ino = ino;
            if kind & 255 == 4 {
                if let (0, Ok(m)) = (how, fs::metadata(std::str::from_utf8(&body[..len]).unwrap_or(""))) {
                    ino = m.ino();
                    self.f.write_all_at(&ino.to_le_bytes(), PG + i as u64 + 8).unwrap();
                }
                more.remove(&ino);
            }
            let there = |a: usize, n: usize| Path::new(std::str::from_utf8(&body[a..a + n]).unwrap()).exists();
            let done = match kind & 255 {
                _ if how != 0 => None,
                1 => now.get(&ino).map(|p| {
                    // A killed write can be done in part.
                    let f = File::open(p).unwrap();
                    let mut is = vec![0; len.min(f.metadata().unwrap().len().saturating_sub(pos) as usize)];
                    f.read_exact_at(&mut is, pos).unwrap();
                    let n = is.iter().zip(body).position(|(a, b)| a != b).unwrap_or(is.len());
                    self.f.write_all_at(&(n as u64).to_le_bytes(), PG + i as u64 + 24).unwrap();
                    self.f.write_all_at(&body[len..len + n], PG + (i + 40 + n) as u64).unwrap();
                    n > 0
                }),
                4 | 5 => Some(!there(0, if kind == 5 { pos as usize } else { len }) == (kind == 5)),
                6 => Some(!there(0, len)),
                7 => now.get(&ino).map(|p| fs::metadata(p).unwrap().len() == len as u64),
                _ => None,
            };
            if let Some(done) = done {
                // On the disk or not: nobody knows, also for one that is durable when it ends.
                let how: u32 = if !done {
                    3
                } else if kind & 255 == 1 && kind >> 8 != 0 {
                    2
                } else {
                    1
                };
                self.f.write_all_at(&how.to_le_bytes(), PG + i as u64 + 4).unwrap();
            }
            i += all;
        }
        more.is_empty()
    }
    /// How much has been noted: the time here.
    pub fn now(&self) -> u64 {
        self.number(0)
    }
    /// When each thing was done.
    pub fn times(&self) -> Vec<u64> {
        let (mut at, mut all) = (0, vec![]);
        while at < self.number(0) {
            all.push(at);
            at += self.number(PG / 8 + at / 8 + 4);
        }
        all
    }
    /// All that was done so far. `None`: the server was killed while it wrote a note.
    pub fn model(&self) -> Option<Model> {
        self.model_until(self.number(0))
    }
    /// The same up to a moment.
    pub fn model_until(&self, end: u64) -> Option<Model> {
        let mut b = vec![0; end as usize];
        self.f.read_exact_at(&mut b, PG).unwrap();
        // What had begun by then and not ended is under way.
        let mut ended = BTreeSet::new();
        let mut i = 0;
        while i < b.len() {
            let n = |k: usize| u64::from_le_bytes(b[i + k..i + k + 8].try_into().unwrap());
            if n(0) as u32 & 255 == 9 {
                ended.insert(n(16) as usize);
            }
            if n(32) == 0 {
                return None;
            }
            i += n(32) as usize;
        }
        let mut m = Model { root: self.dir.to_str().unwrap().into(), files: vec![], names: BTreeMap::new(), later: vec![] };
        let mut at = BTreeMap::new();
        for (ino, p) in &self.inodes {
            let base = self.base.join(Path::new(p).strip_prefix(&self.dir).unwrap());
            let n = fs::metadata(&base).unwrap().len();
            m.names.insert(p.clone(), m.files.len());
            at.insert(*ino, m.files.len());
            m.files.push(One { base: Some(base), size: (n, n), ..One::default() });
        }
        // Creates whose open has not ended yet, by where their note begins: the inode and the name are theirs only from then on.
        // A rename or unlink of the path noted in between is deferred with it, for the name is recorded only when the open ends.
        // A name can wait for more than one open (a create of `s`, then a rename of another new file onto `s`): a rename or unlink of
        // it waits for every one of them, whichever ends last, and is recorded right after it, in the order the calls were noted.
        let mut opening: BTreeMap<u64, (u64, usize, String)> = BTreeMap::new();
        let mut opening_paths: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
        // The last: still under way at the cut, so no flush covers it.
        let mut waiting: Vec<(BTreeSet<u64>, Name, bool, bool)> = vec![];
        // The same for what is in `later`, by its place there.
        let mut under_way: BTreeSet<usize> = BTreeSet::new();
        // A rename or unlink of a name whose create is under way at the cut, which ended: it proves that the open came before it, so a
        // flush that covers the call covers the create too, as for an open that ends (a_flush_after_a_rename_keeps_the_destination).
        let proven =
            |name: &str, later: &[(Name, bool)], under_way: &mut BTreeSet<usize>, waiting: &mut [(BTreeSet<u64>, Name, bool, bool)]| {
                under_way.retain(|i| !matches!(&later[*i].0, Name::New(p, _) if p == name));
                for (_, n, _, under) in waiting {
                    if matches!(n, Name::New(p, _) if p == name) {
                        *under = false;
                    }
                }
            };
        // Names that a deferred rename or unlink took away, and where the first such call was noted: what comes to such a name after
        // that, by a create or a rename, and any rename or unlink of it noted since, waits behind it for the same opens, or the deferred
        // call would act on the newcomer, or the later call on what the deferred one took away. A create noted before it is what the
        // call took away, and goes first.
        let mut away: BTreeMap<String, (BTreeSet<u64>, u64)> = BTreeMap::new();
        let after = |away: &BTreeMap<String, (BTreeSet<u64>, u64)>, name: &str, noted: u64| {
            away.get(name).filter(|(w, since)| !w.is_empty() && noted > *since).map(|(w, _)| w.clone())
        };
        let mut dirs = BTreeMap::new();
        let mut look = |p: &Path| drop(dirs.insert(fs::metadata(p).unwrap().ino(), p.to_str().unwrap().to_string()));
        look(&self.dir);
        fs::read_dir(&self.dir).unwrap().flatten().filter(|e| e.path().is_dir()).for_each(|e| look(&e.path()));
        let mut i = 0;
        while i < b.len() {
            let n = |k: usize| u64::from_le_bytes(b[i + k..i + k + 8].try_into().unwrap());
            let (kind, how, ino, pos, len, all) = (n(0) as u32, n(0) >> 32, n(8), n(16), n(24) as usize, n(32) as usize);
            if kind == 0 || all == 0 {
                return None;
            }
            let body = &b[i + 40..i + all];
            let text = |a: usize, n: usize| String::from_utf8(body[a..a + n].to_vec()).unwrap();
            let now = i as u64 + 1;
            // 3 was found out after a kill, and 0 is what the kill left: they have no end.
            let how = if how == 3 || ended.contains(&i) { how } else { 0 };
            i += all;
            // 0: under way when the server was killed. It may have been done or not, and no flush covered it.
            let (ok, failed) = (how == 1, how == 2);
            match kind & 255 {
                // Never done.
                1 | 4..=7 if how == 3 => {}
                4 if failed => {}
                1 => {
                    let f = &mut m.files[at[&ino]];
                    let pages = f.write(pos, &body[..len]);
                    f.note(&pages, now);
                    match (kind >> 8 != 0, ok) {
                        (true, true) => f.flushed(&pages, now),
                        // On its way, or forgotten by the kernel.
                        (true, false) => f.dirty.retain(|p| !pages.contains(p)),
                        _ => f.dirty.extend(pages),
                    }
                }
                2 if how == 0 => {}
                2 => {
                    let f = &mut m.files[at[&ino]];
                    let pages = std::mem::take(&mut f.dirty);
                    if ok {
                        f.flushed(&pages, now);
                    }
                }
                3 if ok => {
                    let d = &if len > 0 { text(0, len) } else { dirs[&ino].clone() };
                    // A call still under way at the cut is covered by no flush: it may have come after the flush reached the disk.
                    // A known limit: a flush covers what was noted before its own note. A call that ended, but whose end note comes after
                    // this note, still counts as covered, though another thread's flush may have reached the disk before the call was
                    // done. Writes are read the same way. It takes a flush inside the window of the call.
                    for (i, (n, there)) in m.later.iter_mut().enumerate() {
                        let (Name::New(p, _) | Name::Moved(p, _) | Name::Gone(p)) = &*n;
                        *there |= dir_of(p) == d && !under_way.contains(&i);
                    }
                    // A flush also covers a rename or unlink deferred with a create whose open has not ended: the real call was
                    // already done when the flush was noted. The new name itself is not covered until the open ends.
                    for (_, n, there, under) in &mut waiting {
                        let (Name::New(p, _) | Name::Moved(p, _) | Name::Gone(p)) = &*n;
                        *there |= dir_of(p) == d && !*under;
                    }
                }
                3 => {}
                4 => {
                    // Noted before the open. Until it ends, another thread may still make, use and delete a file with the same inode, and
                    // a flush of the directory doesn't cover a name that isn't there yet.
                    if ok {
                        let name = text(0, len);
                        opening_paths.entry(name.clone()).or_default().insert(now - 1);
                        opening.insert(now - 1, (ino, m.files.len(), name));
                    } else {
                        at.insert(ino, m.files.len());
                        let name = text(0, len);
                        match after(&away, &name, now - 1) {
                            Some(w) => {
                                opening_paths.entry(name.clone()).or_default().extend(&w);
                                waiting.push((w, Name::New(name, m.files.len()), false, true));
                            }
                            None => {
                                under_way.insert(m.later.len());
                                m.later.push((Name::New(name, m.files.len()), false));
                            }
                        }
                    }
                    m.files.push(One::default());
                }
                5 if !failed => {
                    let (from, to) = (text(0, pos as usize), text(pos as usize, len));
                    if ok {
                        proven(&from, &m.later, &mut under_way, &mut waiting);
                    }
                    let wait: BTreeSet<u64> = [&from, &to]
                        .into_iter()
                        .flat_map(|p| [opening_paths.get(p), away.get(p).map(|(w, _)| w)])
                        .flatten()
                        .flatten()
                        .copied()
                        .collect();
                    if wait.is_empty() {
                        if how == 0 {
                            under_way.insert(m.later.len());
                        }
                        m.later.push((Name::Moved(from, to), false));
                    } else {
                        // The new name belongs to the same opens: a later rename or unlink of it waits for them too.
                        opening_paths.entry(to.clone()).or_default().extend(&wait);
                        away.entry(from.clone()).or_insert((BTreeSet::new(), now - 1)).0.extend(&wait);
                        waiting.push((wait, Name::Moved(from, to), false, how == 0));
                    }
                }
                6 if !failed => {
                    let path = text(0, len);
                    if ok {
                        proven(&path, &m.later, &mut under_way, &mut waiting);
                    }
                    let w: BTreeSet<u64> =
                        [opening_paths.get(&path), away.get(&path).map(|(w, _)| w)].into_iter().flatten().flatten().copied().collect();
                    match Some(w).filter(|w| !w.is_empty()) {
                        Some(w) => {
                            away.entry(path.clone()).or_insert((BTreeSet::new(), now - 1)).0.extend(&w);
                            waiting.push((w, Name::Gone(path), false, how == 0));
                        }
                        None => {
                            if how == 0 {
                                under_way.insert(m.later.len());
                            }
                            m.later.push((Name::Gone(path), false));
                        }
                    }
                }
                7 if !failed => m.files[at[&ino]].resize(len as u64),
                5..=7 => {}
                9 => {
                    if let Some((ino, f, name)) = opening.remove(&pos) {
                        let flushed = waiting.iter().any(|(w, _, flushed, _)| *flushed && w.contains(&pos));
                        // Calls on the name noted while this open was under way follow the open.
                        let first = waiting.iter().position(|(w, _, _, _)| w.contains(&pos)).unwrap_or(waiting.len());
                        for w in opening_paths.values_mut().chain(away.values_mut().map(|(w, _)| w)) {
                            w.remove(&pos);
                        }
                        opening_paths.retain(|_, w| !w.is_empty());
                        away.retain(|_, (w, _)| !w.is_empty());
                        at.insert(ino, f);
                        match after(&away, &name, pos) {
                            Some(w) => {
                                opening_paths.entry(name.clone()).or_default().extend(&w);
                                waiting.insert(first, (w, Name::New(name, f), flushed, false));
                            }
                            None => m.later.push((Name::New(name, f), flushed)),
                        }
                        for (w, _, _, _) in &mut waiting {
                            w.remove(&pos);
                        }
                        // What waited only for this open (or for others that ended before) follows it, in the order it was noted.
                        let (ready, rest): (Vec<_>, Vec<_>) = waiting.drain(..).partition(|(w, _, _, _)| w.is_empty());
                        waiting = rest;
                        for (_, n, flushed, under) in ready {
                            if under {
                                under_way.insert(m.later.len());
                            }
                            m.later.push((n, flushed));
                        }
                    }
                }
                _ => panic!("a note of kind {kind}"),
            }
        }
        Some(m)
    }
}
impl Drop for Disk {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.notes);
    }
}
pub fn random(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    s.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 20
}
impl Model {
    /// The directory as it is after a loss of power, in `to`. Returns which file is where.
    pub fn after(&self, lost: Lost, to: &Path) -> BTreeMap<PathBuf, usize> {
        let mut places = BTreeMap::new();
        let mut seed = if let Lost::Some(s) | Lost::Back(s, _) = lost { s << 1 | 1 } else { 1 };
        let mut names = self.names.clone();
        // A journal keeps the order: of the names that no flush covered, those up to some moment are there.
        let until = match lost {
            Lost::All => 0,
            Lost::Nothing | Lost::Contents => usize::MAX,
            Lost::Some(_) | Lost::Back(..) => random(&mut seed) as usize % (self.later.len() + 1),
        };
        for (i, (n, flushed)) in self.later.iter().enumerate() {
            if !flushed && i >= until {
                continue;
            }
            match n {
                Name::New(p, f) => drop(names.insert(p.clone(), *f)),
                Name::Gone(p) => drop(names.remove(p)),
                Name::Moved(a, b) => {
                    #[cfg(test)]
                    if LOST_RENAME.with(|p| p.get()) {
                        continue;
                    }
                    if let Some(f) = names.remove(a) {
                        names.insert(b.clone(), f);
                        continue;
                    }
                    // A directory takes along what is in it.
                    let old = format!("{a}/");
                    let all: Vec<_> = names.extract_if(.., |n, _| n.starts_with(&old)).collect();
                    names.extend(all.into_iter().map(|(n, f)| (format!("{b}/{}", &n[old.len()..]), f)));
                }
            }
        }
        let _ = fs::remove_dir_all(to);
        for (p, f) in names {
            let name = p.strip_prefix(&self.root).unwrap().trim_start_matches('/');
            places.insert(name.into(), f);
            let (p, f) = (to.join(name), &self.files[f]);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            if let Some(b) = &f.base {
                copy(b, &p);
            }
            let out = File::options().create(true).truncate(false).write(true).open(&p).unwrap();
            let all = |s: &mut u64| match lost {
                Lost::All | Lost::Contents => false,
                Lost::Nothing => true,
                Lost::Some(_) => random(s) & 1 == 1,
                Lost::Back(..) => random(s) & 3 == 0,
            };
            for (no, page) in &f.cache {
                if let Some(b) = if all(&mut seed) { Some(page) } else { f.disk.get(no) } {
                    out.write_all_at(b, no * PG).unwrap();
                }
                if let (Lost::Back(_, then), true) = (lost, random(&mut seed) & 3 > 0) {
                    let was = f.was.get(no).into_iter().flatten().rfind(|v| v.flushed.is_none() && v.wrote <= then && v.wrote > 0);
                    if let Some(v) = was {
                        out.write_all_at(&v.is, no * PG).unwrap();
                    }
                }
                // The kernel writes a page back whenever it likes: also as it was before the newest write.
                if let (Lost::Some(_), true) = (lost, random(&mut seed) & 3 == 0) {
                    let l: Vec<&Version> = f.was.get(no).into_iter().flatten().filter(|v| v.flushed.is_none()).collect();
                    if !l.is_empty() {
                        out.write_all_at(&l[random(&mut seed) as usize % l.len()].is, no * PG).unwrap();
                    }
                }
                // Not a whole page either: sectors of any version since the last flush.
                if let (Lost::Some(_), true, true) =
                    (lost, f.dirty.contains(no) || f.disk.get(no) != Some(page), random(&mut seed) & 3 == 0)
                {
                    for v in f.was.get(no).into_iter().flatten().filter(|v| v.flushed.is_none()) {
                        for s in (0..PG).step_by(512).filter(|_| random(&mut seed) & 1 == 1) {
                            out.write_all_at(&v.is[s as usize..][..512], no * PG + s).unwrap();
                        }
                    }
                }
            }
            // A page that got there is of no use behind the end that the disk knows.
            out.set_len(if all(&mut seed) { f.size.0 } else { f.size.1 }).unwrap();
        }
        places
    }
    /// How the directory differs from what the notes say that is in the page cache: the control of the notes.
    pub fn differs(&self, dir: &Path, tmp: &Path) -> Option<String> {
        self.after(Lost::Nothing, tmp);
        let all = |d: &Path| {
            let mut m = BTreeMap::new();
            walk(d, &mut |p| drop(m.insert(p.strip_prefix(d).unwrap().to_path_buf(), fs::read(p).unwrap())));
            m
        };
        let (a, b) = (all(dir), all(tmp));
        if !a.keys().eq(b.keys()) {
            return Some(format!("files {:?}, by the notes {:?}", a.keys(), b.keys()));
        }
        a.iter().find(|(p, d)| b[*p] != **d).map(|(p, d)| {
            let o = &b[p];
            format!(
                "{} has {} bytes, by the notes {}; first other one: {:?}",
                p.display(),
                d.len(),
                o.len(),
                d.iter().zip(o).position(|(a, b)| a != b)
            )
        })
    }
}
/// Without the holes: a store has a hundred megabytes of them.
pub fn copy(from: &Path, to: &Path) {
    let o = Command::new("cp").args(["-a", "--reflink=auto", "--sparse=always", "-T"]).arg(from).arg(to).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A note as tests/fail/disk.c writes it; returns where it begins.
    fn note(b: &mut Vec<u8>, kind: u64, ino: u64, at: u64, len: u64, body: &[u8]) -> u64 {
        let i = b.len() as u64;
        let all = (40 + body.len() as u64 + 7) & !7;
        // How it ended: 1, all went well.
        for v in [kind | 1 << 32, ino, at, len, all] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(body);
        b.resize((i + all) as usize, 0);
        i
    }
    fn done(b: &mut Vec<u8>, i: u64) {
        note(b, 9, 0, i, 0, &[]);
    }
    /// A file's create is noted before the open, and the open may come much later on a busy machine. Meanwhile another thread can make a file,
    /// get the inode that was free, write, delete it, and free the inode again: then both creates name it. It belongs to the first one only from
    /// the end of its open. Found in the notes of tests/disk/each.rs ("the notes are wrong", 28 December 2026): the log's new segment had 0 bytes
    /// by the model, and its writes had gone to a checkpoint deleted before.
    #[test]
    fn an_inode_belongs_to_a_new_file_from_the_end_of_its_open() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-ino-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, c) = (dir.join("w").to_str().unwrap().to_string(), dir.join("c").to_str().unwrap().to_string());
        let mut b = vec![];
        // A notes its create of w and waits before the open.
        let a = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        // B makes c, which gets inode 7, writes it and deletes it: 7 is free again.
        let i = note(&mut b, 4, 7, 0, c.len() as u64, c.as_bytes());
        done(&mut b, i);
        let i = note(&mut b, 1, 7, 0, 3, b"bbb\0\0\0");
        done(&mut b, i);
        let i = note(&mut b, 6, 0, 0, c.len() as u64, c.as_bytes());
        done(&mut b, i);
        // A's open ends now, with inode 7, and A writes.
        done(&mut b, a);
        let i = note(&mut b, 1, 7, 0, 3, b"aaa\0\0\0");
        done(&mut b, i);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::Nothing, &after);
        assert_eq!(fs::read(after.join("w")).unwrap(), b"aaa", "the write of w went to c");
        assert!(!after.join("c").exists());
        // c was gone before w was made: no loss of power can leave both (a review, 29 December 2026).
        let m = disk.model().unwrap();
        for s in 0..200 {
            m.after(Lost::Some(s), &after);
            assert!(!(after.join("w").exists() && after.join("c").exists()), "Lost::Some({s}) left both w and c");
        }
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A rename noted after a create's note but before its open ends: the real rename can happen in the window between the real open
    /// and the DONE note in disk.c's open64. The model must not lose the rename: the name moves only when the open ends, and the
    /// rename is noted after that. Found in the notes of tests/disk/each.rs ("the notes are wrong", issue #76).
    #[test]
    fn a_rename_before_the_open_ends_is_not_lost() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-ren-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, s) = (dir.join("w").to_str().unwrap().to_string(), dir.join("s").to_str().unwrap().to_string());
        let mut b = vec![];
        // A notes its create of w; the real open is done, but the DONE note is not yet written.
        let a = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        // B renames w to s in that window: the note is written after the create's note, before its DONE.
        let mut body = Vec::new();
        body.extend_from_slice(w.as_bytes());
        body.extend_from_slice(s.as_bytes());
        let r = note(&mut b, 5, 0, w.len() as u64, s.len() as u64, &body);
        done(&mut b, r);
        // A's open ends now.
        done(&mut b, a);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::Nothing, &after);
        assert!(after.join("s").exists(), "the rename was lost: the model still has w");
        assert!(!after.join("w").exists(), "the model kept the old name w");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// The same window for an unlink: the real unlink can happen between the real open and the DONE note. The model must not keep
    /// the file: the name is recorded when the open ends, and the unlink noted after that takes it away again.
    #[test]
    fn an_unlink_before_the_open_ends_is_not_lost() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-unl-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let w = dir.join("w").to_str().unwrap().to_string();
        let mut b = vec![];
        // A notes its create of w; the real open is done, but the DONE note is not yet written.
        let a = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        // B unlinks w in that window: the note is written after the create's note, before its DONE.
        let u = note(&mut b, 6, 0, 0, w.len() as u64, w.as_bytes());
        done(&mut b, u);
        // A's open ends now.
        done(&mut b, a);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::Nothing, &after);
        assert!(!after.join("w").exists(), "the unlink was lost: the model still has w");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// The same window, with the new name of a deferred rename unlinked before the open ends: create w, rename w to s, unlink s. On
    /// the disk neither name is left. The unlink must come after the rename it undoes, not before the create.
    #[test]
    fn an_unlink_of_a_name_renamed_before_the_open_ends_is_not_lost() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-chain-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, s) = (dir.join("w").to_str().unwrap().to_string(), dir.join("s").to_str().unwrap().to_string());
        let mut b = vec![];
        let a = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        let mut body = Vec::new();
        body.extend_from_slice(w.as_bytes());
        body.extend_from_slice(s.as_bytes());
        let r = note(&mut b, 5, 0, w.len() as u64, s.len() as u64, &body);
        done(&mut b, r);
        let u = note(&mut b, 6, 0, 0, s.len() as u64, s.as_bytes());
        done(&mut b, u);
        done(&mut b, a);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::Nothing, &after);
        assert!(!after.join("w").exists() && !after.join("s").exists(), "the model keeps a name that was unlinked");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A rename onto a name whose own create has not ended yet: create s, create w, rename w to s, unlink s, then the open of w ends
    /// before that of s. On the disk neither name is left: the rename took the place of s, and the unlink took what the rename left.
    /// The unlink waits for the open that made s as well, not only for the one of w.
    #[test]
    fn an_unlink_after_a_rename_onto_a_name_still_opening_is_not_lost() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-onto-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, s) = (dir.join("w").to_str().unwrap().to_string(), dir.join("s").to_str().unwrap().to_string());
        let mut b = vec![];
        let cs = note(&mut b, 4, 8, 0, s.len() as u64, s.as_bytes());
        let cw = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        let mut body = Vec::new();
        body.extend_from_slice(w.as_bytes());
        body.extend_from_slice(s.as_bytes());
        let r = note(&mut b, 5, 0, w.len() as u64, s.len() as u64, &body);
        done(&mut b, r);
        let u = note(&mut b, 6, 0, 0, s.len() as u64, s.as_bytes());
        done(&mut b, u);
        done(&mut b, cw);
        done(&mut b, cs);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::Nothing, &after);
        assert!(!after.join("w").exists() && !after.join("s").exists(), "the model keeps a name that was unlinked");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A rename onto a name whose create has not ended waits for that open; a name that comes back to the old place meanwhile waits
    /// behind the rename. x is made and written, the create of s is noted, x is renamed to s, and a new x comes, by a create or by a
    /// rename, all before the open of s ends. On the disk s has the first x and x the new one: the rename must not take the new x along.
    #[test]
    fn a_name_that_comes_back_after_a_rename_onto_a_name_still_opening_stays() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-back-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for by_rename in [false, true] {
            for d in [&dir, &base] {
                let _ = fs::remove_dir_all(d);
                fs::create_dir_all(d).unwrap();
            }
            let disk = Disk::new(Path::new("unused"), &dir, &base);
            let path = |n: &str| dir.join(n).to_str().unwrap().to_string();
            let (x, s, y) = (path("x"), path("s"), path("y"));
            let rename = |b: &mut Vec<u8>, a: &str, to: &str| {
                let r = note(b, 5, 0, a.len() as u64, to.len() as u64, [a, to].concat().as_bytes());
                done(b, r);
            };
            let mut b = vec![];
            let i = note(&mut b, 4, 7, 0, x.len() as u64, x.as_bytes());
            done(&mut b, i);
            let i = note(&mut b, 1, 7, 0, 2, b"x1\0\0\0\0\0\0");
            done(&mut b, i);
            let cs = note(&mut b, 4, 8, 0, s.len() as u64, s.as_bytes());
            rename(&mut b, &x, &s);
            let new = if by_rename { &y } else { &x };
            let i = note(&mut b, 4, 9, 0, new.len() as u64, new.as_bytes());
            done(&mut b, i);
            let i = note(&mut b, 1, 9, 0, 2, b"x2\0\0\0\0\0\0");
            done(&mut b, i);
            if by_rename {
                rename(&mut b, &y, &x);
            }
            done(&mut b, cs);
            disk.f.write_all_at(&b, PG).unwrap();
            disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
            let m = disk.model().unwrap();
            let right = || {
                m.after(Lost::Nothing, &after);
                let r = |n: &str| fs::read(after.join(n)).ok();
                (r("s"), r("x"), r("y")) == (Some(b"x1".to_vec()), Some(b"x2".to_vec()), None)
            };
            assert!(right(), "by rename {by_rename}: the rename took the new x along, or lost it");
            LOST_RENAME.with(|p| p.set(true));
            let control = right();
            LOST_RENAME.with(|p| p.set(false));
            assert!(!control, "by rename {by_rename}: the planted lost rename was not detected");
            drop(disk);
        }
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// The same, with a call on the new x: x is made and written, the create of s is noted, x is renamed to s, a new x is noted and then
    /// unlinked or renamed to t, its open ends, and then the open of s. On Linux (ext4) s has the first x, x is gone and t is empty. The
    /// call on the new x waits behind the deferred rename, or it would act on the first x.
    #[test]
    fn a_call_on_a_name_that_comes_back_after_a_deferred_rename_waits_behind_it() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-call-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for to_t in [false, true] {
            for d in [&dir, &base] {
                let _ = fs::remove_dir_all(d);
                fs::create_dir_all(d).unwrap();
            }
            let disk = Disk::new(Path::new("unused"), &dir, &base);
            let path = |n: &str| dir.join(n).to_str().unwrap().to_string();
            let (x, s, t) = (path("x"), path("s"), path("t"));
            let rename = |b: &mut Vec<u8>, a: &str, to: &str| {
                let r = note(b, 5, 0, a.len() as u64, to.len() as u64, [a, to].concat().as_bytes());
                done(b, r);
            };
            let mut b = vec![];
            let i = note(&mut b, 4, 7, 0, x.len() as u64, x.as_bytes());
            done(&mut b, i);
            let i = note(&mut b, 1, 7, 0, 2, b"x1\0\0\0\0\0\0");
            done(&mut b, i);
            let cs = note(&mut b, 4, 8, 0, s.len() as u64, s.as_bytes());
            rename(&mut b, &x, &s);
            let cx = note(&mut b, 4, 9, 0, x.len() as u64, x.as_bytes());
            if to_t {
                rename(&mut b, &x, &t);
            } else {
                let u = note(&mut b, 6, 0, 0, x.len() as u64, x.as_bytes());
                done(&mut b, u);
            }
            done(&mut b, cx);
            done(&mut b, cs);
            disk.f.write_all_at(&b, PG).unwrap();
            disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
            disk.model().unwrap().after(Lost::Nothing, &after);
            let r = |n: &str| fs::read(after.join(n)).ok();
            let want = (Some(b"x1".to_vec()), None, to_t.then(Vec::new));
            assert_eq!((r("s"), r("x"), r("t")), want, "renamed to t {to_t}: the call on the new x acted on the first one");
            drop(disk);
        }
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A flush that begins while a rename is still under way (no end note before the cut) may have reached the disk before the rename:
    /// it does not cover it, as with a write that is under way.
    #[test]
    fn a_flush_does_not_cover_a_rename_still_under_way() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-underway-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
            fs::write(d.join("w"), b"w").unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, s, d) =
            (dir.join("w").to_str().unwrap().to_string(), dir.join("s").to_str().unwrap().to_string(), dir.to_str().unwrap().to_string());
        let mut b = vec![];
        // The rename is noted and has not ended at the cut; a flush of its directory is noted after it and ends.
        note(&mut b, 5, 0, w.len() as u64, s.len() as u64, [w.as_str(), s.as_str()].concat().as_bytes());
        let f = note(&mut b, 3, 0, 0, d.len() as u64, d.as_bytes());
        done(&mut b, f);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::All, &after);
        assert!(after.join("w").exists() && !after.join("s").exists(), "a flush covered a rename that was still under way");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A create under way at the cut is covered by no flush, unless a rename of its name ended before the flush was noted: the rename
    /// proves that the open came before it. t holds `old`; the create of s is noted and does not end before the cut; s is renamed onto
    /// t; the directory is flushed. On Linux (ext4) t is the new empty file after everything unflushed is lost; `old` can't come back.
    #[test]
    fn a_rename_of_a_name_still_opening_at_the_cut_is_covered_with_it() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-cutren-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
            fs::write(d.join("t"), b"old").unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (s, t, d) =
            (dir.join("s").to_str().unwrap().to_string(), dir.join("t").to_str().unwrap().to_string(), dir.to_str().unwrap().to_string());
        let mut b = vec![];
        // Its end note comes after the cut.
        note(&mut b, 4, 9, 0, s.len() as u64, s.as_bytes());
        let r = note(&mut b, 5, 0, s.len() as u64, t.len() as u64, [s.as_str(), t.as_str()].concat().as_bytes());
        done(&mut b, r);
        let f = note(&mut b, 3, 0, 0, d.len() as u64, d.as_bytes());
        done(&mut b, f);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::All, &after);
        assert_eq!(fs::read(after.join("t")).ok(), Some(vec![]), "the file that the rename replaced came back");
        assert!(!after.join("s").exists(), "the model kept the old name s");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    #[test]
    fn a_rename_onto_a_name_still_opening_keeps_the_renamed_file() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-dest-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, s) = (dir.join("w").to_str().unwrap().to_string(), dir.join("s").to_str().unwrap().to_string());
        let mut b = vec![];
        let cs = note(&mut b, 4, 8, 0, s.len() as u64, s.as_bytes());
        let cw = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        let mut body = Vec::new();
        body.extend_from_slice(w.as_bytes());
        body.extend_from_slice(s.as_bytes());
        let r = note(&mut b, 5, 0, w.len() as u64, s.len() as u64, &body);
        done(&mut b, r);
        done(&mut b, cw);
        let i = note(&mut b, 1, 7, 0, 3, b"new");
        done(&mut b, i);
        done(&mut b, cs);
        let i = note(&mut b, 1, 8, 0, 3, b"old");
        done(&mut b, i);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        let m = disk.model().unwrap();
        m.after(Lost::Nothing, &after);
        assert_eq!(fs::read(after.join("s")).unwrap(), b"new", "the replaced destination came back");
        assert!(!after.join("w").exists(), "the model kept the old source name");
        LOST_RENAME.with(|p| p.set(true));
        m.after(Lost::Nothing, &after);
        LOST_RENAME.with(|p| p.set(false));
        assert_ne!(fs::read(after.join("s")).ok().as_deref(), Some(&b"new"[..]), "the planted lost rename was not detected");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A rename noted after a create's note but before its open ends proves that the open already happened. A directory flush after
    /// the rename covers both, so a loss of everything else keeps the destination. Without the successful rename, the flush can precede
    /// the open (a_flush_before_the_open_ends_does_not_keep_the_name).
    #[test]
    fn a_flush_after_a_rename_keeps_the_destination() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-refl-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let (w, s) = (dir.join("w").to_str().unwrap().to_string(), dir.join("s").to_str().unwrap().to_string());
        let d = dir.to_str().unwrap().to_string();
        let mut b = vec![];
        let a = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        let mut body = Vec::new();
        body.extend_from_slice(w.as_bytes());
        body.extend_from_slice(s.as_bytes());
        let r = note(&mut b, 5, 0, w.len() as u64, s.len() as u64, &body);
        done(&mut b, r);
        // The directory is flushed after the rename, before the create's DONE note.
        let f = note(&mut b, 3, 0, 0, d.len() as u64, d.as_bytes());
        done(&mut b, f);
        done(&mut b, a);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        let m = disk.model().unwrap();
        // With nothing lost, the rename is there.
        m.after(Lost::Nothing, &after);
        assert!(after.join("s").exists() && !after.join("w").exists(), "Lost::Nothing lost the rename");
        // With all that no flush covered lost, the rename and its destination survive; the old name does not.
        let right = || {
            m.after(Lost::All, &after);
            after.join("s").exists() && !after.join("w").exists()
        };
        assert!(right(), "Lost::All lost the durable rename");
        LOST_RENAME.with(|p| p.set(true));
        let control = right();
        LOST_RENAME.with(|p| p.set(false));
        assert!(!control, "the planted lost rename was not detected");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
    /// A flush of the directory while a create's open is still under way doesn't cover the new name: the file is made only when the
    /// open ends, after the flush. A loss of all that no flush covered can take it away. A review, 29 December 2026: Lost::All kept it,
    /// so a recovery that fails there would have passed.
    #[test]
    fn a_flush_before_the_open_ends_does_not_keep_the_name() {
        let dir = std::env::temp_dir().join(format!("snowglob-model-flush-{}", std::process::id()));
        let (base, after) = (dir.with_extension("base"), dir.with_extension("after"));
        for d in [&dir, &base] {
            let _ = fs::remove_dir_all(d);
            fs::create_dir_all(d).unwrap();
        }
        let disk = Disk::new(Path::new("unused"), &dir, &base);
        let w = dir.join("w").to_str().unwrap().to_string();
        let d = dir.to_str().unwrap().to_string();
        let mut b = vec![];
        let a = note(&mut b, 4, 7, 0, w.len() as u64, w.as_bytes());
        let i = note(&mut b, 3, 0, 0, d.len() as u64, d.as_bytes());
        done(&mut b, i);
        done(&mut b, a);
        disk.f.write_all_at(&b, PG).unwrap();
        disk.f.write_all_at(&(b.len() as u64).to_le_bytes(), 0).unwrap();
        disk.model().unwrap().after(Lost::All, &after);
        assert!(!after.join("w").exists(), "a flush before the file was made kept its name");
        drop(disk);
        for d in [&dir, &base, &after] {
            let _ = fs::remove_dir_all(d);
        }
    }
}
