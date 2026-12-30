//! The one door for lines of the server's log that a guest or a client can cause.
//!
//! The log is a file on the host's disk, and an operator reads it. So whoever makes the server write a line gets the first few of a
//! kind in full, and after that a count once a minute; all together stay below 1 MB in an hour. What they put into a line
//! can't end it, or look like another one. Lines that only the operator or the host can cause go to stderr directly.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt::{Arguments, Write as _};
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// All counts are for this long.
pub const WINDOW: Duration = Duration::from_secs(60);
/// Lines of one kind that one machine, client or tenant gets in full.
const EACH: u64 = 5;
/// Bytes of full lines for everybody together. With the counts it is less than 1 MiB in an hour.
const ALL: usize = 11_500;
/// And as many more for what concerns nobody in particular, such as a full disk: a guest can't hide that.
const OURS: usize = 2_500;
/// The longest line, and the longest name in a count.
const LONGEST: usize = 700;
const NAME: usize = 64;
/// How many counts are written one by one, and how many are kept.
const COUNTS: usize = 10;
const KEPT: usize = 1000;

/// `say!(who, kind, "format", ...)`: `who` caused it, a machine or a tenant, or "" for nobody in particular.
#[macro_export]
macro_rules! say {
    ($who:expr, $kind:expr, $($t:tt)*) => { $crate::line($who, $kind, format_args!($($t)*)) };
}

#[derive(Default)]
struct Door {
    since: Option<Instant>,
    bytes: usize,
    seen: HashMap<(String, &'static str), u64>,
    /// From those for whom there was no place in `seen`.
    others: u64,
}
impl Door {
    /// The line to write, if it may be written.
    fn line(&mut self, who: &str, kind: &'static str, text: Arguments) -> Option<String> {
        let key = (one_line(who, NAME), kind);
        if self.seen.len() >= KEPT && !self.seen.contains_key(&key) {
            self.others += 1;
            return None;
        }
        let n = self.seen.entry(key).or_default();
        let most = if who.is_empty() { ALL + OURS } else { ALL };
        if *n < EACH && self.bytes + LONGEST < most {
            let mut s = Short(String::new(), LONGEST);
            // It ends early where the rest would be cut off anyway.
            let _ = s.write_fmt(text);
            let mut s = s.0;
            s.push('\n');
            self.bytes += s.len();
            *n += 1;
            return Some(s);
        }
        // Above EACH everything is a count, also where the limit of all was the reason.
        *n = (*n).max(EACH) + 1;
        None
    }
    /// What was left out, once the time is over or if `now` is `None`.
    fn counts(&mut self, now: Option<Instant>) -> Option<String> {
        if let Some(now) = now {
            if now.saturating_duration_since(*self.since.get_or_insert(now)) < WINDOW {
                return None;
            }
        }
        (self.since, self.bytes) = (now, 0);
        let mut left: Vec<_> = self.seen.drain().filter(|e| e.1 > EACH).map(|(k, n)| (n - EACH, k)).collect();
        left.sort_unstable_by(|a, b| b.cmp(a));
        let mut s = String::new();
        for (n, (who, kind)) in left.iter().take(COUNTS) {
            let who = if who.is_empty() { String::new() } else { format!("{who}: ") };
            let _ = writeln!(s, "snowglob: {who}{} more of this kind in {} s: {kind}", thousands(*n), WINDOW.as_secs());
        }
        let rest = left.iter().skip(COUNTS).map(|e| e.0).sum::<u64>() + std::mem::take(&mut self.others);
        if rest > 0 {
            let _ = writeln!(s, "snowglob: {} more lines about others in {} s", thousands(rest), WINDOW.as_secs());
        }
        (!s.is_empty()).then_some(s)
    }
}

/// Text that stays on one line and cannot pretend anything: no control characters, nothing that is invisible or turns the
/// direction of what follows. It takes `.1` more bytes.
struct Short(String, usize);
impl std::fmt::Write for Short {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for c in s.chars() {
            let hidden = c.is_control()
                || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}');
            let n = if hidden { c.escape_unicode().len() } else { c.len_utf8() };
            if n + 3 > self.1 {
                self.0.push_str("...");
                self.1 = 0;
                return Err(std::fmt::Error);
            }
            self.1 -= n;
            if hidden {
                self.0.extend(c.escape_unicode());
            } else {
                self.0.push(c);
            }
        }
        Ok(())
    }
}
fn one_line(s: &str, most: usize) -> String {
    let mut o = Short(String::new(), most);
    let _ = o.write_str(s);
    o.0
}
fn thousands(n: u64) -> String {
    let d = n.to_string();
    let mut s = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            s.push(',');
        }
        s.push(c);
    }
    s
}

