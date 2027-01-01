//! Sealed machines on disk, one file per step, named by the step's key.
//!
//! A page is named by the first 8 bytes of its SHA-256, and a file holds only pages that none of its
//! ancestors has. The rest of the machine is written in full with those names in place of the pages,
//! so its hash identifies the machine: two machines are the same exactly if their digests are.
//!
//! ```text
//! "MOTETPL1" | 4 header length | 32 SHA-256 of header, names and state | header (JSON) | names, 8 each | state | pages
//! ```
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use snowglob_crystal::{Machine, PageSink, PageSource, Pid};
use snowglob_flake::{Frame, PAGE_SIZE};

use crate::error::{Error, Result};
use crate::files::hex;

const MAGIC: &[u8; 8] = b"MOTETPL1";
const PAGE: u64 = PAGE_SIZE as u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Service {
    pub name: String,
    pub pid: Pid,
    pub reseeds: bool,
}
/// Random bytes drawn by one program through one library before the seal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RandomUse {
    pub pid: Pid,
    pub command: String,
    pub via: String,
    pub calls: u64,
    pub bytes: u64,
    pub largest: u64,
}
/// What the image says about starting programs.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Base {
    pub env: Vec<(String, String)>,
    pub workdir: String,
    pub argv: Vec<String>,
    pub user: String,
}
/// Kept with a machine because the machine itself cannot tell.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Info {
    pub base: Base,
    pub services: Vec<Service>,
    pub random: Vec<RandomUse>,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Header {
    pub key: String,
    pub parent: Option<String>,
    pub title: String,
    pub pages: usize,
    pub state_len: usize,
    /// Of the whole machine.
    pub digest: String,
    pub info: Info,
}

fn name_of(b: &[u8]) -> u64 {
    u64::from_le_bytes(Sha256::digest(b)[..8].try_into().expect("a hash has 32 bytes"))
}

fn page_bytes(f: &Frame) -> [u8; PAGE_SIZE] {
    let mut p = [0; PAGE_SIZE];
    assert!(f.peek(&mut p), "a page of an image could not be read");
    p
}

/// Pages already in the files of a step and its ancestors.
#[derive(Default)]
pub struct Known {
    by_name: HashMap<u64, Frame>,
    /// Holding a frame makes it immutable, so that its number stands for its contents.
    by_frame: HashMap<u32, (u64, Frame)>,
}
struct Sink<'a> {
    known: &'a mut Known,
    new: Vec<(u64, Frame)>,
    clash: bool,
}
impl PageSink for Sink<'_> {
    fn page(&mut self, f: &Frame) -> u64 {
        if let Some((n, _)) = self.known.by_frame.get(&f.index()) {
            return *n;
        }
        let n = name_of(&page_bytes(f));
        match self.known.by_name.get(&n) {
            Some(o) => self.clash |= page_bytes(o) != page_bytes(f),
            None => {
                self.known.by_name.insert(n, f.clone());
                self.new.push((n, f.clone()));
            }
        }
        self.known.by_frame.insert(f.index(), (n, f.clone()));
        n
    }
}
impl PageSource for Known {
    fn page(&mut self, id: u64) -> Option<Frame> {
        self.by_name.get(&id).cloned()
    }
}

/// A machine written down: its state, and the pages that were not known before.
pub struct Written {
    pub state: Vec<u8>,
    pub digest: String,
    new: Vec<(u64, Frame)>,
}
impl Written {
    pub fn new_pages(&self) -> usize {
        self.new.len()
    }
}
pub fn write_down(m: &Machine, known: &mut Known) -> Result<Written> {
    let mut s = Sink { known, new: vec![], clash: false };
    let mut state = Vec::new();
    m.encode(None, &mut state, &mut s);
    if s.clash {
        return Err(Error::new("two different pages have the same 64-bit hash; the machine cannot be stored"));
    }
    let digest = hex(&Sha256::digest(&state));
    Ok(Written { state, digest, new: s.new })
}

