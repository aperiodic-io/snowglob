//! Paths, directories and names. The order of error checks follows Linux `fs/namei.c`.
use crate::dir::{self, Dir};
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirEntry<'a> {
    /// Pass this to `readdir` to continue after this entry (`d_off`). Fits a positive i64.
    pub cookie: u64,
    pub name: &'a [u8],
    pub ino: Ino,
    pub kind: Kind,
}

/// Result of [`Fs::resolve_create`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub dir: Ino,
    pub name: Vec<u8>,
    /// What the name refers to now; `None` if it can be created.
    pub ino: Option<Ino>,
}

/// A last path component as produced by `resolve_parent`.
enum Name<'a> {
    Dot,
    DotDot,
    Root,
    /// The flag says that a slash followed.
    Normal(&'a [u8], bool),
}
fn parse(raw: &[u8]) -> Result<Name<'_>, Errno> {
    let end = raw.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    let name = &raw[..end];
    match name {
        b"" if raw.is_empty() => Err(Errno::ENOENT),
        b"" => Ok(Name::Root),
        b"." => Ok(Name::Dot),
        b".." => Ok(Name::DotDot),
        _ if name.len() > NAME_MAX => Err(Errno::ENAMETOOLONG),
        _ if name.iter().any(|&b| b == 0 || b == b'/') => Err(Errno::EINVAL),
        _ => Ok(Name::Normal(name, end < raw.len())),
    }
}

/// What to do with the last component.
#[derive(PartialEq, Clone, Copy)]
enum Last {
    Follow,
    NoFollow,
    /// Follow, but a slash after it is `EISDIR` as for `O_CREAT`.
    Create,
    /// Stop before looking at it.
    Parent,
}

impl Fs {
    /// Directory `dir`, checked for search permission.
    fn search(&self, dir: Ino, cred: &Cred) -> Result<&Dir, Errno> {
        let i = self.node(dir)?;
        let d = i.dir()?;
        perm(i, X_OK, cred)?;
        Ok(d)
    }

    /// `search`, except that nothing is searched for when the path was "/".
    fn enter(&self, dir: Ino, name: &[u8], cred: &Cred) -> Result<&Dir, Errno> {
        match parse(name) {
            Ok(Name::Root) => self.node(dir)?.dir(),
            Err(_) if self.stat(dir)?.nlink == 0 => self.search(dir, cred).and(Err(Errno::ENOENT)),
            _ => self.search(dir, cred),
        }
    }

    /// The name in the result is left empty unless `last` is `Create` or `Parent`.
    fn walk(&self, cwd: Ino, path: &[u8], last: Last, cred: &Cred) -> Result<Target, Errno> {
        self.walk_counted(cwd, path, last, cred, &mut 0)
    }

