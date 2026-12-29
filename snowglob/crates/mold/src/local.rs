//! Images from a file instead of a registry: what `docker save` and `podman save` write, and OCI layouts, as an archive or as a directory.
//!
//! The file is as untrusted as a registry. Everything in it goes to a directory of its own first, under the digest of what it really
//! contains; then the images in it are unpacked once, with the limits of a pull, and only what they needed is kept. Names are checked like
//! references, and never stand for an image in a registry: these images are `local:NAME`.
use crate::cache::{Blob, Cache};
use crate::error::{Error, Result};
use crate::reference::{clip, Digest, Hasher, Reference};
use crate::registry::MAX_MANIFEST;
use crate::unpack::{components, in_time};
use crate::{decompress, json, pull_from, tar, Image, Origin, PullRequest, MAX_LAYERS};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::Instant;

/// How such an image is named in place of a reference.
pub const PREFIX: &str = "local:";
/// Files in one archive. An image has a few for each layer.
const MAX_FILES: usize = 10_000;
const MAX_IMAGES: usize = 64;
const MAX_NAMES: usize = 10_000;

/// Loaded images: blobs by digest, and `names.json`.
pub struct Images {
    dir: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What to ask for, without `local:`: a name with its tag, or the digest if the file had no name for it.
    pub name: String,
    pub digest: Digest,
    /// Everything it consists of.
    blobs: Vec<Digest>,
}

/// What was loaded.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub name: String,
    pub digest: Digest,
    pub compressed_bytes: u64,
    pub usage: snowglob_fs::Usage,
}

/// Where the parts of a loaded image are.
struct Local {
    cache: Cache,
    deadline: Option<Instant>,
    used: Mutex<HashSet<Digest>>,
}
impl Local {
    fn get(&self, d: &Digest, size: u64) -> Result<Blob> {
        self.used.lock().unwrap().insert(d.clone());
        in_time(self.deadline)?;
        self.cache.get(d, size)?.ok_or_else(|| Error::NotFound(format!("{d} is missing in the file, damaged, or larger than declared")))
    }
}
impl Origin for Local {
    fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
    fn manifest(&self, _: Option<&str>, digest: Option<&Digest>) -> Result<(Vec<u8>, Digest)> {
        let d = digest.ok_or_else(|| Error::InvalidReference("no digest".into()))?;
        Ok((self.get(d, MAX_MANIFEST)?.to_vec()?, d.clone()))
    }
    fn has(&self, _: &Digest) -> bool {
        true
    }
    fn blob(&self, d: &Digest, size: u64, _: &AtomicBool, on_bytes: &(dyn Fn(i64) + Sync)) -> Result<Blob> {
        let b = self.get(d, size)?;
        on_bytes(size as i64);
        Ok(b)
    }
}

/// Reads at most so much, and not beyond the deadline.
struct Bounded<R> {
    inner: R,
    left: u64,
    deadline: Option<Instant>,
}
impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        in_time(self.deadline).map_err(|e| io::Error::other(e.to_string()))?;
        let n = self.inner.read(b)?;
        self.left = self.left.checked_sub(n as u64).ok_or_else(|| io::Error::other("the file has more in it than an image may have"))?;
        Ok(n)
    }
}

