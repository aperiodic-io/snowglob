//! A deleted folder stays while a live inode names it as parent: the counts of that survive a machine stored as a delta
//! on its template and read back on it, in both directions, so that nothing leaks and nothing goes too early.
use snowglob_flake::{at_rest, Frame};
use snowglob_fs::*;

struct Store(Vec<Frame>);
impl PageSink for Store {
    fn page(&mut self, f: &Frame) -> u64 {
        self.0.push(f.clone());
        self.0.len() as u64 - 1
    }
}
impl PageSource for Store {
    fn page(&mut self, id: u64) -> Option<Frame> {
        self.0.get(id as usize).cloned()
    }
}

/// `a/b` and `c/f` in the template. The copy holds `b`, deletes it and `a`, moves `f` out of `c` and deletes `c`
/// while holding it. Read back as a delta on the template: `a` stays (held by `b`) until `b` is let go, and `c`
/// goes as soon as it is let go (nothing names it as parent any more, though the template's `f` did).
#[test]
fn a_delta_read_back_keeps_the_counts_of_children() {
    let c = Cred::root();
    let mut t = Fs::new();
    let a = t.mkdir(ROOT, b"a", 0o700, &c).unwrap();
    let b = t.mkdir(a, b"b", 0o700, &c).unwrap();
    let d = t.mkdir(ROOT, b"c", 0o700, &c).unwrap();
    let f = t.create(d, b"f", 0o600, &c).unwrap();
    // SAFETY: a file system of this test alone, which no guest maps.
    unsafe { at_rest(|| t.freeze()) };
    let before = t.usage().inodes;
    let mut m = unsafe { at_rest(|| t.clone()) };
    m.incref(b);
    m.rmdir(a, b"b", &c).unwrap();
    m.rmdir(ROOT, b"a", &c).unwrap();
    m.incref(d);
    m.rename(d, b"f", ROOT, b"f", 0, &c).unwrap();
    m.rmdir(ROOT, b"c", &c).unwrap();
    let (mut out, mut store) = (Vec::new(), Store(vec![]));
    m.encode_pages(Some(&t), &mut out, &mut store);
    let mut back = unsafe { at_rest(|| Fs::decode_pages(Some(&t), &out, &mut store)) }.expect("own output decodes");
    assert_eq!(back.lookup(b, b"..", &c), Ok(a), "the way up from the held folder");
    back.decref(d);
    assert!(back.stat(d).is_err(), "nothing names the let-go folder as parent any more");
    back.decref(b);
    assert!(back.stat(b).is_err() && back.stat(a).is_err(), "the chain goes with the last reference");
    back.unlink(ROOT, b"f", &c).unwrap();
    assert!(back.stat(f).is_err());
    assert_eq!(back.usage().inodes, before - 4, "nothing is left counted");
}
