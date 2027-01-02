//! Mounts and paths. There is one tree of files, and trees of their own for each tmpfs; a mount shows a part of one at a
//! place of another mount. A mount namespace is a set of mounts with its own ids. Changes never spread from one
//! namespace to another: everything is private, and MS_SHARED is refused.
use crate::codec;
use crate::kern::*;
use crate::nspace::*;
use crate::state::*;
use crate::vfs::*;
use snowglob_fs::{cap, Errno, Ino, Kind, ROOT};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

pub const TMPFS: u8 = 0;
pub const PROC: u8 = 1;
pub const DEVPTS: u8 = 2;
pub const CGROUP: u8 = 3;
const TYPES: [&str; 4] = ["tmpfs", "proc", "devpts", "cgroup2"];
/// In no namespace: unmounted, but something inside is still in use.
const NONE: u32 = u32::MAX;
const MOUNT_MAX: usize = 8192;
/// In one namespace: a stack of them costs time at every path that crosses it.
const MOUNT_NS_MAX: usize = 1024;

pub const MS_RDONLY: u32 = 1;
pub const MS_NOSUID: u32 = 2;
pub const MS_NODEV: u32 = 4;
pub const MS_NOEXEC: u32 = 8;
const MS_REMOUNT: u32 = 32;
pub const MS_NOATIME: u32 = 1 << 10;
pub const MS_NODIRATIME: u32 = 1 << 11;
const MS_BIND: u32 = 1 << 12;
const MS_MOVE: u32 = 1 << 13;
const MS_REC: u32 = 1 << 14;
const MS_SILENT: u32 = 1 << 15;
const MS_UNBINDABLE: u32 = 1 << 17;
const MS_PRIVATE: u32 = 1 << 18;
const MS_SLAVE: u32 = 1 << 19;
const MS_SHARED: u32 = 1 << 20;
pub const MS_RELATIME: u32 = 1 << 21;
pub const MS_STRICTATIME: u32 = 1 << 24;
const ATIMES: u32 = MS_NOATIME | MS_NODIRATIME | MS_RELATIME;
const KEPT: u32 = MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC;

const DEV_FIRST: u32 = 0x15;
/// The initial mounts.
pub const M_ROOT: u32 = 0;
const CGROUP_DEV: u32 = 0x17;
const SHM_DEV: u32 = 0x18;
/// The first number of a file system mounted in the machine.
const DEV_NEW: u32 = 0x20;

#[derive(Clone)]
pub struct Mount {
    pub ns: u32,
    /// Itself for a mount that hangs nowhere.
    pub parent: u32,
    pub point: At,
    pub root: At,
    /// Root of the whole tree that `root` is in.
    pub top: Ino,
    pub flags: u32,
    /// Flags that this namespace may not take away, because its maker could not have.
    pub locked: u32,
    /// Copied from a more powerful namespace: may not be unmounted alone, which would show what is below.
    pub fixed: bool,
    pub kind: u8,
    pub dev: u32,
    /// For PROC: whose processes it shows.
    pub pidns: u32,
    /// The user namespace that made the tree.
    pub user: u32,
    pub source: Arc<[u8]>,
    /// For DEVPTS: mode of the terminals.
    pub mode: u32,
    /// The mount this was copied from; for `move_fsc` right after.
    pub from: u32,
}
impl Mount {
    /// Shows a part of the machine's first tree.
    pub fn is_first(&self) -> bool {
        self.dev == DEV_FIRST
    }
}
codec!(struct Mount { ns, parent, point, root, top, flags, locked, fixed, kind, dev, pidns, user, source, mode, from });

#[derive(Clone)]
pub struct MntNs {
    pub user: u32,
    pub serial: u32,
    pub root: u32,
    /// Only the initial mounts: paths need no look at the table.
    pub plain: bool,
}
codec!(struct MntNs { user, serial, root, plain });

/// Working folder, root and umask, which processes made with CLONE_FS share.
#[derive(Clone)]
pub struct FsCtx {
    pub users: u32,
    pub cwd: Loc,
    pub root: Loc,
    pub umask: u32,
}
codec!(struct FsCtx { users, cwd, root, umask });

/// What is mounted on a place, found when first asked for after a change.
#[derive(Default)]
pub struct Over(std::sync::OnceLock<Places>);
/// With a fixed hash: nothing in a machine depends on the host's random numbers.
type Places = std::collections::HashMap<(u32, At), u32, std::hash::BuildHasherDefault<std::hash::DefaultHasher>>;
impl Clone for Over {
    fn clone(&self) -> Over {
        Over::default()
    }
}
impl Over {
    fn forget(&mut self) {
        self.0 = Default::default();
    }
}

/// Who follows a path: what /proc/self and permissions depend on.
#[derive(Clone, Copy)]
pub struct Me {
    pub pid: u32,
    pub tid: u32,
}

