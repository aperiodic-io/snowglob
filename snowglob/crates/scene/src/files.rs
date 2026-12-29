//! Files that go into a machine: read from the host next to the recipe, or taken from another image.
use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use snowglob_fs::{Cred, Errno, Fs, Ino, Kind, ROOT};

use crate::error::{Error, Result};

/// Everything read from the host by one recipe.
const MAX_BYTES: u64 = 2 << 30;

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Dir,
    File(Vec<u8>),
    Link(Vec<u8>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Below the target; empty for the target itself.
    pub path: Vec<u8>,
    pub exec: bool,
    pub body: Body,
}

/// Names, contents and executable bits, held in memory so that what is built is what was hashed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Files(pub Vec<Entry>);

impl Files {
    /// `src` relative to `base`; it must not lead out of there. A directory stands for its contents.
    pub fn read(base: &Path, src: &str, budget: &mut u64) -> Result<Files> {
        let p = inside(base, src)?;
        let mut out = Files::default();
        out.add(&p, Vec::new(), budget)?;
        Ok(out)
    }
    fn add(&mut self, p: &Path, name: Vec<u8>, budget: &mut u64) -> Result<()> {
        let fail = |e: std::io::Error| Error::new(format!("cannot read {}: {e}", p.display()));
        let m = std::fs::symlink_metadata(p).map_err(fail)?;
        let exec = m.permissions().mode() & 0o111 != 0;
        if m.is_dir() {
            self.0.push(Entry { path: name.clone(), exec: true, body: Body::Dir });
            let mut l = std::fs::read_dir(p).and_then(|d| d.collect::<Result<Vec<_>, _>>()).map_err(fail)?;
            l.sort_by_key(|e| e.file_name());
            for e in l {
                let mut n = name.clone();
                if !n.is_empty() {
                    n.push(b'/');
                }
                n.extend_from_slice(e.file_name().as_bytes());
                self.add(&e.path(), n, budget)?;
            }
        } else if m.is_symlink() {
            let t = std::fs::read_link(p).map_err(fail)?;
            self.0.push(Entry { path: name, exec: false, body: Body::Link(t.as_os_str().as_bytes().to_vec()) });
        } else if m.is_file() {
            let left = budget.checked_sub(m.len());
            *budget = left.ok_or_else(|| Error::new(format!("{}: a recipe may copy at most {} MiB", p.display(), MAX_BYTES >> 20)))?;
            self.0.push(Entry { path: name, exec, body: Body::File(std::fs::read(p).map_err(fail)?) });
        } else {
            return Err(Error::new(format!("{} is not a file, directory or symbolic link", p.display())));
        }
        Ok(())
    }
    pub fn budget() -> u64 {
        MAX_BYTES
    }
    pub fn digest(&self) -> String {
        let mut h = Sha256::new();
        for e in &self.0 {
            let (kind, b): (u8, &[u8]) = match &e.body {
                Body::Dir => (0, &[]),
                Body::File(b) => (1 + e.exec as u8, b),
                Body::Link(b) => (3, b),
            };
            h.update((e.path.len() as u64).to_le_bytes());
            h.update(&e.path);
            h.update([kind]);
            h.update((b.len() as u64).to_le_bytes());
            h.update(b);
        }
        hex(&h.finalize())
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// `src` below `base`, refusing `..`, absolute paths and symbolic links that lead outside.
pub fn inside(base: &Path, src: &str) -> Result<PathBuf> {
    let out = || Error::new(format!("{src:?} is outside the directory of the template file"));
    if Path::new(src).components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(out());
    }
    let p = base.join(src);
    let gone = |e: std::io::Error| Error::new(format!("cannot read {}: {e}", p.display()));
    let (real, root) = (p.canonicalize().map_err(gone)?, base.canonicalize().map_err(gone)?);
    if !real.starts_with(root) {
        return Err(out());
    }
    Ok(real)
}

/// Who owns new files, and their mode if not taken from the source.
#[derive(Clone)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
    pub mode: Option<u32>,
}

