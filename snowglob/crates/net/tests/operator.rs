//! The operator's file sets the most that any machine of the tenant may reach. It is taken only as a plain file of root or of the
//! server's user that neither its group nor anybody else may change, and what is read is the file that was looked at.
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};

use snowglob_net::Operator;

#[path = "../../not_run.rs"]
mod not_run;

/// Rules that open nothing, and rules that open a port of the host: which of the two was read shows in `not_on`.
const NOTHING: &str = "{}";
const MORE: &str = r#"{"permit_host":["127.0.0.9:4444"]}"#;
const PAUSE: &str = "PK_POLICY_PAUSE";

fn place() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!("snowglob-net-operator-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn file(p: &Path, text: &str, mode: u32) {
    std::fs::write(p, text).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
}
/// What loading `p` gives: which rules were read, or why none were. In a thread, so that a load that waits forever fails the test.
fn load(p: &Path) -> Result<&'static str, String> {
    let (to, from) = std::sync::mpsc::channel();
    let p = p.to_path_buf();
    std::thread::spawn(move || {
        let _ = to.send(Operator::load(&p).map(|o| if o.not_on(4444).is_err() { "more" } else { "nothing" }));
    });
    from.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| panic!("the load still waits after 10 s"))
}

#[test]
fn a_file_that_its_group_or_others_may_change_is_refused() {
    let d = place();
    let p = d.join("rules.json");
    for mode in [0o600, 0o640, 0o644, 0o400] {
        file(&p, NOTHING, mode);
        assert_eq!(load(&p), Ok("nothing"), "mode {mode:o}");
    }
    for mode in [0o620, 0o602, 0o660, 0o666, 0o622] {
        file(&p, MORE, mode);
        let e = load(&p).expect_err(&format!("mode {mode:o} is taken"));
        assert!(e.contains("chmod go-w") && e.contains("rules.json"), "mode {mode:o}: {e}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_link_at_the_path_is_refused() {
    let d = place();
    let (p, real) = (d.join("rules.json"), d.join("real.json"));
    file(&real, NOTHING, 0o600);
    std::os::unix::fs::symlink(&real, &p).unwrap();
    let e = load(&p).expect_err("a file read through a link");
    assert!(e.contains("link"), "{e}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn what_is_not_a_plain_file_is_refused_at_once() {
    let d = place();
    let fifo = d.join("fifo.json");
    let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
    // SAFETY: a plain call with a path that ends in a zero.
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    let took = Instant::now();
    let e = load(&fifo).expect_err("a FIFO is taken");
    assert!(e.contains("not a plain file") && took.elapsed() < Duration::from_secs(5), "{e}");
    let dir = d.join("dir.json");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let e = load(&dir).expect_err("a directory is taken");
    assert!(e.contains("not a plain file"), "{e}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_file_of_another_user_is_refused() {
    // SAFETY: a plain query.
    if unsafe { libc::geteuid() } != 0 {
        return not_run::not_run("only root can give a file to another user");
    }
    let d = place();
    let p = d.join("rules.json");
    file(&p, NOTHING, 0o644);
    std::os::unix::fs::chown(&p, Some(54321), Some(54321)).unwrap();
    let e = load(&p).expect_err("a file of user 54321 is taken by root");
    assert!(e.contains("54321"), "{e}");
    std::os::unix::fs::chown(&p, Some(0), Some(54321)).unwrap();
    assert_eq!(load(&p), Ok("nothing"), "a file of root in another group, which may not write it");
    std::fs::remove_dir_all(&d).unwrap();
}

/// The file is looked at, and then something else is put at its path before it is read (a pause planted by PK_POLICY_PAUSE=PATH:
/// the load makes PATH.here after its check, and goes on when PATH is gone). What is read must be what was looked at.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs a pause of the feature hostile: check.sh, step controls")]
fn a_file_replaced_after_its_check_is_not_what_is_read() {
    // The child: loads the file beside the pause and says what it got.
    if let Ok(pause) = std::env::var(PAUSE) {
        match load(&Path::new(&pause).with_file_name("rules.json")) {
            Ok(what) => println!("\nLOADED {what}"),
            Err(e) => println!("\nREFUSED {e}"),
        }
        return;
    }
    for how in ["renamed over it", "a link put in its place"] {
        let d = place();
        let (p, other, pause) = (d.join("rules.json"), d.join("other.json"), d.join("pause"));
        file(&p, NOTHING, 0o600);
        file(&other, MORE, 0o666);
        std::fs::write(&pause, "").unwrap();
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "a_file_replaced_after_its_check_is_not_what_is_read", "--nocapture", "--test-threads=1"]);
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
        assert_eq!(said, "LOADED nothing", "{how}: what was read is what was put there after the check");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

/// The control of the test above: with the text read again by the path after the check (PK_POLICY_BYPATH=1), as before the repair,
/// the file put there in the pause is what is read, and the test fails.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn with_the_file_read_again_by_its_path_a_replaced_file_is_noticed() {
    let run = |fault: bool| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if fault {
            c.env("PK_POLICY_BYPATH", "1");
        }
        let out = c.args(["--exact", "a_file_replaced_after_its_check_is_not_what_is_read", "--nocapture"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        println!("{fault}: {}", text.lines().filter(|l| l.contains(": LOADED") || l.contains(": REFUSED")).collect::<Vec<_>>().join("; "));
        (out.status.success() && text.contains("1 passed"), text.contains("renamed over it: LOADED more"))
    };
    assert_eq!(run(false), (true, false), "without the fault");
    assert_eq!(run(true), (false, true), "with it");
}