impl Machine {
    pub fn first_mounts(&mut self) {
        let m = |parent, point, root, kind, dev, source: &[u8], flags| Mount {
            ns: 0,
            parent,
            point,
            root,
            top: ROOT,
            flags,
            locked: 0,
            fixed: false,
            kind,
            dev,
            pidns: 0,
            user: 0,
            source: source.into(),
            mode: 0,
            from: 0,
        };
        let sys = KEPT & !MS_RDONLY | MS_RELATIME;
        let i = self.proc_ino;
        self.mounts.insert(m(0, At::Fs(ROOT), At::Fs(ROOT), TMPFS, DEV_FIRST, b"overlay", MS_RELATIME));
        self.mounts.insert(m(0, At::Fs(i), At::Proc(P::Root), PROC, 0x16, b"proc", sys));
        if let Ok(c) = self.fs.resolve(ROOT, b"/sys/fs/cgroup", true, &snowglob_fs::Cred::root()) {
            self.mounts.insert(m(0, At::Fs(c), At::Fs(c), CGROUP, CGROUP_DEV, b"cgroup2", sys | MS_RDONLY));
        }
        if let Some(s) = self.fs.resolve(ROOT, b"/dev/shm", true, &snowglob_fs::Cred::root()).ok().filter(|&s| snowglob_fs::in_memory(s)) {
            self.mounts.insert(m(0, At::Fs(s), At::Fs(s), TMPFS, SHM_DEV, b"shm", MS_RELATIME));
        }
        self.mntns.insert(MntNs { user: 0, serial: 0xf000_0001, root: 0, plain: true });
        for id in 0..self.mounts.len() as u32 {
            self.hold_mount(id);
        }
        // Loop-free by itself: nothing else refers to the mounts of the first namespace.
    }
    fn hold_mount(&mut self, id: u32) {
        self.over.forget();
        let Some((r, p)) = self.mounts.get(id).map(|m| (m.root, m.point)) else { return };
        self.hold(r);
        self.hold(p);
    }
    pub fn hold(&mut self, a: At) {
        if let At::Fs(i) = a {
            self.fs.incref(i);
        }
    }
    pub fn unhold(&mut self, a: At) {
        if let At::Fs(i) = a {
            self.fs.decref(i);
        }
    }
    pub fn mnt_flags(&self, m: u32) -> u32 {
        // Device files in a tmpfs that a user namespace made are nothing but names; that is no flag anyone sees.
        self.mounts.get(m).map_or(0, |m| m.flags | if m.kind == TMPFS && m.user != 0 { MS_NODEV } else { 0 })
    }
    /// `EROFS` if the mount may not be written through.
    pub fn rw(&self, m: u32) -> Result<(), Errno> {
        if self.mnt_flags(m) & MS_RDONLY != 0 {
            Err(Errno::EROFS)
        } else {
            Ok(())
        }
    }
    pub fn dev_of(&self, m: u32) -> u64 {
        self.mounts.get(m).map_or(0x15, |m| m.dev as u64)
    }
    /// The device number of a new file system: the lowest that no mount has, as Linux gives them out again. So mounting and
    /// unmounting over and over never runs a number round to that of a mount in use; with at most `MOUNT_MAX` mounts the
    /// numbers stay below `DEV_NEW + MOUNT_MAX`, far below the 2^20 minors that Linux has.
    fn free_dev(&self) -> u32 {
        let used: BTreeSet<u32> = self.mounts.iter().map(|m| m.1.dev).collect();
        (DEV_NEW..).find(|d| !used.contains(d)).unwrap_or(DEV_NEW)
    }

    // ---- working folder and root ----
    /// The fs context of a process, as /proc shows it: its leader thread's, or the first that is left.
    pub fn fsc(&self, p: &Proc) -> &FsCtx {
        let t = self.leader_task(p).expect("fs context");
        self.fscs.get(t.fsc).expect("fs context")
    }
    /// The same of the thread `tid`, or of the process for 0.
    pub fn fsc_of(&self, p: &Proc, tid: u32) -> Option<&FsCtx> {
        self.fscs.get(self.shown_task(p, tid)?.fsc)
    }
    pub fn new_fsc(&mut self, c: FsCtx) -> u32 {
        self.hold(c.cwd.at);
        self.hold(c.root.at);
        self.fscs.insert(FsCtx { users: 1, ..c })
    }
    pub fn drop_fsc(&mut self, id: u32) {
        let Some(c) = self.fscs.get_mut(id) else { return };
        c.users = c.users.saturating_sub(1);
        if c.users == 0 {
            if let Some(c) = self.fscs.remove(id) {
                self.unhold(c.cwd.at);
                self.unhold(c.root.at);
            }
        }
    }
    /// After the process got a copy of its mounts: stay at the same places in the copy.
    pub fn move_fsc(&mut self, id: u32, old: u32, new: u32) {
        let to = |l: Loc| {
            if self.mounts.get(l.m).is_none_or(|m| m.ns != old) {
                return l;
            }
            let hit = self.mounts.iter().find(|(_, x)| x.ns == new && x.from == l.m).map(|x| x.0);
            Loc { m: hit.unwrap_or(l.m), ..l }
        };
        let Some((cwd, root)) = self.fscs.get(id).map(|c| (to(c.cwd), to(c.root))) else { return };
        if let Some(c) = self.fscs.get_mut(id) {
            (c.cwd, c.root) = (cwd, root);
        }
    }