/// Create a directory and its parents.
pub fn mkdirs(fs: &mut Fs, path: &[u8], o: &Owner) -> Result<Ino, Errno> {
    let c = Cred::root();
    let mut at = ROOT;
    for part in path.split(|b| *b == b'/').filter(|p| !p.is_empty()) {
        at = match fs.resolve(at, part, true, &c) {
            Err(Errno::ENOENT) => {
                let i = fs.mkdir(at, part, 0o755, &c)?;
                fs.chown(i, Some(o.uid), Some(o.gid), &c)?;
                i
            }
            r => r?,
        };
        if fs.stat(at)?.kind != Kind::Dir {
            return Err(Errno::ENOTDIR);
        }
    }
    Ok(at)
}
fn split(path: &[u8]) -> (&[u8], &[u8]) {
    path.iter().rposition(|b| *b == b'/').map_or((&[][..], path), |i| (&path[..i], &path[i + 1..]))
}
fn fill(fs: &mut Fs, i: Ino, data: &[u8]) -> Result<(), Errno> {
    let mut at = 0;
    while at < data.len() {
        match fs.write_at(i, at as u64, &data[at..])? {
            0 => return Err(Errno::ENOSPC),
            n => at += n,
        }
    }
    Ok(())
}
/// Replace what is at `path` (not through a final symbolic link).
fn fresh(fs: &mut Fs, path: &[u8], o: &Owner) -> Result<(Ino, Vec<u8>), Errno> {
    let (dir, name) = split(path);
    let d = mkdirs(fs, dir, o)?;
    match fs.unlink(d, name, &Cred::root()) {
        Ok(()) | Err(Errno::ENOENT) => Ok((d, name.to_vec())),
        Err(e) => Err(e),
    }
}
fn own(fs: &mut Fs, i: Ino, uid: u32, gid: u32, mode: Option<u32>) -> Result<(), Errno> {
    let c = Cred::root();
    fs.chown(i, Some(uid), Some(gid), &c)?;
    // After chown, which clears set-id bits.
    mode.map_or(Ok(()), |m| fs.chmod(i, m, &c))
}

/// Write `files` at `to`; the error names the path in the machine.
pub fn put(fs: &mut Fs, files: &Files, to: &str, o: &Owner) -> Result<(), (String, Errno)> {
    for e in &files.0 {
        let mut p = to.trim_end_matches('/').as_bytes().to_vec();
        if !e.path.is_empty() {
            p.push(b'/');
            p.extend_from_slice(&e.path);
        }
        let r = (|| match &e.body {
            Body::Dir => mkdirs(fs, &p, o).map(drop),
            Body::File(b) => {
                let (d, n) = fresh(fs, &p, o)?;
                let mode = o.mode.unwrap_or(if e.exec { 0o755 } else { 0o644 });
                let i = fs.create(d, &n, mode, &Cred::root())?;
                fill(fs, i, b)?;
                own(fs, i, o.uid, o.gid, Some(mode))
            }
            Body::Link(t) => {
                let (d, n) = fresh(fs, &p, o)?;
                let i = fs.symlink(d, &n, t, &Cred::root())?;
                own(fs, i, o.uid, o.gid, None)
            }
        })();
        r.map_err(|e| (String::from_utf8_lossy(&p).into_owned(), e))?;
    }
    Ok(())
}

