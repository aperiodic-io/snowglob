//! `PK_PROFILE=1`, only in builds with the feature `hostile`: where the time of a machine's stops goes, by kind of stop.
//!
//! A kind is a system call by its number, or a fault on an unmapped page, a fault on a protected page, or any other stop. For each
//! kind: how many there were, and the nanoseconds of three parts of the way back into the guest. `section` is our kernel's answer
//! under the lock, `catch_up` is the commands that bring the guest's process up to date (`Stub::catch_up`, mappings mostly), and
//! `enter` is the run of guest code that ended in a stop of this kind, the host's round trip included. Only machines that run on the
//! server's CPUs are counted (`Smp::host`).
//!
//! Once a second, while there are new stops, one line goes to stderr: `profile: KIND=count/section/catch_up/enter ...`, sums since the
//! start, the kinds that took us the most first. KIND is the number of the call, or `unmapped`, `protected`, `other`. Whoever sets the
//! switch causes the line, not a guest: so not `say!`.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

pub(crate) const UNMAPPED: usize = 512;
pub(crate) const PROTECTED: usize = 513;
pub(crate) const OTHER: usize = 514;
const KINDS: usize = 515;
/// `si_code` of a SIGSEGV: no mapping, or one that doesn't allow the access.
const SEGV_MAPERR: i32 = 1;
const SEGV_ACCERR: i32 = 2;
/// The parts, as indexes of a row of `TABLE` after its count.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    Section = 1,
    CatchUp = 2,
    Enter = 3,
}
static TABLE: [[AtomicU64; 4]; KINDS] = [const { [const { AtomicU64::new(0) }; 4] }; KINDS];

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| snowglob_flake::switch("PK_PROFILE").is_ok_and(|v| v == "1"))
}
/// The kind of a stop, from `Stop::why` and the guest's rax, which holds the number of a call that stopped.
pub(crate) fn kind(why: Option<(i32, i32, u64, u64)>, rax: u64) -> usize {
    match why {
        Some((libc::SIGSYS, ..)) => rax.min(UNMAPPED as u64 - 1) as usize,
        Some((libc::SIGSEGV, SEGV_MAPERR, ..)) => UNMAPPED,
        Some((libc::SIGSEGV, SEGV_ACCERR, ..)) => PROTECTED,
        _ => OTHER,
    }
}
pub(crate) fn count(kind: usize) {
    TABLE[kind.min(OTHER)][0].fetch_add(1, Relaxed);
}
pub(crate) fn add(kind: usize, part: Part, ns: u64) {
    TABLE[kind.min(OTHER)][part as usize].fetch_add(ns, Relaxed);
}
/// The line for these sums, without its prefix: every kind that has a stop, those with the most of section and catch_up first.
fn line(table: &[[u64; 4]]) -> String {
    let mut kinds: Vec<usize> = (0..table.len()).filter(|&k| table[k][0] > 0).collect();
    kinds.sort_by_key(|&k| (std::cmp::Reverse(table[k][1] + table[k][2]), k));
    let one = |k: usize| format!("{}={}/{}/{}/{}", name(k), table[k][0], table[k][1], table[k][2], table[k][3]);
    kinds.into_iter().map(one).collect::<Vec<_>>().join(" ")
}
/// Writes the line if a second has passed since the last one and something stopped since.
pub(crate) fn report(now: u64) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static STOPS: AtomicU64 = AtomicU64::new(0);
    let last = LAST.load(Relaxed);
    if now < last.saturating_add(1_000_000_000) || LAST.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    let table: Vec<[u64; 4]> = TABLE.iter().map(|r| [0, 1, 2, 3].map(|i| r[i].load(Relaxed))).collect();
    let stops = table.iter().map(|r| r[0]).sum();
    if STOPS.swap(stops, Relaxed) != stops {
        eprintln!("profile: {}", line(&table));
    }
}
fn name(kind: usize) -> String {
    match kind {
        UNMAPPED => "unmapped".into(),
        PROTECTED => "protected".into(),
        OTHER => "other".into(),
        n => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The table is only worth something if each stop lands in its own row: a call by its number, and the two faults apart, which
    /// cost differently (in December 2026 an unmapped page took 12.5 us of commands, a protected one 10.6).
    #[test]
    fn each_stop_has_its_kind() {
        assert_eq!(kind(Some((libc::SIGSYS, 1, 0, 0)), 9), 9);
        assert_eq!(kind(Some((libc::SIGSYS, 1, 0, 0)), 281), 281);
        // A number no call has is one row, not a write past the table.
        assert_eq!(kind(Some((libc::SIGSYS, 1, 0, 0)), u64::MAX), 511);
        assert_eq!(kind(Some((libc::SIGSEGV, SEGV_MAPERR, 6, 14)), 0), UNMAPPED);
        assert_eq!(kind(Some((libc::SIGSEGV, SEGV_ACCERR, 7, 14)), 0), PROTECTED);
        assert_eq!(kind(Some((libc::SIGURG, 0, 0, 0)), 9), OTHER);
        assert_eq!(kind(None, 9), OTHER);
    }
    /// Whoever reads the line wants the costliest first, and nothing that never happened.
    #[test]
    fn the_line_puts_the_costliest_first() {
        let mut t = vec![[0u64; 4]; KINDS];
        t[19] = [100, 2000, 0, 8000];
        t[UNMAPPED] = [10, 6000, 12000, 15000];
        t[9] = [5, 3000, 3000, 1000];
        assert_eq!(line(&t), "unmapped=10/6000/12000/15000 9=5/3000/3000/1000 19=100/2000/0/8000");
        assert_eq!(line(&vec![[0u64; 4]; KINDS]), "");
    }
}
