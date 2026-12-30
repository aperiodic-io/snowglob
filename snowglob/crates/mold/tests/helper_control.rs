//! The control of the checks in `helper.rs`: with `SNOWGLOB_OCI_NOCHECK=1` the server takes the answer
//! of the image helper as it is, and each test here must then find the wrong data that its check
//! would have refused. A test that passes both ways proves nothing.
//!
//! All tests of this file take the checks away together, so none of them can be looking at a
//! process where another one still has them.
//!
//! The switch is heard only in a build with the feature `hostile`: `cargo test -p snowglob-mold --features hostile --test helper_control`.
//! Without it these tests are skipped aloud, and `tests/switch.rs` shows that the product does not hear it.
mod common;
use common::*;
use serde_json::json;
use snowglob_mold::remote::{self, Bounds, Job, Reply};
use snowglob_mold::{read_file, PullRequest};
use std::path::PathBuf;

const NONCE: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

fn without_checks() {
    std::env::set_var("SNOWGLOB_OCI_NOCHECK", "1");
}

/// A directory of this test's own, and one inside it: the page file goes in the inner one, and
/// whatever the test leaves beside it is beside it, not in the temporary directory that the whole
/// machine shares.
fn dirs_for(what: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("snowglob-mold-control-{}-{what}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let inside = base.join("unpack");
    std::fs::create_dir_all(&inside).unwrap();
    (base, inside)
}

fn dir_for(what: &str) -> PathBuf {
    dirs_for(what).1
}

fn pack(what: &str) -> (remote::Answer, PathBuf) {
    without_checks();
    let a = T::new().file("etc/passwd", b"root:x:0:0::/root:/bin/sh\n").file("plain", b"p").file("data", &b"mote".repeat(1000)).end();
    let (st, _) = image(&[(gz(&a), a)], json!({}));
    let (host, _) = serve(move |r| lookup(&st, &r.path));
    let dir = dir_for(what);
    let job = Job::new(request(&host), dir.clone(), NONCE.into());
    let (mut from_server, mut to_helper) = std::io::pipe().unwrap();
    let (mut from_helper, mut to_server) = std::io::pipe().unwrap();
    let t = std::thread::spawn(move || snowglob_mold::helper::serve(&mut from_server, &mut to_server));
    remote::write_job(&job, &mut to_helper).unwrap();
    drop(to_helper);
    let reply = remote::read_reply(&mut from_helper, 100_000).unwrap();
    assert_eq!(t.join().unwrap(), 0);
    match reply {
        Reply::Image(a) => (a, dir),
        Reply::Failed(e) => panic!("{e}"),
    }
}

fn bounds() -> Bounds {
    let mut r = PullRequest::new("x");
    r.max_unpacked_bytes = 1 << 30;
    r.max_entries = 100_000;
    Bounds::of(&r, 1 << 30)
}

/// With the name check gone, a file the helper chooses — here one directory up — is read as the
/// contents of the image. `another_name_is_not_believed` is the test that must notice.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn a_name_of_another_file_is_read() {
    let (mut a, dir) = pack("name");
    let elsewhere = dir.parent().unwrap().join("x");
    std::fs::write(&elsewhere, vec![0xAAu8; 1 << 20]).unwrap();
    a.name = "../x".into();
    let img = remote::adopt(Reply::Image(a), &bounds(), &dir, NONCE).expect("with no check the other file is read");
    // "plain" held one byte, "p". What is in it now comes from the file that was named.
    assert_eq!(read_file(&img.fs, "/plain", 1 << 20).unwrap(), [0xAA], "the wrong data is there, which the check prevents");
    let base = dir.parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(base).unwrap();
}

/// With the link check gone, a link where the page file should be leads out of the directory.
/// `a_link_is_not_followed` is the test that must notice.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn a_link_out_of_the_directory_is_read() {
    let (a, dir) = pack("link");
    let path = dir.join(NONCE);
    std::fs::remove_file(&path).unwrap();
    let outside = dir.join("outside");
    std::fs::write(&outside, vec![0xBBu8; 1 << 20]).unwrap();
    std::os::unix::fs::symlink(&outside, &path).unwrap();
    let img = remote::adopt(Reply::Image(a), &bounds(), &dir, NONCE).expect("with no check the link is followed");
    assert_eq!(read_file(&img.fs, "/plain", 1 << 20).unwrap(), [0xBB], "the wrong data is there, which the check prevents");
    std::fs::remove_dir_all(dir).unwrap();
}

/// With the kind-of-file check gone, a FIFO under the name the server gave holds it in an open that
/// never ends: it does not answer at all. `a_page_file_that_is_not_a_file_is_refused` is the test
/// that must notice, and a test that hangs is the failure here.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn a_page_file_that_is_not_a_file_holds_the_server() {
    let (a, dir) = pack("fifo");
    let path = dir.join(NONCE);
    std::fs::remove_file(&path).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&path).status().is_ok_and(|s| s.success()));
    let (tx, rx) = std::sync::mpsc::channel();
    let d = dir.clone();
    let t = std::thread::spawn(move || {
        let _ = remote::adopt(Reply::Image(a), &bounds(), &d, NONCE);
        let _ = tx.send(());
    });
    let waited = rx.recv_timeout(std::time::Duration::from_secs(2));
    assert!(waited.is_err(), "with no check the server answers, so the open did not wait for a writer");
    // Let it go, then nothing of this test outlives it.
    let _ = std::fs::OpenOptions::new().write(true).open(&path);
    let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
    let _ = t.join();
    std::fs::remove_dir_all(dir).ok();
}

