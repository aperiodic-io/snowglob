//! Counting, always outside the machine, so that a rewind refunds nothing.
use serde::Deserialize;
use std::time::{Duration, Instant};

use crate::ledger::Booked;

/// Unset fields do not limit; see [`Limits::or`] for the defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    pub conns: Option<u32>,
    pub rate: Option<u32>,
    pub burst: Option<u32>,
    /// Questions to the guest's DNS server a second, and five times that at once. The worker counts them: nothing is looked up,
    /// but every answer costs its log.
    pub names: Option<u32>,
    /// Different destinations, refused ones included, that a session may name in a minute: each costs a few lines of the audit log.
    pub different: Option<u32>,
    pub bytes_in: Option<u64>,
    pub bytes_out: Option<u64>,
    pub connect_ms: Option<u64>,
    pub idle_ms: Option<u64>,
}
pub const SESSION: Limits = Limits {
    conns: Some(64),
    rate: Some(10),
    burst: Some(50),
    names: Some(50),
    different: Some(300),
    bytes_in: Some(2 << 30),
    bytes_out: Some(256 << 20),
    connect_ms: Some(10_000),
    idle_ms: Some(300_000),
};

macro_rules! each {
    ($a:expr, $b:expr, $f:expr) => {
        Limits {
            conns: $f($a.conns.map(u64::from), $b.conns.map(u64::from)).map(|v| v as u32),
            rate: $f($a.rate.map(u64::from), $b.rate.map(u64::from)).map(|v| v as u32),
            burst: $f($a.burst.map(u64::from), $b.burst.map(u64::from)).map(|v| v as u32),
            names: $f($a.names.map(u64::from), $b.names.map(u64::from)).map(|v| v as u32),
            different: $f($a.different.map(u64::from), $b.different.map(u64::from)).map(|v| v as u32),
            bytes_in: $f($a.bytes_in, $b.bytes_in),
            bytes_out: $f($a.bytes_out, $b.bytes_out),
            connect_ms: $f($a.connect_ms, $b.connect_ms),
            idle_ms: $f($a.idle_ms, $b.idle_ms),
        }
    };
}
impl Limits {
    /// Fields that are not set take the value of `d`.
    pub fn or(self, d: Limits) -> Limits {
        each!(self, d, |a: Option<u64>, b: Option<u64>| a.or(b))
    }
    /// The stricter of both, field by field.
    pub fn min(self, o: Limits) -> Limits {
        each!(self, o, |a: Option<u64>, b: Option<u64>| a.into_iter().chain(b).min())
    }
    /// Default for the whole tenant.
    pub fn total(self) -> Limits {
        let four = |v: Option<u32>| v.map(|v| v.saturating_mul(4));
        let wide = |v: Option<u64>| v.map(|v| v.saturating_mul(4));
        Limits {
            conns: four(self.conns),
            rate: four(self.rate),
            burst: four(self.burst),
            names: four(self.names),
            different: four(self.different),
            bytes_in: wide(self.bytes_in),
            bytes_out: wide(self.bytes_out),
            ..self
        }
    }
    pub fn connect(&self) -> Duration {
        Duration::from_millis(self.connect_ms.unwrap_or(10_000))
    }
    pub fn idle(&self) -> Duration {
        Duration::from_millis(self.idle_ms.unwrap_or(300_000))
    }
}

pub(crate) const DAY: Duration = Duration::from_secs(24 * 3600);

/// So many a second, and so many at once.
#[derive(Debug)]
pub struct Rate {
    left: f64,
    filled: Instant,
}
impl Rate {
    pub fn new(burst: u32, now: Instant) -> Rate {
        Rate { left: burst as f64, filled: now }
    }
    /// True if there is room for one more. Changes nothing but the clock.
    pub fn may(&mut self, rate: u32, burst: u32, now: Instant) -> bool {
        let new = now.saturating_duration_since(self.filled).as_secs_f64() * rate as f64;
        (self.left, self.filled) = ((self.left + new).min(burst.max(1) as f64), now);
        self.left >= 1.0
    }
    pub fn take(&mut self) {
        self.left -= 1.0;
    }
}
/// Questions of one session, or of the tenant, to the DNS server.
#[derive(Debug)]
pub struct Questions {
    most: Option<u32>,
    r: Rate,
}
impl Questions {
    pub fn new(l: Limits, now: Instant) -> Questions {
        Questions { most: l.names, r: Rate::new(l.names.unwrap_or(0).saturating_mul(5), now) }
    }
    pub fn may(&mut self, now: Instant) -> bool {
        self.most.is_none_or(|n| n > 0 && self.r.may(n, n.saturating_mul(5), now))
    }
    pub fn take(&mut self) {
        self.r.take();
    }
}