    /// Adds to `steps` one for each component, those in the targets of links too, and one for every 64 bytes looked at or copied.
    fn walk_counted(&self, cwd: Ino, path: &[u8], last: Last, cred: &Cred, steps: &mut u64) -> Result<Target, Errno> {
        if path.is_empty() {
            return Err(Errno::ENOENT);
        }
        if path.len() > PATH_MAX {
            return Err(Errno::ENAMETOOLONG);
        }
        if path.contains(&0) {
            return Err(Errno::EINVAL);
        }
        // `owned` holds the path once a symlink has been spliced in.
        let mut owned: Vec<u8>;
        let mut rest = path;
        let mut cur = cwd;
        let mut links = 0;
        if rest[0] == b'/' {
            cur = ROOT;
        }
        loop {
            let start = rest.iter().position(|&b| b != b'/').unwrap_or(rest.len());
            rest = &rest[start..];
            *steps += 1 + start as u64 / 64;
            if rest.is_empty() {
                // Only slashes: the root itself.
                return Ok(Target { dir: cur, name: b"/".to_vec(), ino: Some(cur) });
            }
            let d = self.search(cur, cred)?;
            let end = rest.iter().position(|&b| b == b'/').unwrap_or(rest.len());
            let (comp, tail) = rest.split_at(end);
            let is_last = tail.iter().all(|&b| b == b'/');
            let slash = !tail.is_empty();
            let done = |ino| {
                let name = match last {
                    Last::Follow | Last::NoFollow => Vec::new(),
                    _ if slash => [comp, b"/"].concat(),
                    _ => comp.to_vec(),
                };
                Ok(Target { dir: cur, name, ino })
            };
            if is_last && last == Last::Parent {
                return done(None);
            }
            if is_last && slash && last == Last::Create && comp != b"." && comp != b".." {
                return Err(Errno::EISDIR);
            }
            let child = match comp {
                b"." => Some((cur, Kind::Dir)),
                b".." => Some((self.node(cur)?.parent, Kind::Dir)),
                // In a removed directory nothing is found, whatever its name.
                _ if comp.len() > NAME_MAX && self.stat(cur)?.nlink > 0 => return Err(Errno::ENAMETOOLONG),
                _ => d.get(comp),
            };
            let Some((ino, kind)) = child else {
                return if is_last { done(None) } else { Err(Errno::ENOENT) };
            };
            if kind == Kind::Symlink && (!is_last || slash || last != Last::NoFollow) {
                links += 1;
                if links > MAX_SYMLINKS {
                    return Err(Errno::ELOOP);
                }
                let target = self.readlink(ino)?;
                if target.first() == Some(&b'/') {
                    cur = ROOT;
                }
                let next = [target, tail].concat();
                *steps += next.len() as u64 / 64;
                owned = next;
                rest = &owned;
                continue;
            }
            if is_last {
                if slash && kind != Kind::Dir {
                    return Err(Errno::ENOTDIR);
                }
                return done(Some(ino));
            }
            if kind != Kind::Dir {
                return Err(Errno::ENOTDIR);
            }
            cur = ino;
            rest = tail;
        }
    }

    /// Walk a path from `cwd` (ignored if the path is absolute). An empty path is `ENOENT`.
    pub fn resolve(&self, cwd: Ino, path: &[u8], follow_last: bool, cred: &Cred) -> Result<Ino, Errno> {
        let last = if follow_last { Last::Follow } else { Last::NoFollow };
        self.walk(cwd, path, last, cred)?.ino.ok_or(Errno::ENOENT)
    }
    /// `resolve`, and the folder in which the last name was found, after the links that were followed: `(folder, inode)`.
    pub fn resolve_in(&self, cwd: Ino, path: &[u8], follow_last: bool, cred: &Cred) -> Result<(Ino, Ino), Errno> {
        let last = if follow_last { Last::Follow } else { Last::NoFollow };
        let t = self.walk(cwd, path, last, cred)?;
        Ok((t.dir, t.ino.ok_or(Errno::ENOENT)?))
    }
    /// `resolve`, and adds to `steps` how much there was to do, also if it fails: a short path can lead through 40 links and the
    /// tens of thousands of names in them.
    pub fn resolve_counted(&self, cwd: Ino, path: &[u8], follow_last: bool, cred: &Cred, steps: &mut u64) -> Result<Ino, Errno> {
        let last = if follow_last { Last::Follow } else { Last::NoFollow };
        self.walk_counted(cwd, path, last, cred, steps)?.ino.ok_or(Errno::ENOENT)
    }
    /// Parent directory and last component, which is neither looked up nor followed. The name is
    /// meant to be passed unchanged to `create`/`mkdir`/`unlink`/`rename`/...: it can be ".", "..",
    /// "/" or end in one '/', and those operations then return what Linux returns.
    pub fn resolve_parent(&self, cwd: Ino, path: &[u8], cred: &Cred) -> Result<(Ino, Vec<u8>), Errno> {
        let t = self.walk(cwd, path, Last::Parent, cred)?;
        Ok((t.dir, t.name))
    }
    /// For `open(O_CREAT)` without `O_EXCL`/`O_NOFOLLOW`: follows a final symlink, even a dangling
    /// one, and tells where to create the file.
    pub fn resolve_create(&self, cwd: Ino, path: &[u8], cred: &Cred) -> Result<Target, Errno> {
        self.walk(cwd, path, Last::Create, cred)
    }
    /// One name in one directory. Checks search permission; does not follow symlinks.
    pub fn lookup(&self, dir: Ino, name: &[u8], cred: &Cred) -> Result<Ino, Errno> {
        let d = self.enter(dir, name, cred)?;
        match parse(name)? {
            Name::Root => Ok(ROOT),
            Name::Dot => Ok(dir),
            Name::DotDot => Ok(self.node(dir)?.parent),
            Name::Normal(n, slash) => match d.get(n) {
                None => Err(Errno::ENOENT),
                Some((_, k)) if slash && k != Kind::Dir => Err(Errno::ENOTDIR),
                Some((i, _)) => Ok(i),
            },
        }
    }
    /// Absolute path (getcwd, /proc/self/fd). `ENOENT` if unlinked; for a file with several names,
    /// the most recent one, or `ENOENT` if that was removed.
    pub fn path_of(&self, ino: Ino) -> Result<Vec<u8>, Errno> {
        Ok(self.path_under(ino, ROOT)?.0)
    }
    /// The path from `top` down to `ino`, and whether `top` was above it at all; if not, from the root of the tree.
    pub fn path_under(&self, ino: Ino, top: Ino) -> Result<(Vec<u8>, bool), Errno> {
        let mut parts: Vec<&[u8]> = Vec::new();
        let (mut at, mut len) = (ino, 0);
        while at != top {
            let i = self.node(at)?;
            if i.parent == at {
                // The root of another tree; or a file that never had a name.
                i.dir()?;
                break;
            }
            let e = self.node(i.parent)?.dir()?.by_key(i.key).filter(|e| e.ino == at).ok_or(Errno::ENOENT)?;
            len += e.name.len() + 1;
            if len > PATH_MAX {
                return Err(Errno::ENAMETOOLONG);
            }
            parts.push(e.name);
            at = i.parent;
        }
        if parts.is_empty() {
            return Ok((b"/".to_vec(), at == top));
        }
        parts.reverse();
        Ok((parts.iter().flat_map(|p| [b"/", *p].concat()).collect(), at == top))
    }
    pub(crate) fn forget_name(&mut self, dir: Ino, name: &[u8], ino: Ino) {
        self.unbind(dir, name);
        self.drop_link(ino);
    }
    pub(crate) fn forget_root(&mut self, ino: Ino) {
        let _ = self.touch(ino, |s| s.nlink = 0);
    }

