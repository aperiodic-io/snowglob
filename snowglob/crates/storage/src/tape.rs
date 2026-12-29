//! For tests of power loss: everything that a store does to its directory, in order, and writes that fail.
//!
//! A write is durable once it has ended, a name once the directory was flushed after it.
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum Ev {
    Begin {
        id: usize,
        what: &'static str,
        file: String,
        at: u64,
        data: Vec<u8>,
    },
    End(usize),
    /// What the next write of this kind says was settled a little before it begins: when there were so many events.
    Decided(&'static str, usize),
    /// Records up to this position of all that ever came need these blocks.
    Made(u64, Vec<(u64, u64)>),
    /// From now on the notes count the batch that was written last.
    Counts,
    /// Somebody is about to be told of everything up to this position.
    Told(u64),
    /// The store is made from here on, in a new directory.
    Dir,
    New(String),
    /// The names in the directory are there.
    DirSync,
    /// The directory got its name, which is there for sure once its parent was flushed.
    Placed,
    ParentSync,
    /// Something the test wants to remember.
    Say(String),
}
#[derive(Default)]
struct Tape {
    ev: Vec<Ev>,
    /// One in so many writes fails, 0: none. Whether its bytes arrive is open.
    fail: u64,
    /// The control: having failed once, a write is taken for done at the next try, as by those who only flush again.
    trust: bool,
    failed: Vec<(String, u64)>,
}
/// Directories that will have another name, and that name.
static MOVING: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(vec![]);
static T: Mutex<Option<HashMap<PathBuf, Tape>>> = Mutex::new(None);

fn with<R>(dir: &Path, f: impl FnOnce(&mut Tape) -> R) -> Option<R> {
    T.lock().unwrap().as_mut()?.get_mut(dir).map(f)
}
pub(super) fn made(tmp: &Path, dir: &Path) {
    let mut m = MOVING.lock().unwrap();
    m.retain(|x| x.1 != dir);
    m.push((tmp.into(), dir.into()));
    drop(m);
    note(dir, Ev::Dir);
}
fn known_as(dir: &Path) -> PathBuf {
    MOVING.lock().unwrap().iter().find(|x| x.0 == dir).map_or_else(|| dir.into(), |x| x.1.clone())
}
pub fn start(dir: &Path) {
    T.lock().unwrap().get_or_insert_default().insert(dir.into(), Tape::default());
}
pub fn stop(dir: &Path) -> Vec<Ev> {
    T.lock().unwrap().as_mut().and_then(|t| t.remove(dir)).unwrap_or_default().ev
}
pub fn faults(dir: &Path, one_in: u64, trust: bool) {
    with(dir, |t| (t.fail, t.trust) = (one_in, trust));
}
pub fn note(dir: &Path, e: Ev) {
    with(dir, |t| t.ev.push(e));
}
/// How much has happened so far.
pub(super) fn now(f: &File) -> usize {
    dir_of(f).and_then(|d| with(&d, |t| t.ev.len())).unwrap_or(0)
}
pub(super) fn tell(f: &File, e: Ev) {
    if let Some(d) = dir_of(f) {
        note(&d, e);
    }
}
pub(super) fn decided(f: &File, what: &'static str) {
    if let Some(d) = dir_of(f) {
        with(&d, |t| t.ev.push(Ev::Decided(what, t.ev.len())));
    }
}
fn dir_of(f: &File) -> Option<PathBuf> {
    if T.lock().unwrap().as_ref().is_none_or(HashMap::is_empty) {
        return None;
    }
    std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())).ok()?.parent().map(known_as)
}
fn eio() -> io::Error {
    io::Error::from_raw_os_error(libc::EIO)
}
/// `parts` go to `f` by `run`, after which they are durable. None: nobody listens.
pub(super) fn write(f: &File, what: &'static str, parts: &[(&[u8], u64)], run: impl FnOnce() -> io::Result<()>) -> Option<io::Result<()>> {
    if T.lock().unwrap().as_ref().is_none_or(HashMap::is_empty) {
        return None;
    }
    let path = std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())).ok()?;
    let (dir, file) = (&known_as(path.parent()?), path.file_name()?.to_str()?.to_string());
    let n = super::nonce();
    let place = (file.clone(), parts[0].1);
    let (ids, fails) = with(dir, |t| {
        if let Some(i) = t.failed.iter().position(|p| *p == place).filter(|_| t.trust) {
            t.failed.remove(i);
            return (vec![], false);
        }
        let first = t.ev.len();
        t.ev.extend(parts.iter().enumerate().map(|(i, (b, at))| Ev::Begin {
            id: first + i,
            what,
            file: file.clone(),
            at: *at,
            data: b.to_vec(),
        }));
        let fails = t.fail > 0 && n.is_multiple_of(t.fail);
        if fails && t.trust {
            t.failed.push(place);
        }
        ((first..first + parts.len()).collect(), fails)
    })?;
    if ids.is_empty() {
        return Some(Ok(()));
    }
    if fails {
        if n >> 32 & 1 == 0 {
            let _ = run();
        }
        return Some(Err(eio()));
    }
    // Some take long, so that others overtake them.
    std::thread::sleep(Duration::from_micros(if n >> 40 & 3 == 0 { n >> 8 & 4095 } else { n >> 8 & 127 }));
    let r = run();
    if r.is_ok() {
        with(dir, |t| t.ev.extend(ids.into_iter().map(Ev::End)));
    }
    Some(r)
}
pub(super) fn names(dir: &Path, run: impl FnOnce() -> io::Result<()>) -> Option<io::Result<()>> {
    // Either a new directory or the one that it is put in. Tests work side by side, so the latter must not be shared.
    let new = known_as(dir);
    let up = || MOVING.lock().unwrap().iter().find(|x| x.1.parent() == Some(dir)).map(|x| x.1.clone());
    let (dir, ev) = if new != dir { (new, Ev::DirSync) } else { (up()?, Ev::ParentSync) };
    let n = super::nonce();
    if with(&dir, |t| t.fail > 0 && n.is_multiple_of(t.fail))? {
        return Some(Err(eio()));
    }
    let r = run();
    if r.is_ok() {
        note(&dir, ev);
    }
    Some(r)
}
