//! The decisions of `--store files`, as pure functions: no input, no output, no locks. The state they decide on stays in the server
//! (crates/base-server/src/keep.rs), which reads it under its locks, calls these, and does what they say. Moving the state itself here is in
//! the list for after the modularization (docs/lab/storage-contract.md, "Later").
//!
//! What they get comes from the server, not from a guest; it is checked all the same, as a value that crosses into this crate.

use std::collections::BTreeMap;

/// What a session that is kept holds of the log: the position of its stored state (`ck`, 0: none yet), of its newest change (`last`)
/// and where its records begin (`first`).
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub ck: u64,
    pub last: u64,
    pub first: u64,
}

/// Where the log may be cut: before `end` (what is durable), before the first record of each session whose newest change isn't in
/// its stored state, and before the deletion of each session that is going away (`gone`, the position of its record). A `last` behind
/// `ck` holds nothing: a session beyond its share stores its state without records in the log (keep.rs, `over`), so its stored state is
/// newer than its last record. Found by share::a_full_session_does_not_hold_the_log, when a first version kept the log for it.
pub fn cut_at(end: u64, held: impl IntoIterator<Item = Held>, gone: Option<u64>) -> u64 {
    let mut keep = end;
    for h in held {
        if h.last > h.ck {
            // Without a stored state the session's first record may be anywhere before `last`.
            keep = keep.min(if h.ck == 0 { h.first } else { h.ck });
        }
    }
    if let Some(g) = gone {
        keep = keep.min(g.saturating_sub(1));
    }
    keep
}

/// Whether a stored state at `lsn` may take the place of the one at `at`, of generation `gen` (`u64::MAX`: the session is deleted).
/// Never an older one: a copy that waited while a newer one was stored must not replace it. At the same position only the last one of
/// a server that ends (`last`) has something newer.
pub fn may_replace(gen: u64, at: u64, lsn: u64, last: bool) -> bool {
    gen != u64::MAX && (lsn > at || lsn == at && last)
}

/// The order in which a stored state is made, so that under its final name a file is always whole and the log reaches as far as the
/// states it names: write it under a name of its own; wait until the log is durable up to the session's newest change (its pages may be
/// named there by their old numbers); give it its name; make the name durable. Whatever fails, nothing after it is done.
pub fn store_in_order<F>(
    write: impl FnOnce() -> std::io::Result<F>,
    log_reaches: impl FnOnce() -> bool,
    name: impl FnOnce(&mut F) -> std::io::Result<()>,
    sync_names: impl FnOnce() -> std::io::Result<()>,
) -> std::io::Result<F> {
    let mut f = write()?;
    if !log_reaches() {
        return Err(std::io::Error::other("the log is unavailable"));
    }
    name(&mut f)?;
    sync_names()?;
    Ok(f)
}