    /// The directory that holds `ino` and its name there; for a file with several names, the most recent one.
    pub fn name_of(&self, ino: Ino) -> Option<(Ino, Vec<u8>)> {
        let i = self.node(ino).ok()?;
        let e = self.node(i.parent).ok()?.dir().ok()?.by_key(i.key).filter(|e| e.ino == ino)?;
        Some((i.parent, e.name.to_vec()))
    }

    /// Of several names of `ino` this one counts from now on.
    pub fn named(&mut self, ino: Ino, dir: Ino, name: &[u8]) {
        let Ok(i) = self.node(ino) else { return };
        let (old, key) = (i.parent, i.key);
        if (old, key) != (dir, dir::key(name)) {
            if let Some(i) = self.inode_mut(ino) {
                (i.parent, i.key) = (dir, dir::key(name));
            }
            self.repin_parent(ino, old, dir);
        }
    }

    /// The full path of `ino` as `path` reaches it. Differs from `path_of` for a file with several names, and programs that
    /// are one file under many names (uutils coreutils) look at it.
    pub fn opened_as(&self, mut cwd: Ino, path: &[u8], ino: Ino) -> Option<Vec<u8>> {
        let (c, mut path) = (Cred::root(), path.to_vec());
        for _ in 0..40 {
            let (dir, name) = self.resolve_parent(cwd, &path, &c).ok()?;
            let i = self.lookup(dir, &name, &c).ok()?;
            if let Ok(to) = self.readlink(i) {
                (cwd, path) = (dir, to.to_vec());
                continue;
            }
            let d = self.path_of(dir).ok()?;
            return (i == ino).then(|| [if d == b"/" { &[] } else { &d[..] }, &name].join(&b'/'));
        }
        None
    }

    // ---- creating ----

