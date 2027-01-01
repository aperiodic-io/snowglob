//! What somebody sees who starts `snowglob` for the first time and gets something wrong. A message that doesn't say what to do
//! next is where a newcomer stops, so what these tests ask for is the next step.
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const SNOWGLOB: &str = env!("CARGO_BIN_EXE_snowglob");

fn place(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("snowglob-first-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn exec(args: &[&str], key: Option<&str>) -> String {
    let mut c = Command::new(SNOWGLOB);
    c.arg("exec").args(args).env_remove("SNOWGLOB_API_KEY").env("SNOWGLOB_URL", "http://127.0.0.1:1");
    let o = c.envs(key.map(|k| ("SNOWGLOB_API_KEY", k))).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    String::from_utf8(o.stderr).unwrap()
}
/// A server whose default image cannot be had, and the lines it prints.
struct Server(Child, Receiver<String>, String);
impl Server {
    fn start(dir: &Path, listen: &str) -> Server {
        let mut c = Command::new(SNOWGLOB);
        c.args(["serve", "--image", "127.0.0.1:1/x:1", "--listen", listen, "--data"]).arg(dir);
        Server::of(c.env_remove("SNOWGLOB_ENGINE").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap())
    }
    fn of(mut c: Child) -> Server {
        let (tx, rx) = channel();
        fn read(from: impl std::io::Read + Send + 'static, tx: std::sync::mpsc::Sender<String>) {
            std::thread::spawn(move || BufReader::new(from).lines().map_while(Result::ok).for_each(|l| _ = tx.send(l)));
        }
        read(c.stdout.take().unwrap(), tx.clone());
        read(c.stderr.take().unwrap(), tx);
        Server(c, rx, String::new())
    }
    /// The first line with all of `words`, among those that came already too.
    fn says(&mut self, words: &[&str], within: u64) -> String {
        let fits = |l: &str| words.iter().all(|w| l.contains(w));
        if let Some(l) = self.2.lines().find(|l| fits(l)) {
            return l.into();
        }
        let end = Instant::now() + Duration::from_secs(within);
        while let Ok(l) = self.1.recv_timeout(end.saturating_duration_since(Instant::now())) {
            self.2 += &format!("{l}\n");
            if fits(&l) {
                return l;
            }
        }
        panic!("no line with {words:?} in\n{}", self.2)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Whoever asks a command how it works is told, and nothing is started or changed.
#[test]
fn every_command_answers_help() {
    let d = place("help");
    for args in [
        &["serve", "--help"][..],
        &["image", "load", "--help"],
        &["image", "-h"],
        &["keys", "add", "--help"],
        &["registry", "--help"],
        &["help", "image"],
    ] {
        let mut c = Command::new("timeout");
        let o = c.arg("5").arg(SNOWGLOB).args(args).env("HOME", &d).env_remove("XDG_DATA_HOME").output().unwrap();
        let said = String::from_utf8_lossy(&o.stdout);
        assert!(o.status.success() && said.contains("snowglob image load FILE"), "{args:?}: {o:?}");
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "a key called --help, or a data directory");
    // What is run is not ours: `ls -h` is asked, not we.
    let o = Command::new(SNOWGLOB).args(["exec", "ls", "--help"]).env_remove("SNOWGLOB_API_KEY").output().unwrap();
    assert!(!String::from_utf8_lossy(&o.stdout).contains("snowglob image load FILE"), "{o:?}");
    std::fs::remove_dir_all(d).unwrap();
}
/// A mistyped option is named, not taken for a missing command; and the help names every operation of `keys` (#209).
#[test]
fn a_mistyped_option_is_named() {
    for (args, word) in [(&["exec", "--sessoin", "x", "true"][..], "--sessoin"), (&["exec", "--timeout=abc", "true"], "--timeout=abc")] {
        let o = Command::new(SNOWGLOB).args(args).env_remove("SNOWGLOB_API_KEY").output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.code() == Some(2) && said.contains(&format!("unexpected argument {word}")), "{args:?}: {o:?}");
    }
    let o = Command::new(SNOWGLOB).arg("exec").env_remove("SNOWGLOB_API_KEY").output().unwrap();
    assert!(o.status.code() == Some(2) && String::from_utf8_lossy(&o.stderr).contains("missing command"), "{o:?}");
    let o = Command::new("timeout").arg("5").arg(SNOWGLOB).arg("--help").output().unwrap();
    assert!(String::from_utf8_lossy(&o.stdout).contains("keys (add LABEL | manager LABEL | admin LABEL | list | revoke ID)"), "{o:?}");
}
/// `snowglob serve > log` is told once that its log is reopened append-only, not by each process of the server (#209).
#[test]
fn the_start_tells_once_what_became_of_the_log() {
    let said = log_of_a_start("log", &[]);
    assert_eq!(said.matches("before locking").count(), 1, "{said}");
    assert!(said.contains("reopened append-only [1, 2]"), "{said}");
}
/// With `--multi` the front and the tenant's server are two programs with a log: each says it once, not their starters too.
#[test]
fn a_front_and_its_server_tell_it_once_each() {
    let said = log_of_a_start("log-multi", &["--multi"]);
    assert_eq!(said.matches("before locking").count(), 2, "{said}");
}
/// What `snowglob serve > log` has written until its template has failed.
fn log_of_a_start(name: &str, more: &[&str]) -> String {
    let dir = place(name);
    let log = dir.join("log");
    let to = || std::fs::File::options().create(true).append(true).open(&log).unwrap();
    let mut c = Command::new(SNOWGLOB);
    c.args(["serve", "--image", "127.0.0.1:1/x:1", "--listen", "127.0.0.1:0"]).args(more).arg("--data").arg(dir.join("data"));
    let c = c.env_remove("SNOWGLOB_ENGINE").stdout(to()).stderr(to()).spawn().unwrap();
    let server = Server(c, channel().1, String::new());
    // The server starts after its image helpers, and says this last: by then both have locked themselves.
    let t0 = Instant::now();
    let said = loop {
        let said = std::fs::read_to_string(&log).unwrap();
        if said.contains("template default failed") {
            break said;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{said}");
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(server);
    // Workers of a front end after it, and may still write there.
    let _ = std::fs::remove_dir_all(dir);
    said
}
#[test]
fn a_client_without_a_key_or_with_a_bad_name() {
    let o = exec(&["true"], None);
    assert!(o.contains("SNOWGLOB_API_KEY") && o.contains("snowglob keys add"), "{o}");
    let o = exec(&["-s", "a b", "true"], Some("k"));
    assert!(o.contains("session") && o.contains("\"a b\""), "{o}");
    let o = exec(&["true"], Some("k"));
    assert!(o.contains("127.0.0.1:1") && o.contains("snowglob serve"), "{o}");
}

#[test]
fn the_start_says_what_runs_and_how_the_template_ended() {
    let dir = place("start");
    // A file of that name left there, readable by all (a copy, a restore): the keys must not go into it.
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(dir.join("initial-keys"), "old\n").unwrap();
    std::fs::set_permissions(dir.join("initial-keys"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut s = Server::start(&dir, "127.0.0.1:0");
    let arch = if cfg!(feature = "native") { ["native", "amd64"] } else { ["engine", "riscv64"] };
    s.says(&arch, 10);
    // It goes on, since other templates may work. But whoever waits for this one has to hear of it.
    let l = s.says(&["template default", "failed"], 10);
    assert!(l.contains("127.0.0.1:1"), "{l}");
    // stdout is a pipe here: no key in it, but a file of mode 0600 in the data directory, and its path said.
    s.says(&["initial-keys"], 10);
    // Everything up to the end of the start, stdout and stderr both: the keys would be before this line.
    s.says(&["open files"], 10);
    assert!(s.0.try_wait().unwrap().is_none());
    let keys_file = dir.join("initial-keys");
    let meta = std::fs::metadata(&keys_file).expect("no keys file in the data directory");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600, "the keys file is not mode 0600");
    let keys = first_keys(&std::fs::read_to_string(&keys_file).unwrap());
    assert!(keys.iter().all(|k| !s.2.contains(k.as_str())), "a key in the piped output: {}", s.2);
    // It is the operator's own and does all that a newcomer does: templates too.
    let o = Command::new(SNOWGLOB).args(["keys", "list", "--data"]).arg(&dir).output().unwrap();
    let list = String::from_utf8(o.stdout).unwrap();
    assert!(list.lines().any(|l| l.ends_with("first run") && l.contains(" manager ")), "{list}");
    // The key was shown once. Next time the way to another one is, and no key.
    drop(s);
    let mut again = Server::start(&dir, "127.0.0.1:0");
    again.says(&["snowglob keys add"], 10);
    again.says(&["open files"], 10);
    assert!(keys.iter().all(|k| !again.2.contains(k.as_str())), "a key in the output of a restart: {}", again.2);
    drop(again);
    std::fs::remove_dir_all(dir).unwrap();
}

/// What lies beside the keys file under its temporary name is not used: a file left there at 0644 would keep its mode through
/// the rename, and a link would be written through.
#[test]
fn a_file_left_under_the_temporary_name_is_not_used() {
    use std::os::unix::fs::PermissionsExt;
    for how in ["file", "link"] {
        let dir = place(&format!("tmp-{how}"));
        let (tmp, victim) = (dir.join("initial-keys.tmp"), dir.join("victim"));
        std::fs::write(&victim, "victim\n").unwrap();
        std::fs::set_permissions(&victim, std::fs::Permissions::from_mode(0o644)).unwrap();
        if how == "file" {
            std::fs::copy(&victim, &tmp).unwrap();
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
        } else {
            std::os::unix::fs::symlink(&victim, &tmp).unwrap();
        }
        let mut s = Server::start(&dir, "127.0.0.1:0");
        s.says(&["open files"], 10);
        let keys_file = dir.join("initial-keys");
        let meta = std::fs::symlink_metadata(&keys_file).unwrap_or_else(|e| panic!("{how}: no keys file ({e}): {}", s.2));
        assert!(meta.file_type().is_file(), "{how}: the keys file is not a plain file");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600, "{how}: the keys file is not mode 0600");
        first_keys(&std::fs::read_to_string(&keys_file).unwrap());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "victim\n", "{how}: written through the link");
        drop(s);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// The admin token and the API key in what the first start wrote, both there: a search for them can find them.
fn first_keys(held: &str) -> Vec<String> {
    let find = |p: &str| held.lines().find_map(|l| l.strip_prefix(p)).unwrap_or_else(|| panic!("no {p:?} in {held}")).trim().to_string();
    let keys = vec![find("admin token (console sign-in): "), find("API key: ")];
    assert!(keys.iter().all(|k| k.starts_with("sg_")), "{keys:?}");
    keys
}

/// The control of the test above: with the check taken away (PK_KEYSINPIPE=1), the same search finds the keys in the pipe.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn the_control_finds_the_keys_in_a_pipe() {
    let dir = place("control");
    let mut c = Command::new(SNOWGLOB);
    c.args(["serve", "--image", "127.0.0.1:1/x:1", "--listen", "127.0.0.1:0", "--data"]).arg(&dir);
    let c = c.env_remove("SNOWGLOB_ENGINE").env("PK_KEYSINPIPE", "1").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut s = Server::of(c);
    s.says(&["open files"], 10);
    assert!(!dir.join("initial-keys").exists(), "a keys file, though the keys were shown");
    let said = s.2.clone();
    let keys = first_keys(&said);
    assert!(keys.iter().all(|k| said.contains(k.as_str())), "{said}");
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A start on a terminal still shows the key: the control that the search above can find one.
#[test]
fn a_start_on_a_terminal_still_shows_the_key() {
    if Command::new("script").arg("--version").output().is_err() {
        eprintln!("NOT RUN: first.rs: a_start_on_a_terminal_still_shows_the_key: no `script` for a pty");
        return;
    }
    let dir = place("tty");
    let o = Command::new("script")
        .args([
            "-qc",
            &format!("timeout 10 {} serve --image 127.0.0.1:1/x:1 --listen 127.0.0.1:0 --data {}", SNOWGLOB, dir.display()),
            "/dev/null",
        ])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert!(said.contains("API key: sg_") || said.contains("admin token (console sign-in): sg_admin_"), "no key on a terminal: {said}");
    assert!(!dir.join("initial-keys").exists(), "a keys file, though the keys were shown");
    std::fs::remove_dir_all(dir).unwrap();
}

/// release.sh holds this line against the sources it built from, and an operator reads it before moving machines over.
#[test]
fn version_names_the_guest_version() {
    let o = Command::new(SNOWGLOB).arg("version").output().unwrap();
    let out = String::from_utf8(o.stdout).unwrap();
    let want = format!("guest snowglob-{}/{}", env!("CARGO_PKG_VERSION"), snowglob_crystal::GUEST_VERSION);
    assert!(out.lines().any(|l| l == want), "no line {want:?} in {out:?}");
}

/// `snowglob inspect | head` is what people type.
#[test]
fn a_reader_that_leaves_early_is_no_crash() {
    for args in [&["version"][..], &["help"], &["check"]] {
        let mut c = Command::new(SNOWGLOB).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        drop(c.stdout.take());
        let o = c.wait_with_output().unwrap();
        assert!(!String::from_utf8_lossy(&o.stderr).contains("panicked"), "{args:?}: {o:?}");
    }
}

/// The instructions make a key and use it in the next line, and so do scripts.
#[test]
fn a_new_key_counts_at_once() {
    let dir = place("key");
    let mut s = Server::start(&dir, "127.0.0.1:0");
    let addr = s.says(&["listening on http://"], 10).split("listening on ").nth(1).unwrap().to_string();
    for i in 0..3 {
        let o = Command::new(SNOWGLOB).args(["keys", "add", &format!("k{i}"), "--data"]).arg(&dir).output().unwrap();
        let key = String::from_utf8(o.stdout).unwrap().lines().next().unwrap().to_string();
        let o = Command::new(SNOWGLOB).args(["exec", "true"]).env("SNOWGLOB_URL", &addr).env("SNOWGLOB_API_KEY", &key).output().unwrap();
        // This server has no template, which only a client with a valid key gets to hear.
        let o = String::from_utf8(o.stderr).unwrap();
        assert!(o.contains("template") && !o.contains("invalid API key"), "{i}: {o}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_port_or_a_directory_that_is_taken() {
    let (dir, other) = (place("taken"), place("other"));
    let mut s = Server::start(&dir, "127.0.0.1:0");
    let l = s.says(&["listening on http://"], 10);
    let addr = l.split("http://").nth(1).unwrap().to_string();
    Server::start(&other, &addr).says(&[&addr, "--listen"], 10);
    // It waits for a predecessor that may still be saving, but not in silence.
    let t = Instant::now();
    Server::start(&dir, "127.0.0.1:0").says(&[dir.to_str().unwrap(), "in use", "waiting"], 10);
    assert!(t.elapsed() < Duration::from_secs(5));
    [dir, other].iter().for_each(|d| std::fs::remove_dir_all(d).unwrap());
}

/// After the rename the default data directory is `snowglob`; one who upgrades and starts without `--data` must hear where
/// their sessions are, not get an empty server.
fn without_data(home: &Path, args: &[&str]) -> (bool, String) {
    let mut c = Command::new(SNOWGLOB)
        .args(args)
        .env_remove("XDG_DATA_HOME")
        .env("HOME", home)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    // A server that doesn't refuse runs on: stopped after a while, it counts as started.
    while c.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            c.kill().unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let o = c.wait_with_output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stderr).into_owned())
}
#[test]
fn the_old_default_data_directory_is_named() {
    let home = place("old-data");
    let old = home.join(".local/share/mote");
    std::fs::create_dir_all(&old).unwrap();
    for args in [&["inspect"][..], &["serve", "--listen", "127.0.0.1:0"]] {
        let (ok, err) = without_data(&home, args);
        assert!(!ok, "{args:?} started with only the old directory: {err}");
        assert!(
            err.contains(&old.display().to_string()) && err.contains("--data"),
            "{args:?} doesn't name the old directory and --data: {err}"
        );
    }
    // Control: given --data, or once the new directory exists, the old one is no reason to stop.
    let given = home.join("given");
    for args in [&["inspect", "--data", given.to_str().unwrap()][..], &["run", "--data", given.to_str().unwrap(), "alpine:3"]] {
        let (_, err) = without_data(&home, args);
        assert!(!err.contains(".local/share/mote"), "{args:?}: {err}");
    }
    // `run` without --data keeps nothing, so it needs no data directory and is not refused; it says what it doesn't read.
    let (_, err) = without_data(&home, &["run", "alpine:3"]);
    assert!(!err.contains("give it with --data"), "run without --data was refused: {err}");
    std::fs::create_dir_all(home.join(".local/share/snowglob")).unwrap();
    let (_, err) = without_data(&home, &["inspect"]);
    assert!(!err.contains(".local/share/mote"), "with the new directory: {err}");
    let _ = std::fs::remove_dir_all(&home);
}
/// A size too large for its unit is refused at the start, with the flag's name, not taken as whatever the shift left of it:
/// `--memory-mib` of 2^54 was a machine of 0 KiB.
#[test]
fn a_size_too_large_for_its_unit_is_refused() {
    let d = place("too-large");
    let huge = u64::MAX.to_string();
    for flag in [
        "--memory-mib",
        "--tenant-mib",
        "--pause-mib",
        "--job-mib",
        "--disk-mib",
        "--key-stored-mib",
        "--key-memory-mib",
        "--memory-reserve-mib",
        "--session-stored-mib",
        "--image-mib",
        "--store-mib",
        "--output-kib",
    ] {
        let mut c = Command::new("timeout");
        c.arg("10").arg(SNOWGLOB).args(["serve", "--image", "127.0.0.1:1/x:1", "--listen", "127.0.0.1:0", "--data"]).arg(&d);
        let o = c.args([flag, &huge]).env_remove("SNOWGLOB_ENGINE").output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.code() == Some(2) && said.contains(flag) && said.contains("at most"), "{flag}: {o:?}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn serve_refuses_numbers_outside_their_ranges() {
    let d = place("numeric-ranges");
    for (flag, value) in [
        ("--slots", "0"),
        ("--slots", "1025"),
        ("--memory-mib", "0"),
        ("--memory-mib", "1048577"),
        ("--tenant-mib", "0"),
        ("--tenant-mib", "1048577"),
        ("--pause-mib", "-1"),
        ("--pause-mib", "1048577"),
        ("--job-mib", "-1"),
        ("--job-mib", "1048577"),
        ("--image-mib", "0"),
        ("--image-mib", "1048577"),
        ("--image-in-memory-mib", "-1"),
        ("--image-in-memory-mib", "1025"),
        ("--disk-mib", "-1"),
        ("--disk-mib", "1048577"),
        ("--max-processes", "0"),
        ("--max-processes", "16385"),
        ("--output-kib", "0"),
        ("--output-kib", "1048577"),
        ("--key-memory-mib", "-1"),
        ("--key-memory-mib", "1048577"),
        ("--memory-reserve-mib", "-1"),
        ("--memory-reserve-mib", "1048577"),
        ("--session-stored-mib", "-1"),
        ("--session-stored-mib", "1048577"),
        ("--key-stored-mib", "-1"),
        ("--key-stored-mib", "1048577"),
        ("--cpu-seconds", "-1"),
        ("--cpu-seconds", "4294967296"),
        ("--idle-timeout", "-1"),
        ("--idle-timeout", "31536001"),
        ("--max-lifetime", "-1"),
        ("--max-lifetime", "4294967296"),
        ("--cpus", "0"),
        ("--cpus", "9"),
        ("--store-mib", "0"),
        ("--store-mib", "1048577"),
        ("--rps", "-1"),
        ("--rps", "0"),
        ("--rps", "1000000.1"),
        ("--rps", "NaN"),
        ("--rps", "inf"),
        ("--in-flight", "0"),
        ("--in-flight", "100001"),
        ("--network-user", "0"),
        ("--network-user", "4294967295"),
        ("--network-user", "1:0"),
        ("--network-user", "1:4294967295"),
    ] {
        let mut c = Command::new("timeout");
        c.arg("2").arg(SNOWGLOB).args(["serve", "--image", "127.0.0.1:1/x:1", "--listen", "127.0.0.1:0", "--data"]).arg(&d);
        let o = c.args([flag, value]).env_remove("SNOWGLOB_ENGINE").output().unwrap();
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(
            o.status.code() == Some(2) && said.contains(flag) && said.contains("at least") && said.contains("at most"),
            "{flag} {value}: status {:?}, stderr {said}",
            o.status.code()
        );
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "a refused start changed the data directory");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn serve_accepts_zero_where_it_disables_a_limit() {
    let d = place("numeric-zero");
    let mut c = Command::new("timeout");
    c.arg("2").arg(SNOWGLOB).args(["serve", "--image", "127.0.0.1:1/x:1", "--listen", "127.0.0.1:0", "--data"]).arg(&d);
    let o = c
        .args([
            "--pause-mib",
            "0",
            "--job-mib",
            "0",
            "--image-in-memory-mib",
            "0",
            "--disk-mib",
            "0",
            "--key-memory-mib",
            "0",
            "--memory-reserve-mib",
            "0",
            "--session-stored-mib",
            "0",
            "--key-stored-mib",
            "0",
            "--cpu-seconds",
            "0",
            "--idle-timeout",
            "0",
            "--max-lifetime",
            "0",
        ])
        .env_remove("SNOWGLOB_ENGINE")
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.code() == Some(124) && said.contains("listening on http://"), "status {:?}, output {said}", o.status.code());
    let _ = std::fs::remove_dir_all(&d);
}
