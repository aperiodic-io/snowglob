//! The files of the keys that the operator's file names under `secrets`. A key file is taken only as a plain file, not reached
//! through a link, that others (neither its owner nor its group) may not read, write or run, and what is read is the file that was
//! looked at.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

use snowglob_net::Operator;

/// A key that is taken, and one that is too short to be: which of the two was read shows in the answer.
const GOOD: &str = "sk-0123456789\n";
const SHORT: &str = "short\n";
const PAUSE: &str = "PK_SECRET_PAUSE";

fn place() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("snowglob-net-secrets-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn file(p: &Path, text: &str, mode: u32) {
    std::fs::write(p, text).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}
/// Rules with one key, in the file `p`: taken, or why not. In a thread, so that a load that waits forever fails the test.
fn load(p: &Path) -> Result<(), String> {
    let (to, from) = std::sync::mpsc::channel();
    let rules = format!(r#"{{"secrets":[{{"name":"k","host":"a.example","file":{:?}}}]}}"#, p.to_str().unwrap());
    std::thread::spawn(move || {
        let _ = to.send(Operator::parse(&rules).map(drop));
    });
    from.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("the load still waits after 10 s"))
}

#[test]
fn a_key_file_that_others_may_use_is_refused() {
    let d = place();
    let p = d.join("key");
    for mode in [0o600, 0o640, 0o660, 0o400] {
        file(&p, GOOD, mode);
        assert_eq!(load(&p), Ok(()), "mode {mode:o}");
    }
    for mode in [0o604, 0o644, 0o602, 0o601, 0o666] {
        file(&p, GOOD, mode);
        let e = load(&p).expect_err(&format!("mode {mode:o} is taken"));
        assert!(e.contains("chmod 600") && e.contains("key"), "mode {mode:o}: {e}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_link_at_the_path_of_a_key_is_refused() {
    let d = place();
    let (p, real) = (d.join("key"), d.join("real"));
    file(&real, GOOD, 0o600);
    std::os::unix::fs::symlink(&real, &p).unwrap();
    let e = load(&p).expect_err("a key read through a link");
    assert!(e.contains("link"), "{e}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_key_that_is_not_a_plain_file_is_refused_at_once() {
    let d = place();
    let fifo = d.join("fifo");
    let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    // SAFETY: a plain call with a path that ends in a zero.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let took = Instant::now();
    let e = load(&fifo).expect_err("a FIFO is taken");
    assert!(e.contains("not a plain file") && took.elapsed() < Duration::from_secs(5), "{e}");
    let dir = d.join("dir");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let e = load(&dir).expect_err("a directory is taken");
    assert!(e.contains("not a plain file"), "{e}");
    std::fs::remove_dir_all(&d).unwrap();
}

/// The key file is looked at, and then something else is put at its path before it is read (a pause planted by
/// PK_SECRET_PAUSE=PATH: the load makes PATH.here after its check, and goes on when PATH is gone). What is read must be what was
/// looked at.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs a pause of the feature hostile: check.sh, step controls")]
fn a_key_file_replaced_after_its_check_is_not_what_is_read() {
    // The child: loads the key beside the pause and says what it got.
    if let Ok(pause) = std::env::var(PAUSE) {
        match load(&Path::new(&pause).with_file_name("key")) {
            Ok(()) => println!("\nLOADED"),
            Err(e) => println!("\nREFUSED {e}"),
        }
        return;
    }
    for how in ["renamed over it", "a link put in its place"] {
        let d = place();
        let (p, other, pause) = (d.join("key"), d.join("other"), d.join("pause"));
        file(&p, GOOD, 0o600);
        file(&other, SHORT, 0o600);
        std::fs::write(&pause, "").unwrap();
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "a_key_file_replaced_after_its_check_is_not_what_is_read", "--nocapture", "--test-threads=1"]);
        let child = c.env(PAUSE, &pause).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let here = d.join("pause.here");
        let until = Instant::now() + Duration::from_secs(20);
        while !here.exists() {
            assert!(Instant::now() < until, "{how}: the load never came to its pause");
            std::thread::sleep(Duration::from_millis(2));
        }
        match how {
            "renamed over it" => std::fs::rename(&other, &p).unwrap(),
            _ => {
                std::fs::remove_file(&p).unwrap();
                std::os::unix::fs::symlink(&other, &p).unwrap();
            }
        }
        std::fs::remove_file(&pause).unwrap();
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let said = text.lines().find(|l| l.starts_with("LOADED") || l.starts_with("REFUSED")).unwrap_or("");
        println!("{how}: {said}");
        assert!(out.status.success(), "{how}: {text}");
        assert_eq!(said, "LOADED", "{how}: what was read is what was put there after the check");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

/// The control of the test above: with the key read again by the path after the check (PK_SECRET_BYPATH=1), as before the repair,
/// the file put there in the pause is what is read, and the test fails.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn with_the_key_read_again_by_its_path_a_replaced_file_is_noticed() {
    let run = |fault: bool| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if fault {
            c.env("PK_SECRET_BYPATH", "1");
        }
        let out = c.args(["--exact", "a_key_file_replaced_after_its_check_is_not_what_is_read", "--nocapture"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        println!("{fault}: {}", text.lines().filter(|l| l.contains(": LOADED") || l.contains(": REFUSED")).collect::<Vec<_>>().join("; "));
        (out.status.success() && text.contains("1 passed"), text.contains("renamed over it: REFUSED"))
    };
    assert_eq!(run(false), (true, false), "without the fault");
    assert_eq!(run(true), (false, true), "with it");
}
