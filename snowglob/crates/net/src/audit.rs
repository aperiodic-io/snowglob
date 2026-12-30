//! An append-only log, one JSON object per line. No line, no connection.
//!
//! When `NAME.jsonl` is full it becomes `NAME.N.jsonl`, where N is the number of the line that comes after
//! it, and never changes again. The chain of hashes goes on across files.
//!
//! What a guest does in a loop is limited, not left out: see [`Audit::note`].
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Longest text of the guest's choosing in one field.
const TEXT_MAX: usize = 253;

pub struct Audit {
    path: PathBuf,
    /// `None` after a failed write: the next one opens the file again and looks where it stands.
    file: Option<File>,
    seq: u64,
    prev: String,
    len: u64,
    keep: Keep,
    /// By session.
    windows: BTreeMap<String, Window>,
    /// Of all sessions together.
    all: (Option<Instant>, u32),
    /// A line could not be written since.
    stuck: bool,
    /// The file ended without "stop", and doesn't say so yet.
    unclean: bool,
    /// Whether the disk has room to spare, when that was looked at, and how.
    room: (bool, Option<Instant>, Room),
    /// How a line is made sure of: `sync_data`, unless a test has the disk slow.
    sync: SyncFn,
    /// The lines before this one are on disk.
    synced: u64,
}
type Room = Box<dyn Fn(&File) -> bool + Send>;
type SyncFn = std::sync::Arc<dyn Fn(&File) -> io::Result<()> + Send + Sync>;
/// See [`Audit::to_sync`].
pub struct Pending {
    f: File,
    how: SyncFn,
    /// What is on disk once it is done: see [`Audit::synced_to`].
    pub upto: u64,
}
impl Pending {
    pub fn sync(self) -> io::Result<()> {
        (self.how)(&self.f)
    }
}
/// What a session did since `since`.
struct Window {
    since: Instant,
    different: u32,
    /// By what makes them the same: the text of the line.
    entries: BTreeMap<String, Again>,
}
/// Entries like one that was written: they are counted, and get one line together.
struct Again {
    kind: &'static str,
    fields: Map<String, Value>,
    more: u64,
    first_ms: u64,
    last_ms: u64,
    sums: Vec<(&'static str, u64)>,
}
/// Why there is no line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    Disk,
    /// More different ones in a minute than allowed.
    Many,
}
/// How many different entries a session and all of them together may cause in one window. Unset: any number.
#[derive(Clone, Copy, Debug, Default)]
pub struct Most {
    pub one: Option<u32>,
    pub all: Option<u32>,
}
/// What must be true when `note` returns without an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sure {
    /// Nothing: it has happened already. If there is no room the line comes later.
    Best,
    Written,
    OnDisk,
}
pub const MANY: &str = "too many different destinations in a minute";
/// How much log there may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Keep {
    /// Start a new file at this size.
    pub file_bytes: u64,
    /// Remove the oldest full files beyond this number. Unset: keep all, and when the disk is full, no network.
    pub files: Option<usize>,
    /// Entries of a session that are the same within this time become one, with a count. 0: a line for each.
    pub again_ms: u64,
}
impl Default for Keep {
    fn default() -> Keep {
        Keep { file_bytes: 64 << 20, files: None, again_ms: 60_000 }
    }
}
/// Commands stop when a disk is nearly full (`docs/OPERATING.md`). The log stops before that, or a guest could stop them with it.
fn has_room(f: &File) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: a plain struct, filled by the call; the descriptor is open.
    let (r, s) = unsafe {
        let mut s: libc::statfs = std::mem::zeroed();
        (libc::fstatfs(f.as_raw_fd(), &mut s), s)
    };
    let (all, free) = (s.f_blocks as u128 * s.f_bsize as u128, s.f_bavail as u128 * s.f_bsize as u128);
    // Some file systems have no size.
    r != 0 || all == 0 || free > (all / 10).min(512 << 20)
}
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
fn hash(line: &[u8]) -> String {
    Sha256::digest(line).iter().map(|b| format!("{b:02x}")).collect()
}

