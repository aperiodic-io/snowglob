//! Sessions made on another kind of processor. The registers of a machine lie in memory as its processor lays them out, and a
//! program that has seen AVX-512 may use it, so another kind can't go on with them (`hub::state`).
//!
//! A directory holds the state of one kind only. If ours is another, we leave everything in it alone and keep our own in a
//! directory below it, `cpu-SIZE-PARTS`. So nothing has to be kept open or converted here, and back on the old processor all is as
//! it was. What is in the others is only read, to list the names.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use snowglob_storage::tree::Tree;

use crate::hub::state;
use crate::session::rec;
use crate::wal::{self, Dec};

const MARK: &str = "/registers-";
const DIR: &str = "cpu-";

/// Names of sessions that can't be used here, and why.
pub type Elsewhere = BTreeMap<String, String>;

/// Size of the registers and their parts, from the name of a state.
fn processor(state: &str) -> Option<(u64, u64)> {
    let (size, parts) = state.split_once(MARK)?.1.split_once('-')?;
    Some((size.parse().ok()?, u64::from_str_radix(parts, 16).ok()?))
}
/// Whose state is in `dir`: the first file that says so.
fn found(dir: &Path) -> Option<String> {
    if let Some(n) = Tree::name_of(&dir.join("store")) {
        return n.rsplit_once(' ').map(|n| n.1.to_string());
    }
    let mut files: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    files.sort();
    let ours = |p: &&PathBuf| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("t-") || n.starts_with("s-"));
    files.iter().filter(ours).find_map(|p| Dec(&crate::image::meta(p)?).s().filter(|s| s.starts_with("state/")))
}
/// Where our own state goes, and what is in the places of others.
pub fn look(root: &Path) -> io::Result<(PathBuf, Elsewhere)> {
    let Some(me) = processor(state()) else { return Ok((root.into(), Elsewhere::new())) };
    let foreign = |d: &Path| found(d).and_then(|s| processor(&s)).filter(|p| *p != me);
    let mut others = vec![];
    let mut mine = root.to_path_buf();
    if let Some(p) = foreign(root) {
        others.push((root.to_path_buf(), p));
        mine = root.join(format!("{DIR}{}-{:x}", me.0, me.1));
    }
    for e in std::fs::read_dir(root)?.flatten() {
        if e.file_name().to_str().is_some_and(|n| n.starts_with(DIR)) && e.path() != mine {
            others.extend(foreign(&e.path()).map(|p| (e.path(), p)));
        }
    }
    let mut all = Elsewhere::new();
    for (dir, p) in others {
        let why = differs(p, me);
        let names = names(&dir);
        eprintln!("snowglob: {} has {} sessions {why}. They are left as they are; use them there", dir.display(), names.len());
        all.extend(names.into_iter().map(|n| (n, why.clone())));
    }
    Ok((mine, all))
}
/// Reading only: a file with half a record at its end stays like that too.
fn names(dir: &Path) -> BTreeSet<String> {
    if Tree::exists(&dir.join("store")) {
        let heads = Tree::look(&dir.join("store")).unwrap_or_default();
        return heads.iter().filter(|h| h.0 & 1 == 0).filter_map(|h| stored_name(h.1.meta())).collect();
    }
    let mut by_id = HashMap::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name();
        if let Some((sid, _)) = n.to_str().and_then(snowglob_storage::files::session_of) {
            let name = crate::image::meta(&e.path()).and_then(|m| {
                let mut d = Dec(&m);
                (d.s()?, d.u()?, d.s()?).2.into()
            });
            by_id.extend(name.map(|n| (sid, n)));
        }
    }
    // Those that were never saved are in the log only, and some of the saved were deleted since.
    let _ = wal::scan(dir, |_, b| {
        let mut d = Dec(&b[1..]);
        match (b[0], d.u()) {
            (rec::CREATE, Some(sid)) => by_id.extend(d.s().map(|n| (sid, n))),
            (rec::DELETE, Some(sid)) => _ = by_id.remove(&sid),
            _ => {}
        }
    });
    by_id.into_values().collect()
}
/// The name of a session, from what the store has of it.
pub fn stored_name(meta: &[u8]) -> Option<String> {
    let mut d = Dec(meta.get(1..)?);
    if meta[0] == rec::CREATE {
        d.u()?;
    }
    d.s()
}
/// In words, for whoever moved the data.
fn differs(theirs: (u64, u64), ours: (u64, u64)) -> String {
    let words = |parts: u64| -> Vec<&str> {
        // The numbers are those of XCR0.
        let known = [(1 << 2, "AVX"), (7 << 5, "AVX-512"), (1 << 9, "protection keys"), (3 << 17, "AMX"), (3 << 11, "shadow stacks")];
        known
            .iter()
            .filter(|k| parts & k.0 != 0)
            .map(|k| k.1)
            .chain((parts & !0x61ae7 != 0).then_some("parts unknown to snowglob"))
            .collect()
    };
    let (lacks, more) = (words(theirs.1 & !ours.1).join(", "), words(ours.1 & !theirs.1).join(", "));
    let mut s = String::from("made on another kind of processor");
    match (lacks.is_empty(), more.is_empty()) {
        (false, false) => s += &format!(": with {lacks}, which this one lacks, and without {more}, which this one has"),
        (false, true) => s += &format!(": with {lacks}, which this one lacks"),
        (true, false) => s += &format!(": without {more}, which this one has"),
        (true, true) => s += &format!(": its registers take {} bytes, here {}", theirs.0, ours.0),
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn says_what_is_different() {
        assert_eq!(processor("state/6/ab/registers-2688-2e7"), Some((2688, 0x2e7)));
        assert_eq!(processor("state/6/ab"), None);
        let with = "made on another kind of processor: with AVX-512, which this one lacks";
        assert_eq!(differs((2688, 0x2e7), (832, 0x207)), with);
        assert!(differs((832, 0x207), (2688, 0x2e7)).contains("without AVX-512, which this one has"));
        assert!(differs((832, 7), (840, 7)).contains("832 bytes, here 840"));
        assert!(differs((2688, 0xe7), (832, 0x207)).contains("with AVX-512, which this one lacks, and without protection keys"));
    }
}
