//! The door of the HTTP API (docs/HTTP_API.md): which route a request takes, and what its body says, checked once and turned into
//! a type that can't be wrong. Nothing here looks anything up or changes anything: each function takes what the client sent and
//! returns a value or the refusal that the client gets, with status and words. The server's handlers take only these types.
//!
//! Where a refusal of the server (a session that isn't there, a template that isn't known) comes before a check of the body, the
//! server calls the check after its lookup, as it did when both were in one file; see `routes` for the order of each route.
use crate::json::J;

pub mod console;
pub mod exec;
pub mod files;
pub mod fork;
pub mod routes;
pub mod services;
pub mod sessions;
pub mod socket;
pub mod templates;
pub mod versions;

pub use routes::{route, Console, Route, Templates, V1};

/// Status and message of a refused request.
pub type Fail = (u16, String);
pub fn fail<T>(code: u16, m: impl Into<String>) -> Result<T, Fail> {
    Err((code, m.into()))
}

/// What a session, a template or a branch may be called: 1 to 64 letters, digits, `-`, `_` or `.`, not beginning with `.`.
pub fn valid_name(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c)) && !s.starts_with('.')
}
/// A name that `valid_name` has accepted; there is no other way to one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name(String);
impl Name {
    pub fn new(s: &str) -> Option<Name> {
        valid_name(s).then(|| Name(s.into()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl std::ops::Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

/// A request body: an object, or nothing.
pub(crate) fn object(b: &[u8]) -> Result<J, Fail> {
    match J::parse(if b.is_empty() { b"{}" } else { b }) {
        Ok(j @ J::Obj(_)) => Ok(j),
        Ok(_) => fail(400, "the body must be a JSON object"),
        Err(e) => fail(400, e.to_string()),
    }
}
/// A field that nobody reads was meant to do something, so it is an error to have one.
/// `at` is the path to `b` within the body, such as `auth.`. Clients know the refusal by its wording.
pub(crate) fn only(b: &J, at: &str, known: &[&str]) -> Result<(), Fail> {
    match b {
        J::Obj(l) => match l.iter().find(|(k, _)| !known.contains(&k.as_str())) {
            Some((k, _)) => fail(400, format!("unknown field '{at}{}'", k.chars().take(80).collect::<String>())),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}
/// A body that is an object with no other fields than `known`.
pub(crate) fn body(b: &[u8], known: &[&str]) -> Result<J, Fail> {
    object(b).and_then(|j| only(&j, "", known).map(|_| j))
}
/// An optional string.
pub(crate) fn text(b: &J, k: &str) -> Result<Option<String>, Fail> {
    match b.get(k) {
        J::Null => Ok(None),
        J::Str(s) => Ok(Some(s.clone())),
        _ => fail(400, format!("'{k}' must be a string")),
    }
}
/// Whether a copy is to be refused if a program in it is known to repeat its random numbers.
pub(crate) fn strict(b: &J) -> Result<bool, Fail> {
    match b.get("fresh") {
        J::Null => Ok(false),
        v if v.str() == Some("strict") => Ok(true),
        _ => fail(400, "'fresh' must be \"strict\""),
    }
}
/// A body that must be empty or `{}`: of `interrupt`, `park` and `logout`.
pub fn nothing(b: &[u8]) -> Result<(), Fail> {
    body(b, &[]).map(|_| ())
}

#[cfg(test)]
mod tests;