impl Audit {
    pub fn open(path: &Path) -> io::Result<Audit> {
        Audit::keeping(path, Keep::default())
    }
    pub fn keeping(path: &Path, keep: Keep) -> io::Result<Audit> {
        let mut a = Audit {
            path: path.into(),
            file: None,
            seq: 0,
            prev: hash(b""),
            len: 0,
            keep,
            windows: BTreeMap::new(),
            all: (None, 0),
            stuck: false,
            unclean: false,
            room: (true, None, Box::new(has_room)),
            sync: std::sync::Arc::new(File::sync_data),
            synced: 0,
        };
        match a.reopen() {
            Ok(last) => a.unclean = last.is_some_and(|l| l != "stop"),
            // A full disk must not keep us from starting: without us the server doesn't either, and nobody could make room by deleting
            // machines. Until this file can be written nothing is connected.
            Err(e) if e.kind() == io::ErrorKind::StorageFull => a.unclean = true,
            Err(e) => return Err(e),
        }
        let _ = a.began();
        Ok(a)
    }
    /// For tests: who says whether the disk has room.
    pub fn with_room(mut self, f: impl Fn(&File) -> bool + Send + 'static) -> Audit {
        self.room = (true, None, Box::new(f));
        self
    }
    /// Whether a line was written that is not known to be on disk: maybe the one that what was just noted is counted in, which another
    /// is making sure of just now.
    pub fn unsure(&self) -> bool {
        self.synced < self.seq
    }
    /// What makes the lines written so far sure, to be done after letting go of the log: others need not wait for the disk too.
    pub fn to_sync(&self) -> io::Result<Pending> {
        let f = self.file.as_ref().ok_or(io::ErrorKind::NotFound)?.try_clone()?;
        Ok(Pending { f, how: self.sync.clone(), upto: self.seq })
    }
    /// The lines before `upto` are on disk.
    pub fn synced_to(&mut self, upto: u64) {
        self.synced = self.synced.max(upto);
    }
    /// That could not be done: as after a line that could not be written.
    pub fn sync_failed(&mut self) {
        self.file = None;
        self.stuck = true;
    }
    /// For tests: how lines are made sure of, in place of `sync_data`.
    pub fn with_sync(mut self, f: impl Fn(&File) -> io::Result<()> + Send + Sync + 'static) -> Audit {
        self.sync = std::sync::Arc::new(f);
        self
    }
    /// Note what a session did. The first of its kind gets its line at once. Those with the same `fields` in the time after it are
    /// counted, and get one line when it is over, with `more`, `first_ms` and `last_ms` and the sums of `sums`. So nothing is left
    /// out, whatever a guest does all day, and what limits the lines is `most`: an error means that it must not happen.
    #[allow(clippy::too_many_arguments)]
    pub fn note(
        &mut self,
        now: Instant,
        session: &str,
        kind: &'static str,
        mut fields: Map<String, Value>,
        sums: &[(&'static str, u64)],
        most: Most,
        sure: Sure,
    ) -> Result<(), No> {
        fields.insert("session".into(), session.into());
        fields.values_mut().for_each(cut);
        let must = sure != Sure::Best;
        if must && !self.has_room(now) {
            return Err(No::Disk);
        }
        let key = format!("{kind} {}", Value::Object(fields.clone()));
        let entries = self.windows.get_mut(session).map(|w| &mut w.entries);
        if let Some(mut e) = entries.and_then(|e| e.remove(&key)) {
            e.add(sums);
            // After a line that could not be written nobody knows whether the one with the count could be. This is that line.
            let r = if must && self.stuck { self.line(&e, sure == Sure::OnDisk).map(|_| e.told()) } else { Ok(()) };
            if r.is_err() {
                e.take(sums);
            }
            self.keep_entry(session, now, key, e);
            return r.map_err(|_| No::Disk);
        }
        let each = self.keep.again_ms == 0;
        if !each {
            if self.all.0.is_none_or(|t| now.saturating_duration_since(t) >= self.window()) {
                self.all = (Some(now), 0);
            }
            let one = self.windows.get(session).map_or(0, |w| w.different);
            if most.one.is_some_and(|m| one >= m) || most.all.is_some_and(|m| self.all.1 >= m) {
                return Err(No::Many);
            }
        }
        let mut e = Again { kind, fields, more: 0, first_ms: 0, last_ms: 0, sums: sums.iter().map(|s| (s.0, 0)).collect() };
        let mut line = e.fields.clone();
        line.extend(sums.iter().map(|s| (s.0.to_string(), json!(s.1))));
        if self.write(kind, Value::Object(line), sure == Sure::OnDisk).is_err() {
            if must {
                return Err(No::Disk);
            }
            // Its line comes when there is room.
            e.add(sums);
        }
        if !each {
            self.keep_entry(session, now, key, e);
            if most.one.or(most.all).is_some() {
                self.all.1 += 1;
                self.windows.get_mut(session).into_iter().for_each(|w| w.different += 1);
            }
        }
        Ok(())
    }
    fn keep_entry(&mut self, session: &str, now: Instant, key: String, e: Again) {
        let w = self.windows.entry(session.into()).or_insert_with(|| Window { since: now, different: 0, entries: BTreeMap::new() });
        w.entries.insert(key, e);
    }
    fn window(&self) -> Duration {
        Duration::from_millis(self.keep.again_ms)
    }
    fn has_room(&mut self, now: Instant) -> bool {
        if self.room.1.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(1)) {
            let ok = self.file.as_ref().is_none_or(|f| (self.room.2)(f));
            (self.room.0, self.room.1) = (ok, Some(now));
        }
        self.room.0
    }
    fn line(&mut self, e: &Again, sync: bool) -> io::Result<()> {
        let mut l = e.fields.clone();
        l.extend(e.sums.iter().map(|s| (s.0.to_string(), json!(s.1))));
        l.extend([("more", e.more), ("first_ms", e.first_ms), ("last_ms", e.last_ms)].map(|(k, v)| (k.to_string(), json!(v))));
        self.write(e.kind, Value::Object(l), sync)
    }
    /// Write the counts of what is over; with `end` all of them. Call it now and then.
    pub fn tick(&mut self, now: Instant, end: bool) {
        let old = |w: &Window| end || now.saturating_duration_since(w.since) >= self.window();
        let over: Vec<String> = self.windows.iter().filter(|w| old(w.1)).map(|w| w.0.clone()).collect();
        for name in over {
            let Some(mut w) = self.windows.remove(&name) else { continue };
            while let Some((k, e)) = w.entries.pop_first() {
                if e.more > 0 && self.line(&e, false).is_err() {
                    // It stays until there is room, and so does the limit.
                    w.entries.insert(k, e);
                    self.windows.insert(name, w);
                    return;
                }
            }
        }
    }
    /// A clean end: all counts are written.
    pub fn stop(&mut self) {
        self.tick(Instant::now(), true);
        if self.seq > 0 && self.windows.is_empty() {
            let _ = self.write("stop", json!({}), true);
        }
    }
    /// Returns the kind of the last line, if there is one.
    fn reopen(&mut self) -> io::Result<Option<String>> {
        let mut last = None;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = File::options().read(true).append(true).create(true).mode(0o600).open(&self.path)?;
        self.len = f.metadata()?.len();
        if self.len == 0 {
            // Perhaps the process ended just after the last file was put away.
            if let Some((_, p)) = full_files(&self.path)?.last() {
                last = Some(self.look_at(&mut File::open(p)?)?.1);
            }
        } else {
            let (torn, kind) = self.look_at(&mut f)?;
            last = Some(kind);
            if torn {
                // A crash or a full disk cut the last line. It stays, as a line of its own.
                f.write_all(b"\n")?;
                self.len += 1;
            }
        }
        self.file = Some(f);
        Ok(last)
    }
    /// Learn from the end of a file where the chain stands. True if its last line has no end, and that line's kind.
    fn look_at(&mut self, f: &mut File) -> io::Result<(bool, String)> {
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(64 << 10)))?;
        let mut tail = Vec::new();
        f.take(64 << 10).read_to_end(&mut tail)?;
        let torn = tail.last().is_some_and(|c| *c != b'\n');
        if torn {
            tail.push(b'\n');
        }
        let lines: Vec<&[u8]> = tail.split(|c| *c == b'\n').collect();
        if let Some(l) = lines.len().checked_sub(2).map(|i| lines[i]) {
            self.prev = hash(l);
        }
        let seq = lines.iter().rev().find_map(|l| serde_json::from_slice::<Value>(l).ok()?.get("seq")?.as_u64());
        self.seq = seq.map_or(0, |s| s + 1).max(self.seq);
        let kind =
            lines.len().checked_sub(2).and_then(|i| serde_json::from_slice::<Value>(lines[i]).ok()?["kind"].as_str().map(String::from));
        Ok((torn, kind.unwrap_or_default()))
    }
    /// Put the file away and begin the next one.
    fn rotate(&mut self) -> io::Result<()> {
        let Some(f) = self.file.take() else { return Ok(()) };
        f.sync_all()?;
        self.synced_to(self.seq);
        std::fs::rename(&self.path, full_name(&self.path, self.seq))?;
        self.reopen()?;
        File::open(self.path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")))?.sync_all()?;
        let old = full_files(&self.path)?;
        for (n, p) in &old[..old.len().saturating_sub(self.keep.files.unwrap_or(usize::MAX))] {
            std::fs::remove_file(p)?;
            self.append("removed", json!({"before": n}), false)?;
        }
        Ok(())
    }
    /// Whoever adds the numbers up has to know that they are too small at this place.
    fn began(&mut self) -> io::Result<()> {
        if self.unclean && self.file.is_some() {
            self.append("start", json!({"error": "ended without \"stop\": what came again in its last minute was not counted"}), false)?;
            self.unclean = false;
        }
        Ok(())
    }
    /// Append one line. With `sync` it, and all lines before it, are on disk when this returns.
    pub fn write(&mut self, kind: &str, fields: Value, sync: bool) -> io::Result<()> {
        if self.file.is_none() {
            self.reopen()?;
        }
        self.began()?;
        if self.len >= self.keep.file_bytes.max(1) {
            self.rotate()?;
        }
        let r = self.append(kind, fields, sync);
        self.stuck = r.is_err();
        r
    }
    fn append(&mut self, kind: &str, fields: Value, sync: bool) -> io::Result<()> {
        let ms = now_ms();
        let mut m = Map::new();
        m.insert("seq".into(), json!(self.seq));
        m.insert("time_ms".into(), json!(ms));
        m.insert("kind".into(), json!(kind));
        if let Value::Object(o) = fields {
            for (k, mut v) in o {
                cut(&mut v);
                m.insert(k, v);
            }
        }
        m.insert("prev".into(), json!(self.prev));
        let mut line = serde_json::to_vec(&m)?;
        let h = hash(&line);
        line.push(b'\n');
        let f = self.file.as_mut().ok_or(io::ErrorKind::NotFound)?;
        if let Err(e) = f.write_all(&line).and_then(|_| if sync { (self.sync)(f) } else { Ok(()) }) {
            self.file = None;
            return Err(e);
        }
        self.prev = h;
        self.seq += 1;
        self.len += line.len() as u64;
        if sync {
            self.synced_to(self.seq);
        }
        Ok(())
    }
}