/// Copy `from` in one filesystem to `to` in another with owners, modes, times and hard links. With
/// `overwrite` off, paths that exist are left alone.
pub fn graft(src: &Fs, from: &str, fs: &mut Fs, to: &str, overwrite: bool) -> Result<(), (String, Errno)> {
    let o = Owner { uid: 0, gid: 0, mode: None };
    let i = src.resolve(ROOT, from.as_bytes(), true, &Cred::root()).map_err(|e| (from.to_string(), e))?;
    let to = to.trim_end_matches('/').as_bytes().to_vec();
    walk(src, i, fs, to, overwrite, &o, &mut HashMap::new())
}
fn walk(src: &Fs, i: Ino, fs: &mut Fs, to: Vec<u8>, over: bool, o: &Owner, links: &mut HashMap<Ino, Ino>) -> Result<(), (String, Errno)> {
    let c = Cred::root();
    let here = |e| (String::from_utf8_lossy(&to).into_owned(), e);
    let st = *src.stat(i).map_err(here)?;
    let old = fs.resolve(ROOT, &to, st.kind == Kind::Dir, &c).ok();
    if st.kind == Kind::Dir {
        let new = match old {
            Some(d) => d,
            None => {
                let d = mkdirs(fs, &to, o).map_err(here)?;
                own(fs, d, st.uid, st.gid, Some(st.mode)).map_err(here)?;
                d
            }
        };
        if fs.stat(new).map_err(here)?.kind != Kind::Dir {
            return if over { Err(here(Errno::ENOTDIR)) } else { Ok(()) };
        }
        let mut l: Vec<_> = src.readdir(i, 0).map_err(here)?.map(|e| (e.name.to_vec(), e.ino)).collect();
        l.sort();
        for (n, ino) in l.into_iter().filter(|e| e.0 != b"." && e.0 != b"..") {
            let p = [&to[..], b"/", &n].concat();
            walk(src, ino, fs, p, over, o, links)?;
        }
        return Ok(());
    }
    if old.is_some() && !over {
        return Ok(());
    }
    (|| {
        let (d, n) = fresh(fs, &to, o)?;
        if let Some(l) = links.get(&i) {
            return fs.link(*l, d, &n, &c);
        }
        let new = match st.kind {
            Kind::Symlink => {
                let l = fs.symlink(d, &n, src.readlink(i)?, &c)?;
                own(fs, l, st.uid, st.gid, None)?;
                l
            }
            Kind::File => {
                let f = fs.create(d, &n, st.mode, &c)?;
                let mut b = vec![0; 1 << 20];
                let mut at = 0;
                while at < st.size {
                    let k = src.read_at(i, at, &mut b)?;
                    if k == 0 {
                        break;
                    }
                    fill_at(fs, f, at, &b[..k])?;
                    at += k as u64;
                }
                own(fs, f, st.uid, st.gid, Some(st.mode))?;
                f
            }
            _ => return Ok(()), // devices and sockets make no sense in another machine
        };
        if st.kind == Kind::File {
            // Python compares the times of its sources with those in its caches.
            fs.utimens(new, snowglob_fs::SetTime::At(st.atime), snowglob_fs::SetTime::At(st.mtime), &c)?;
        }
        links.insert(i, new);
        Ok(())
    })()
    .map_err(here)
}
fn fill_at(fs: &mut Fs, i: Ino, off: u64, data: &[u8]) -> Result<(), Errno> {
    let mut at = 0;
    while at < data.len() {
        match fs.write_at(i, off + at as u64, &data[at..])? {
            0 => return Err(Errno::ENOSPC),
            n => at += n,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(fs: &Fs, p: &str) -> Vec<u8> {
        snowglob_mold::read_file(fs, p, 1 << 20).unwrap()
    }
    #[test]
    fn put_and_graft() {
        let dir = std::env::temp_dir().join(format!("snowglob-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/x"), "one").unwrap();
        std::fs::write(dir.join("a/b/y"), "two").unwrap();
        std::os::unix::fs::symlink("b/y", dir.join("a/l")).unwrap();
        let mut left = 100;
        let f = Files::read(&dir, "a", &mut left).unwrap();
        assert_eq!(left, 94);
        let mut fs = Fs::new();
        let o = Owner { uid: 7, gid: 8, mode: None };
        put(&mut fs, &f, "/srv/app/", &o).unwrap();
        assert_eq!(read(&fs, "/srv/app/l"), b"two");
        let i = fs.resolve(ROOT, b"/srv/app/x", true, &Cred::root()).unwrap();
        assert_eq!((fs.stat(i).unwrap().uid, fs.stat(i).unwrap().mode), (7, 0o644));
        fs.link(i, ROOT, b"hard", &Cred::root()).unwrap();

        let mut to = Fs::new();
        put(&mut to, &Files(vec![Entry { path: vec![], exec: false, body: Body::File(b"old".into()) }]), "/srv/app/x", &o).unwrap();
        graft(&fs, "/", &mut to, "/", false).unwrap();
        assert_eq!((read(&to, "/srv/app/x"), read(&to, "/srv/app/l")), (b"old".to_vec(), b"two".to_vec()));
        graft(&fs, "/", &mut to, "/", true).unwrap();
        let ino = |p: &str| to.resolve(ROOT, p.as_bytes(), true, &Cred::root()).unwrap();
        assert_eq!((read(&to, "/hard"), ino("/hard")), (b"one".to_vec(), ino("/srv/app/x")));

        let before = f.digest();
        std::fs::write(dir.join("a/x"), "One").unwrap();
        assert_ne!(Files::read(&dir, "a", &mut Files::budget()).unwrap().digest(), before);
        assert!(Files::read(&dir, "a", &mut 5).is_err());
        assert!(inside(&dir, "../etc").is_err() && inside(&dir, "/etc").is_err());
        std::os::unix::fs::symlink("/etc", dir.join("out")).unwrap();
        assert!(inside(&dir, "out/passwd").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