/// With the page check gone, contents that were changed after the helper wrote them reach a
/// machine. `a_page_that_was_changed_is_refused` is the test that must notice.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn a_page_that_was_changed_is_taken() {
    use std::os::unix::fs::FileExt;
    let (a, dir) = pack("page");
    let path = dir.join(NONCE);
    let f = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
    for p in a.pages.iter() {
        f.write_all_at(&[0xCCu8; 4096], p.at).unwrap();
    }
    let img = remote::adopt(Reply::Image(a), &bounds(), &dir, NONCE).expect("with no check the pages are taken");
    assert_eq!(read_file(&img.fs, "/plain", 1 << 20).unwrap(), [0xCC], "the wrong data is there, which the check prevents");
    std::fs::remove_dir_all(dir).unwrap();
}

/// With the size checks gone, a page file that is not at all an image of this pull is taken.
/// `sizes_that_are_claimed_are_not_taken` is the test that must notice.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn sizes_that_are_claimed_are_taken() {
    let (a, dir) = pack("size");
    let mut b = bounds();
    b.max_unpacked_bytes = 4096;
    assert!(remote::adopt(Reply::Image(a), &b, &dir, NONCE).is_ok(), "with no check the size is not measured");
    std::fs::remove_dir_all(dir).unwrap();
}

/// With the checks gone, the pages of a large image are read from the helper's own file, and whoever still holds it changes what
/// the machine reads after the image was taken, keeping the marks. `review4_page_mark.rs` is the test that must notice.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn a_page_changed_after_adopt_is_read() {
    use std::os::unix::fs::FileExt;
    let (a, dir) = pack("late");
    let kept = std::fs::OpenOptions::new().read(true).write(true).open(dir.join(NONCE)).unwrap();
    let pages = a.pages.clone();
    let mut b = bounds();
    b.in_memory = 0;
    let img = remote::adopt(Reply::Image(a), &b, &dir, NONCE).expect("taken");
    let mut p = [0u8; 4096];
    let mut changed = 0;
    for at in pages.iter().map(|p| p.at) {
        kept.read_exact_at(&mut p, at).unwrap();
        if &p[..8] == b"motemote" {
            let before = mark(&p);
            forge(&mut p, b"EVILEVIL");
            assert_eq!(mark(&p), before);
            kept.write_all_at(&p, at).unwrap();
            changed += 1;
        }
    }
    assert!(changed > 0);
    let got = read_file(&img.fs, "/data", 1 << 20).unwrap();
    assert_eq!(&got[..8], b"EVILEVIL", "the wrong data is there, which the copy prevents");
    std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

/// The same function as `wire::page_hash`, which is not public: copied to forge with it.
fn mark(p: &[u8]) -> u64 {
    let mut h = [0x9e37_79b9_7f4a_7c15u64 ^ (p.len() as u64), 0xc2b2_ae3d_27d4_eb4f, 0x1656_67b1_9e37_79f9, 0x9ddf_ea08_eb38_2d69];
    let mut i = 0;
    let word = |at: usize| u64::from_le_bytes(p[at..at + 8].try_into().unwrap());
    while i + 32 <= p.len() {
        for (k, h) in h.iter_mut().enumerate() {
            *h = (*h ^ word(i + 8 * k)).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(31);
        }
        i += 32;
    }
    while i + 8 <= p.len() {
        h[0] = (h[0] ^ word(i)).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(31);
        i += 8;
    }
    let mut r = h[0] ^ h[1].rotate_left(17) ^ h[2].rotate_left(33) ^ h[3].rotate_left(49);
    for &b in &p[i..] {
        r = (r ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    r ^ r >> 29
}

/// Other contents in the first eight bytes, and the mark kept: the first lane after chunk 1 is made
/// what it was by choosing the word at offset 32.
fn forge(p: &mut [u8; 4096], first: &[u8; 8]) {
    let step = |h: u64, w: u64| (h ^ w).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(31);
    let init = 0x9e37_79b9_7f4a_7c15u64 ^ 4096;
    let w = |p: &[u8; 4096], at: usize| u64::from_le_bytes(p[at..at + 8].try_into().unwrap());
    let (w0, w4) = (w(p, 0), w(p, 32));
    let (old, new) = (step(init, w0), step(init, u64::from_le_bytes(*first)));
    p[0..8].copy_from_slice(first);
    p[32..40].copy_from_slice(&(new ^ old ^ w4).to_le_bytes());
}

/// With the checks gone, one place named for many pages is taken: a page file of a few pages stands for ten thousand, all read
/// into memory. `pages_that_share_a_place_are_refused` is the test that must notice.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn pages_that_share_a_place_are_taken() {
    let (mut a, dir) = pack("shared-places");
    let first = a.pages[0];
    a.pages.extend(std::iter::repeat_n(first, 10_000));
    assert!(remote::adopt(Reply::Image(a), &bounds(), &dir, NONCE).is_ok(), "with no check the shared places are taken");
    std::fs::remove_dir_all(dir.parent().unwrap()).ok();
}