impl Again {
    fn add(&mut self, sums: &[(&'static str, u64)]) {
        let ms = now_ms();
        self.more += 1;
        self.last_ms = ms;
        if self.more == 1 {
            self.first_ms = ms;
        }
        for (s, n) in self.sums.iter_mut().zip(sums) {
            s.1 = s.1.saturating_add(n.1);
        }
    }
    /// It did not happen after all.
    fn take(&mut self, sums: &[(&'static str, u64)]) {
        self.more -= 1;
        for (s, n) in self.sums.iter_mut().zip(sums) {
            s.1 = s.1.saturating_sub(n.1);
        }
    }
    /// A line has said it.
    fn told(&mut self) {
        self.more = 0;
        self.sums.iter_mut().for_each(|s| s.1 = 0);
    }
}
pub(crate) fn object(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}
/// The guest chooses names, of any length.
fn cut(v: &mut Value) {
    if let Value::String(s) = v {
        if s.len() > TEXT_MAX {
            *s = s.chars().take(TEXT_MAX).collect();
        }
    }
}

/// `dir/audit.jsonl` and 12: `dir/audit.000000000012.jsonl`.
fn full_name(path: &Path, seq: u64) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    path.with_file_name(format!("{stem}.{seq:012}{ext}"))
}
/// The files put away so far, oldest first.
fn full_files(path: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut l = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let p = e?.path();
        let n = p.file_stem().and_then(|s| s.to_str()?.rsplit_once('.')?.1.parse::<u64>().ok());
        if let Some(n) = n.filter(|n| full_name(path, *n).file_name() == p.file_name()) {
            l.push((n, p));
        }
    }
    l.sort();
    Ok(l)
}

/// A log on a full disk.
#[cfg(test)]
pub(crate) fn full() -> Audit {
    Audit {
        path: "/dev/full".into(),
        file: Some(File::options().append(true).open("/dev/full").unwrap()),
        seq: 0,
        prev: String::new(),
        len: 0,
        keep: Keep::default(),
        windows: BTreeMap::new(),
        all: (None, 0),
        stuck: false,
        unclean: false,
        room: (true, None, Box::new(|_| true)),
        sync: std::sync::Arc::new(File::sync_data),
        synced: 0,
    }
}

/// Check the chain. Returns the number of lines, or the number of the first line whose predecessor
/// is not the one it was written after. A cut-off end cannot be noticed.
pub fn verify(text: &[u8]) -> Result<usize, usize> {
    check(text, hash(b"")).map(|r| r.0)
}
/// Check a log with all its files: the number of lines, and the number of the first one that is still
/// there, which is 0 unless files were removed. The error names the file and the line.
pub fn verify_files(path: &Path) -> io::Result<(usize, u64)> {
    let (mut prev, mut lines, mut first) = (None, 0, None);
    for p in full_files(path)?.into_iter().map(|f| f.1).chain([path.to_path_buf()]) {
        let t = std::fs::read(&p)?;
        let head: Option<Value> = t.split(|c| *c == b'\n').next().and_then(|l| serde_json::from_slice(l).ok());
        let seq = head.as_ref().and_then(|h| h["seq"].as_u64());
        first = first.or(seq);
        let start = prev.unwrap_or_else(|| match (&head, seq) {
            (Some(h), Some(1..)) => h["prev"].as_str().unwrap_or("").into(),
            _ => hash(b""),
        });
        let (n, end) =
            check(&t, start).map_err(|n| io::Error::other(format!("{}: line {n} does not follow the one before", p.display())))?;
        (prev, lines) = (Some(end), lines + n);
    }
    Ok((lines, first.unwrap_or(0)))
}
fn check(text: &[u8], mut prev: String) -> Result<(usize, String), usize> {
    let mut n = 0;
    for l in text.split(|c| *c == b'\n').filter(|l| !l.is_empty()) {
        n += 1;
        // A torn line has no fields to check, but the next one vouches for it.
        if let Ok(v) = serde_json::from_slice::<Value>(l) {
            if v.get("prev").and_then(Value::as_str) != Some(&prev) {
                return Err(n);
            }
        }
        prev = hash(l);
    }
    Ok((n, prev))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("snowglob-net-audit-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn chain_survives_restarts_and_torn_lines() {
        let p = file("chain");
        let mut a = Audit::open(&p).unwrap();
        a.write("open", json!({"name": "pypi.org"}), true).unwrap();
        a.write("close", json!({}), false).unwrap();
        drop(a);
        Audit::open(&p).unwrap().write("open", json!({}), true).unwrap();
        File::options().append(true).open(&p).unwrap().write_all(b"{\"seq\":3,\"ti").unwrap();
        let mut a = Audit::open(&p).unwrap();
        a.write("open", json!({}), true).unwrap();
        a.write("open", json!({}), true).unwrap();
        let t = std::fs::read(&p).unwrap();
        // Four of ours, the torn one, and one for each start after an end that was not clean.
        assert_eq!(verify(&t), Ok(8));
        let last: Value = serde_json::from_slice(t.split(|c| *c == b'\n').rfind(|l| !l.is_empty()).unwrap()).unwrap();
        assert_eq!(last["seq"], 6);
        let s = String::from_utf8(t).unwrap();
        assert_eq!(verify(s.replacen("pypi.org", "evil.org", 1).as_bytes()), Err(2), "a changed line");
        let without: String = s.lines().enumerate().filter(|(i, _)| *i != 1).map(|(_, l)| format!("{l}\n")).collect();
        assert_eq!(verify(without.as_bytes()), Err(2), "a missing line");
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn guest_text_cannot_break_a_line() {
        let p = file("text");
        let mut a = Audit::open(&p).unwrap();
        a.write("deny", json!({"name": format!("x\n{{\"kind\":\"open\"}}\r\n\0{}", "y".repeat(999))}), false).unwrap();
        let t = std::fs::read(&p).unwrap();
        assert_eq!(t.iter().filter(|c| **c == b'\n').count(), 1);
        let v: Value = serde_json::from_slice(&t).unwrap();
        assert_eq!((v["kind"].as_str(), v["name"].as_str().unwrap().len()), (Some("deny"), 253));
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn full_files_are_put_away() {
        let d = file("rotate");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d).unwrap();
        let p = d.join("audit.jsonl");
        let keep = Keep { file_bytes: 1000, files: None, ..Default::default() };
        let mut a = Audit::keeping(&p, keep).unwrap();
        for i in 0..40 {
            a.write("open", json!({"i": i}), i % 7 == 0).unwrap();
            if i % 9 == 0 {
                a = Audit::keeping(&p, keep).unwrap(); // a restart
            }
        }
        let l = full_files(&p).unwrap();
        let sizes: Vec<_> = l.iter().map(|f| std::fs::metadata(&f.1).unwrap().len()).collect();
        assert!(sizes.len() > 3 && sizes.iter().all(|s| (1000..1300).contains(s)), "{sizes:?}");
        // Five restarts say that the end before was not clean.
        assert_eq!(verify_files(&p).unwrap(), (45, 0));
        // The process ended between putting a file away and writing to the next.
        std::fs::rename(&p, full_name(&p, 45)).unwrap();
        let mut a = Audit::keeping(&p, Keep { files: Some(2), ..keep }).unwrap();
        for _ in 0..20 {
            a.write("open", json!({}), false).unwrap();
        }
        assert_eq!(full_files(&p).unwrap().len(), 2);
        let (n, first) = verify_files(&p).unwrap();
        assert!(first > 0 && n > 5);
        assert!(std::fs::read_to_string(&p).unwrap().contains("removed"));
        // A file missing in the middle.
        let l = full_files(&p).unwrap();
        std::fs::remove_file(&l[1].1).unwrap();
        assert!(verify_files(&p).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_full_disk_is_an_error() {
        let mut a = full();
        assert!(a.write("open", json!({}), true).is_err());
        assert!(a.write("open", json!({}), true).is_err());
    }
}
