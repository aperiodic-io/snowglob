//! Blobs by digest, on disk if a cache directory is configured, else in memory.
use crate::error::{Error, Result};
use crate::reference::{Digest, Hasher};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// `<dir>/<algo>/<hex>`; entries appear by atomic rename and are re-verified on every use, so a
/// damaged entry is replaced, not trusted. Nothing is ever evicted here.
#[derive(Clone, Default)]
pub(crate) struct Cache {
    pub dir: Option<PathBuf>,
}

/// Verified content.
#[derive(Clone)]
pub(crate) enum Blob {
    Mem(Arc<Vec<u8>>),
    /// The open file that was hashed (not its path, which could be replaced), and its size.
    File(Arc<File>, u64),
}

pub(crate) struct BlobReader {
    blob: Blob,
    pos: u64,
}

impl Blob {
    pub fn reader(&self) -> BlobReader {
        BlobReader { blob: self.clone(), pos: 0 }
    }
    pub fn to_vec(&self) -> Result<Vec<u8>> {
        let mut v = Vec::new();
        self.reader().read_to_end(&mut v)?;
        Ok(v)
    }
}

impl Read for BlobReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = match &self.blob {
            Blob::Mem(v) => {
                let rest = &v[self.pos as usize..];
                let n = rest.len().min(buf.len());
                buf[..n].copy_from_slice(&rest[..n]);
                n
            }
            Blob::File(f, size) => {
                let max = (size - self.pos).min(buf.len() as u64) as usize;
                f.read_at(&mut buf[..max], self.pos)?
            }
        };
        self.pos += n as u64;
        Ok(n)
    }
}

impl Cache {
    pub fn path(&self, d: &Digest) -> Option<PathBuf> {
        self.dir.as_ref().map(|p| p.join(d.algo_name()).join(&d.hex))
    }

    pub fn has(&self, d: &Digest) -> bool {
        self.path(d).is_some_and(|p| p.is_file())
    }

    pub fn get(&self, d: &Digest, max: u64) -> Result<Option<Blob>> {
        let Some(p) = self.path(d) else { return Ok(None) };
        let Ok(f) = File::open(&p) else { return Ok(None) };
        let size = f.metadata()?.len();
        if size <= max {
            let b = Blob::File(Arc::new(f), size);
            let mut h = Hasher::new(d.algo);
            let mut r = b.reader();
            let mut buf = vec![0u8; 256 << 10];
            loop {
                match r.read(&mut buf)? {
                    0 => break,
                    n => h.update(&buf[..n]),
                }
            }
            if h.finish() == *d {
                return Ok(Some(b));
            }
        }
        let _ = fs::remove_file(&p);
        Ok(None)
    }

    pub fn put(&self, d: &Digest, data: &[u8]) -> Result<()> {
        if self.dir.is_some() {
            let mut w = self.writer(d, data.len() as u64)?;
            w.write(data)?;
            w.finish()?;
        }
        Ok(())
    }

    pub fn writer(&self, d: &Digest, size: u64) -> Result<BlobWriter> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let sink = match self.path(d) {
            None => Sink::Mem(Vec::new()),
            Some(dst) => {
                let dir = dst.parent().expect("cache path has a parent");
                fs::create_dir_all(dir)?;
                let tmp = dir.join(format!(".tmp-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
                let f = File::options().read(true).write(true).create(true).truncate(true).open(&tmp)?;
                Sink::File { f: Some(f), tmp, dst }
            }
        };
        Ok(BlobWriter { sink, hash: Some(Hasher::new(d.algo)), want: d.clone(), size, len: 0 })
    }
}

enum Sink {
    Mem(Vec<u8>),
    File { f: Option<File>, tmp: PathBuf, dst: PathBuf },
}

/// Hashes while writing; the blob becomes visible only once size and digest match.
pub(crate) struct BlobWriter {
    sink: Sink,
    hash: Option<Hasher>,
    want: Digest,
    size: u64,
    len: u64,
}

impl BlobWriter {
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn complete(&self) -> bool {
        self.len == self.size
    }
    pub fn write(&mut self, d: &[u8]) -> Result<()> {
        if d.len() as u64 > self.size - self.len {
            return Err(Error::Protocol(format!("{} is larger than declared", self.want)));
        }
        if let Some(h) = &mut self.hash {
            h.update(d);
        }
        match &mut self.sink {
            Sink::Mem(v) => v.extend_from_slice(d),
            Sink::File { f, .. } => f.as_mut().expect("open").write_all(d)?,
        }
        self.len += d.len() as u64;
        Ok(())
    }
    pub fn finish(mut self) -> Result<Blob> {
        self.want.expect(self.hash.take().expect("finished once").finish())?;
        Ok(match &mut self.sink {
            Sink::Mem(v) => Blob::Mem(Arc::new(std::mem::take(v))),
            Sink::File { f, tmp, dst } => {
                fs::rename(&*tmp, &*dst)?;
                Blob::File(Arc::new(f.take().expect("open")), self.len)
            }
        })
    }
}

impl Drop for BlobWriter {
    fn drop(&mut self) {
        if let Sink::File { f: Some(_), tmp, .. } = &self.sink {
            let _ = fs::remove_file(tmp);
        }
    }
}