    // ---- the mounts of a namespace ----
    fn in_ns(&self, ns: u32) -> Vec<u32> {
        self.mounts.iter().filter(|m| m.1.ns == ns).map(|m| m.0).collect()
    }
    /// The mounts that hang on each mount.
    fn kids(&self) -> BTreeMap<u32, Vec<u32>> {
        let mut v = BTreeMap::<u32, Vec<u32>>::new();
        self.mounts.iter().filter(|(k, m)| m.parent != *k).for_each(|(k, m)| v.entry(m.parent).or_default().push(k));
        v
    }
    /// `id` and everything mounted on it, parents first.
    fn below(&self, id: u32) -> Vec<u32> {
        let (mut v, kids) = (vec![id], self.kids());
        let mut i = 0;
        while i < v.len() {
            let up = v[i];
            v.extend(kids.get(&up).into_iter().flatten());
            i += 1;
        }
        v
    }
    /// The mounts in namespaces `ns`, and the ones that a file, a folder or a program in use belongs to.
    pub fn live_mounts(&self, ns: &BTreeSet<u32>) -> BTreeSet<u32> {
        let mut v: BTreeSet<u32> = self.mounts.iter().filter(|m| ns.contains(&m.1.ns)).map(|m| m.0).collect();
        for (_, f) in self.files.iter() {
            v.insert(f.m);
            if let FileKind::Path(l) = f.kind {
                v.insert(l.m);
            }
        }
        self.fscs.iter().for_each(|(_, c)| v.extend([c.cwd.m, c.root.m]));
        self.procs.iter().for_each(|(_, p)| v.extend([p.exe_m]));
        // A mapping holds a file that was opened for writing, and so its mount.
        self.mms.iter().for_each(|(_, mm)| v.extend(mm.vmas().iter().filter_map(|x| x.mnt.checked_sub(1))));
        // What still hangs on an unmounted one lasts as long as that, but not the other way round.
        let kids = self.kids();
        let mut todo: Vec<u32> = v.iter().copied().collect();
        while let Some(p) = todo.pop() {
            for &i in kids.get(&p).into_iter().flatten() {
                if self.is_off(i) && v.insert(i) {
                    todo.push(i);
                }
            }
        }
        v
    }
    pub fn drop_mounts(&mut self, keep: &BTreeSet<u32>, ns: &BTreeSet<u32>) {
        self.over.forget();
        let gone: BTreeSet<u32> = self.mounts.iter().map(|m| m.0).filter(|m| !keep.contains(m)).collect();
        let mut tops = BTreeSet::new();
        for &id in &gone {
            if let Some(m) = self.mounts.remove(id) {
                self.unhold(m.root);
                self.unhold(m.point);
                tops.insert(m.top);
            }
        }
        let alone: Vec<(u32, At)> = self.mounts.iter().filter(|(_, m)| gone.contains(&m.parent)).map(|(i, m)| (i, m.root)).collect();
        alone.into_iter().for_each(|(i, root)| self.hang(i, i, root));
        for &t in &tops {
            if t != ROOT && !self.mounts.iter().any(|m| m.1.top == t) {
                self.fs.drop_root(t);
            }
        }
        for n in self.mntns.iter().map(|n| n.0).filter(|n| !ns.contains(n)).collect::<Vec<_>>() {
            self.mntns.remove(n);
        }
    }
    /// The mounts of namespaces that are not in `ns` any more come apart, as by a lazy unmount.
    pub fn end_mntns(&mut self, ns: &BTreeSet<u32>) {
        let old: Vec<u32> = self.mntns.iter().filter(|(i, _)| !ns.contains(i)).map(|(_, n)| n.root).collect();
        old.into_iter().for_each(|r| self.detach(r));
    }
    fn hang(&mut self, id: u32, parent: u32, point: At) {
        self.over.forget();
        self.hold(point);
        let Some(m) = self.mounts.get_mut(id) else { return };
        let was = std::mem::replace(&mut m.point, point);
        m.parent = parent;
        self.unhold(was);
    }
    /// Take a mount and all below it out of its namespace. Fixed ones stay where they hang, so that a file still open
    /// there does not show what they cover.
    fn detach(&mut self, id: u32) {
        for x in self.below(id) {
            let Some(m) = self.mounts.get_mut(x) else { continue };
            m.ns = NONE;
            if x == id || !m.fixed {
                let root = m.root;
                self.hang(x, x, root);
            }
        }
    }
    /// The files and folders that something is mounted on in this namespace.
    pub fn points(&self, ns: u32) -> Vec<Ino> {
        let on = |(k, m): (u32, &Mount)| if let (At::Fs(i), true) = (m.point, m.parent != k && m.ns == ns) { Some(i) } else { None };
        self.mounts.iter().filter_map(on).collect()
    }
    /// Unmounted, and there only as long as something in it is used.
    pub fn is_off(&self, m: u32) -> bool {
        self.mounts.get(m).is_some_and(|m| m.ns == NONE)
    }
    /// Its name is gone: mounts on it in other namespaces come off, as in Linux. Mounts are on a file here, not on one of
    /// its names; while it has another, they stay, or what they cover would show under that one.
    pub fn unmount_on(&mut self, i: Ino) {
        if self.fs.stat(i).is_ok_and(|s| s.kind != Kind::Dir && s.nlink > 0) {
            return;
        }
        if self.mntns.len() > 1 && i != 0 {
            let on: Vec<u32> = self.mounts.iter().filter(|(k, m)| m.point == At::Fs(i) && m.parent != *k).map(|m| m.0).collect();
            on.into_iter().for_each(|x| self.detach(x));
        }
    }

    /// The process `pid` was reaped, or only its thread `tid` if that is not 0: what is mounted on their places in /proc comes off
    /// in every namespace, as by a lazy unmount, as Linux forgets those entries. Else a process that gets the number later would
    /// find somebody else's mount on its own folder.
    pub fn unmount_on_proc(&mut self, pid: u32, tid: u32) {
        let on = |m: &Mount| match m.point {
            At::Proc(p) => p.whose().is_some_and(|(p, t)| p == pid && (tid == 0 || t == tid)),
            At::Fs(_) => false,
        };
        let gone: Vec<u32> = self.mounts.iter().filter(|(k, m)| m.parent != *k && m.ns != NONE && on(m)).map(|m| m.0).collect();
        if !gone.is_empty() {
            gone.into_iter().for_each(|x| self.detach(x));
            self.sweep();
        }
    }