/// A directory that goes away with whoever made it.
struct Staging {
    dir: PathBuf,
    cache: Cache,
    /// Files by their path, and links with where they lead.
    files: HashMap<Vec<u8>, (Digest, u64)>,
    links: HashMap<Vec<u8>, Vec<u8>>,
}
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
impl Staging {
    fn add(&mut self, path: &[u8], r: &mut dyn Read) -> Result<()> {
        let parts = components(path)?;
        let path = parts.join(&b'/');
        // A blob says itself what it has to be.
        let want = match parts[..] {
            [b"blobs", algo, hex] => {
                let s = |b| String::from_utf8_lossy(b).into_owned();
                Some(Digest::parse(&format!("{}:{}", s(algo), s(hex)))?)
            }
            _ => None,
        };
        fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join("new");
        let mut f = File::create(&tmp)?;
        let (mut hash, mut size) = (Hasher::new(want.as_ref().map_or(crate::Algo::Sha256, |d| d.algo)), 0);
        let mut b = vec![0; 256 << 10];
        loop {
            let n = match r.read(&mut b) {
                Ok(0) => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                n => n?,
            };
            hash.update(&b[..n]);
            f.write_all(&b[..n])?;
            size += n as u64;
        }
        let d = hash.finish();
        if let Some(w) = want {
            w.expect(d.clone())?;
        }
        if self.links.contains_key(&path) || self.files.get(&path).is_some_and(|f| f.0 != d) {
            return Err(Error::Layer(format!("two different files are named {}", show(&path))));
        }
        self.count()?;
        // It is kept if the image needs it, and then it has to outlast a power cut.
        f.sync_all()?;
        let to = self.cache.path(&d).expect("it has a directory");
        fs::create_dir_all(to.parent().unwrap())?;
        fs::rename(&tmp, to)?;
        self.files.insert(path, (d, size));
        Ok(())
    }
    fn count(&self) -> Result<()> {
        if self.files.len() + self.links.len() < MAX_FILES {
            return Ok(());
        }
        Err(Error::Limit(format!("more than {MAX_FILES} files in the archive")))
    }
    fn link(&mut self, path: &[u8], to: &[u8], symbolic: bool) -> Result<()> {
        let parts = components(path)?;
        let mut whole = vec![];
        if symbolic && !to.starts_with(b"/") {
            whole = parts[..parts.len().saturating_sub(1)].join(&b'/');
            whole.push(b'/');
        }
        whole.extend_from_slice(to);
        let to = components(&whole)?.join(&b'/');
        let path = parts.join(&b'/');
        self.count()?;
        if self.files.contains_key(&path) || self.links.insert(path.clone(), to).is_some() {
            return Err(Error::Layer(format!("two different files are named {}", show(&path))));
        }
        Ok(())
    }
    /// Older versions of Docker save a layer that two images share as a link.
    fn find(&self, path: &str) -> Result<&(Digest, u64)> {
        let mut p = components(path.as_bytes())?.join(&b'/');
        for _ in 0..8 {
            if let Some(f) = self.files.get(&p) {
                return Ok(f);
            }
            match self.links.get(&p) {
                Some(to) => p = to.clone(),
                None => break,
            }
        }
        Err(Error::NotFound(format!("{:?} is not in the file", clip(path))))
    }
    fn json(&self, path: &str) -> Result<Option<Value>> {
        let Ok((d, size)) = self.find(path) else { return Ok(None) };
        if *size > MAX_MANIFEST {
            return Err(Error::Limit(format!("{path} is too large")));
        }
        self.cache.get(d, *size)?.map(|b| json(&b.to_vec()?)).transpose()
    }

    /// The images: names, and the digest of a manifest or an index.
    fn images(&self) -> Result<Vec<(Vec<String>, Digest)>> {
        let list = |v: &Value| v.as_array().cloned().ok_or_else(|| bad("a list is missing"));
        // Recent versions of Docker write both. This one has the digests that a registry would have.
        if let Some(v) = self.json("index.json")? {
            let mut out = vec![];
            for e in list(&v["manifests"])? {
                let a = &e["annotations"];
                // Statements about an image, not one.
                if a["vnd.docker.reference.type"].is_string() {
                    continue;
                }
                // The second is often only the tag.
                let whole = a["org.opencontainers.image.ref.name"].as_str().filter(|n| n.contains([':', '/']));
                let name = a["io.containerd.image.name"].as_str().or(whole);
                out.push((name.map(String::from).into_iter().collect(), Digest::parse(e["digest"].as_str().unwrap_or(""))?));
            }
            return Ok(out);
        }
        let Some(v) = self.json("manifest.json")? else {
            return Err(no_image());
        };
        let mut out = vec![];
        for e in list(&v)?.iter().take(MAX_IMAGES + 1) {
            let part = |p: &Value, kind: &str| {
                let (d, size) = self.find(p.as_str().ok_or_else(|| bad("a path is missing"))?)?;
                Ok(json!({"mediaType": format!("application/vnd.docker.{kind}"), "digest": d.to_string(), "size": size}))
            };
            let layers = list(&e["Layers"])?;
            if layers.len() > MAX_LAYERS {
                return Err(Error::Limit(format!("more than {MAX_LAYERS} layers")));
            }
            let layers = layers.iter().map(|l| part(l, "image.rootfs.diff.tar")).collect::<Result<Vec<_>>>()?;
            // Its name is what it has to be, too; the layers are checked against what it says.
            let config = part(&e["Config"], "container.image.v1+json")?;
            let hex = e["Config"].as_str().unwrap_or("").strip_suffix(".json").unwrap_or("");
            if hex.len() == 64 {
                Digest::parse(&format!("sha256:{hex}"))?.expect(Digest::parse(config["digest"].as_str().unwrap())?)?;
            }
            let m = json!({
                "schemaVersion": 2, "mediaType": "application/vnd.docker.distribution.manifest.v2+json", "config": config, "layers": layers,
            });
            let m = m.to_string().into_bytes();
            let d = Digest::of(&m);
            self.cache.put(&d, &m)?;
            let names = e["RepoTags"].as_array().map(Vec::as_slice).unwrap_or_default().iter();
            out.push((names.take(MAX_NAMES).filter_map(|n| n.as_str().map(String::from)).collect(), d));
        }
        Ok(out)
    }
}

