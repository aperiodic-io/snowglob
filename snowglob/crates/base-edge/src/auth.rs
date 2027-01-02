//! What a request shows for its sender, and which key file is which. The key file and what the keys may do are elsewhere: the file in the server's auth.rs,
//! the keys in keys.rs.
use std::net::IpAddr;
use std::path::Path;
use std::time::SystemTime;

use snowglob_dome::foreign::number;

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

/// Where a request comes from (`Foreign::source`), when the connection is `from`. A proxy that the operator named (`--proxy`) says it in
/// the last entry of `X-Forwarded-For` that isn't such a proxy itself; anybody else's word doesn't count.
pub fn source(r: &Request, from: u64, proxies: &[IpAddr]) -> u64 {
    let known = |a: u64| proxies.iter().any(|p| number(*p) == a);
    if !known(from) {
        return from;
    }
    let all = r.headers.iter().filter(|h| h.0 == "x-forwarded-for").flat_map(|h| h.1.split(','));
    // What can't be read is nobody's address, and what stands before it is no better.
    let l: Vec<Option<u64>> = all.map(|a| a.trim().parse().ok().map(number)).collect();
    l.into_iter().rev().find(|a| a.is_none_or(|a| !known(a))).flatten().unwrap_or(from)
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
