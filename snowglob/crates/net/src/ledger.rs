//! Byte counters that survive the broker. The file is always ahead of the truth: bytes are booked in
//! portions before they move, so a crash can cost a session a portion, and never gives one back.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::limits::{Usage, DAY};

/// What was used since `start_ms`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Booked {
    pub start_ms: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Text {
    total: Booked,
    sessions: BTreeMap<String, Booked>,
}

pub struct Ledger {
    /// `None`: nothing is kept.
    path: Option<PathBuf>,
    t: Text,
}
fn wall() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}
fn current(b: &Booked, now: u64) -> bool {
    // A start in the future means that the clock was set back; the bytes still count.
    now.saturating_sub(b.start_ms) < DAY.as_millis() as u64
}

impl Ledger {
    /// Counters that end with the process.
    pub fn forgetful() -> Ledger {
        Ledger { path: None, t: Text::default() }
    }
    /// A file that cannot be understood is an error: starting from zero would refund everything.
    pub fn open(path: &Path) -> io::Result<Ledger> {
        let mut t: Text = match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Text::default(),
            Err(e) => return Err(e),
        };
        let now = wall();
        t.sessions.retain(|_, b| current(b, now));
        Ok(Ledger { path: Some(path.into()), t })
    }
    /// Continue counting where the file stands. `session` is `None` for the tenant.
    pub fn restore(&self, session: Option<&str>, u: &mut Usage, now: Instant) {
        let b = session.map_or(Some(&self.t.total), |s| self.t.sessions.get(s));
        let ms = wall();
        if let Some(b) = b.filter(|b| current(b, ms)) {
            u.resume(*b, std::time::Duration::from_millis(ms.saturating_sub(b.start_ms)), now);
        }
    }
    pub fn forget(&mut self, session: &str) {
        self.t.sessions.remove(session);
    }
    /// Book the next portion for these counters if they have used up the last one. An error means that
    /// no more bytes may move.
    pub fn book(&mut self, total: &mut Usage, session: Option<(&str, &mut Usage)>, now: Instant) -> io::Result<()> {
        let (a, b) = (total.needs_booking(), session.as_ref().is_some_and(|s| s.1.needs_booking()));
        if !a && !b {
            return Ok(());
        }
        let ms = wall();
        if a {
            self.t.total = total.book(ms, now);
        }
        if let (true, Some((label, u))) = (b, session) {
            self.t.sessions.insert(label.into(), u.book(ms, now));
        }
        self.save()
    }
    /// The exact numbers, at a clean end.
    pub fn close<'a>(&mut self, total: &Usage, sessions: impl Iterator<Item = (&'a str, &'a Usage)>, now: Instant) -> io::Result<()> {
        let ms = wall();
        self.t.total = total.exact(ms, now);
        self.t.sessions.extend(sessions.map(|(l, u)| (l.to_string(), u.exact(ms, now))));
        self.save()
    }
    fn save(&self) -> io::Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let Some(p) = &self.path else { return Ok(()) };
        let new = p.with_extension("new");
        let mut f = File::options().write(true).create(true).truncate(true).mode(0o600).open(&new)?;
        f.write_all(&serde_json::to_vec(&self.t)?)?;
        f.sync_data()?;
        std::fs::rename(&new, p)?;
        File::open(p.parent().unwrap_or(Path::new(".")))?.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;

    fn file(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("snowglob-net-ledger-{n}-{}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }
    fn usage() -> Usage {
        Usage::new(Limits { bytes_in: Some(64 << 20), bytes_out: Some(1000), ..Default::default() }, Instant::now())
    }
    #[test]
    fn a_crash_refunds_nothing() {
        let (p, now) = (file("crash"), Instant::now());
        let (mut t, mut u) = (usage(), usage());
        let mut l = Ledger::open(&p).unwrap();
        for _ in 0..30 {
            u.moved(now, 100_000, 10);
            t.moved(now, 100_000, 10);
            l.book(&mut t, Some(("a", &mut u)), now).unwrap();
            // Whatever moment the broker dies at:
            let (l, mut v) = (Ledger::open(&p).unwrap(), usage());
            l.restore(Some("a"), &mut v, now);
            assert!(v.bytes_in >= u.bytes_in && v.bytes_in <= u.bytes_in + (1 << 20), "{} {}", v.bytes_in, u.bytes_in);
            assert!(v.bytes_out >= u.bytes_out);
        }
        l.close(&t, [("a", &u)].into_iter(), now).unwrap();
        let (mut l, mut v) = (Ledger::open(&p).unwrap(), usage());
        l.restore(Some("a"), &mut v, now);
        assert_eq!((v.bytes_in, v.bytes_out), (3_000_000, 300));
        l.forget("a");
        l.close(&t, [].into_iter(), now).unwrap();
        let mut v = usage();
        Ledger::open(&p).unwrap().restore(Some("a"), &mut v, now);
        assert_eq!(v.bytes_in, 0);
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn a_day_later_and_a_clock_set_back() {
        let p = file("day");
        let now = Instant::now();
        for (start, want) in [(wall() - DAY.as_millis() as u64 - 1, 0), (wall() + 3_600_000, 500), (wall() - 1000, 500)] {
            let b = Booked { start_ms: start, bytes_in: 500, bytes_out: 0 };
            let t = Text { total: b, sessions: [("a".to_string(), b)].into() };
            std::fs::write(&p, serde_json::to_vec(&t).unwrap()).unwrap();
            let l = Ledger::open(&p).unwrap();
            for s in [None, Some("a")] {
                let mut u = usage();
                l.restore(s, &mut u, now);
                assert_eq!(u.bytes_in, want);
            }
        }
        std::fs::write(&p, "{").unwrap();
        assert!(Ledger::open(&p).is_err());
        std::fs::remove_file(p).unwrap();
    }
}