/// An open step file: header, names of its pages, state, and where the pages start.
type Head = (File, Header, Vec<u64>, Vec<u8>, u64);

/// The cache directory.
#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
}
fn io(what: &str, p: &Path, e: std::io::Error) -> Error {
    Error::new(format!("cannot {what} {}: {e}", p.display()))
}

impl Store {
    pub fn open(dir: &Path) -> Result<Store> {
        for d in ["steps", "blobs"] {
            let p = dir.join(d);
            std::fs::create_dir_all(&p).map_err(|e| io("create", &p, e))?;
        }
        Ok(Store { dir: dir.into() })
    }
    pub fn blobs(&self) -> PathBuf {
        self.dir.join("blobs")
    }
    /// Random bytes made once per cache. Seeds of builds derive from them, so that what is made in a
    /// build (keys, salts) can be repeated here, but not guessed by somebody who has the recipe.
    pub fn secret(&self) -> Result<[u8; 32]> {
        let p = self.dir.join("secret");
        for _ in 0..2 {
            match std::fs::read(&p) {
                Ok(b) => return b.try_into().map_err(|_| Error::new(format!("{} is damaged", p.display()))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io("read", &p, e)),
            }
            let mut b = [0; 32];
            File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| io("read", Path::new("/dev/urandom"), e))?;
            let tmp = self.temp("secret");
            self.replace(&tmp, |f| f.write_all(&b))?;
            // The first of several processes wins.
            let _ = std::fs::hard_link(&tmp, &p);
            let _ = std::fs::remove_file(&tmp);
        }
        Err(Error::new(format!("cannot create {}", p.display())))
    }
    fn temp(&self, name: &str) -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        self.dir.join(format!("{name}.{}.{}.tmp", std::process::id(), N.fetch_add(1, Relaxed)))
    }
    fn replace(&self, tmp: &Path, f: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>) -> Result<()> {
        let r = File::options().write(true).create_new(true).mode(0o600).open(tmp).and_then(|file| {
            let mut w = BufWriter::with_capacity(1 << 20, file);
            f(&mut w)?;
            w.flush()
        });
        r.map_err(|e| {
            let _ = std::fs::remove_file(tmp);
            io("write", tmp, e)
        })
    }
    fn put(&self, name: &str, f: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>) -> Result<()> {
        let (tmp, p) = (self.temp(name.rsplit('/').next().unwrap_or(name)), self.dir.join(name));
        self.replace(&tmp, f)?;
        std::fs::rename(&tmp, &p).map_err(|e| io("write", &p, e))
    }
    /// Small facts by name: digests of image tags, results of probes.
    pub fn note<T: for<'a> Deserialize<'a>>(&self, name: &str) -> Option<T> {
        serde_json::from_slice(&std::fs::read(self.dir.join(format!("{name}.json"))).ok()?).ok()
    }
    pub fn set_note<T: Serialize>(&self, name: &str, v: &T) -> Result<()> {
        let b = serde_json::to_vec(v).map_err(|e| Error::new(e.to_string()))?;
        self.put(&format!("{name}.json"), |f| f.write_all(&b))
    }

    fn step(&self, key: &str) -> PathBuf {
        self.dir.join("steps").join(key)
    }
    pub fn save(&self, h: &Header, w: &Written) -> Result<()> {
        let json = serde_json::to_vec(h).map_err(|e| Error::new(e.to_string()))?;
        let names: Vec<u8> = w.new.iter().flat_map(|p| p.0.to_le_bytes()).collect();
        let sum = Sha256::new().chain_update(&json).chain_update(&names).chain_update(&w.state).finalize();
        self.put(&format!("steps/{}", h.key), |f| {
            f.write_all(MAGIC)?;
            f.write_all(&(json.len() as u32).to_le_bytes())?;
            for b in [&sum[..], &json, &names, &w.state] {
                f.write_all(b)?;
            }
            w.new.iter().try_for_each(|p| f.write_all(&page_bytes(&p.1)))
        })
    }
    /// Header, names and state of a step, checked. `None` if it is missing or damaged.
    fn head(&self, key: &str) -> Option<Head> {
        let mut f = File::open(self.step(key)).ok()?;
        let mut fixed = [0; 44];
        f.read_exact(&mut fixed).ok()?;
        let len = u32::from_le_bytes(fixed[8..12].try_into().ok()?) as u64;
        let size = f.metadata().ok()?.len();
        if &fixed[..8] != MAGIC || len > size {
            return None;
        }
        let mut json = vec![0; len as usize];
        f.read_exact(&mut json).ok()?;
        let h: Header = serde_json::from_slice(&json).ok()?;
        // Nobody has checked these numbers yet: a sum that wraps could fit the size of the file.
        let pages = h.pages as u64;
        let at = pages.checked_mul(8)?.checked_add(h.state_len as u64)?.checked_add(44 + len)?;
        if h.key != key || size != at.checked_add(pages.checked_mul(PAGE)?)? {
            return None;
        }
        let (mut names, mut state) = (vec![0; h.pages * 8], vec![0; h.state_len]);
        f.read_exact(&mut names).ok()?;
        f.read_exact(&mut state).ok()?;
        let sum = Sha256::new().chain_update(&json).chain_update(&names).chain_update(&state).finalize();
        if sum[..] != fixed[12..44] {
            return None;
        }
        let names = names.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes"))).collect();
        Some((f, h, names, state, at))
    }
    pub fn header(&self, key: &str) -> Option<Header> {
        self.head(key).map(|h| h.1)
    }
    /// The machine of a step, unsealed, with every page checked. `None` if anything is missing or
    /// damaged; the step is then built again.
    pub fn load(&self, key: &str) -> Option<(Machine, Header, Known)> {
        let (mut files, mut next, mut first) = (Vec::new(), Some(key.to_string()), None);
        while let Some(k) = next {
            let (f, h, names, state, at) = self.head(&k)?;
            // For `prune`: this was of use today.
            let _ = f.set_modified(SystemTime::now());
            next = h.parent.clone();
            first.get_or_insert((h, state));
            files.push((f, names, at));
            if files.len() > 10_000 {
                return None;
            }
        }
        const RUN: usize = 256;
        let jobs: Vec<_> =
            files.iter().flat_map(|(f, n, at)| n.chunks(RUN).enumerate().map(move |(i, c)| (f, c, at + (i * RUN) as u64 * PAGE))).collect();
        let (turn, out) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        let work = || -> Option<()> {
            let (mut buf, mut got) = (vec![0; RUN * PAGE_SIZE], Vec::new());
            while let Some((f, names, at)) = jobs.get(turn.fetch_add(1, Relaxed)) {
                let b = &mut buf[..names.len() * PAGE_SIZE];
                f.read_exact_at(b, *at).ok()?;
                for (n, p) in names.iter().zip(b.chunks_exact(PAGE_SIZE)) {
                    if name_of(p) != *n {
                        return None;
                    }
                    got.push((*n, Frame::from_slice(p)));
                }
            }
            out.lock().ok()?.extend(got);
            Some(())
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        let ok = std::thread::scope(|s| {
            let l: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            l.into_iter().all(|t| matches!(t.join(), Ok(Some(()))))
        });
        if !ok {
            return None;
        }
        let mut known = Known::default();
        for (n, f) in out.into_inner().ok()? {
            known.by_frame.insert(f.index(), (n, f.clone()));
            known.by_name.insert(n, f);
        }
        let (h, state) = first?;
        let m = Machine::decode(None, &state, &mut known)?;
        Some((m, h, known))
    }
    /// Delete what no build has used for `age`, except what newer steps are based on. Returns the
    /// number of bytes freed.
    pub fn prune(&self, age: Duration) -> Result<u64> {
        let old = |m: &std::fs::Metadata| m.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e >= age);
        let list = |d: PathBuf| -> Vec<(PathBuf, std::fs::Metadata)> {
            let l = std::fs::read_dir(d).into_iter().flatten().flatten();
            l.filter_map(|e| Some((e.path(), e.metadata().ok()?))).collect()
        };
        let steps = list(self.dir.join("steps"));
        let mut keep = std::collections::HashSet::new();
        for (p, _) in steps.iter().filter(|s| !old(&s.1)) {
            let mut k = p.file_name().map(|n| n.to_string_lossy().into_owned());
            while let Some(x) = k.filter(|x| keep.insert(x.clone())) {
                k = self.header(&x).and_then(|h| h.parent);
            }
        }
        let mut dead: Vec<_> =
            steps.into_iter().filter(|(p, _)| !p.file_name().is_some_and(|n| keep.contains(&*n.to_string_lossy()))).collect();
        for d in list(self.blobs()).into_iter().filter(|d| d.1.is_dir()) {
            dead.extend(list(d.0).into_iter().filter(|b| old(&b.1)));
        }
        dead.extend(list(self.dir.clone()).into_iter().filter(|(p, m)| p.extension().is_some_and(|e| e == "tmp") && old(m)));
        let mut freed = 0;
        for (p, m) in dead {
            if std::fs::remove_file(p).is_ok() {
                freed += m.len();
            }
        }
        Ok(freed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A damaged file is no step, whatever its lengths say, and reading it neither panics nor asks for memory without end.
    #[test]
    fn a_damaged_step_is_no_step() {
        let dir = std::env::temp_dir().join(format!("snowglob-steps-{}", std::process::id()));
        let st = Store::open(&dir).unwrap();
        let h = Header {
            key: "k".into(),
            parent: None,
            title: "t".into(),
            pages: 2,
            state_len: 100,
            digest: "d".into(),
            info: Info::default(),
        };
        let page = |c| (c as u64, Frame::from_slice(&[c; 9]));
        st.save(&h, &Written { new: vec![page(1), page(2)], state: vec![7; 100], digest: String::new() }).unwrap();
        let good = std::fs::read(st.step("k")).unwrap();
        assert_eq!(st.header("k").unwrap().state_len, 100);
        let json = 44..44 + u32::from_le_bytes(good[8..12].try_into().unwrap()) as usize;
        let text = String::from_utf8(good[json.clone()].to_vec()).unwrap();
        let put = |json: &str, b: &[u8]| {
            let b = [&b[..8], &(json.len() as u32).to_le_bytes(), &b[12..44], json.as_bytes(), &b[44 + text.len()..]].concat();
            std::fs::write(st.step("k"), b).unwrap();
        };
        // Lengths that come out as the true size of the file if the sum wraps.
        let changed = |pages: u64, len: u64| {
            let t = text.replace("\"pages\":2", &format!("\"pages\":{pages}"));
            t.replace("\"state_len\":100", &format!("\"state_len\":{len}"))
        };
        for pages in [1u64 << 61, u64::MAX, u64::MAX / 8, 1 << 52] {
            let rest = good.len() as u64 - 44;
            for len in [100, u64::MAX, rest.wrapping_sub(pages.wrapping_mul(8 + PAGE)).wrapping_sub(text.len() as u64)] {
                put(&changed(pages, len), &good);
                assert!(st.header("k").is_none(), "{pages} pages, {len} bytes of state");
            }
        }
        let mut r = crate::noise::Noise::new();
        let head = &good[..good.len() - 2 * PAGE_SIZE];
        for _ in 0..crate::noise::rounds(3000) {
            let b = r.damage(head, &[b"18446744073709551615", b"\"pages\":", &[0xff; 4]]);
            if b != head {
                std::fs::write(st.step("k"), [&b, &good[head.len()..]].concat()).unwrap();
                assert!(st.header("k").is_none());
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