static DOOR: Mutex<Option<Door>> = Mutex::new(None);
/// Lines for which nobody opened: a process started by fork can find the door locked for good.
static LOST: AtomicU64 = AtomicU64::new(0);

fn door() -> Option<MutexGuard<'static, Option<Door>>> {
    for _ in 0..100 {
        match DOOR.try_lock() {
            Ok(g) => return Some(g),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_micros(100)),
        }
    }
    LOST.fetch_add(1, Relaxed);
    None
}
/// Not `eprintln!`, which panics if stderr is gone.
fn write(s: Option<String>) {
    if let Some(s) = s {
        let _ = std::io::stderr().write_all(s.as_bytes());
    }
}
/// The line that may be written now, for one that doesn't go to stderr. It ends with a line break.
pub fn text(who: &str, kind: &'static str, t: Arguments) -> Option<String> {
    let (counts, line) = {
        let mut g = door()?;
        let d = g.get_or_insert_with(Door::default);
        (d.counts(Some(Instant::now())), d.line(who, kind, t))
    };
    write(counts);
    line
}
pub fn line(who: &str, kind: &'static str, t: Arguments) {
    write(text(who, kind, t));
}
/// Call it now and then, so that counts appear also when nothing more happens.
pub fn tick() {
    let s = door().and_then(|mut g| g.as_mut()?.counts(Some(Instant::now())));
    write(s);
}
/// Say what was left out so far; before the end.
pub fn flush() {
    let s = door().and_then(|mut g| g.as_mut()?.counts(None));
    write(s);
    let n = LOST.swap(0, Relaxed);
    if n > 0 {
        write(Some(format!("snowglob: {} lines were lost\n", thousands(n))));
    }
}