fn no_image() -> Error {
    let s = "the file is neither an archive of `docker save` nor an OCI layout (`docker export` writes the files of a container without its image: take `docker save`)";
    Error::Unsupported(s.into())
}
/// Said by a reader that knows only layers. `first`: nothing of the archive could be read.
fn unread(e: Error, first: bool) -> Error {
    match &e {
        Error::Layer(_) if first => no_image(),
        Error::Layer(m) | Error::Io(m) if m.ends_with(tar::TRUNCATED) => {
            Error::Unsupported("the file ends too early: it was not written or copied completely".into())
        }
        _ => e,
    }
}
fn bad(s: &str) -> Error {
    Error::Layer(format!("malformed image archive: {s}"))
}
fn show(p: &[u8]) -> String {
    format!("{:?}", clip(&String::from_utf8_lossy(p)))
}

/// As people write it: `alpine:latest` for `docker.io/library/alpine:latest`.
fn name(s: &str) -> Result<String> {
    let r = Reference::parse(s)?;
    if r.digest.is_some() {
        return Err(Error::InvalidReference(format!("{:?} names a digest", clip(s))));
    }
    let n = r.to_string();
    let n = n.strip_prefix("docker.io/").unwrap_or(&n);
    Ok(n.strip_prefix("library/").unwrap_or(n).into())
}

impl Images {
    pub fn new(dir: impl Into<PathBuf>) -> Images {
        Images { dir: dir.into() }
    }

