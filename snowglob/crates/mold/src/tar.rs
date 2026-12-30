//! Streaming tar reader for hostile input: ustar, pax (`x`/`g`) and GNU long names.
//!
//! Every size is bounded before it is used, arithmetic is checked, and all failures are errors.
use crate::error::{Error, Result};
use std::io::Read;

pub(crate) const TRUNCATED: &str = "archive is truncated";
const BLOCK: u64 = 512;
/// Paths longer than this cannot be used by a guest anyway.
const MAX_NAME: u64 = 64 << 10;
const MAX_PAX: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Hardlink,
    Symlink,
    Char { major: u32, minor: u32 },
    Block { major: u32, minor: u32 },
    Dir,
    Fifo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: Vec<u8>,
    pub link: Vec<u8>,
    pub kind: Kind,
    /// Permission bits only (07777).
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub mtime_ns: i64,
    /// Content length; zero unless `kind` is `File`.
    pub size: u64,
    pub xattrs: Vec<(Vec<u8>, Vec<u8>)>,
}

#[derive(Clone, Default)]
struct Pax {
    path: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
    uid: Option<u64>,
    gid: Option<u64>,
    mtime_ns: Option<i64>,
    xattrs: Vec<(Vec<u8>, Vec<u8>)>,
}

pub struct Reader<R> {
    inner: R,
    /// Unread content of the current entry, and its padding.
    left: u64,
    pad: u64,
    global: Pax,
    /// Bytes of global headers. Each entry gets a copy of what they say.
    global_bytes: u64,
    /// Bytes of extended headers read since somebody last asked.
    pub(crate) header_bytes: u64,
    done: bool,
}

fn bad(s: impl Into<String>) -> Error {
    Error::Layer(s.into())
}

impl<R: Read> Reader<R> {
    pub fn new(inner: R) -> Reader<R> {
        Reader { inner, left: 0, pad: 0, global: Pax::default(), global_bytes: 0, header_bytes: 0, done: false }
    }

