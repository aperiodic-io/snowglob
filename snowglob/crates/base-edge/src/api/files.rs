//! `GET` and `PUT /v1/sessions/NAME/files?path=...`: one file under /work.
use super::{fail, Fail};

/// What a file may be, read or written.
pub const MAX_FILE: usize = 1 << 20;

/// A path under /work, without `.`, `..` or empty parts: `/work/a/b`. Nothing else can be one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkPath(String);
impl WorkPath {
    /// Everything is relative to `/work`, and `/work/...` is too; leaving it is an error.
    pub fn of(p: Option<&str>) -> Result<WorkPath, Fail> {
        let p = p.filter(|p| !p.is_empty() && !p.contains('\0')).ok_or((400, "'path' is required".to_string()))?;
        let rel = match p.strip_prefix('/') {
            None => p,
            Some(a) => a.strip_prefix("work/").ok_or((400, "paths must be inside /work".to_string()))?,
        };
        let mut parts: Vec<&str> = Vec::new();
        for s in rel.split('/') {
            match s {
                "" | "." => {}
                ".." => {
                    parts.pop().ok_or((400, "paths must be inside /work".to_string()))?;
                }
                s => parts.push(s),
            }
        }
        if parts.is_empty() || rel.ends_with('/') {
            return fail(400, "'path' must name a file");
        }
        Ok(WorkPath(format!("/work/{}", parts.join("/"))))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn into_string(self) -> String {
        self.0
    }
}
/// What `PUT` writes: the path, then the body of at most `MAX_FILE`.
pub fn upload(path: Option<&str>, body: &[u8]) -> Result<(WorkPath, Vec<u8>), Fail> {
    let path = WorkPath::of(path)?;
    if body.len() > MAX_FILE {
        return fail(413, "files are limited to 1 MiB");
    }
    Ok((path, body.to_vec()))
}