    /// Take the images in `file`: `-` is the standard input. `called` names the only one of them.
    pub fn load(&self, file: &Path, called: Option<&str>, req: &PullRequest) -> Result<Vec<Loaded>> {
        let called = called.map(name).transpose()?;
        let _lock = self.lock()?;
        let deadline = req.timeout.map(|t| Instant::now() + t);
        let dir = self.dir.join("new");
        // Of somebody who was killed: nobody else is here.
        let _ = fs::remove_dir_all(&dir);
        let mut s = Staging { cache: Cache { dir: Some(dir.join("blobs")) }, dir, files: HashMap::new(), links: HashMap::new() };
        let left = req.max_bytes.max(req.max_unpacked_bytes).saturating_add(64 << 20);

        let from_stdin = file == Path::new("-");
        let named = |e: io::Error| Error::Io(format!("{}: {e}", file.display()));
        if !from_stdin && fs::metadata(file).map_err(named)?.is_dir() {
            read_dir(file, &mut s, left, deadline)?;
        } else {
            let from: Box<dyn Read + Send> = if from_stdin { Box::new(io::stdin()) } else { Box::new(File::open(file).map_err(named)?) };
            if let (false, Some((spill, _))) = (from_stdin, &req.spill) {
                spill.begin(fs::metadata(file)?.len(), 0).map_err(Error::Limit)?;
            }
            // On both sides: compressed data can go on for long without giving a byte.
            let plain = decompress::open(Bounded { inner: from, left, deadline })?;
            let mut tar = tar::Reader::new(Bounded { inner: plain, left, deadline });
            let mut n = 0;
            while let Some(e) = tar.next_entry().map_err(|e| unread(e, n == 0))? {
                n += 1;
                if n > MAX_FILES {
                    return Err(Error::Limit(format!("more than {MAX_FILES} files in the archive")));
                }
                match e.kind {
                    tar::Kind::File => s.add(&e.path, &mut Content(&mut tar)).map_err(|e| unread(e, false))?,
                    tar::Kind::Symlink => s.link(&e.path, &e.link, true)?,
                    tar::Kind::Hardlink => s.link(&e.path, &e.link, false)?,
                    // Nothing that an image needs.
                    _ => {}
                }
            }
        }

        let found = s.images()?;
        if found.is_empty() || found.len() > MAX_IMAGES {
            return Err(Error::Limit(format!("the file has {} images; it may have 1 to {MAX_IMAGES}", found.len())));
        }
        // Of one image with several names there is one entry for each.
        let mut digests: Vec<Digest> = vec![];
        found.iter().for_each(|f| {
            if !digests.contains(&f.1) {
                digests.push(f.1.clone())
            }
        });
        if called.is_some() && digests.len() > 1 {
            return Err(Error::InvalidReference("one name for several images".into()));
        }
        let (mut out, mut entries) = (vec![], vec![]);
        for d in digests {
            let mut names = match &called {
                Some(n) => vec![n.clone()],
                None => found.iter().filter(|f| f.1 == d).flat_map(|f| &f.0).map(|n| name(n)).collect::<Result<Vec<_>>>()?,
            };
            names.sort();
            names.dedup();
            if names.is_empty() {
                names.push(d.to_string());
            }
            let from = Local { cache: s.cache.clone(), deadline, used: Mutex::default() };
            let (image, _) = pull_from(req, &from, reference(&names[0], &d))?;
            let mut blobs: Vec<Digest> = from.used.into_inner().unwrap().into_iter().collect();
            blobs.sort_by(|a, b| a.hex.cmp(&b.hex));
            for name in names {
                out.push(Loaded {
                    name: name.clone(),
                    digest: d.clone(),
                    compressed_bytes: image.compressed_bytes,
                    usage: image.fs.usage(),
                });
                entries.push(Entry { name, digest: d.clone(), blobs: blobs.clone() });
            }
        }

        // All of it is good. First the parts, then the names for them.
        let to = self.cache();
        for d in entries.iter().flat_map(|e| &e.blobs).collect::<HashSet<_>>() {
            let (from, to) = (s.cache.path(d).unwrap(), to.path(d).unwrap());
            fs::create_dir_all(to.parent().unwrap())?;
            fs::rename(from, &to)?;
            File::open(to.parent().unwrap())?.sync_all()?;
        }
        let mut all = self.list()?;
        all.extend(entries.into_iter().map(|e| (e.name.clone(), e)));
        if all.len() > MAX_NAMES {
            return Err(Error::Limit(format!("more than {MAX_NAMES} names of loaded images")));
        }
        self.write(&all)?;
        Ok(out)
    }

    /// By name.
    pub fn list(&self) -> Result<BTreeMap<String, Entry>> {
        let b = match fs::read(self.dir.join("names.json")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            b => b?,
        };
        let entry = |(name, v): (&String, &Value)| {
            let digest = Digest::parse(v["digest"].as_str().unwrap_or(""))?;
            let blobs = v["blobs"].as_array().map(Vec::as_slice).unwrap_or_default().iter();
            let blobs = blobs.map(|d| Digest::parse(d.as_str().unwrap_or(""))).collect::<Result<_>>()?;
            Ok((name.clone(), Entry { name: name.clone(), digest, blobs }))
        };
        json(&b)?["images"].as_object().ok_or_else(|| bad("names.json is damaged"))?.iter().map(entry).collect()
    }

    /// Forget a name, and what only it needed. `false`: there is none.
    pub fn remove(&self, wanted: &str) -> Result<bool> {
        let _lock = self.lock()?;
        let mut all = self.list()?;
        let gone = all.remove(&key(wanted)?).is_some();
        if gone {
            self.write(&all)?;
        }
        Ok(gone)
    }

