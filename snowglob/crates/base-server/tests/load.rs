//! `snowglob image load` with what the tools at hand write. Needs Docker, and SNOWGLOB_REAL_DATA like the tests in real.rs.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SNOWGLOB: &str = env!("CARGO_BIN_EXE_snowglob");

fn run(c: &mut Command) -> String {
    let o = c.output().unwrap();
    assert!(o.status.success(), "{c:?}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}
/// `docker save app | snowglob image load -`: the command of the help. The `-` was taken for an option, and the file said to be missing.
#[test]
fn a_dash_is_the_standard_input() {
    let dir = std::env::temp_dir().join(format!("snowglob-load-dash-{}", std::process::id()));
    let o = Command::new(SNOWGLOB).args(["image", "load", "-", "--data"]).arg(&dir).stdin(Stdio::null()).output().unwrap();
    let said = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && !said.contains("missing file") && said.contains("docker save"), "{said}");
    let _ = std::fs::remove_dir_all(dir);
}
#[test]
#[ignore = "needs SNOWGLOB_REAL_DATA=DIR and Docker"]
fn images_that_docker_saved() {
    let dir = PathBuf::from(std::env::var_os("SNOWGLOB_REAL_DATA").expect("SNOWGLOB_REAL_DATA")).join("load");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let image = "mirror.gcr.io/library/busybox:1.37";
    run(Command::new("docker").args(["pull", "-q", "--platform", "linux/amd64", image]));
    let file = dir.join("saved.tar");
    run(Command::new("docker").args(["save", image, "-o"]).arg(&file));
    let load = |f: &Path, more: &[&str]| run(Command::new(SNOWGLOB).args(["image", "load"]).arg(f).args(more).arg("--data").arg(&dir));
    let said = load(&file, &[]);
    assert!(said.starts_with("local:mirror.gcr.io/library/busybox:1.37\n  sha256:"), "{said}");
    // The archive of Docker is a layout too. Unpacked, and compressed as a whole.
    let layout = dir.join("layout");
    std::fs::create_dir_all(&layout).unwrap();
    run(Command::new("tar").arg("xf").arg(&file).arg("-C").arg(&layout));
    let same = |s: String| assert_eq!(s.lines().nth(1), said.lines().nth(1), "{s}");
    same(load(&layout, &["--name", "unpacked"]));
    run(Command::new("gzip").arg(&file));
    same(load(&dir.join("saved.tar.gz"), &["--name", "zipped:2"]));
    // Only what older versions of Docker have.
    std::fs::remove_file(layout.join("index.json")).unwrap();
    run(Command::new("tar").arg("cf").arg(dir.join("old.tar")).arg("-C").arg(&layout).arg("."));
    let old = load(&dir.join("old.tar"), &["--name", "old"]);
    assert!(old.contains("unpacked"), "{old}");
    let list = run(Command::new(SNOWGLOB).args(["image", "list", "--data"]).arg(&dir));
    assert_eq!(list.lines().count(), 4, "{list}");
    for n in ["mirror.gcr.io/library/busybox:1.37", "unpacked", "zipped:2", "old:latest"] {
        let said = run(Command::new(SNOWGLOB).args(["pull", &format!("local:{n}"), "--data"]).arg(&dir));
        assert!(said.contains("MiB unpacked"), "{said}");
    }
    run(Command::new(SNOWGLOB).args(["image", "rm", "local:old", "--data"]).arg(&dir));
    assert!(!Command::new(SNOWGLOB).args(["pull", "local:old", "--data"]).arg(&dir).output().unwrap().status.success());
    // A template from it.
    let (port, key) = (45123.to_string(), run(Command::new(SNOWGLOB).args(["keys", "add", "t", "--data"]).arg(&dir)));
    let key = key.split_whitespace().find(|w| w.starts_with("mote_")).unwrap().to_string();
    let mut s = Command::new(SNOWGLOB)
        .args(["serve", "--listen", &format!("127.0.0.1:{port}"), "--image", "local:unpacked", "--data"])
        .arg(&dir)
        .spawn()
        .unwrap();
    let ready = |c: &mut snowglob_base_server::run::Client| {
        c.call("GET", "/v1/templates/default", b"").is_ok_and(|r| String::from_utf8_lossy(&r.1).contains("\"ready\""))
    };
    let mut c = loop {
        if let Ok(mut c) = snowglob_base_server::run::Client::new(&format!("127.0.0.1:{port}"), &key) {
            if ready(&mut c) {
                break c;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(s.try_wait().unwrap().is_none());
    };
    assert_eq!(c.call("POST", "/v1/sessions", br#"{"session_id":"a"}"#).unwrap().0 / 100, 2);
    let r = c.call("POST", "/v1/sessions/a/exec", br#"{"command":"busybox | head -1"}"#).unwrap();
    assert!(String::from_utf8_lossy(&r.1).contains("BusyBox v1.37"), "{}", String::from_utf8_lossy(&r.1));
    // Deleted: its file goes, with 32 GiB it would matter, but not before the last machine that needs it.
    let files =
        || std::fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().as_encoded_bytes().starts_with(b"t-")).count();
    let mut ask = |m: &str, p: &str, b: &[u8]| c.call(m, p, b).unwrap();
    assert_eq!(ask("POST", "/v1/templates", br#"{"name":"b","image":"local:unpacked"}"#).0, 202);
    while !String::from_utf8_lossy(&ask("GET", "/v1/templates/b", b"").1).contains("\"ready\"") {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(ask("POST", "/v1/sessions", br#"{"session_id":"b","template":"b"}"#).0 / 100, 2);
    let soon = |n: usize| {
        (0..100).any(|_| {
            files() == n || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                false
            }
        })
    };
    assert_eq!((files(), ask("DELETE", "/v1/templates/b", b"").0), (2, 200));
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert_eq!(files(), 2);
    assert_eq!(ask("POST", "/v1/sessions/b/exec", br#"{"command":"busybox"}"#).0, 200);
    assert_eq!(ask("DELETE", "/v1/sessions/b", b"").0, 200);
    assert!(soon(1), "the file of a deleted template stays");
    s.kill().unwrap();
    s.wait().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
