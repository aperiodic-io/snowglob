//! How long an answer may wait for who reads it.
use std::time::Duration;

/// A client has to take at least so many bytes a second while the server waits for it.
pub const RATE: u64 = 16 << 10;
/// So far it may fall behind that.
pub const BEHIND: Duration = Duration::from_secs(60);

/// How far the reader of one answer is behind `RATE`. Only time spent waiting for it counts, so an answer may take as long as it
/// takes to make, and `n` bytes keep the server waiting for at most `BEHIND` and `n / RATE` seconds.
#[derive(Debug, Default)]
pub struct Pace(Duration);
impl Pace {
    /// The server waited so long for the client, which then took `n` bytes. Nobody saves up by reading fast.
    pub fn waited(&mut self, t: Duration, n: usize) {
        self.0 = self.0.saturating_add(t).saturating_sub(Duration::from_micros(n as u64 * 1_000_000 / RATE));
    }
    /// It is too slow: nothing more is written to it.
    pub fn late(&self) -> bool {
        self.0 > BEHIND
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// So many seconds a client at this rate is waited for, each time for `each` seconds, up to an hour.
    fn lasts(rate: u64, each: u64) -> u64 {
        let (mut p, mut t) = (Pace::default(), 0);
        while !p.late() && t < 3600 {
            p.waited(Duration::from_secs(each), (rate * each) as usize);
            t += each;
        }
        t
    }
    #[test]
    fn a_reader_below_the_rate_has_a_limited_time() {
        assert_eq!(lasts(0, 1), 61);
        assert_eq!(lasts(1, 1), 61);
        assert_eq!(lasts(RATE / 4, 1), 81);
        assert_eq!(lasts(RATE / 2, 1), 121);
    }
    /// Also if what it takes comes in lumps, as it does through the buffers of two hosts.
    #[test]
    fn a_reader_at_the_rate_has_none() {
        for each in [1, 7, 59] {
            assert!(lasts(RATE, each) >= 3600, "{each}");
            assert!(lasts(RATE * 100, each) >= 3600, "{each}");
        }
    }
    #[test]
    fn nothing_is_saved_up() {
        let mut p = Pace::default();
        p.waited(Duration::ZERO, usize::MAX >> 24);
        p.waited(BEHIND + Duration::from_secs(1), 0);
        assert!(p.late());
    }
}
