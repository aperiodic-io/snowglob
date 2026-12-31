//! inotify: an eventfd-like object with a list of watches and a queue of events.
//!
//! Events are made where our kernel changes files, by [`Machine::note`] (an inode, and its name in the directory that
//! holds it) and [`Machine::note_name`] (a name in a directory). Without any instance both return at once.
use crate::guest::Reach;
use std::collections::VecDeque;
use std::sync::Arc;

use snowglob_fs::{Errno, Ino, Kind};

use crate::guest::Iov;
use crate::kern::{Machine, Res, K};
use crate::state::*;
use crate::vfs::{AT_FDCWD, AT_SYMLINK_NOFOLLOW, O_CLOEXEC, O_NONBLOCK};

pub const ACCESS: u32 = 1;
pub const MODIFY: u32 = 2;
pub const ATTRIB: u32 = 4;
pub const CLOSE_WRITE: u32 = 8;
pub const CLOSE_NOWRITE: u32 = 0x10;
pub const OPEN: u32 = 0x20;
const MOVED_FROM: u32 = 0x40;
const MOVED_TO: u32 = 0x80;
pub const CREATE: u32 = 0x100;
pub const DELETE: u32 = 0x200;
const DELETE_SELF: u32 = 0x400;
const MOVE_SELF: u32 = 0x800;
const ALL: u32 = 0xfff;
const OVERFLOW: u32 = 0x4000;
const IGNORED: u32 = 0x8000;
const ONLYDIR: u32 = 0x100_0000;
const DONT_FOLLOW: u32 = 0x200_0000;
const MASK_CREATE: u32 = 0x1000_0000;
const MASK_ADD: u32 = 0x2000_0000;
const EXCL_UNLINK: u32 = 0x400_0000;
const ISDIR: u32 = 0x4000_0000;
const ONESHOT: u32 = 0x8000_0000;
/// As in /proc/sys/fs/inotify.
const QUEUE_MAX: usize = 16384;
const WATCHES_MAX: usize = 65536;
const INSTANCES_MAX: u32 = 128;

#[derive(Clone, Default)]
pub struct Inotify {
    /// (watch descriptor, inode, mask), by inode: every use of a file looks here, and editors watch thousands of directories.
    watches: Vec<(u32, Ino, u32)>,
    pub(crate) last: u32,
    /// Encoded events, oldest first.
    queue: VecDeque<Vec<u8>>,
    /// Host bytes of the queued events, kept up to date: a queue holds up to `QUEUE_MAX`, too many to add up at each call.
    /// Not part of a snapshot.
    bytes: usize,
}
/// What one queued event costs us.
fn cost(e: &[u8]) -> usize {
    e.len() + 32
}
impl crate::util::Codec for Inotify {
    fn enc(&self, w: &mut crate::util::W) {
        self.watches.enc(w);
        self.last.enc(w);
        self.queue.enc(w);
    }
    fn dec(r: &mut crate::util::R) -> Option<Self> {
        use crate::util::Codec;
        let (watches, last, queue): (_, _, VecDeque<Vec<u8>>) = (Codec::dec(r)?, Codec::dec(r)?, Codec::dec(r)?);
        Some(Inotify { watches, last, bytes: queue.iter().map(|e| cost(e)).sum(), queue })
    }
}
impl Inotify {
    /// The number of the next watch: one more than the last, and from 1 again after the greatest. One that is in use is passed over, as
    /// its events could not be told from the new ones.
    fn next_wd(&self) -> u32 {
        const MOST: u32 = i32::MAX as u32;
        let first = if self.last >= MOST { 1 } else { self.last + 1 };
        if !self.watches.iter().any(|w| w.0 == first) {
            return first;
        }
        let mut used: Vec<u32> = self.watches.iter().map(|w| w.0).collect();
        used.sort_unstable();
        let free = |from: u32| {
            let behind = used.iter().skip_while(|u| **u < from);
            from + behind.zip(from..).take_while(|(u, i)| *u == i).count() as u32
        };
        // At most `WATCHES_MAX` are in use, so behind 1 there is one.
        Some(free(first)).filter(|w| *w <= MOST).unwrap_or_else(|| free(1))
    }
    /// Watches are in order, with numbers that stand for one each, and what waits are events.
    pub(crate) fn sound(&self) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        let event = |e: &Vec<u8>| e.len() >= 16 && e[12..16] == (e.len() as u32 - 16).to_le_bytes();
        self.watches.is_sorted_by(|a, b| a.1 < b.1)
            && self.watches.iter().all(|w| (1..=i32::MAX as u32).contains(&w.0) && seen.insert(w.0))
            && self.queue.len() <= QUEUE_MAX + 1
            && self.queue.iter().all(event)
    }
    #[cfg(test)]
    pub(crate) fn with(watches: &[(u32, Ino)], queue: Vec<Vec<u8>>) -> Inotify {
        Inotify { watches: watches.iter().map(|w| (w.0, w.1, ALL)).collect(), last: 9, bytes: 0, queue: queue.into() }
    }
    pub(crate) fn queued(&self) -> usize {
        self.queue.len()
    }
    fn find(&self, ino: Ino) -> Result<usize, usize> {
        self.watches.binary_search_by_key(&ino, |w| w.1)
    }
    /// `full`: the machine has no room for more; the reader is told that events were lost, as for a long queue.
    fn push(&mut self, wd: u32, mask: u32, cookie: u32, name: &[u8], full: bool) -> bool {
        let full = full && self.bytes >= 4096;
        let (wd, mask, name) = match self.queue.len() {
            n if n < QUEUE_MAX && !full => (wd, mask, name),
            n if n <= QUEUE_MAX => (u32::MAX, OVERFLOW, &b""[..]),
            // The control of a test (PK_NOTEWAKE=1): a dropped event counts as new, as before the repair.
            _ => return dropped_is_new(),
        };
        let pad = if name.is_empty() { 0 } else { (name.len() + 1).next_multiple_of(16) };
        let mut e = Vec::with_capacity(16 + pad);
        [wd, mask, cookie, pad as u32].iter().for_each(|v| e.extend(v.to_le_bytes()));
        e.extend_from_slice(name);
        e.resize(16 + pad, 0);
        // An event equal to the last unread one says nothing new.
        if self.queue.back() == Some(&e) {
            return false;
        }
        self.bytes += cost(&e);
        self.queue.push_back(e);
        true
    }
}

