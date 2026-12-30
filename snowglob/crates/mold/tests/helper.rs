//! What the server does with what the image helper returns.
//!
//! The helper writes archives made by strangers into a filesystem, and the server treats its answer
//! as one more hostile input. Each test here takes a real answer from the real helper and then
//! breaks one thing in it; the control of each protection is in `helper_control.rs`, where the
//! checks are taken away and the same test must find the wrong data.
mod common;
use common::*;
use serde_json::json;
use snowglob_mold::remote::{self, Answer, Bounds, Job, Place, Reply};
use snowglob_mold::{read_file, PullRequest};
use std::path::PathBuf;

/// The name the server makes: 32 hex digits, and no other is taken.
const NONCE: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";

fn dir_for(what: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("snowglob-mold-helper-{}-{what}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn layers() -> Vec<(Vec<u8>, Vec<u8>)> {
    let a =
        T::new().file("etc/passwd", b"root:x:0:0::/root:/bin/sh\napp:x:5:6::/srv:/bin/sh\n").file("data", &b"mote".repeat(100_000)).end();
    let b = T::new().file("plain", b"p").end();
    vec![(gz(&a), a), (gz(&b), b)]
}

/// One pull by the helper, in this process, over two pipes: the answer and the directory that
/// holds the page file `NONCE`.
fn pack(what: &str) -> (Answer, PathBuf) {
    let (st, _) = image(&layers(), json!({"User": "app", "Cmd": ["x"]}));
    let (host, _) = serve(move |r| lookup(&st, &r.path));
    let dir = dir_for(what);
    let job = Job::new(request(&host), dir.clone(), NONCE.into());
    let (mut from_server, mut to_helper) = std::io::pipe().unwrap();
    let (mut from_helper, mut to_server) = std::io::pipe().unwrap();
    let t = std::thread::spawn(move || snowglob_mold::helper::serve(&mut from_server, &mut to_server));
    remote::write_job(&job, &mut to_helper).unwrap();
    drop(to_helper);
    let reply = remote::read_reply(&mut from_helper, 100_000).unwrap();
    assert_eq!(t.join().unwrap(), 0, "the helper pulls what the fixture serves");
    match reply {
        Reply::Image(a) => (a, dir),
        Reply::Failed(e) => panic!("the helper failed: {e}"),
    }
}

/// What the server says about an answer it refuses. A helper that is believed here gives wrong data
/// to a machine, so the test fails if nothing is refused.
fn refused(reply: Reply, b: &Bounds, dir: &std::path::Path) -> String {
    match remote::adopt(reply, b, dir, NONCE) {
        Ok(_) => panic!("the answer was taken"),
        Err(e) => e.to_string(),
    }
}

fn bounds() -> Bounds {
    let mut r = PullRequest::new("x");
    r.max_unpacked_bytes = 1 << 30;
    r.max_entries = 100_000;
    Bounds::of(&r, 1 << 30)
}

/// The whole way: the helper pulls, the server takes the answer back, and the files are there.
#[test]
fn an_image_comes_back_whole() {
    let (a, dir) = pack("whole");
    let path = dir.join(NONCE);
    assert!(path.exists(), "the helper writes one page file");
    let img = remote::adopt(Reply::Image(a), &bounds(), &dir, NONCE).unwrap();
    assert_eq!(img.config.user.uid, 5);
    assert_eq!(read_file(&img.fs, "/data", 1 << 20).unwrap(), b"mote".repeat(100_000));
    assert_eq!(read_file(&img.fs, "/plain", 9).unwrap(), b"p");
    assert!(img.digest.to_string().starts_with("sha256:"));
    assert_ne!(img.ref_digest, img.digest);
    // Nothing of the page file is left once the image is the server's.
    assert!(!path.exists(), "the page file stays");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A helper that answers nonsense, or that stops in the middle, is not a helper that pulled an
/// image: what it says is refused rather than guessed at.
#[test]
fn nonsense_and_half_answers_are_refused() {
    let junk: &[(&str, Vec<u8>)] = &[
        ("nothing at all", vec![]),
        ("a length of zero", vec![0; 8]),
        ("a length with nothing behind it", [500u64.to_le_bytes().as_slice(), b"snowglob"].concat()),
        ("a kind nobody knows", [16u64.to_le_bytes().as_slice(), b"0123456789abcdef"].concat()),
        ("a message that is not an answer", [16u64.to_le_bytes().as_slice(), b"................".as_slice()].concat()),
    ];
    for (what, bytes) in junk {
        assert!(remote::read_reply(&mut &bytes[..], 1000).is_err(), "{what}");
    }
    // A real answer with its last byte gone.
    let (a, dir) = pack("short");
    let mut bytes = a.encode();
    bytes.truncate(bytes.len() - 1);
    let framed = [&(bytes.len() as u64).to_le_bytes()[..], &bytes].concat();
    let r = remote::read_reply(&mut &framed[..], 100_000);
    assert!(matches!(r, Err(snowglob_mold::Error::Protocol(_))), "{:?}", r.err().map(|e| e.to_string()));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The file name is the server's, not the helper's. A name like `../x` would be a file of the
/// server, or of another tenant, read as the contents of an image.
#[test]
fn another_name_is_not_believed() {
    let (a, dir) = pack("other-name");
    let mut a = a;
    a.name = "../x".into();
    let e = refused(Reply::Image(a), &bounds(), &dir);
    assert!(e.to_string().contains("named the file"), "{e}");
    // And a name of the right shape that is not the one that was given.
    let (a, dir2) = pack("other-nonce");
    let mut a = a;
    a.name = "0f1e2d3c4b5a69788796a5b4c3d2e1f1".into();
    assert!(remote::adopt(Reply::Image(a), &bounds(), &dir2, NONCE).is_err());
    // The control for both: an answer that is not touched is taken with the name it was given.
    let (a2, dir3) = pack("control-name");
    assert!(remote::adopt(Reply::Image(a2), &bounds(), &dir3, NONCE).is_ok());
    for d in [dir, dir2, dir3] {
        std::fs::remove_dir_all(d).ok();
    }
}

/// A link where the page file should be would lead out of the directory that the server opened.
#[test]
fn a_link_is_not_followed() {
    let (a, dir) = pack("link");
    let path = dir.join(NONCE);
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", &path).unwrap();
    let e = refused(Reply::Image(a), &bounds(), &dir);
    assert!(e.to_string().contains("cannot open"), "{e}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A helper that is told to reach a private address is refused by the policy of the pull, which is
/// the same code it ran inside the server: the address of this machine is where a client would aim
/// if it wanted the host's neighbours. The control is the same request with the policy lifted.
#[test]
fn a_private_address_is_refused() {
    let (st, _) = image(&layers(), json!({}));
    let (host, _) = serve(move |r| lookup(&st, &r.path));
    let dir = dir_for("private");
    for (allow, refused_by_policy) in [(false, true), (true, false)] {
        let mut req = request(&host);
        req.net.allow_private = allow;
        let job = Job::new(req, dir.clone(), NONCE.into());
        let (mut from_server, mut to_helper) = std::io::pipe().unwrap();
        let (mut from_helper, mut to_server) = std::io::pipe().unwrap();
        let t = std::thread::spawn(move || snowglob_mold::helper::serve(&mut from_server, &mut to_server));
        remote::write_job(&job, &mut to_helper).unwrap();
        drop(to_helper);
        match remote::read_reply(&mut from_helper, 100_000).unwrap() {
            Reply::Failed(e) => {
                assert!(refused_by_policy, "the address was refused with the policy lifted: {e}");
                assert!(matches!(e, snowglob_mold::Error::Policy(_)), "{e}");
                assert!(e.to_string().contains("private address"), "{e}");
            }
            Reply::Image(_) => assert!(!refused_by_policy, "the control: with the policy the image comes back"),
        }
        let _ = t.join().unwrap();
        std::fs::remove_file(dir.join(NONCE)).ok();
    }
    std::fs::remove_dir_all(dir).ok();
}

/// A FIFO or a directory under the name the server gave is not the files of an image. The server
/// opens without waiting and takes only a plain file, so a helper that leaves something else there
/// is refused at once instead of holding the server in an open that never ends.
#[test]
fn a_page_file_that_is_not_a_file_is_refused() {
    let (a, dir) = pack("fifo");
    let path = dir.join(NONCE);
    std::fs::remove_file(&path).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&path).status().is_ok_and(|s| s.success());
    assert!(made, "mkfifo makes the FIFO this test is about");
    let e = refused(Reply::Image(a), &bounds(), &dir);
    assert!(e.contains("not a plain file"), "{e}");
    // A refused answer takes the file with it; what is left is a directory, which an open would
    // take for a file.
    std::fs::create_dir(&path).unwrap();
    let (a, dir2) = pack("fifo-dir");
    std::fs::remove_file(dir2.join(NONCE)).unwrap();
    std::fs::create_dir(dir2.join(NONCE)).unwrap();
    let e = refused(Reply::Image(a), &bounds(), &dir2);
    assert!(e.contains("not a plain file"), "{e}");
    std::fs::remove_dir_all(dir).ok();
    std::fs::remove_dir_all(dir2).ok();
}

/// Sizes are the helper's claim until the server measures them.
#[test]
fn sizes_that_are_claimed_are_not_taken() {
    // A page outside the file.
    let (a, dir) = pack("far-page");
    let path = dir.join(NONCE);
    let mut a = a;
    a.pages[0].at = 1 << 40;
    let e = refused(Reply::Image(a), &bounds(), &dir);
    assert!(e.to_string().contains("page data at"), "{e}");
    assert!(!path.exists(), "the page file of a failed pull stays");

    // A page file larger than an image of this pull may have, however few pages it names.
    let (mut a, dir2) = pack("many-pages");
    let mut b = bounds();
    b.max_unpacked_bytes = 8192;
    a.pages.push(Place { at: 0, sum: 0 });
    let e = refused(Reply::Image(a), &b, &dir2);
    assert!(e.contains("at most"), "{e}");

    // A filesystem with more files than the pull allows: counted here, from the answer itself, and
    // not from any number the helper chose to name.
    let (a, dir3) = pack("many-files");
    let mut b = bounds();
    b.max_entries = 2;
    let e = refused(Reply::Image(a), &b, &dir3);
    assert!(e.contains("more than 2 files"), "{e}");
    for d in [dir, dir2, dir3] {
        std::fs::remove_dir_all(d).ok();
    }
}

/// The contents of a page are checked where they are read: a page that was changed after the
/// helper wrote it is refused, not given to a machine.
#[test]
fn a_page_that_was_changed_is_refused() {
    use std::os::unix::fs::FileExt;
    let (a, dir) = pack("changed-page");
    let path = dir.join(NONCE);
    let p = a.pages[1];
    let f = std::fs::OpenOptions::new().read(true).write(true).open(&path).unwrap();
    let mut was = vec![0u8; 4096];
    f.read_exact_at(&mut was, p.at).unwrap();
    f.write_all_at(&[0xffu8; 4096], p.at).unwrap();
    let e = refused(Reply::Image(a.clone()), &bounds(), &dir);
    assert!(e.to_string().contains("not what the helper wrote"), "{e}");
    // Put it back, and the same answer is good: it was the page, not the check.
    let (a, dir2) = pack("changed-page-back");
    let path2 = dir2.join(NONCE);
    let f2 = std::fs::OpenOptions::new().read(true).write(true).open(&path2).unwrap();
    let p2 = a.pages[1];
    let mut was2 = vec![0u8; 4096];
    f2.read_exact_at(&mut was2, p2.at).unwrap();
    f2.write_all_at(&[0xffu8; 4096], p2.at).unwrap();
    f2.write_all_at(&was2, p2.at).unwrap();
    assert!(remote::adopt(Reply::Image(a), &bounds(), &dir2, NONCE).is_ok());
    std::fs::remove_dir_all(dir).ok();
    std::fs::remove_dir_all(dir2).ok();
}

/// The config and the filesystem must be of the same image, and the config must be the one its
/// digest names.
#[test]
fn a_config_of_another_image_is_refused() {
    let (mut a, dir) = pack("other-config");
    a.config_digest = "sha256:0000000000000000000000000000000000000000000000000000000000000000".into();
    let e = refused(Reply::Image(a), &bounds(), &dir);
    assert!(e.to_string().contains("digest mismatch"), "{e}");
    // The platform is the server's, not the helper's.
    let (a, dir2) = pack("platform");
    let mut b = bounds();
    b.platform = "linux/arm64".into();
    let e = refused(Reply::Image(a), &b, &dir2);
    assert!(e.to_string().contains("available platforms"), "{e}");
    for d in [dir, dir2] {
        std::fs::remove_dir_all(d).ok();
    }
}

/// What the helper says about failing is read back as the error it was, so that the message a user
/// knows is the message they get.
#[test]
fn a_failure_keeps_its_words() {
    let errors = [
        snowglob_mold::Error::NotFound("alpine:latest".into()),
        snowglob_mold::Error::Limit("image decompresses to more than allowed".into()),
        snowglob_mold::Error::Policy("registry 10.0.0.1 is not public".into()),
        snowglob_mold::Error::Http { status: 404, url: "https://x/v2/".into() },
        snowglob_mold::Error::DigestMismatch { expected: "a".into(), actual: "b".into() },
        snowglob_mold::Error::PlatformMissing { wanted: "linux/amd64".into(), available: vec!["linux/arm64".into()] },
        snowglob_mold::Error::Layer("bad".into()),
        snowglob_mold::Error::Io("os error 28".into()),
        snowglob_mold::Error::Fs { path: "/x".into(), errno: 13 },
        snowglob_mold::Error::Transport("no route".into()),
        snowglob_mold::Error::Unauthorized("login".into()),
        snowglob_mold::Error::Protocol("odd".into()),
        snowglob_mold::Error::Unsupported("zstd".into()),
        snowglob_mold::Error::InvalidReference("x:".into()),
    ];
    for e in errors {
        let mut bytes = Vec::new();
        remote::write_reply(&Reply::Failed(e.clone()), &mut bytes).unwrap();
        match remote::read_reply(&mut &bytes[..], 1000) {
            Ok(Reply::Failed(g)) => assert_eq!(g, e, "{g}"),
            r => panic!("{} {:?}", e, r.err().map(|x| x.to_string())),
        }
    }
}

/// The answer's own message is bounded before it is read.
#[test]
fn a_huge_answer_is_not_allocated_for() {
    let mut bytes = (1u64 << 40).to_le_bytes().to_vec();
    bytes.extend_from_slice(b"sglob-a1");
    let e = match remote::read_reply(&mut &bytes[..], 1000) {
        Ok(_) => panic!("a huge answer was taken"),
        Err(e) => e,
    };
    assert!(e.to_string().contains("at most"), "{e}");
}

/// One page file per pull: the second pull of the same name cannot have the file of the first.
#[test]
fn one_page_file_per_pull() {
    let (_a, dir) = pack("one-file");
    assert!(dir.join(NONCE).exists());
    let job = Job::new(request("127.0.0.1:1"), dir.clone(), NONCE.into());
    let (mut from_server, mut to_helper) = std::io::pipe().unwrap();
    let (mut from_helper, mut to_server) = std::io::pipe().unwrap();
    let t = std::thread::spawn(move || snowglob_mold::helper::serve(&mut from_server, &mut to_server));
    remote::write_job(&job, &mut to_helper).unwrap();
    drop(to_helper);
    let r = remote::read_reply(&mut from_helper, 100_000).unwrap();
    assert_eq!(t.join().unwrap(), 1, "a second pull of the same name must fail");
    assert!(matches!(r, Reply::Failed(_)));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a pull asked for by digest is held to that digest, not to what the helper says it was asked for: a helper that named
/// the image without its digest skipped the check, and the server took whatever image it unpacked.
#[test]
fn a_digest_that_was_asked_for_holds_whatever_the_helper_names() {
    let pin = format!("sha256:{}", "ab".repeat(32));
    let mut r = PullRequest::new(format!("example.com/app@{pin}"));
    r.max_unpacked_bytes = 1 << 30;
    r.max_entries = 100_000;
    let b = Bounds::of(&r, 1 << 30);
    let (mut a, dir) = pack("pinned");
    a.reference = "example.com/app:latest".into();
    let e = refused(Reply::Image(a), &b, &dir);
    assert!(e.contains(&pin), "{e}");
    // The control: the same answer with the digest that was asked for is taken.
    let (mut a, dir2) = pack("pinned-control");
    (a.reference, a.ref_digest) = ("example.com/app:latest".into(), pin.clone());
    assert!(remote::adopt(Reply::Image(a), &b, &dir2, NONCE).is_ok());
    for d in [dir, dir2] {
        std::fs::remove_dir_all(d).ok();
    }
}

/// Every page has a place of its own in the page file. A helper that named one place for many pages made a small file stand for
/// as many pages as the pull may unpack, and as the file was small, all of them were read into memory at once, past the bound
/// on the memory that an image may take before it is left on the disk (`--image-in-memory-mib`).
#[test]
fn pages_that_share_a_place_are_refused() {
    let (mut a, dir) = pack("shared-places");
    let first = a.pages[0];
    a.pages.extend(std::iter::repeat_n(first, 10_000));
    let e = refused(Reply::Image(a), &bounds(), &dir);
    assert!(e.contains("place"), "{e}");
    // Nor by part of a page.
    let (mut a, dir2) = pack("overlapping-places");
    // One byte after the first page, so inside the file: a check of the file's size alone sees nothing wrong.
    let first = a.pages[0];
    a.pages.push(Place { at: first.at + 1, ..first });
    let e = refused(Reply::Image(a), &bounds(), &dir2);
    assert!(e.contains("place"), "{e}");
    for d in [dir, dir2] {
        std::fs::remove_dir_all(d).ok();
    }
}