/// What a start finds in the directory, by the names of files alone.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    /// Session files by session and generation, ascending: the server reads them in this order, and a newer one that can be read takes
    /// the place of an older one (a newer one is whole: `store_in_order`).
    pub sessions: BTreeMap<(u64, u64), String>,
    /// Files that were being written (`unfinished`): never whole.
    pub unfinished: Vec<String>,
}
/// The name of a session's file: `s-` and 16 hexadecimal digits, a point, the generation in hexadecimal. The only spelling ever written
/// (the history of keep.rs, checked on 27 December 2026).
pub fn name(sid: u64, gen: u64) -> String {
    format!("s-{sid:016x}.{gen:x}")
}
/// The session and generation of a file's name, if it is one we write: exactly as `name` spells it. Another spelling of the same numbers
/// is a file we never wrote, and stands neither in place of nor beside ours (rule 4; a review's finding at 5fb20b8).
pub fn session_of(n: &str) -> Option<(u64, u64)> {
    let (a, b) = n.strip_prefix("s-")?.split_once('.')?;
    let (sid, gen) = (u64::from_str_radix(a, 16).ok()?, u64::from_str_radix(b, 16).ok()?);
    (name(sid, gen) == n).then_some((sid, gen))
}
/// The name of a stored state while it is written, before it gets its own (`store_in_order`).
pub fn unfinished(sid: u64) -> String {
    format!("new-{sid:016x}")
}
/// Whether `n` is a file we were writing: a stored state (`unfinished`) or the log's new segment or reserve (wal.rs). Only those are
/// thrown away at a start; another `new-` file is not ours and is left alone.
pub fn is_unfinished(n: &str) -> bool {
    n == "new-wal"
        || n == "new-reserve"
        || n.strip_prefix("new-").and_then(|s| u64::from_str_radix(s, 16).ok()).is_some_and(|s| unfinished(s) == n)
}
/// Sort the names in the directory: session files (`session_of`) and those being written; anything else is not ours and is left alone.
pub fn found<'a>(names: impl IntoIterator<Item = &'a str>) -> Found {
    let mut f = Found::default();
    for n in names {
        if is_unfinished(n) {
            f.unfinished.push(n.into());
            continue;
        }
        if let Some(k) = session_of(n) {
            f.sessions.insert(k, n.into());
        }
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_is_cut_before_what_anybody_holds() {
        let h = |ck, last, first| Held { ck, last, first };
        // Nobody holds anything: up to what is durable.
        assert_eq!(cut_at(100, [], None), 100);
        // Stored as new as its newest change: holds nothing.
        assert_eq!(cut_at(100, [h(50, 50, 10)], None), 100);
        // Newer than its stored state: from the stored state on.
        assert_eq!(cut_at(100, [h(50, 70, 10)], None), 50);
        // Nothing stored yet: from its first record on.
        assert_eq!(cut_at(100, [h(0, 70, 10)], None), 10);
        // The deletion of one that goes: before its record.
        assert_eq!(cut_at(100, [h(50, 70, 10)], Some(30)), 29);
        // The smallest of all.
        assert_eq!(cut_at(100, [h(50, 70, 10), h(0, 90, 40), h(80, 80, 5)], None), 40);
    }

    /// A session whose stored state is newer than its last record (beyond its share, it stores without records) holds nothing.
    #[test]
    fn a_stored_state_newer_than_the_records_holds_nothing() {
        assert_eq!(cut_at(100, [Held { ck: 60, last: 20, first: 15 }], None), 100);
        // And never beyond what is durable, whatever a session says.
        assert_eq!(cut_at(100, [Held { ck: 500, last: 900, first: 400 }], None), 100);
        assert_eq!(cut_at(100, [], Some(0)), 0);
    }

    #[test]
    fn an_older_state_never_replaces_a_newer_one() {
        assert!(may_replace(1, 50, 60, false));
        assert!(!may_replace(1, 50, 40, false), "older");
        assert!(!may_replace(1, 50, 40, true), "older, also at the end");
        assert!(!may_replace(1, 50, 50, false), "the same position");
        assert!(may_replace(1, 50, 50, true), "the same position, at the end: it has what came since");
        assert!(!may_replace(u64::MAX, 50, 60, true), "deleted");
    }

    #[test]
    fn nothing_after_a_step_that_fails() {
        use std::cell::RefCell;
        let done = RefCell::new(vec![]);
        let step = |n: &'static str, ok: bool| {
            done.borrow_mut().push(n);
            if ok {
                Ok(())
            } else {
                Err(std::io::Error::other(n))
            }
        };
        for fail in 0..4 {
            done.borrow_mut().clear();
            let r = store_in_order(
                || step("write", fail != 0),
                || step("log", fail != 1).is_ok(),
                |_| step("name", fail != 2),
                || step("sync", fail != 3),
            );
            assert!(r.is_err());
            assert_eq!(*done.borrow(), ["write", "log", "name", "sync"][..=fail], "failed at {fail}");
        }
        done.borrow_mut().clear();
        assert!(store_in_order(|| step("write", true), || step("log", true).is_ok(), |_| step("name", true), || step("sync", true)).is_ok());
        assert_eq!(*done.borrow(), ["write", "log", "name", "sync"]);
    }

    #[test]
    /// Session files in the order of session and generation; unfinished ones apart; names we never write are left alone (rule 4):
    /// upper case, a sign, too many digits, nothing after the point.
    fn a_start_reads_session_files_in_order_and_nothing_else() {
        let f = found([
            "s-000000000000001a.1",
            "s-000000000000001a.3",
            "s-000000000000001a.2",
            "new-000000000000001a",
            "new-wal",
            "new-1a",
            "new-something",
            "s-0000000000000002.0",
            "wal-0",
            "s-x.1",
            "s-1.",
            "s-+1.1",
            "s-1a.4",
            "s-000000000000001A.5",
            "s-00000000000000001.1",
        ]);
        let want = [
            ((2, 0), "s-0000000000000002.0"),
            ((0x1a, 1), "s-000000000000001a.1"),
            ((0x1a, 2), "s-000000000000001a.2"),
            ((0x1a, 3), "s-000000000000001a.3"),
        ];
        assert_eq!(f.sessions.into_iter().collect::<Vec<_>>(), want.map(|(k, n)| (k, n.to_string())));
        assert_eq!(f.unfinished, ["new-000000000000001a", "new-wal"]);
    }
}
#[cfg(test)]
mod review4 {
    use super::*;
    /// A review at 5fb20b8: the server writes `s-{sid:016x}.{gen:x}` only. Another spelling of the same numbers is a file we never wrote,
    /// and must not stand in for, or beside, the one we did (rule 4).
    #[test]
    fn only_the_spelling_we_write_is_ours() {
        for other in ["s-1a.1", "s-000000000000001a.01"] {
            for order in [["s-000000000000001a.1", other], [other, "s-000000000000001a.1"]] {
                let f = found(order);
                assert_eq!(f.sessions.values().collect::<Vec<_>>(), ["s-000000000000001a.1"], "{order:?}");
            }
        }
    }
    /// Control: the canonical names alone are read as before.
    #[test]
    fn control_the_names_we_write_are_read() {
        let f = found(["s-000000000000001a.1", "s-000000000000001a.0", "s-0000000000000002.ff"]);
        assert_eq!(f.sessions.len(), 3);
    }
}