impl Machine {
    /// The queued events and watches of all instances have the machine's share.
    fn inotify_full(&self) -> bool {
        let held: usize = self.eventfds.iter().filter_map(|e| e.1.notes.as_ref()).map(|n| n.bytes + n.watches.len() * 32).sum();
        held >= self.kernel_share()
    }
    /// Tell who watches one of these inodes, each with the name to give. The kernel's own events ignore the mask.
    fn tell(&mut self, mask: u32, cookie: u32, dir: bool, who: &[(Ino, &[u8])]) {
        let ids: Vec<u32> = self
            .eventfds
            .iter()
            .filter(|e| e.1.notes.as_ref().is_some_and(|n| who.iter().any(|w| n.find(w.0).is_ok())))
            .map(|e| e.0)
            .collect();
        for id in ids {
            let full = self.inotify_full();
            let Some(ev) = self.eventfds.get_mut(id) else { continue };
            let Some(n) = ev.notes.as_mut() else { continue };
            let mut new = 0;
            for (ino, name) in who {
                let Ok(at) = n.find(*ino) else { continue };
                let (wd, _, want) = n.watches[at];
                if want & mask & ALL == 0 || want & mask & EXCL_UNLINK != 0 {
                    continue;
                }
                new += n.push(wd, mask & !EXCL_UNLINK | if dir { ISDIR } else { 0 }, cookie, name, full) as u64;
                if want & ONESHOT != 0 {
                    new += n.push(wd, IGNORED, 0, b"", full) as u64;
                    n.watches.remove(at);
                }
            }
            if new > 0 {
                (ev.count, ev.gen) = (n.queue.len() as u64, ev.gen + new);
                self.wake(Chan::Event(id));
            }
        }
    }
    /// Something happened to `ino`: for those who watch it, and those who watch its directory.
    #[inline]
    pub fn note(&mut self, ino: Ino, mask: u32) {
        if self.inotifies != 0 {
            self.note_slow(ino, mask);
        }
    }
    #[cold]
    fn note_slow(&mut self, ino: Ino, mask: u32) {
        let dir = self.fs.stat(ino).is_ok_and(|s| s.kind == Kind::Dir);
        let at = self.fs.name_of(ino);
        match &at {
            Some((d, name)) if *d != ino => self.tell(mask, 0, dir, &[(*d, name), (ino, b"")]),
            _ => {
                // The control of `unlinked_close` (abi.rs): PK_NAMELESSQUIET=1 tells the directory nothing of a file that lost its name.
                let quiet = snowglob_flurry::mem::switch("PK_NAMELESSQUIET").is_ok();
                if let Some(((_, d), (name, _))) = self.nameless.iter().find(|n| n.0 .0 == ino).cloned().filter(|_| !quiet) {
                    self.tell(mask | EXCL_UNLINK, 0, dir, &[(d, &name)]);
                }
                self.tell(mask, 0, dir, &[(ino, b"")])
            }
        }
    }
    pub fn note_self(&mut self, ino: Ino, mask: u32) {
        if self.inotifies != 0 {
            self.tell(mask, 0, false, &[(ino, b"")]);
        }
    }
    /// A name in a directory came or went. `ino`: what it named.
    #[inline]
    pub fn note_name(&mut self, dir: Ino, name: &[u8], isdir: bool, mask: u32) {
        if self.inotifies != 0 {
            self.tell(mask, 0, isdir, &[(dir, trim(name))]);
        }
    }
    /// `ino` lost a name. If that was the last, and nobody has it open, it is gone, and so are its watches.
    pub fn note_unlinked(&mut self, ino: Ino, isdir: bool, (d, name): (Ino, &[u8])) {
        // While it is open, its folder still hears of it, by its old name, and so does who asks /proc.
        self.keep_name(ino, d, trim(name));
        if self.inotifies == 0 {
            return;
        }
        if !isdir {
            self.tell(ATTRIB, 0, false, &[(ino, b"")]);
        }
        self.note_gone(ino);
    }
    /// The name `ino` had in folder `d` (0: none), if it lives on without one.
    pub fn keep_name(&mut self, ino: Ino, d: Ino, name: &[u8]) {
        const MOST: usize = 1024;
        if !self.fs.stat(ino).is_ok_and(|s| s.nlink == 0) {
            return;
        }
        let path = if d == 0 { vec![] } else { self.fs.path_of(d).unwrap_or_default() };
        let (fs, v) = (&self.fs, Arc::make_mut(&mut self.nameless));
        if v.len() >= MOST {
            // Numbers of files are not used again, so what is over can stay until now.
            v.retain(|n| fs.stat(n.0 .0).is_ok());
            v.drain(..v.len().saturating_sub(MOST / 2));
        }
        v.push(((ino, d), (name.to_vec(), path)));
    }
    pub fn note_gone(&mut self, ino: Ino) {
        if self.inotifies == 0 || self.fs.stat(ino).is_ok() {
            return;
        }
        if self.nameless.iter().any(|n| n.0 .0 == ino) {
            Arc::make_mut(&mut self.nameless).retain(|n| n.0 .0 != ino);
        }
        self.tell(DELETE_SELF, 0, false, &[(ino, b"")]);
        for id in self.eventfds.iter().filter(|e| e.1.notes.is_some()).map(|e| e.0).collect::<Vec<_>>() {
            let Some(ev) = self.eventfds.get_mut(id) else { continue };
            let Some(n) = ev.notes.as_mut() else { continue };
            let Ok(at) = n.find(ino) else { continue };
            let wd = n.watches.remove(at).0;
            // Nobody is told of an event that a full queue didn't take.
            if n.push(wd, IGNORED, 0, b"", false) {
                (ev.count, ev.gen) = (n.queue.len() as u64, ev.gen + 1);
                self.wake(Chan::Event(id));
            }
        }
    }
    pub fn note_moved(&mut self, from: (Ino, &[u8]), to: (Ino, &[u8]), ino: Ino) {
        if self.inotifies == 0 {
            return;
        }
        self.cookie = self.cookie.wrapping_add(1).max(1);
        let (c, dir) = (self.cookie, self.fs.stat(ino).is_ok_and(|s| s.kind == Kind::Dir));
        self.tell(MOVED_FROM, c, dir, &[(from.0, trim(from.1))]);
        self.tell(MOVED_TO, c, dir, &[(to.0, trim(to.1))]);
        self.tell(MOVE_SELF, 0, false, &[(ino, b"")]);
    }
}
fn trim(n: &[u8]) -> &[u8] {
    &n[..n.iter().rposition(|c| *c != b'/').map_or(0, |i| i + 1)]
}