    // ---- following paths ----
    /// What is mounted on this place, if anything, and on that.
    pub fn onto(&self, mut l: Loc) -> Loc {
        let over =
            self.over.0.get_or_init(|| self.mounts.iter().filter(|(i, m)| m.parent != *i).map(|(i, m)| ((m.parent, m.point), i)).collect());
        while let Some(m) = over.get(&(l.m, l.at)).and_then(|&i| self.mounts.get(i).map(|m| Loc { m: i, at: m.root })) {
            l = m;
        }
        l
    }
    fn up(&self, mut l: Loc, root: Loc) -> Result<Loc, Errno> {
        loop {
            if l == root {
                return Ok(l);
            }
            let m = self.mounts.get(l.m).ok_or(Errno::ENOENT)?;
            if l.at != m.root {
                break;
            }
            if m.parent == l.m {
                return Ok(l);
            }
            l = Loc { m: m.parent, at: m.point };
        }
        let m = self.mounts.get(l.m).ok_or(Errno::ENOENT)?;
        Ok(match (l.at, m.root) {
            (At::Fs(i), At::Fs(top)) => {
                let up = self.fs.lookup(i, b"..", &snowglob_fs::Cred::root())?;
                // A folder that was moved out of what the mount shows has no way back to its root, and none out either.
                if m.root != At::Fs(m.top) && !self.fs.is_above(top, up) {
                    return Err(Errno::ENOENT);
                }
                Loc::fs(l.m, up)
            }
            (At::Proc(p), _) => Loc { m: l.m, at: At::Proc(self.proc_up(p)) },
            _ => return Err(Errno::ENOENT),
        })
    }
    /// Sees the files of the machine as they are: only the first mounts, and no other root.
    pub fn whole_view(&self, p: &Proc) -> bool {
        self.is_plain(self.fsc(p).root)
    }
    /// Only the initial mounts are there for someone with this root.
    pub fn is_plain(&self, root: Loc) -> bool {
        root == Loc::fs(M_ROOT, ROOT) && self.mntns.get(0).is_some_and(|n| n.plain)
    }
    /// The place of a file `i` that was reached with only the initial mounts there, found as a name in the folder `d` (`d` is `i`
    /// for a folder asked about by itself): what is in memory is in /dev/shm, and what lies below /sys/fs/cgroup is in the
    /// read-only cgroup mount there. Unlike the real /proc, the folder it covers is not empty, so a path into it doesn't fail on the
    /// way and find the mount that way. A folder has one parent, which tells; a file is decided by the folder its path names: its
    /// parent is the folder of its newest link, which may lie on the other side, also once that name is gone.
    pub fn first(&self, d: Ino, i: Ino) -> Loc {
        if snowglob_fs::in_memory(i) {
            let shm = self.mounts.iter().find(|m| m.1.dev == SHM_DEV).map(|m| m.0);
            return Loc::fs(shm.unwrap_or(M_ROOT), i);
        }
        // The initial mounts have the first numbers; once unmounted, it is in no namespace.
        let cgroup = (0..4)
            .find_map(|id| self.mounts.get(id).filter(|m| m.ns == 0 && m.kind == CGROUP && m.dev == CGROUP_DEV).map(|m| (id, m.root)));
        let Some((id, At::Fs(top))) = cgroup else { return Loc::fs(M_ROOT, i) };
        let by = if self.fs.stat(i).is_ok_and(|s| s.kind == Kind::Dir) { i } else { d };
        Loc::fs(if self.fs.is_above(top, by) { id } else { M_ROOT }, i)
    }
    /// Follow a path for a process, or for one that is yet to be.
    pub fn find_path(&self, me: Me, cred: &snowglob_fs::Cred, root: Loc, base: Loc, path: &[u8], follow: bool) -> Result<Loc, Errno> {
        if let (Loc { m: M_ROOT, at: At::Fs(b) }, true) = (base, self.is_plain(root)) {
            if !path.starts_with(b"/proc") {
                match self.fs.resolve_in(b, path, follow, cred) {
                    Ok((d, i)) if i != self.proc_ino => return Ok(self.first(d, i)),
                    // The real /proc is empty, so a path through it fails this way.
                    Ok(_) | Err(Errno::ENOENT) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        self.walk(me, cred, root, base, path, follow)
    }
    fn walk(&self, me: Me, cred: &snowglob_fs::Cred, root: Loc, base: Loc, path: &[u8], follow: bool) -> Result<Loc, Errno> {
        if path.is_empty() {
            return Err(Errno::ENOENT);
        }
        let split = |p: &[u8]| -> Vec<Vec<u8>> {
            let mut v: Vec<Vec<u8>> = p.split(|&b| b == b'/').filter(|c| !c.is_empty()).map(|c| c.to_vec()).collect();
            // A trailing slash demands a directory, and follows a final symlink.
            if p.last() == Some(&b'/') {
                v.push(b".".to_vec());
            }
            v
        };
        let mut cur = if path[0] == b'/' { root } else { base };
        let mut todo: VecDeque<Vec<u8>> = split(path).into();
        let mut links = 0;
        while let Some(c) = todo.pop_front() {
            if c.len() > snowglob_fs::NAME_MAX {
                return Err(Errno::ENAMETOOLONG);
            }
            let next = match cur.at {
                // The lookup also checks the permission to search.
                At::Fs(d) => {
                    let i = self.fs.lookup(d, &c, cred)?;
                    match &c[..] {
                        b"." => cur,
                        b".." => self.onto(self.up(cur, root)?),
                        _ => self.onto(Loc::fs(cur.m, i)),
                    }
                }
                // The folder of a process that has ended, which some take for a root because it leads nowhere.
                At::Proc(P::FdDir(i, _) | P::FdInfoDir(i, _)) if self.procs.get(i).is_none_or(|p| p.exit.is_some()) => {
                    return Err(Errno::ESRCH)
                }
                At::Proc(p) if c == b".." => {
                    if self.proc_kind(p) != Kind::Dir {
                        return Err(Errno::ENOTDIR);
                    }
                    self.onto(self.up(cur, root)?)
                }
                At::Proc(p) => self.onto(Loc { m: cur.m, at: At::Proc(self.proc_lookup(me, cur.m, p, &c)?) }),
            };
            if todo.is_empty() && !follow {
                return Ok(next);
            }
            let target = match next.at {
                At::Fs(i) if self.fs.stat(i)?.kind == Kind::Symlink => self.fs.readlink(i)?.to_vec(),
                At::Proc(p) => {
                    cur = self.proc_follow(me, next.m, p)?.unwrap_or(next);
                    continue;
                }
                _ => {
                    cur = next;
                    continue;
                }
            };
            links += 1;
            if links > snowglob_fs::MAX_SYMLINKS || todo.len() > 4096 {
                return Err(Errno::ELOOP);
            }
            if target.first() == Some(&b'/') {
                cur = root;
            }
            for c in split(&target).into_iter().rev() {
                todo.push_front(c);
            }
        }
        Ok(cur)
    }
    /// The path of a place as seen from `root`. The flag says whether `root` is above it; if not, the path is from
    /// wherever the way up ends.
    pub fn path_seen(&self, mut l: Loc, root: Loc) -> Result<(Vec<u8>, bool), Errno> {
        let mut out: Vec<u8> = vec![];
        let mut add = |p: Vec<u8>| {
            if p != b"/" {
                out.splice(0..0, p);
            }
        };
        let mut seen = false;
        for _ in 0..=self.mounts.len() {
            let m = self.mounts.get(l.m).ok_or(Errno::ENOENT)?;
            let from = |top: At| match (l.at, top) {
                (At::Fs(i), At::Fs(t)) => self.fs.path_under(i, t),
                (At::Proc(p), At::Proc(t)) => {
                    let (p, t) = (self.proc_path(m.pidns, p), self.proc_path(m.pidns, t));
                    Ok(match p.strip_prefix(&t[..]).filter(|r| r.is_empty() || r[0] == b'/') {
                        Some(r) if !r.is_empty() => (r.to_vec(), true),
                        _ if t == b"/" => (p, true),
                        r => (b"/".to_vec(), r.is_some()),
                    })
                }
                _ => Ok((b"/".to_vec(), false)),
            };
            if l.m == root.m {
                let (p, ok) = from(root.at)?;
                if ok {
                    add(p);
                    seen = true;
                    break;
                }
            }
            let (p, inside) = from(m.root)?;
            add(p);
            if m.parent == l.m || !inside {
                break;
            }
            l = Loc { m: m.parent, at: m.point };
        }
        Ok((if out.is_empty() { b"/".to_vec() } else { out }, seen))
    }
    /// The name a file had that lives on without one, as Linux shows it; `see` gives the path of its folder.
    pub fn old_name(&self, i: Ino, see: impl Fn(Ino) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
        let ((_, d), (name, path)) = self.nameless.iter().rev().find(|n| n.0 .0 == i)?;
        let mut p = if *d == 0 { vec![] } else { see(*d).unwrap_or(path.clone()) };
        if p.last() != Some(&b'/') {
            p.push(b'/');
        }
        Some([&p[..], name, b" (deleted)"].concat())
    }
    /// The name by which a namespace knows a file that a program has mapped, as seen from `root`.
    pub fn name_seen(&self, ns: u32, root: Loc, i: Ino) -> Option<Vec<u8>> {
        if self.mntns.get(ns).is_some_and(|n| n.plain) && root == Loc::fs(M_ROOT, ROOT) {
            return self.fs.path_of(i).ok();
        }
        self.fs.path_of(i).ok()?;
        let hit = self.mounts.iter().filter(|m| m.1.ns == ns).find_map(|(k, m)| {
            let At::Fs(top) = m.root else { return None };
            if !self.fs.path_under(i, top).ok()?.1 {
                return None;
            }
            self.path_seen(Loc::fs(k, i), root).ok().filter(|p| p.1)
        });
        Some(hit.map_or(b"(unreachable)".to_vec(), |h| h.0))
    }

    // ---- /proc/PID/mounts and mountinfo ----
    /// What the thread `tid` of the process sees, or the process for 0.
    pub fn mounts_text(&self, p: &Proc, tid: u32, info: bool) -> String {
        let mut s = String::new();
        if p.exit.is_some() {
            return s;
        }
        let Some(root) = self.fsc_of(p, tid).map(|c| c.root) else { return s };
        let esc = |b: &[u8]| -> String {
            let one =
                |c: &u8| if matches!(c, b' ' | b'\t' | b'\n' | b'\\' | b'#') { format!("\\{c:03o}") } else { (*c as char).to_string() };
            // Other bytes go through as they are only if they are text.
            if std::str::from_utf8(b).is_ok() && b.iter().any(|c| *c >= 128) {
                String::from_utf8_lossy(b).into_owned()
            } else {
                b.iter().map(one).collect()
            }
        };
        for (id, m) in self.mounts.iter().filter(|m| m.1.ns == p.ns.mnt) {
            let Ok((at, true)) = self.path_seen(Loc { m: id, at: m.root }, root) else { continue };
            let mut o = String::from(if m.flags & MS_RDONLY != 0 { "ro" } else { "rw" });
            for (f, n) in [
                (MS_NOSUID, ",nosuid"),
                (MS_NODEV, ",nodev"),
                (MS_NOEXEC, ",noexec"),
                (MS_NOATIME, ",noatime"),
                (MS_NODIRATIME, ",nodiratime"),
                (MS_RELATIME, ",relatime"),
            ] {
                if m.flags & f != 0 {
                    o += n;
                }
            }
            let (ty, src) = (if m.is_first() { "overlay" } else { TYPES[m.kind as usize & 3] }, esc(&m.source));
            use std::fmt::Write;
            if info {
                let inner = match m.root {
                    At::Fs(_) if m.kind == CGROUP => b"/".to_vec(),
                    At::Fs(i) => self.fs.path_under(i, m.top).map_or(b"//deleted".to_vec(), |p| p.0),
                    At::Proc(P::Root) => b"/".to_vec(),
                    At::Proc(q) => self.proc_path(m.pidns, q),
                };
                let _ = writeln!(s, "{} {} 0:{} {} {} {o} - {ty} {src} rw", id + 1, m.parent + 1, m.dev, esc(&inner), esc(&at));
            } else {
                let _ = writeln!(s, "{src} {} {ty} {o} 0 0", esc(&at));
            }
        }
        s
    }
}

impl K<'_> {
    pub fn me(&self) -> Me {
        Me { pid: self.pid(), tid: self.m.cur }
    }
    pub fn fsc(&self) -> &FsCtx {
        self.m.fscs.get(self.task().fsc).expect("fs context")
    }
    /// Stop sharing the working folder with others.
    pub fn own_fsc(&mut self) {
        if self.fsc().users > 1 {
            let c = self.fsc().clone();
            let (old, new) = (self.task().fsc, self.m.new_fsc(c));
            self.task_mut().fsc = new;
            self.m.drop_fsc(old);
        }
    }
    /// The root is not the root of the namespace.
    pub fn chrooted(&self) -> bool {
        let r = self.fsc().root;
        let Some(top) = self.m.mntns.get(self.proc().ns.mnt).map(|n| n.root) else { return true };
        let Some(m) = self.m.mounts.get(top) else { return true };
        r != self.m.onto(Loc { m: top, at: m.root })
    }
    fn mnt_user(&self) -> u32 {
        self.m.mntns.get(self.proc().ns.mnt).map_or(0, |n| n.user)
    }
    /// A new namespace with copies of all mounts of `ns`.
    pub fn copy_mounts(&mut self, ns: u32, user: u32) -> Result<u32, Errno> {
        let list = self.m.in_ns(ns);
        if self.m.mounts.len() + list.len() > MOUNT_MAX || self.m.mntns.len() >= NS_MAX {
            return Err(Errno::ENOSPC);
        }
        let old = self.m.mntns.get(ns).ok_or(Errno::EINVAL)?.clone();
        let serial = self.m.next_serial();
        let new = self.m.mntns.insert(MntNs { user, serial, root: 0, plain: false });
        let map = self.copy_list(&list, new, user != old.user);
        let root = map.iter().find(|m| m.0 == old.root).ok_or(Errno::EINVAL)?.1;
        if let Some(n) = self.m.mntns.get_mut(new) {
            n.root = root;
        }
        Ok(new)
    }
    /// Copies of mounts, hanging together as the originals do. `lock`: for a less powerful namespace.
    fn copy_list(&mut self, list: &[u32], ns: u32, lock: bool) -> Vec<(u32, u32)> {
        let mut map: Vec<(u32, u32)> = vec![];
        for &id in list {
            let Some(mut m) = self.m.mounts.get(id).cloned() else { continue };
            (m.ns, m.from) = (ns, id);
            if lock {
                m.locked |= m.flags & (KEPT | ATIMES);
                m.locked |= MS_STRICTATIME; // the kind of access times is fixed, whatever it is
                m.fixed = true;
            }
            map.push((id, self.m.mounts.insert(m)));
        }
        for &(_, n) in &map {
            self.m.hold_mount(n);
            if let Some(m) = self.m.mounts.get_mut(n) {
                m.parent = map.iter().find(|x| x.0 == m.parent).map_or(n, |x| x.1);
            }
        }
        self.m.over.forget();
        map
    }
    /// The namespace has more than the initial mounts now.
    fn not_plain(&mut self) {
        let ns = self.proc().ns.mnt;
        if let Some(n) = self.m.mntns.get_mut(ns) {
            n.plain = false;
        }
    }
    /// `EINVAL` unless this mount is in the caller's namespace.
    fn ours(&self, m: u32) -> Result<&Mount, Errno> {
        let ns = self.proc().ns.mnt;
        self.m.mounts.get(m).filter(|m| m.ns == ns).ok_or(Errno::EINVAL)
    }
    /// As `ours`, for a place to mount something on. A removed folder is none.
    fn place(&self, l: Loc) -> Result<(), Errno> {
        let gone = match l.at {
            At::Fs(i) => self.m.fs.stat(i)?.nlink == 0,
            At::Proc(p) => matches!(p, P::Fd(..)),
        };
        if self.m.is_off(l.m) || gone {
            Err(Errno::ENOENT)
        } else {
            self.ours(l.m).map(|_| ())
        }
    }
    /// `EOVERFLOW` for a new file whose owner has no number in the namespace that made this tree. Other reasons go first.
    pub fn can_own(&self, m: u32, d: Ino, name: &[u8], c: &snowglob_fs::Cred) -> Result<(), Errno> {
        let Some(n) = self.m.mounts.get(m).filter(|m| m.user != 0).and_then(|m| self.m.users.get(m.user)) else { return Ok(()) };
        let has = |v: &[_], id| snowglob_fs::IdMap::inside(v, id).is_some();
        if has(&n.uid, c.uid) && has(&n.gid, c.gid) {
            return Ok(());
        }
        match self.m.fs.lookup(d, name, c) {
            Err(Errno::ENOENT) if self.m.fs.stat(d)?.nlink > 0 => Err(Errno::EOVERFLOW),
            r => r.map(|_| ()),
        }
    }
    /// As `ours`, and the place is the root of the mount.
    fn whole(&self, l: Loc) -> Result<&Mount, Errno> {
        self.ours(l.m).and_then(|m| if m.root == l.at { Ok(m) } else { Err(Errno::EINVAL) })
    }
    pub fn sys_mount(&mut self, src: u64, dst: u64, ty: u64, flags: u64, data: u64) -> Res {
        let mut f = flags as u32;
        if f & 0xffff_0000 == 0xc0ed_0000 {
            f &= 0xffff;
        }
        let ty = if ty == 0 { None } else { Some(self.get_path(ty)?) };
        let src = if src == 0 { None } else { Some(self.get_path(src)?) };
        let data = if data == 0 { Vec::new() } else { self.get_str(data, 4095, Errno::EINVAL)? };
        let at = self.at_path(self.at_cwd(), dst, 0)?;
        self.need_in(self.mnt_user(), cap::SYS_ADMIN)?;
        let mut keep = f & KEPT | f & (MS_NOATIME | MS_NODIRATIME);
        if f & (MS_NOATIME | MS_STRICTATIME) == 0 {
            keep |= MS_RELATIME;
        }
        if f & (MS_REMOUNT | MS_BIND) == MS_REMOUNT | MS_BIND {
            let m = self.whole(at)?;
            if f & (ATIMES | MS_STRICTATIME) == 0 {
                keep = keep & !ATIMES | m.flags & ATIMES;
            }
            let lost = m.locked & KEPT & !keep;
            if lost != 0 || m.locked & MS_STRICTATIME != 0 && keep & ATIMES != m.flags & ATIMES {
                return Err(Errno::EPERM);
            }
            // Someone has it open for writing, or a mapping holds such a file.
            let open = self.m.files.iter().any(|(_, x)| x.m == at.m && x.kind == FileKind::Reg && x.flags & O_ACCMODE != 0);
            if keep & MS_RDONLY != 0
                && (open || self.m.mms.iter().any(|(_, mm)| mm.vmas().iter().any(|v| v.mnt.checked_sub(1) == Some(at.m))))
            {
                return Err(Errno::EBUSY);
            }
            if let Some(m) = self.m.mounts.get_mut(at.m) {
                m.flags = keep;
            }
            self.not_plain();
            return Ok(0);
        }
        // Something new goes on top of what is there.
        let place = self.m.onto(at);
        // Not offered: changing a whole file system, moving a mount.
        if f & (MS_REMOUNT | MS_MOVE) != 0 {
            return Err(Errno::EINVAL);
        }
        if f & MS_BIND != 0 {
            let s = src.ok_or(Errno::EINVAL)?;
            let base = self.fsc().cwd;
            let from = self.walk(base, &s, true)?;
            return self.bind(from, place, f & MS_REC != 0);
        }
        let how = f & (MS_SHARED | MS_PRIVATE | MS_SLAVE | MS_UNBINDABLE);
        if how != 0 {
            self.whole(at)?;
            // Everything is private already. Shared would be a promise, and so would unbindable.
            let ok = f & !(how | MS_REC | MS_SILENT) == 0 && (how == MS_PRIVATE || how == MS_SLAVE);
            return if ok { Ok(0) } else { Err(Errno::EINVAL) };
        }
        let (at, ty) = (place, ty.ok_or(Errno::EINVAL)?);
        let kind = TYPES.iter().position(|t| t.as_bytes() == ty).ok_or(Errno::ENODEV)? as u8;
        let user = self.creds().cred().ns;
        let c = self.files_as();
        let (mut mode, mut owner) = (if kind == TMPFS { 0o1777 } else { 0o600 }, (c.uid, c.gid));
        let mut ptmx = 0;
        for o in data.split(|&c| c == b',').filter(|o| !o.is_empty()) {
            let o = std::str::from_utf8(o).map_err(|_| Errno::EINVAL)?;
            let (k, v) = o.split_once('=').unwrap_or((o, ""));
            let num = |r| u32::from_str_radix(v, r).map_err(|_| Errno::EINVAL);
            match (kind, k) {
                (TMPFS | DEVPTS, "mode") => mode = num(8)? & 0o1777,
                (TMPFS, "uid") => owner.0 = self.ruid(num(10)?)?,
                (TMPFS, "gid") => owner.1 = self.rgid(num(10)?)?,
                (DEVPTS, "newinstance") if v.is_empty() => {}
                (DEVPTS, "ptmxmode") => ptmx = num(8)? & 0o777,
                // Also `size`: nothing would keep to it.
                _ => return Err(Errno::EINVAL),
            }
        }
        if self.m.mounts.len() >= MOUNT_MAX || self.m.in_ns(self.proc().ns.mnt).len() >= MOUNT_NS_MAX {
            return Err(Errno::ENOSPC);
        }
        self.place(at)?;
        if !self.is_dir(at) {
            return Err(Errno::ENOTDIR);
        }
        let (mut pidns, mut root, mut top, mut locked) = (0, At::Proc(P::Root), ROOT, 0);
        match kind {
            PROC => {
                pidns = self.proc().ns.pid;
                self.need_in(self.m.pidns.get(pidns).map_or(0, |n| n.user), cap::SYS_ADMIN)?;
                if user != 0 {
                    locked = self.proc_visible(keep)?;
                }
            }
            CGROUP => return Err(Errno::EPERM),
            _ => {
                let dir = if kind == TMPFS { (mode, owner.0, owner.1) } else { (0o755, owner.0, owner.1) };
                top = self.fsw().new_root(dir.0, dir.1, dir.2)?;
                root = At::Fs(top);
                if kind == DEVPTS {
                    let c = snowglob_fs::Cred::root();
                    let i = self.m.fs.mknod(top, b"ptmx", Kind::Char, ptmx, DEV_PTMX, &c);
                    let _ = i.and_then(|i| self.m.fs.chown(i, Some(owner.0), Some(owner.1), &c));
                }
            }
        }
        let dev = self.m.free_dev();
        let source = src.unwrap_or(b"none".to_vec()).into();
        let ns = self.proc().ns.mnt;
        let m = Mount {
            ns,
            parent: at.m,
            point: at.at,
            root,
            top,
            flags: keep,
            locked,
            fixed: false,
            kind,
            dev,
            pidns,
            user,
            source,
            mode,
            from: 0,
        };
        let id = self.m.mounts.insert(m);
        self.m.hold_mount(id);
        self.not_plain();
        Ok(0)
    }
    /// A user namespace may mount a fresh /proc only where it already sees a whole one: else it could look at what
    /// someone covered. Returns the flags that the new one must keep.
    fn proc_visible(&self, keep: u32) -> Result<u32, Errno> {
        let ns = self.proc().ns.mnt;
        for (id, m) in self.m.mounts.iter().filter(|(_, m)| m.ns == ns && m.kind == PROC && m.root == At::Proc(P::Root)) {
            let lock = m.locked & (MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC);
            if lock & MS_RDONLY & !keep != 0 {
                continue;
            }
            if !self.m.mounts.iter().any(|(k, x)| x.parent == id && k != id && x.fixed) {
                return Ok(m.locked & (MS_RDONLY | MS_STRICTATIME) & keep);
            }
        }
        Err(Errno::EPERM)
    }
    fn bind(&mut self, from: Loc, at: Loc, rec: bool) -> Res {
        self.place(at)?;
        self.ours(from.m)?;
        match from.at {
            At::Fs(i) if self.m.fs.stat(i)?.nlink == 0 => return Err(Errno::ENOENT),
            // An open file without a name, or no file of a folder at all: not the entry in /proc that leads to it.
            At::Proc(P::Fd(i, t, n)) => {
                let me = self.me();
                let f = self.m.proc_fd(me, from.m, i, t, n).ok().and_then(|f| self.m.files.get(f));
                return Err(if f.is_some_and(|f| f.kind == FileKind::Reg && f.m != NO_MOUNT) { Errno::ENOENT } else { Errno::EINVAL });
            }
            _ => {}
        }
        // Only what lies below the source comes along.
        let mut list = vec![from.m];
        for k in self.m.below(from.m).into_iter().skip(1) {
            let Some(m) = self.m.mounts.get(k) else { continue };
            let under = if m.parent == from.m {
                match (m.point, from.at) {
                    (At::Fs(i), At::Fs(t)) => self.m.fs.is_above(t, i),
                    (At::Proc(_), At::Proc(P::Root)) => true,
                    (a, b) => a == b,
                }
            } else {
                list.contains(&m.parent)
            };
            if under && !rec && m.fixed {
                return Err(Errno::EINVAL);
            }
            if under && rec {
                list.push(k);
            }
        }
        if self.is_dir(from) != self.is_dir(at) {
            return Err(Errno::ENOTDIR);
        }
        if self.m.mounts.len() + list.len() > MOUNT_MAX || self.m.in_ns(self.proc().ns.mnt).len() + list.len() > MOUNT_NS_MAX {
            return Err(Errno::ENOSPC);
        }
        let ns = self.proc().ns.mnt;
        let top = self.copy_list(&list, ns, false)[0].1;
        self.m.hold(from.at);
        if let Some(m) = self.m.mounts.get_mut(top) {
            let was = std::mem::replace(&mut m.root, from.at);
            m.fixed = false;
            self.m.unhold(was);
        }
        self.m.hang(top, at.m, at.at);
        self.not_plain();
        Ok(0)
    }
    pub fn sys_umount(&mut self, path: u64, flags: u64) -> Res {
        if flags & !15 != 0 {
            return Err(Errno::EINVAL);
        }
        let l = self.at_path(self.at_cwd(), path, if flags & 8 != 0 { AT_SYMLINK_NOFOLLOW } else { 0 })?;
        let l = self.m.onto(l);
        self.need_in(self.mnt_user(), cap::SYS_ADMIN)?;
        let m = self.whole(l)?;
        let top = self.m.mntns.get(self.proc().ns.mnt).is_some_and(|n| n.root == l.m);
        // MNT_EXPIRE is not offered.
        if m.fixed || flags & 4 != 0 || top {
            return Err(Errno::EINVAL);
        }
        if flags & 2 == 0 {
            let all = self.m.below(l.m);
            let used = self.m.files.iter().any(|(_, f)| f.m == l.m || matches!(f.kind, FileKind::Path(p) if p.m == l.m))
                || self.m.fscs.iter().any(|(_, c)| c.cwd.m == l.m || c.root.m == l.m)
                || self.m.procs.iter().any(|(_, p)| p.exe_m == l.m);
            if all.len() > 1 || used {
                return Err(Errno::EBUSY);
            }
        }
        self.m.detach(l.m);
        self.m.sweep();
        Ok(0)
    }
    pub fn sys_pivot_root(&mut self, new: u64, old: u64) -> Res {
        self.need_in(self.mnt_user(), cap::SYS_ADMIN)?;
        let n = self.at_path(self.at_cwd(), new, 0)?;
        if !self.is_dir(n) {
            return Err(Errno::ENOTDIR);
        }
        let o = self.at_path(self.at_cwd(), old, 0)?;
        if !self.is_dir(o) {
            return Err(Errno::ENOTDIR);
        }
        let ns = self.proc().ns.mnt;
        let (r, o) = (self.fsc().root, self.m.onto(o));
        self.place(o)?;
        let (rm, nm) = (self.ours(r.m)?.clone(), self.ours(n.m)?.clone());
        if nm.fixed {
            return Err(Errno::EINVAL);
        }
        if n.m == r.m || o.m == r.m {
            return Err(Errno::EBUSY);
        }
        if rm.root != r.at || nm.root != n.at || nm.parent == n.m {
            return Err(Errno::EINVAL);
        }
        // The new root lies below the old one, and the place for the old one below the new.
        if !self.m.path_seen(o, n)?.1 || !self.m.path_seen(n, r)?.1 {
            return Err(Errno::EINVAL);
        }
        // `n` takes the place of the old root, which goes to `o`.
        let above = (rm.parent != r.m).then_some((rm.parent, rm.point));
        match above {
            Some((p, at)) => self.m.hang(n.m, p, at),
            None => self.m.hang(n.m, n.m, n.at),
        }
        self.m.hang(r.m, o.m, o.at);
        if let Some(m) = self.m.mounts.get_mut(n.m) {
            m.fixed = rm.fixed;
        }
        if let Some(m) = self.m.mounts.get_mut(r.m) {
            m.fixed = false;
        }
        if let Some(x) = self.m.mntns.get_mut(ns).filter(|x| x.root == r.m) {
            x.root = n.m;
        }
        for i in self.m.fscs.iter().map(|c| c.0).collect::<Vec<_>>() {
            for cwd in [true, false] {
                let c = self.m.fscs.get_mut(i).ok_or(Errno::EINVAL)?;
                let l = if cwd { &mut c.cwd } else { &mut c.root };
                if *l == r {
                    *l = n;
                    self.m.hold(n.at);
                    self.m.unhold(r.at);
                }
            }
        }
        self.not_plain();
        Ok(0)
    }
}