/// What one session, or the tenant, has used.
#[derive(Debug)]
pub struct Usage {
    pub limits: Limits,
    pub conns: u32,
    new: Rate,
    pub bytes_in: u64,
    pub bytes_out: u64,
    day: Instant,
    /// In the ledger; never less than what was used. `None`: nothing is, for this day.
    booked: Option<(u64, u64)>,
}
impl Usage {
    pub fn new(limits: Limits, now: Instant) -> Usage {
        Usage { limits, conns: 0, new: Rate::new(limits.burst.unwrap_or(0), now), bytes_in: 0, bytes_out: 0, day: now, booked: None }
    }
    fn roll(&mut self, now: Instant) {
        if now.duration_since(self.day) >= DAY {
            (self.day, self.bytes_in, self.bytes_out, self.booked) = (now, 0, 0, None);
        }
    }
    /// Go on from what the ledger has, `age` into its day.
    pub(crate) fn resume(&mut self, b: Booked, age: Duration, now: Instant) {
        (self.day, self.bytes_in, self.bytes_out) = (now.checked_sub(age).unwrap_or(now), b.bytes_in, b.bytes_out);
        self.booked = Some((b.bytes_in, b.bytes_out));
    }
    pub(crate) fn needs_booking(&self) -> bool {
        self.booked.is_none_or(|(i, o)| self.bytes_in > i || self.bytes_out > o)
    }
    pub(crate) fn exact(&self, wall_ms: u64, now: Instant) -> Booked {
        let start_ms = wall_ms.saturating_sub(now.duration_since(self.day).as_millis() as u64);
        Booked { start_ms, bytes_in: self.bytes_in, bytes_out: self.bytes_out }
    }
    /// The next portion: large enough that writing it down costs little, small against the limit.
    pub(crate) fn book(&mut self, wall_ms: u64, now: Instant) -> Booked {
        let next = |used: u64, max: Option<u64>| {
            let max = max.unwrap_or(u64::MAX);
            used.saturating_add((max / 64).clamp(256 << 10, 16 << 20)).min(max).max(used)
        };
        let b = Booked {
            bytes_in: next(self.bytes_in, self.limits.bytes_in),
            bytes_out: next(self.bytes_out, self.limits.bytes_out),
            ..self.exact(wall_ms, now)
        };
        self.booked = Some((b.bytes_in, b.bytes_out));
        b
    }
    /// True if one more connection may be opened now. Changes nothing but the clock.
    pub fn may_open(&mut self, now: Instant) -> bool {
        self.roll(now);
        if let Some(rate) = self.limits.rate {
            if !self.new.may(rate, self.limits.burst.unwrap_or(rate), now) {
                return false;
            }
        }
        self.limits.conns.is_none_or(|m| self.conns < m) && self.bytes_left()
    }
    pub fn opened(&mut self) {
        self.conns += 1;
        self.new.take();
    }
    pub fn closed(&mut self) {
        self.conns = self.conns.saturating_sub(1);
    }
    fn bytes_left(&self) -> bool {
        self.limits.bytes_in.is_none_or(|m| self.bytes_in < m) && self.limits.bytes_out.is_none_or(|m| self.bytes_out < m)
    }
    /// Count bytes; false once more were moved than allowed.
    pub fn moved(&mut self, now: Instant, received: usize, sent: usize) -> bool {
        self.roll(now);
        self.bytes_in += received as u64;
        self.bytes_out += sent as u64;
        self.limits.bytes_in.is_none_or(|m| self.bytes_in <= m) && self.limits.bytes_out.is_none_or(|m| self.bytes_out <= m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_never_raises() {
        let s = Limits { conns: Some(1000), bytes_in: Some(5), ..Default::default() }.min(SESSION);
        assert_eq!((s.conns, s.bytes_in, s.rate), (Some(64), Some(5), Some(10)));
    }
    #[test]
    fn rate_burst_and_count() {
        let t = Instant::now();
        let l = Limits { conns: Some(3), rate: Some(1), burst: Some(2), ..Default::default() };
        let mut u = Usage::new(l, t);
        for _ in 0..2 {
            assert!(u.may_open(t));
            u.opened();
        }
        assert!(!u.may_open(t), "burst used up");
        let t = t + Duration::from_secs(1);
        assert!(u.may_open(t));
        u.opened();
        let t = t + Duration::from_secs(60);
        assert!(!u.may_open(t), "three are open");
        u.closed();
        assert!(u.may_open(t));
    }
    #[test]
    fn questions() {
        let t = Instant::now();
        let mut q = Questions::new(Limits { names: Some(2), ..Default::default() }, t);
        let mut ask = |t| {
            (0..100)
                .filter(|_| {
                    q.may(t) && {
                        q.take();
                        true
                    }
                })
                .count()
        };
        assert_eq!((ask(t), ask(t), ask(t + Duration::from_secs(1)), ask(t + Duration::from_secs(1000))), (10, 0, 2, 10));
        // An earlier time refunds nothing.
        assert_eq!(ask(t), 0);
        assert!(!Questions::new(Limits { names: Some(0), ..Default::default() }, t).may(t));
        assert!(Questions::new(Limits::default(), t).may(t));
    }
    #[test]
    fn bytes_come_back_after_a_day() {
        let t = Instant::now();
        let mut u = Usage::new(Limits { bytes_out: Some(10), ..Default::default() }, t);
        assert!(u.moved(t, 1 << 40, 10));
        assert!(!u.may_open(t), "nothing left");
        assert!(!u.moved(t, 0, 1));
        assert!(u.may_open(t + DAY));
    }
    #[test]
    fn zero_connections_means_none() {
        let t = Instant::now();
        assert!(!Usage::new(Limits { conns: Some(0), ..SESSION }, t).may_open(t));
        assert!(!Usage::new(Limits { rate: Some(0), burst: Some(0), ..SESSION }, t).may_open(t));
    }
}