impl K<'_> {
    pub fn sys_inotify_init(&mut self, flags: u32) -> Res {
        if flags & !(O_CLOEXEC | O_NONBLOCK) != 0 {
            return Err(Errno::EINVAL);
        }
        if self.m.inotifies >= INSTANCES_MAX {
            return Err(Errno::EMFILE);
        }
        let e = self.m.eventfds.insert(EventFd { notes: Some(Box::default()), ..Default::default() });
        // Counted before, as one that finds no free number is dropped, and taken off, like any other. Without that the
        // count reaches 0 while others still watch, and they are told of nothing any more.
        self.m.inotifies += 1;
        let r = self.new_obj(FileKind::Event(e), flags & O_NONBLOCK, flags & O_CLOEXEC != 0);
        if r == Err(Errno::ENFILE) {
            self.m.inotifies -= 1; // it never became a file
        }
        r
    }
    fn notes(&mut self, fd: u64) -> Result<(u32, &mut EventFd), Errno> {
        let FileKind::Event(e) = self.file(fd)?.1.kind else { return Err(Errno::EINVAL) };
        self.m.eventfds.get_mut(e).filter(|e| e.notes.is_some()).map(|v| (e, v)).ok_or(Errno::EINVAL)
    }
    pub fn sys_inotify_add(&mut self, fd: u64, path: u64, mask: u32) -> Res {
        // Any bit that means something, as on Linux.
        if mask & 0xf700_efff == 0 || mask & !0xf700_efff != 0 {
            return Err(Errno::EINVAL);
        }
        self.file(fd)?;
        if mask & MASK_ADD != 0 && mask & MASK_CREATE != 0 {
            return Err(Errno::EINVAL);
        }
        self.notes(fd)?;
        let ino = self.at_ino(AT_FDCWD as i64 as u64, path, if mask & DONT_FOLLOW != 0 { AT_SYMLINK_NOFOLLOW } else { 0 })?;
        if mask & ONLYDIR != 0 && self.m.fs.stat(ino)?.kind != Kind::Dir {
            return Err(Errno::ENOTDIR);
        }
        let c = self.cred();
        self.m.fs.access(ino, 4, &c)?;
        let keep = mask & (ALL | ONESHOT | EXCL_UNLINK);
        let full = self.m.inotify_full();
        let n = self.notes(fd)?.1.notes.as_mut().ok_or(Errno::EINVAL)?;
        let at = n.find(ino);
        if let Ok(i) = at {
            let w = &mut n.watches[i];
            if mask & MASK_CREATE != 0 {
                return Err(Errno::EEXIST);
            }
            w.2 = if mask & MASK_ADD != 0 { w.2 | keep } else { keep };
            return Ok(w.0 as u64);
        }
        // A new watch takes memory of ours; an instance with few gets one even when the share is used up.
        if n.watches.len() >= WATCHES_MAX || at.is_err() && full && n.watches.len() >= 64 {
            return Err(Errno::ENOSPC);
        }
        n.last = n.next_wd();
        n.watches.insert(at.unwrap_or_else(|i| i), (n.last, ino, keep));
        Ok(n.last as u64)
    }
    pub fn sys_inotify_rm(&mut self, fd: u64, wd: u32) -> Res {
        let (id, ev) = self.notes(fd)?;
        let n = ev.notes.as_mut().ok_or(Errno::EINVAL)?;
        let i = n.watches.iter().position(|w| w.0 == wd).ok_or(Errno::EINVAL)?;
        n.watches.remove(i);
        if n.push(wd, IGNORED, 0, b"", false) {
            (ev.count, ev.gen) = (n.queue.len() as u64, ev.gen + 1);
            self.m.wake(Chan::Event(id));
        }
        Ok(0)
    }
    /// As many whole events as fit, into each place by itself. An event leaves the queue before it is copied, as on Linux: the one that
    /// can't be delivered is lost, and no other.
    pub fn read_notes(&mut self, e: u32, iov: &Iov, nb: bool) -> Res {
        let mut done = 0;
        for (va, len) in iov.apart() {
            let mut at = 0;
            loop {
                let ev = self.m.eventfds.get_mut(e).ok_or(Errno::EBADF)?;
                let n = ev.notes.as_mut().ok_or(Errno::EINVAL)?;
                let fits = n.queue.front().map(|f| at + f.len() as u64 <= len);
                if fits != Some(true) {
                    if done + at > 0 {
                        break;
                    }
                    return Err(match fits {
                        Some(_) => Errno::EINVAL,
                        None if nb => Errno::EAGAIN,
                        None => self.block_on(Chan::Event(e)),
                    });
                }
                let event = n.queue.pop_front().unwrap_or_default();
                n.bytes -= cost(&event);
                ev.count = n.queue.len() as u64;
                match self.put(va.wrapping_add(at), &event) {
                    Ok(()) => at += event.len() as u64,
                    // Linux tells of what earlier places got, but not of what this one got.
                    Err(_) if done > 0 => return Ok(done),
                    Err(e) => return Err(e),
                }
            }
            done += at;
            if at != len {
                break;
            }
        }
        self.cpu.icount += done >> crate::kern::COPY_SHIFT;
        Ok(done)
    }
    /// For FIONREAD.
    pub fn notes_len(&self, e: u32) -> Option<usize> {
        Some(self.m.eventfds.get(e)?.notes.as_ref()?.queue.iter().map(Vec::len).sum())
    }
    /// For /proc/PID/fdinfo, the newest first as on Linux.
    pub fn notes_info(&self, e: u32) -> String {
        let mut w = self.m.eventfds.get(e).and_then(|e| e.notes.as_ref()).map_or(vec![], |n| n.watches.clone());
        w.sort_by_key(|w| std::cmp::Reverse(w.0));
        w.iter().map(|(wd, ino, mask)| format!("inotify wd:{wd:x} ino:{ino:x} sdev:1 mask:{mask:x} ignored_mask:0 \n")).collect()
    }
    /// A file with several names tells the directory of the one it was reached by.
    pub fn reached_by(&mut self, base: Loc, path: &[u8], follow: bool, l: Loc) {
        if self.m.inotifies == 0 || !self.m.is_plain(self.fsc().root) {
            return;
        }
        let (At::Fs(b), At::Fs(ino)) = (base.at, l.at) else { return };
        if !self.m.fs.stat(ino).is_ok_and(|s| s.kind != Kind::Dir && (s.nlink > 1 || self.m.fs.name_of(ino).is_none())) {
            return;
        }
        let c = self.cred();
        let at =
            if follow { self.m.fs.resolve_create(b, path, &c).map(|t| (t.dir, t.name)) } else { self.m.fs.resolve_parent(b, path, &c) };
        if let Ok((d, n)) = at {
            if self.m.fs.lookup(d, &n, &c) == Ok(ino) {
                self.m.fs.named(ino, d, trim(&n));
            }
        }
    }
}
#[test]
fn numbers_of_watches_are_never_shared() {
    const MOST: u32 = i32::MAX as u32;
    let next = |last, used: &[u32]| {
        let watches = used.iter().enumerate().map(|(i, wd)| (*wd, i as Ino + 1, ALL)).collect();
        Inotify { watches, last, ..Default::default() }.next_wd()
    };
    assert_eq!(next(0, &[]), 1);
    assert_eq!(next(7, &[3, 7]), 8);
    assert_eq!(next(7, &[]), 8); // not used again at once
    assert_eq!(next(MOST - 1, &[1]), MOST);
    assert_eq!(next(MOST, &[]), 1);
    assert_eq!(next(MOST, &[MOST, 2, 1, 4]), 3);
    assert_eq!(next(3, &[5, 4, 7]), 6);
    assert_eq!(next(MOST - 2, &[MOST, MOST - 1, 1, 3]), 2);
}

/// PK_NOTEWAKE=1, the control of `inotify_events`: an event that a full queue didn't take still wakes and counts.
fn dropped_is_new() -> bool {
    static NEW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NEW.get_or_init(|| snowglob_flurry::mem::switch("PK_NOTEWAKE").is_ok())
}
