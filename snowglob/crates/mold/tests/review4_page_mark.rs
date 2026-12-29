//! Review of pull request 101: the mark of a page (`wire::page_hash`) is the only thing that holds
//! a page of a large image to what the helper wrote, once the image is the server's and its pages
//! are read from the page file later. Whoever can still write that file (a process the helper left
//! behind: it has no seccomp filter and may fork, and its Landlock rights include writing in the
//! page file's directory) can give the machine other contents with the same marks.
//! This test changes a page after `adopt`, keeps its mark, and must find the change refused.
mod common;
use common::*;
use serde_json::json;
use snowglob_mold::remote::{self, Bounds, Job, Reply};
use snowglob_mold::{read_file, PullRequest};
use std::os::unix::fs::FileExt;

const NONCE: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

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

#[test]
fn a_page_changed_after_adopt_with_its_mark_kept_is_refused() {
    let a = T::new().file("data", &b"mote".repeat(100_000)).end();
    let (st, _) = image(&[(gz(&a), a)], json!({"Cmd": ["x"]}));
    let (host, _) = serve(move |r| lookup(&st, &r.path));
    let dir = std::env::temp_dir().join(format!("snowglob-review4-mark-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let job = Job::new(request(&host), dir.clone(), NONCE.into());
    let (mut from_server, mut to_helper) = std::io::pipe().unwrap();
    let (mut from_helper, mut to_server) = std::io::pipe().unwrap();
    let t = std::thread::spawn(move || snowglob_mold::helper::serve(&mut from_server, &mut to_server));
    remote::write_job(&job, &mut to_helper).unwrap();
    drop(to_helper);
    let reply = remote::read_reply(&mut from_helper, 100_000).unwrap();
    assert_eq!(t.join().unwrap(), 0);
    // What a process left by the helper holds: the page file, opened while it had its name.
    let kept = std::fs::OpenOptions::new().read(true).write(true).open(dir.join(NONCE)).unwrap();
    let mut r = PullRequest::new("x");
    r.max_unpacked_bytes = 1 << 30;
    r.max_entries = 100_000;
    // A large image: its pages stay in the file (in_memory below its size, as above 1 GiB).
    let img = remote::adopt(
        Reply::Image(match reply {
            Reply::Image(a) => a,
            Reply::Failed(e) => panic!("{e}"),
        }),
        &Bounds::of(&r, 0),
        &dir,
        NONCE,
    )
    .unwrap();
    assert!(!dir.join(NONCE).exists(), "the name is gone, as after a real pull");
    // Find a page of /data and change it, keeping its mark.
    let size = kept.metadata().unwrap().len();
    let mut changed = 0;
    let mut p = [0u8; 4096];
    for at in (0..size).step_by(4096) {
        kept.read_exact_at(&mut p, at).unwrap();
        if &p[..8] == b"motemote" {
            let before = mark(&p);
            forge(&mut p, b"EVILEVIL");
            assert_eq!(mark(&p), before, "the forged page keeps its mark");
            kept.write_all_at(&p, at).unwrap();
            changed += 1;
        }
    }
    assert!(changed > 0, "a page of /data was found");
    let got = read_file(&img.fs, "/data", 1 << 20);
    let _ = std::fs::remove_dir_all(&dir);
    // None is a refusal: what the test asks for.
    if let Some(b) = got {
        assert_eq!(b, b"mote".repeat(100_000), "the machine reads contents the helper never wrote ({changed} pages)");
    }
}