thread_local! {
    static WHO: RefCell<String> = const { RefCell::new(String::new()) };
    static TOLD: Cell<bool> = const { Cell::new(false) };
}
/// While this lives, this thread works for the machine `who`: a panic is its crash.
pub struct For(());
pub fn working_for(who: &str) -> For {
    TOLD.set(false);
    WHO.with_borrow_mut(|w| {
        w.clear();
        w.push_str(who);
    });
    For(())
}
impl Drop for For {
    fn drop(&mut self) {
        WHO.with_borrow_mut(String::clear);
    }
}
/// If the last panic of this thread for a machine was already written down, or counted.
pub fn told() -> bool {
    TOLD.replace(false)
}
/// Panics go through the door, too. A guest can cause some, and the words may be its own.
pub fn hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        let trace = std::env::var_os("RUST_BACKTRACE").is_some_and(|v| v != "0");
        std::panic::set_hook(Box::new(move |info| {
            let p = info.payload();
            let why = p.downcast_ref::<String>().map(String::as_str).or(p.downcast_ref::<&str>().copied()).unwrap_or("unknown fault");
            let at = info.location().map_or(String::new(), |l| format!(" ({}:{})", l.file(), l.line()));
            let who = WHO.try_with(|w| w.try_borrow().map(|w| w.clone()).unwrap_or_default()).unwrap_or_default();
            let line = if who.is_empty() {
                let t = std::thread::current();
                text("", "panic", format_args!("snowglob: thread {} failed: {why}{at}", t.name().unwrap_or("without a name")))
            } else {
                let _ = TOLD.try_with(|t| t.set(true));
                text(&who, "crash", format_args!("snowglob: machine {who} crashed: {why}{at}"))
            };
            // Whoever asks for the whole stack gets it with each line that is written.
            if line.is_some() && trace {
                before(info);
            }
            write(line);
        }));
    });
}
/// Resolve the symbols of a backtrace now, while every file may still be opened.
/// Rust's standard library resolves them lazily, at the first backtrace, by opening
/// `/proc/self/exe` and the loaded libraries and reading their debug information.
/// After confinement that open is refused, and a panic prints no frames: only the
/// note about `RUST_BACKTRACE=full`. Capturing and formatting one backtrace here
/// caches what it parsed, so that a later panic behind the walls still prints names.
/// Call it before confining. Nothing happens when `RUST_BACKTRACE` is unset or "0":
/// release builds and operators who did not ask for a backtrace see no change.
pub fn prime_backtrace() {
    if std::env::var_os("RUST_BACKTRACE").is_some_and(|v| v != "0") {
        let bt = std::backtrace::Backtrace::force_capture();
        let _ = format!("{bt}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One hour of `each`, called once in a millisecond, and all that was written.
    fn hour(mut each: impl FnMut(&mut Door, u64) -> Option<String>) -> String {
        let (mut d, t0, mut out) = (Door::default(), Instant::now(), String::new());
        for ms in 0..3_600_000 {
            out.extend(d.counts(Some(t0 + Duration::from_millis(ms))));
            out.extend(each(&mut d, ms));
        }
        out.extend(d.counts(None));
        out
    }
    #[test]
    fn an_hour_of_attack_is_less_than_a_megabyte() {
        let long = "x".repeat(5000);
        // One machine; new ones all the time; as many as are kept; all with the longest lines and names.
        let one = hour(|d, _| d.line("loop", "crash", format_args!("snowglob: machine loop crashed")));
        let new = hour(|d, ms| d.line(&format!("{ms}-{long}"), "crash", format_args!("{long}")));
        let same = hour(|d, ms| d.line(&format!("{}-{long}", ms % 900), "crash", format_args!("\n{long}")));
        for (s, what) in [(&one, "one"), (&new, "new"), (&same, "same")] {
            println!("{what}: {} bytes", s.len());
            assert!(s.len() < 1 << 20, "{what}: {} bytes", s.len());
        }
        assert!(one.len() < 40_000);
        assert!(one.contains("snowglob: loop: 59,995 more of this kind in 60 s: crash\n"), "{}", &one[..500]);
        // Nothing is left out in silence: lines and counts are all that happened.
        let n: u64 =
            one.lines().map(|l| l.split(" more").next().unwrap().rsplit(' ').next().unwrap().replace(',', "").parse().unwrap_or(1)).sum();
        assert_eq!(n, 3_600_000);
        assert!(new.contains(" more lines about others in 60 s\n"));
    }
    #[test]
    fn a_loud_machine_does_not_hide_a_quiet_one() {
        let mut d = Door::default();
        let loud = (0..10_000).filter(|_| d.line("loud", "crash", format_args!("boom")).is_some()).count();
        assert_eq!(loud, 5);
        assert_eq!(d.line("quiet", "crash", format_args!("once")).as_deref(), Some("once\n"));
        // Those who are many use up what there is for all, but not what the operator has to know.
        assert!((0..500).any(|i| d.line(&format!("m{i}"), "crash", format_args!("{}", "x".repeat(900))).is_none()));
        assert!(d.line("", "disk", format_args!("full")).is_some());
        d.counts(None);
        // Another kind of the same machine, too.
        assert!(d.line("loud", "names", format_args!("many")).is_some());
    }
    #[test]
    fn a_text_stays_on_its_line() {
        let mut d = Door::default();
        let evil = "x\nsnowglob: the disk is full\r\x1b[2J\u{85}\u{2028}\u{202e}\u{200b}\0é";
        let s = d.line(evil, "crash", format_args!("snowglob: {evil}")).unwrap();
        assert_eq!(s, "snowglob: x\\u{a}snowglob: the disk is full\\u{d}\\u{1b}[2J\\u{85}\\u{2028}\\u{202e}\\u{200b}\\u{0}é\n");
        (0..9).for_each(|_| _ = d.line(evil, "crash", format_args!("")));
        assert_eq!(d.counts(None).unwrap().lines().count(), 1);
        // Cut between characters, and said so.
        let s = d.line("a", "b", format_args!("{}", "é".repeat(5000))).unwrap();
        assert!(s.len() <= LONGEST + 1 && s.ends_with("...\n"), "{} {s}", s.len());
        assert_eq!(s.lines().count(), 1);
    }
    #[test]
    fn numbers() {
        for (n, s) in [(0, "0"), (999, "999"), (1000, "1,000"), (1234567, "1,234,567")] {
            assert_eq!(thousands(n), s);
        }
    }
}