    /// Next entry, skipping any content of the previous one that was not read.
    pub fn next_entry(&mut self) -> Result<Option<Entry>> {
        if self.done {
            return Ok(None);
        }
        self.skip_rest()?;
        let mut pax = self.global.clone();
        self.header_bytes += self.global_bytes;
        let (mut long_name, mut long_link): (Option<Vec<u8>>, Option<Vec<u8>>) = (None, None);
        let mut meta = 0u32;
        loop {
            let mut h = [0u8; 512];
            if !self.read_header(&mut h)? {
                if meta > 0 {
                    return Err(bad("archive ends after an extension header"));
                }
                self.done = true;
                return Ok(None);
            }
            let size = number(&h[124..136])?;
            let flag = h[156];
            if matches!(flag, b'x' | b'g' | b'L' | b'K') {
                meta += 1;
                if meta > 16 {
                    return Err(bad("too many extension headers"));
                }
                let max = if matches!(flag, b'L' | b'K') { MAX_NAME } else { MAX_PAX };
                let data = self.read_meta(size, max)?;
                match flag {
                    b'L' => long_name = Some(until_nul(&data).to_vec()),
                    b'K' => long_link = Some(until_nul(&data).to_vec()),
                    b'x' => pax.merge(&data)?,
                    _ => {
                        // Each entry after them carries a copy of what they say.
                        if self.global_bytes + size > MAX_PAX {
                            return Err(bad("global pax headers together are larger than 1 MiB"));
                        }
                        self.global.merge(&data)?;
                        self.global_bytes += size;
                        // A per-file header seen earlier would win, but `g` always comes first.
                        pax = self.global.clone();
                    }
                }
                continue;
            }
            let ustar = &h[257..263] == b"ustar\0";
            let mut path = until_nul(&h[0..100]).to_vec();
            if ustar && h[345] != 0 {
                let mut p = until_nul(&h[345..500]).to_vec();
                p.push(b'/');
                p.append(&mut path);
                path = p;
            }
            let path = pax.path.take().or(long_name).unwrap_or(path);
            let link = pax.link.take().or(long_link).unwrap_or_else(|| until_nul(&h[157..257]).to_vec());
            if path.is_empty() || path.contains(&0) || link.contains(&0) {
                return Err(bad("empty or NUL-containing path"));
            }
            let size = pax.size.unwrap_or(size);
            let dev = || -> Result<(u32, u32)> {
                let n = |r| number(r)?.try_into().map_err(|_| bad("device number too large"));
                Ok((n(&h[329..337])?, n(&h[337..345])?))
            };
            let kind = match flag {
                b'0' | 0 | b'7' if path.ends_with(b"/") => Kind::Dir, // pre-POSIX convention
                b'0' | 0 | b'7' => Kind::File,
                b'1' => Kind::Hardlink,
                b'2' => Kind::Symlink,
                b'3' => dev().map(|(major, minor)| Kind::Char { major, minor })?,
                b'4' => dev().map(|(major, minor)| Kind::Block { major, minor })?,
                b'5' => Kind::Dir,
                b'6' => Kind::Fifo,
                f => return Err(Error::Unsupported(format!("tar entry type {:?}", f as char))),
            };
            // Only regular files carry content; other types ignore the size field.
            let size = if kind == Kind::File { size } else { 0 };
            self.begin(size)?;
            let id = |v: u64| u32::try_from(v).ok().filter(|&v| v != u32::MAX).ok_or_else(|| bad("uid or gid too large"));
            let mtime_ns = match pax.mtime_ns {
                Some(t) => t,
                None => signed(&h[136..148])?.checked_mul(1_000_000_000).ok_or_else(|| bad("mtime out of range"))?,
            };
            return Ok(Some(Entry {
                path,
                link,
                kind,
                mode: (number(&h[100..108])? & 0o7777) as u32,
                uid: id(match pax.uid {
                    Some(v) => v,
                    None => number(&h[108..116])?,
                })?,
                gid: id(match pax.gid {
                    Some(v) => v,
                    None => number(&h[116..124])?,
                })?,
                mtime_ns,
                size,
                xattrs: pax.xattrs,
            }));
        }
    }

    /// Read content of the current entry; 0 at its end.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let n = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        if n == 0 {
            return Ok(0);
        }
        let n = read_some(&mut self.inner, &mut buf[..n])?;
        if n == 0 {
            return Err(bad(TRUNCATED));
        }
        self.left -= n as u64;
        Ok(n)
    }

    pub fn into_inner(self) -> R {
        self.inner
    }

    fn begin(&mut self, size: u64) -> Result<()> {
        if size > i64::MAX as u64 {
            return Err(bad("entry too large"));
        }
        self.left = size;
        self.pad = (BLOCK - size % BLOCK) % BLOCK;
        Ok(())
    }

    fn skip_rest(&mut self) -> Result<()> {
        let mut n = self.left + self.pad;
        let mut buf = [0u8; 8192];
        while n > 0 {
            let want = n.min(buf.len() as u64) as usize;
            let got = read_some(&mut self.inner, &mut buf[..want])?;
            if got == 0 {
                return Err(bad(TRUNCATED));
            }
            n -= got as u64;
        }
        (self.left, self.pad) = (0, 0);
        Ok(())
    }

    fn read_meta(&mut self, size: u64, max: u64) -> Result<Vec<u8>> {
        if size > max {
            return Err(bad("extension header too large"));
        }
        self.begin(size)?;
        self.header_bytes += size;
        let mut out = vec![0u8; size as usize];
        let mut at = 0;
        while at < out.len() {
            at += self.read(&mut out[at..])?;
        }
        self.skip_rest()?;
        Ok(out)
    }

    /// False at the end of the archive (a zero block, or a clean end of stream).
    fn read_header(&mut self, h: &mut [u8; 512]) -> Result<bool> {
        let mut at = 0;
        while at < h.len() {
            let n = read_some(&mut self.inner, &mut h[at..])?;
            if n == 0 {
                return if at == 0 { Ok(false) } else { Err(bad(TRUNCATED)) };
            }
            at += n;
        }
        if h.iter().all(|&b| b == 0) {
            return Ok(false);
        }
        let want = number(&h[148..156])?;
        let (mut u, mut s) = (0u64, 0i64);
        for (i, &b) in h.iter().enumerate() {
            let b = if (148..156).contains(&i) { b' ' } else { b };
            u += b as u64;
            s += (b as i8) as i64;
        }
        if want != u && want as i64 != s {
            return Err(bad("bad header checksum"));
        }
        Ok(true)
    }
}