    pub(crate) fn open(&self, wanted: &str, req: &PullRequest) -> Result<Image> {
        let k = key(wanted)?;
        // By digest whatever it is called.
        let all = self.list()?;
        let e = all.get(&k).or_else(|| all.values().find(|e| e.digest.to_string() == k));
        let e = e.ok_or_else(|| Error::NotFound(format!("no loaded image is named {k:?}; see `snowglob image list`")))?;
        let from = Local { cache: self.cache(), deadline: req.timeout.map(|t| Instant::now() + t), used: Mutex::default() };
        pull_from(req, &from, reference(&e.name, &e.digest)).map(|(image, _)| image)
    }

    /// Delete what a killed process left, unless somebody is at it just now.
    pub fn tidy(&self) {
        let new = self.dir.join("new");
        if !new.exists() {
            return;
        }
        let Ok(lock) = File::open(self.dir.join("lock")) else { return };
        if lock.try_lock().is_ok() {
            let _ = fs::remove_dir_all(new);
        }
    }
    fn cache(&self) -> Cache {
        Cache { dir: Some(self.dir.join("blobs")) }
    }
    /// One at a time; readers need none, as `names.json` is replaced whole.
    fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.dir)?;
        let f = File::create(self.dir.join("lock"))?;
        f.lock()?;
        Ok(f)
    }
    fn write(&self, all: &BTreeMap<String, Entry>) -> Result<()> {
        let of = |e: &Entry| json!({"digest": e.digest.to_string(), "blobs": e.blobs.iter().map(Digest::to_string).collect::<Vec<_>>()});
        let v = json!({"images": all.iter().map(|(n, e)| (n.clone(), of(e))).collect::<serde_json::Map<_, _>>()});
        let (tmp, to) = (self.dir.join("names.tmp"), self.dir.join("names.json"));
        let mut f = File::create(&tmp)?;
        f.write_all(v.to_string().as_bytes())?;
        f.sync_all()?;
        fs::rename(tmp, to)?;
        File::open(&self.dir)?.sync_all()?;
        // Nobody finds these any more.
        let keep: HashSet<&Digest> = all.values().flat_map(|e| &e.blobs).collect();
        for algo in fs::read_dir(self.dir.join("blobs")).into_iter().flatten().flatten() {
            for f in fs::read_dir(algo.path()).into_iter().flatten().flatten() {
                let d = format!("{}:{}", algo.file_name().to_string_lossy(), f.file_name().to_string_lossy());
                if !Digest::parse(&d).is_ok_and(|d| keep.contains(&d)) {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        Ok(())
    }
}

/// A name with its tag, or a digest.
fn key(wanted: &str) -> Result<String> {
    if Digest::parse(wanted).is_ok() {
        Ok(wanted.into())
    } else {
        name(wanted)
    }
}
fn reference(name: &str, d: &Digest) -> Reference {
    let named = Reference::parse(name).ok().filter(|_| Digest::parse(name).is_err());
    let r = named.unwrap_or(Reference { registry: "local".into(), repository: "image".into(), tag: None, digest: None });
    Reference { digest: Some(d.clone()), ..r }
}

struct Content<'a, R>(&'a mut tar::Reader<R>);
impl<R: Read> Read for Content<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b).map_err(|e| io::Error::other(e.to_string()))
    }
}

/// An OCI layout that was never packed. Only plain files: a link could lead anywhere.
fn read_dir(dir: &Path, s: &mut Staging, mut left: u64, deadline: Option<Instant>) -> Result<()> {
    let mut all = vec![(b"index.json".to_vec(), dir.join("index.json")), (b"manifest.json".to_vec(), dir.join("manifest.json"))];
    for algo in ["sha256", "sha512"] {
        for f in fs::read_dir(dir.join("blobs").join(algo)).into_iter().flatten() {
            let f = f?;
            all.push(([b"blobs/", algo.as_bytes(), b"/", f.file_name().as_encoded_bytes()].concat(), f.path()));
            if all.len() > MAX_FILES {
                return Err(Error::Limit(format!("more than {MAX_FILES} files in the archive")));
            }
        }
    }
    for (name, p) in all {
        if !fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let mut r = Bounded { inner: File::open(&p)?, left, deadline };
        s.add(&name, &mut r)?;
        left = r.left;
    }
    Ok(())
}
