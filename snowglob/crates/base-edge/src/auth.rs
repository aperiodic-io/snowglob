//! What a request shows for its sender, and which key file is which. The key file and what the keys may do are elsewhere: the file in the server's auth.rs,
//! the keys in keys.rs.
use std::path::Path;
use std::time::SystemTime;

use crate::http::Request;

pub const COOKIE: &str = "snowglob_session";
/// The cookie's name before 30 December 2026, after the project's earlier name: still read until 1.0, never set.
pub const OLD_COOKIE: &str = "mote_session";
/// What a request shows for its sender. The front, which chooses the process, and the server in that process both ask here:
/// if each read the request for itself, one could see another tenant than the other.
pub enum Shown<'a> {
    /// Empty if the header holds anything but a bearer token.
    Key(&'a str),
    Cookie(&'a str),
}
pub fn shown(r: &Request) -> Option<Shown<'_>> {
    if let Some(h) = r.header("authorization") {
        let key = h.split_once(' ').filter(|(s, _)| s.eq_ignore_ascii_case("bearer")).map(|(_, t)| t.trim());
        return Some(Shown::Key(key.unwrap_or("")));
    }
    let value = |name: &str| r.header("cookie")?.split(';').find_map(|kv| kv.trim().strip_prefix(name)?.strip_prefix('='));
    value(COOKIE).or_else(|| value(OLD_COOKIE)).map(Shown::Cookie)
}
/// Signing in is the one request that carries its key in the body. Nothing in its head counts.
pub fn signs_in(r: &Request) -> bool {
    r.method == "POST" && r.segments() == ["api", "console", "login"]
}

/// Which key file this is. It is replaced, never changed, and two may be written in the same moment.
pub type Mark = (SystemTime, u64, u64);
pub fn mark(p: &Path) -> Option<Mark> {
    mark_of(&std::fs::metadata(p).ok()?)
}
pub fn mark_of(m: &std::fs::Metadata) -> Option<Mark> {
    use std::os::unix::fs::MetadataExt;
    Some((m.modified().ok()?, m.ino(), m.len()))
}
