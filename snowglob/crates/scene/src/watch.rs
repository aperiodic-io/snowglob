//! From which library a program asked for random bytes while a template was built. What it keeps of them is the same in every fork,
//! whatever seed the fork gets. Our kernel tells who asked (`Machine::watch_random`), and this guesses through what.
use snowglob_crystal::{Drawn, Machine, Pid};

/// File that the call came from: the first caller outside the C library, else the C library. The
/// stack also holds leftovers, so this is a good guess, not a proof.
pub fn via(m: &Machine, pid: Pid, d: &Drawn) -> Option<String> {
    let maps = m.mappings(pid);
    let fs = m.fs();
    let find = |a: u64| {
        let (start, off, path) = maps.iter().filter(|m| m.0 <= a).max_by_key(|m| m.0)?;
        // Ends are not reported, but nothing lies beyond the end of the file.
        let ino = fs.resolve(snowglob_fs::ROOT, path, true, &snowglob_fs::Cred::root()).ok()?;
        let name = path.rsplit(|b| *b == b'/').next()?;
        (a - start + off < fs.stat(ino).ok()?.size && !path.starts_with(b"/dev/")).then(|| String::from_utf8_lossy(name).into_owned())
    };
    let libc = |n: &String| ["ld-musl", "ld-linux", "libc.so", "libc.musl"].iter().any(|p| n.starts_with(p));
    let mut names = d.callers.iter().filter_map(|a| find(*a));
    let first = names.next()?;
    if !libc(&first) {
        return Some(first);
    }
    names.find(|n| !libc(n)).or(Some(first))
}