fn read_some(r: &mut impl Read, buf: &mut [u8]) -> Result<usize> {
    loop {
        match r.read(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            // Decompressors report corrupt data as I/O errors.
            Err(e) => return Err(bad(e.to_string())),
            Ok(n) => return Ok(n),
        }
    }
}

fn until_nul(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

fn number(f: &[u8]) -> Result<u64> {
    u64::try_from(signed(f)?).map_err(|_| bad("negative number in header"))
}

/// Octal text, or GNU base-256 when the top bit is set.
fn signed(f: &[u8]) -> Result<i64> {
    let range = || bad("number out of range in header");
    if f[0] & 0x80 != 0 {
        let neg = f[0] & 0x40 != 0;
        let mut v: i64 = if neg { -1 } else { 0 };
        for (i, &b) in f.iter().enumerate() {
            let b = match (i, neg) {
                (0, true) => b, // sign bits are already ones
                (0, false) => b & 0x7f,
                _ => b,
            };
            v = v.checked_mul(256).ok_or_else(range)?;
            v |= b as i64;
        }
        return Ok(v);
    }
    let t = until_nul(f);
    let start = t.iter().position(|&c| c != b' ').unwrap_or(t.len());
    let t = &t[start..];
    let end = t.iter().position(|&c| c == b' ').unwrap_or(t.len());
    let mut v: i64 = 0;
    for &c in &t[..end] {
        if !(b'0'..=b'7').contains(&c) {
            return Err(bad("invalid octal number in header"));
        }
        v = v.checked_mul(8).ok_or_else(range)? + (c - b'0') as i64;
    }
    Ok(v)
}

fn decimal(b: &[u8]) -> Option<u64> {
    if b.is_empty() || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(b).ok()?.parse().ok()
}

/// `[-]seconds[.fraction]` in nanoseconds.
fn pax_time(b: &[u8]) -> Option<i64> {
    let (neg, b) = match b.strip_prefix(b"-") {
        Some(r) => (true, r),
        None => (false, b),
    };
    let dot = b.iter().position(|&c| c == b'.');
    let (secs, frac) = match dot {
        Some(i) => (&b[..i], &b[i + 1..]),
        None => (b, &b""[..]),
    };
    if !frac.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let ns = (0..9).fold(0i64, |a, i| a * 10 + frac.get(i).map_or(0, |c| (c - b'0') as i64));
    let v = i64::try_from(decimal(secs)?).ok()?.checked_mul(1_000_000_000)?.checked_add(ns)?;
    Some(if neg { -v } else { v })
}

impl Pax {
    fn merge(&mut self, mut d: &[u8]) -> Result<()> {
        let err = || bad("malformed pax record");
        while !d.is_empty() && d[0] != 0 {
            let sp = d.iter().take(20).position(|&c| c == b' ').ok_or_else(err)?;
            let len = decimal(&d[..sp]).and_then(|n| usize::try_from(n).ok()).ok_or_else(err)?;
            if len < sp + 3 || len > d.len() || d[len - 1] != b'\n' {
                return Err(err());
            }
            let rec = &d[sp + 1..len - 1];
            d = &d[len..];
            let eq = rec.iter().position(|&c| c == b'=').ok_or_else(err)?;
            let (key, val) = (&rec[..eq], &rec[eq + 1..]);
            // An empty value deletes an earlier (global) setting.
            fn num(v: &[u8]) -> Result<Option<u64>> {
                if v.is_empty() {
                    return Ok(None);
                }
                decimal(v).map(Some).ok_or_else(|| bad("malformed pax number"))
            }
            let text = |v: &[u8]| (!v.is_empty()).then(|| v.to_vec());
            match key {
                b"path" => self.path = text(val),
                b"linkpath" => self.link = text(val),
                b"size" => self.size = num(val)?,
                b"uid" => self.uid = num(val)?,
                b"gid" => self.gid = num(val)?,
                b"mtime" if val.is_empty() => self.mtime_ns = None,
                b"mtime" => self.mtime_ns = Some(pax_time(val).ok_or_else(|| bad("malformed pax mtime"))?),
                _ if key.starts_with(b"GNU.sparse.") => return Err(Error::Unsupported("sparse files in tar".into())),
                _ => {
                    if let Some(name) = key.strip_prefix(b"SCHILY.xattr.") {
                        self.xattrs.retain(|(k, _)| k != name);
                        if self.xattrs.len() >= 256 {
                            return Err(bad("too many extended attributes"));
                        }
                        self.xattrs.push((name.to_vec(), val.to_vec()));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::{rounds, Noise};

    fn header(name: &[u8], flag: u8, size: usize) -> [u8; 512] {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name);
        for (at, t) in [
            (100, "0000644\0"),
            (108, "0001750\0"),
            (116, "0001750\0"),
            (124, &format!("{size:011o}\0")),
            (136, "00000001000\0"),
            (257, "ustar\x0000"),
        ] {
            h[at..at + t.len()].copy_from_slice(t.as_bytes());
        }
        h[156] = flag;
        h
    }
    fn seal(h: &mut [u8]) {
        h[148..156].fill(b' ');
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    }
    /// Gives at most `most` bytes at a time.
    struct Bits<'a>(&'a [u8], usize);
    impl Read for Bits<'_> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            let n = b.len().min(self.1);
            self.0.read(&mut b[..n])
        }
    }
    /// What is in there up to the first error, and whether there was one. Content is looked at for every second entry only.
    fn all(b: &[u8], most: usize) -> (Vec<(Entry, Vec<u8>)>, Option<String>) {
        let (mut r, mut out) = (Reader::new(Bits(b, most)), vec![]);
        loop {
            match r.next_entry() {
                Ok(None) => return (out, None),
                Err(e) => return (out, Some(e.to_string())),
                Ok(Some(e)) => {
                    let mut c = vec![];
                    let mut part = [0; 700];
                    while out.len() % 2 == 0 {
                        match r.read(&mut part) {
                            Ok(0) => break,
                            Ok(n) => c.extend_from_slice(&part[..n]),
                            Err(e) => return (out, Some(e.to_string())),
                        }
                    }
                    assert!(out.len() % 2 == 1 || c.len() as u64 == e.size, "less content than it says, and no error");
                    out.push((e, c));
                }
            }
        }
    }
    /// A global header says something for every entry after it, so each entry carries a copy. What they say together is bounded as one
    /// header is, or a small layer of many of them would be held, and copied, many times over.
    #[test]
    fn global_headers_together_are_bounded() {
        let record = |name: &str, n: usize| {
            let body = format!(" SCHILY.xattr.user.{name}={}\n", "v".repeat(n));
            let mut len = body.len() + 1;
            while format!("{len}{body}").len() != len {
                len += 1;
            }
            format!("{len}{body}").into_bytes()
        };
        let layer = |globals: &[Vec<u8>]| {
            let mut out = vec![];
            for (i, g) in globals.iter().map(|g| (header(b"g", b'g', g.len()), g)).enumerate() {
                let (mut h, d) = g;
                seal(&mut h);
                out.extend_from_slice(&h);
                out.extend_from_slice(d);
                out.resize(out.len().next_multiple_of(512), 0);
                let mut f = header(format!("f{i}").as_bytes(), b'0', 0);
                seal(&mut f);
                out.extend_from_slice(&f);
            }
            out.resize(out.len() + 1024, 0);
            out
        };
        let (ok, e) = all(&layer(&[record("a", 400 << 10), record("b", 400 << 10)]), 1 << 20);
        assert_eq!((ok.len(), e), (2, None), "800 KiB together");
        let (ok, e) = all(&layer(&[record("a", 600 << 10), record("b", 600 << 10)]), 1 << 20);
        assert_eq!(ok.len(), 1);
        assert!(e.as_deref().is_some_and(|e| e.contains("global")), "{e:?}");
    }
    /// Whatever is in a layer: no panic, no more than there is, and the same however the bytes arrive.
    #[test]
    fn damage_is_an_error_or_another_archive() {
        let mut r = Noise::new();
        let pax = b"19 path=dir/longer\n12 size=700\n27 SCHILY.xattr.user.a=bcd\n20 mtime=-12.000005\n";
        let mut big = [0u8; 12];
        (big[0], big[11]) = (0x80, 9);
        let parts: Vec<(Vec<u8>, Vec<u8>)> = vec![
            (header(b"a", b'0', 1000).to_vec(), vec![1; 1000]),
            (header(b"x", b'x', pax.len()).to_vec(), pax.to_vec()),
            (header(b"b", b'0', 700).to_vec(), vec![2; 700]),
            (header(b"@LongLink", b'L', 201).to_vec(), [vec![b'n'; 200], vec![0]].concat()),
            ([&header(b"c", b'0', 9)[..124], &big, &header(b"c", b'0', 9)[136..]].concat(), vec![3; 9]),
            (header(b"dev", b'3', 0).to_vec(), vec![]),
            (header(b"g", b'g', 13).to_vec(), b"13 uid=70000\n".to_vec()),
            (header(b"d/", b'5', 0).to_vec(), vec![]),
        ];
        let build = |parts: &[(Vec<u8>, Vec<u8>)]| {
            let mut out = vec![];
            for (h, d) in parts {
                let mut h = h.clone();
                h.resize(512, 0);
                seal(&mut h);
                out.extend([&h, &d[..]].concat());
                out.resize(out.len().next_multiple_of(512), 0);
            }
            out.resize(out.len() + 1024, 0);
            out
        };
        let good = all(&build(&parts), 512);
        assert_eq!((good.0.len(), &good.1), (5, &None));
        let e = &good.0[1].0;
        assert_eq!((&e.path[..], e.size, e.mtime_ns, e.xattrs.len()), (&b"dir/longer"[..], 700, -12_000_005_000, 1));
        assert_eq!((good.0[2].0.path.len(), good.0[2].0.size, good.0[4].0.uid), (200, 9, 70000));
        let words: [&[u8]; 7] =
            [b"77777777777\0", &[0x80, 0xff, 0xff], &[0xff; 12], b"size=", b"18446744073709551615", b"-9223372036.9", b" "];
        let (mut fine, mut wrong) = (0, 0);
        for _ in 0..rounds(20_000) {
            let mut p = parts.clone();
            // With a right checksum, or no damage would come past it.
            for _ in 0..=r.below(2) {
                let i = r.below(p.len());
                if r.below(2) == 0 {
                    p[i].0 = r.damage(&p[i].0, &words)
                } else {
                    p[i].1 = r.damage(&p[i].1, &words)
                }
                p[i].0.truncate(512);
            }
            let mut b = build(&p);
            if r.below(8) == 0 {
                b.truncate(r.below(b.len()));
            }
            let (x, y) = (all(&b, 1 + r.below(600)), all(&b, usize::MAX));
            assert_eq!(x, y);
            assert!(x.0.iter().map(|e| e.1.len()).sum::<usize>() <= b.len());
            if x.1.is_none() {
                fine += 1
            } else {
                wrong += 1
            }
        }
        assert!(fine > 1000 && wrong > 1000, "{fine} read, {wrong} refused: this looks at too little");
    }
}