    /// Checks common to everything that adds a name. `Err(EEXIST)` if it is taken.
    fn may_add<'a>(&self, dir: Ino, raw: &'a [u8], want_dir: bool, cred: &Cred) -> Result<&'a [u8], Errno> {
        let name = self.free_name(dir, raw, want_dir, cred)?;
        self.may_create(dir, cred)?;
        Ok(name)
    }
    fn free_name<'a>(&self, dir: Ino, raw: &'a [u8], want_dir: bool, cred: &Cred) -> Result<&'a [u8], Errno> {
        let d = self.enter(dir, raw, cred)?;
        let Name::Normal(name, slash) = parse(raw)? else { return Err(Errno::EEXIST) };
        match d.get(name) {
            Some(_) => Err(Errno::EEXIST),
            None if slash && !want_dir => Err(Errno::ENOENT),
            None if d.clashes(name) => Err(Errno::ENOSPC),
            None => Ok(name),
        }
    }
    fn may_create(&self, dir: Ino, cred: &Cred) -> Result<(), Errno> {
        let i = self.node(dir)?;
        if i.stat.nlink == 0 {
            return Err(Errno::ENOENT);
        }
        perm(i, W_OK | X_OK, cred)
    }
    /// Bind a name that `may_add` accepted (or one just removed). Never fails after those checks.
    fn bind(&mut self, dir: Ino, name: &[u8], ino: Ino, kind: Kind) {
        let now = self.now;
        if let Some(Inode { stat, body: Body::Dir(d), .. }) = self.inode_mut(dir) {
            let r = d.insert(name, ino, kind);
            debug_assert!(r.is_ok());
            stat.nlink = stat.nlink.saturating_add((kind == Kind::Dir) as u32);
            (stat.mtime, stat.ctime) = (now, now);
        }
        let old = self.inode(ino).map(|i| i.parent);
        if let Some(i) = self.inode_mut(ino) {
            (i.parent, i.key) = (dir, dir::key(name));
        }
        if let Some(old) = old {
            self.repin_parent(ino, old, dir);
        }
    }
    fn unbind(&mut self, dir: Ino, name: &[u8]) {
        let now = self.now;
        if let Some(Inode { stat, body: Body::Dir(d), .. }) = self.inode_mut(dir) {
            if let Some((_, Kind::Dir)) = d.remove(name) {
                stat.nlink = stat.nlink.saturating_sub(1);
            }
            (stat.mtime, stat.ctime) = (now, now);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn make(&mut self, dir: Ino, raw: &[u8], kind: Kind, mode: u32, rdev: u64, body: Body, cred: &Cred) -> Result<Ino, Errno> {
        let name = self.may_add(dir, raw, kind == Kind::Dir, cred)?;
        let ds = *self.stat(dir)?;
        let (mut mode, mut gid) = (mode & 0o7777, cred.gid);
        if ds.mode & 0o2000 != 0 {
            gid = ds.gid;
            if kind == Kind::Dir {
                mode |= 0o2000;
            } else if mode & 0o2010 == 0o2010 && !cred.has_over(cap::FSETID, &ds) && !cred.in_group(gid) {
                mode &= !0o2000;
            }
        }
        let ino = self.alloc(in_memory(dir), kind, mode, (cred.uid, gid), rdev, body)?;
        if kind == Kind::Dir {
            if let Some(i) = self.inode_mut(ino) {
                i.stat.nlink = 2;
            }
        }
        self.bind(dir, name, ino, kind);
        Ok(ino)
    }

    /// New regular file (`O_CREAT|O_EXCL`). The caller applies the umask, here and below.
    pub fn create(&mut self, dir: Ino, name: &[u8], mode: u32, cred: &Cred) -> Result<Ino, Errno> {
        self.enter(dir, name, cred)?;
        if matches!(parse(name), Ok(Name::Normal(_, true)) | Err(Errno::ENAMETOOLONG)) && name.ends_with(b"/") {
            return Err(Errno::EISDIR);
        }
        self.make(dir, name, Kind::File, mode, 0, Body::File(PageMap::new()), cred)
    }
    pub fn mkdir(&mut self, dir: Ino, name: &[u8], mode: u32, cred: &Cred) -> Result<Ino, Errno> {
        self.make(dir, name, Kind::Dir, mode & 0o1777, 0, Body::Dir(Dir::default()), cred)
    }
    /// A tmpfs mounted on a new directory. What is made below it counts as memory, and nothing moves in or out.
    pub fn mount_tmpfs(&mut self, dir: Ino, name: &[u8], mode: u32) -> Result<Ino, Errno> {
        let name = self.free_name(dir, name, true, &Cred::root())?.to_vec();
        let ino = self.alloc(true, Kind::Dir, mode, (0, 0), 0, Body::Dir(Dir::default()))?;
        self.touch(ino, |s| s.nlink = 2)?;
        self.bind(dir, &name, ino, Kind::Dir);
        Ok(ino)
    }
    pub fn symlink(&mut self, dir: Ino, name: &[u8], target: &[u8], cred: &Cred) -> Result<Ino, Errno> {
        if target.is_empty() {
            return Err(Errno::ENOENT);
        }
        if target.len() > PATH_MAX {
            return Err(Errno::ENAMETOOLONG);
        }
        if target.contains(&0) {
            return Err(Errno::EINVAL);
        }
        self.make(dir, name, Kind::Symlink, 0o777, 0, Body::Link(target.into()), cred)
    }
    /// FIFO, socket, device or regular file. Devices need CAP_MKNOD.
    pub fn mknod(&mut self, dir: Ino, name: &[u8], kind: Kind, mode: u32, rdev: u64, cred: &Cred) -> Result<Ino, Errno> {
        let body = match kind {
            Kind::File => Body::File(PageMap::new()),
            Kind::Fifo | Kind::Sock => Body::Special,
            Kind::Char | Kind::Block => {
                self.may_add(dir, name, false, cred)?;
                if !cred.has_all(cap::MKNOD) {
                    return Err(Errno::EPERM);
                }
                Body::Special
            }
            Kind::Dir | Kind::Symlink => return Err(Errno::EPERM),
        };
        let rdev = if matches!(kind, Kind::Char | Kind::Block) { rdev } else { 0 };
        self.make(dir, name, kind, mode, rdev, body, cred)
    }
    pub fn link(&mut self, ino: Ino, dir: Ino, name: &[u8], cred: &Cred) -> Result<(), Errno> {
        let s = *self.stat(ino)?;
        if in_memory(ino) != in_memory(dir) {
            return Err(Errno::EXDEV);
        }
        let name = self.free_name(dir, name, false, cred)?;
        // As with fs.protected_hardlinks=1, others' files need to be ordinary and read-writable.
        let odd = s.kind != Kind::File || s.mode & 0o4000 != 0 || s.mode & 0o2010 == 0o2010;
        if !cred.owns(&s) && (odd || self.access(ino, R_OK | W_OK, cred).is_err()) {
            return Err(Errno::EPERM);
        }
        self.may_create(dir, cred)?;
        if s.kind == Kind::Dir {
            return Err(Errno::EPERM);
        }
        if s.nlink == 0 && self.node(ino)?.parent != ino {
            return Err(Errno::ENOENT);
        }
        if s.nlink >= i32::MAX as u32 {
            return Err(Errno::EMLINK);
        }
        if self.usage.inodes >= self.limits.inodes {
            return Err(Errno::ENOSPC);
        }
        self.usage.inodes += (s.nlink != 0) as u64;
        self.touch(ino, |s| s.nlink += 1)?;
        self.bind(dir, name, ino, s.kind);
        Ok(())
    }

    // ---- removing ----

    fn may_delete(&self, dir: Ino, victim: Ino, want_dir: bool, cred: &Cred) -> Result<(), Errno> {
        let d = self.node(dir)?;
        let v = self.node(victim)?;
        perm(d, W_OK | X_OK, cred)?;
        if d.stat.mode & 0o1000 != 0 && !cred.has_over(cap::FOWNER, &v.stat) && cred.uid != v.stat.uid && cred.uid != d.stat.uid {
            return Err(Errno::EPERM);
        }
        match (want_dir, v.stat.kind == Kind::Dir) {
            (true, false) => Err(Errno::ENOTDIR),
            (false, true) => Err(Errno::EISDIR),
            // The second: something is mounted there; the last: the root of another tree.
            _ if victim == ROOT || in_memory(victim) != in_memory(dir) || v.parent == victim => Err(Errno::EBUSY),
            _ => Ok(()),
        }
    }
    fn drop_link(&mut self, ino: Ino) {
        let dir = self.stat(ino).is_ok_and(|s| s.kind == Kind::Dir);
        let _ = self.touch(ino, |s| s.nlink = if dir { 0 } else { s.nlink.saturating_sub(1) });
        if self.stat(ino).is_ok_and(|s| s.nlink > 0) {
            self.usage.inodes = self.usage.inodes.saturating_sub(1);
        }
        self.reap(ino);
    }
    pub fn unlink(&mut self, dir: Ino, name: &[u8], cred: &Cred) -> Result<(), Errno> {
        self.unlink_but(dir, name, cred, &[])
    }
    /// `EBUSY` for what is in `busy`, after all reasons why it could not be done anyway.
    pub fn unlink_but(&mut self, dir: Ino, name: &[u8], cred: &Cred, busy: &[Ino]) -> Result<(), Errno> {
        let d = self.enter(dir, name, cred)?;
        let Name::Normal(name, slash) = parse(name)? else { return Err(Errno::EISDIR) };
        let (ino, kind) = d.get(name).ok_or(Errno::ENOENT)?;
        if slash {
            return Err(if kind == Kind::Dir { Errno::EISDIR } else { Errno::ENOTDIR });
        }
        self.may_delete(dir, ino, false, cred)?;
        if busy.contains(&ino) {
            return Err(Errno::EBUSY);
        }
        self.unbind(dir, name);
        self.drop_link(ino);
        Ok(())
    }
    pub fn rmdir(&mut self, dir: Ino, name: &[u8], cred: &Cred) -> Result<(), Errno> {
        self.rmdir_but(dir, name, cred, &[])
    }
    pub fn rmdir_but(&mut self, dir: Ino, name: &[u8], cred: &Cred, busy: &[Ino]) -> Result<(), Errno> {
        let d = self.enter(dir, name, cred)?;
        let name = match parse(name)? {
            Name::Normal(n, _) => n,
            Name::Dot => return Err(Errno::EINVAL),
            Name::DotDot => return Err(Errno::ENOTEMPTY),
            Name::Root => return Err(Errno::EBUSY),
        };
        let (ino, _) = d.get(name).ok_or(Errno::ENOENT)?;
        self.may_delete(dir, ino, true, cred)?;
        if busy.contains(&ino) {
            return Err(Errno::EBUSY);
        }
        if !self.is_empty(ino) {
            return Err(Errno::ENOTEMPTY);
        }
        self.unbind(dir, name);
        self.drop_link(ino);
        Ok(())
    }
    /// True for anything that is not a directory with entries.
    fn is_empty(&self, ino: Ino) -> bool {
        self.node(ino).and_then(|i| i.dir()).map_or(true, |d| d.len() == 0)
    }
    /// Is `a` equal to `ino` or one of its ancestors?
    pub fn is_above(&self, a: Ino, ino: Ino) -> bool {
        let mut at = ino;
        // The bound only matters for a corrupt image whose parents form a cycle.
        for _ in 0..=self.usage.inodes {
            if at == a {
                return true;
            }
            match self.inode(at) {
                Some(i) if i.parent != at => at = i.parent,
                _ => return false,
            }
        }
        true
    }

    pub fn rename(&mut self, odir: Ino, oname: &[u8], ndir: Ino, nname: &[u8], flags: u32, cred: &Cred) -> Result<(), Errno> {
        self.rename_but((odir, oname), (ndir, nname), flags, cred, &[])
    }
    pub fn rename_but(
        &mut self,
        (odir, oname): (Ino, &[u8]),
        (ndir, nname): (Ino, &[u8]),
        flags: u32,
        cred: &Cred,
        busy: &[Ino],
    ) -> Result<(), Errno> {
        let noreplace = flags & RENAME_NOREPLACE != 0;
        let exchange = flags & RENAME_EXCHANGE != 0;
        if flags > 3 || (noreplace && exchange) {
            return Err(Errno::EINVAL);
        }
        if in_memory(odir) != in_memory(ndir) {
            return Err(Errno::EXDEV);
        }
        let od = self.enter(odir, oname, cred)?;
        let nd = self.enter(ndir, nname, cred)?;
        // Special names are refused before anything is looked up, and the old name is looked up
        // before the new one is even checked for length.
        let (old, new) = (parse(oname), parse(nname));
        if matches!(old, Ok(Name::Dot | Name::DotDot | Name::Root)) {
            return Err(Errno::EBUSY);
        }
        if matches!(new, Ok(Name::Dot | Name::DotDot | Name::Root)) {
            return Err(if noreplace { Errno::EEXIST } else { Errno::EBUSY });
        }
        let Name::Normal(oname, oslash) = old? else { return Err(Errno::EBUSY) };
        let (src, skind) = od.get(oname).ok_or(Errno::ENOENT)?;
        if self.stat(ndir)?.nlink == 0 {
            return Err(Errno::ENOENT);
        }
        let Name::Normal(nname, nslash) = new? else { return Err(Errno::EBUSY) };
        let dst = nd.get(nname);
        let src_dir = skind == Kind::Dir;
        let dst_dir = dst.is_some_and(|d| d.1 == Kind::Dir);
        if noreplace && dst.is_some() {
            return Err(Errno::EEXIST);
        }
        if exchange && dst.is_none() {
            return Err(Errno::ENOENT);
        }
        if (exchange && !dst_dir && nslash) || (!src_dir && (oslash || (!exchange && nslash))) {
            return Err(Errno::ENOTDIR);
        }
        if odir != ndir {
            if src_dir && self.is_above(src, ndir) {
                return Err(Errno::EINVAL);
            }
            if dst.is_some_and(|d| dst_dir && self.is_above(d.0, odir)) {
                return Err(if exchange { Errno::EINVAL } else { Errno::ENOTEMPTY });
            }
        }
        if dst.is_some_and(|d| d.0 == src) {
            return Ok(());
        }
        self.may_delete(odir, src, src_dir, cred)?;
        match dst {
            None => self.may_create(ndir, cred)?,
            Some((d, _)) => self.may_delete(ndir, d, if exchange { dst_dir } else { src_dir }, cred)?,
        }
        if odir != ndir {
            // ".." of a directory changes, which counts as writing to it.
            if src_dir {
                self.access(src, W_OK, cred)?;
            }
            if let (true, true, Some((d, _))) = (exchange, dst_dir, dst) {
                self.access(d, W_OK, cred)?;
            }
        }
        if busy.contains(&src) || dst.is_some_and(|d| busy.contains(&d.0)) {
            return Err(Errno::EBUSY);
        }
        if !exchange && dst.is_some_and(|d| !self.is_empty(d.0)) {
            return Err(Errno::ENOTEMPTY);
        }
        if nd.clashes(nname) {
            return Err(Errno::ENOSPC);
        }
        self.unbind(odir, oname);
        if let Some((d, dkind)) = dst {
            self.unbind(ndir, nname);
            if exchange {
                self.bind(odir, oname, d, dkind);
                self.touch(d, |_| {})?;
            } else {
                self.drop_link(d);
            }
        }
        self.bind(ndir, nname, src, skind);
        self.touch(src, |_| {})
    }

    // ---- listing ----

    /// Entries after `cookie` (0 for the start), beginning with "." and "..". Each entry carries
    /// the cookie that resumes after it. Entries that exist throughout a listing are returned
    /// exactly once, whatever else is added or removed. No permission check (done at open).
    pub fn readdir(&self, dir: Ino, cookie: u64) -> Result<ReadDir<'_>, Errno> {
        let i = self.node(dir)?;
        let d = i.dir()?;
        if i.stat.nlink == 0 {
            return Err(Errno::ENOENT);
        }
        // Keys are even and cookies are keys halved, so this resumes just after the entry.
        let from = if cookie < 1 << 63 { cookie << 1 | 1 } else { u64::MAX };
        Ok(ReadDir { dir, parent: i.parent, dots: cookie, rest: d.iter_from(from) })
    }
}

pub struct ReadDir<'a> {
    dir: Ino,
    parent: Ino,
    dots: u64,
    rest: dir::Iter<'a>,
}
impl<'a> Iterator for ReadDir<'a> {
    type Item = DirEntry<'a>;
    fn next(&mut self) -> Option<DirEntry<'a>> {
        if self.dots < 2 {
            self.dots += 1;
            let (name, ino): (&[u8], _) = if self.dots == 1 { (b".", self.dir) } else { (b"..", self.parent) };
            return Some(DirEntry { cookie: self.dots, name, ino, kind: Kind::Dir });
        }
        self.rest.next().map(|e| DirEntry { cookie: e.key >> 1, name: e.name, ino: e.ino, kind: e.kind })
    }
}
