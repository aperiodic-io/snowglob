//! `POST /v1/sessions/NAME/branch`, `.../checkout` and `.../undo`: the history of a session.
use super::{body, strict, Fail};

/// A branch's name: a string of 1 to 128 bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch(String);
impl Branch {
    fn of(b: &crate::json::J) -> Result<Branch, Fail> {
        let name = b.get("name").str().filter(|s| !s.is_empty() && s.len() <= 128);
        Ok(Branch(name.ok_or((400, "'name' must be a string of 1 to 128 bytes".to_string()))?.into()))
    }
    pub fn into_string(self) -> String {
        self.0
    }
}
pub fn branch(b: &[u8]) -> Result<Branch, Fail> {
    Branch::of(&body(b, &["name"])?)
}
/// The branch, and whether a copy that repeats its random numbers is refused.
pub fn checkout(b: &[u8]) -> Result<(Branch, bool), Fail> {
    let b = body(b, &["name", "fresh"])?;
    Ok((Branch::of(&b)?, strict(&b)?))
}
/// Whether a copy that repeats its random numbers is refused. An empty body is allowed.
pub fn undo(b: &[u8]) -> Result<bool, Fail> {
    if b.is_empty() {
        return Ok(false);
    }
    strict(&body(b, &["fresh"])?)
}
