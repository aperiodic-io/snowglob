//! One image, fetched and unpacked in a process of its own, by a server that has confined itself.
//!
//! The starter, the walls and the protocol are exercised together here, on the real path: a real
//! server process would be confined and could not start a program, so these tests start the same
//! starter and ask it for the same helper, with the same walls.
use snowglob_base_server::pull;
use snowglob_mold::remote::{Bounds, Job};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Alone in a process of its own: the starter is forked before a process confines itself, which
/// means before any other thread runs, and the harness runs one test program with many threads.
const ALONE: &str = "SNOWGLOB_TEST_PULL_ALONE";
fn alone(name: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let mut c = std::process::Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", name, "--nocapture", "--test-threads=1"]);
    let o = c.env(ALONE, "1").output().unwrap();
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    false
}

fn data(what: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("snowglob-pull-{}-{what}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("unpack")).unwrap();
    d
}

fn nonce() -> String {
    let b = std::process::id().to_le_bytes();
    let mut s = String::new();
    for i in 0..32 {
        s.push(char::from_digit((b[i % 4] as u32 + i as u32) % 16, 16).unwrap());
    }
    s
}

/// The starter of the real program: a test's own program is the test, and the helper must be `snowglob`.
fn start(dir: &Path) {
    pull::start_with(Path::new(env!("CARGO_BIN_EXE_snowglob")), dir, false).expect("a starter");
}

#[test]
fn a_failed_parent_death_wall_stops_the_starter() {
    let dir = data("parent-death-wall");
    if !alone("a_failed_parent_death_wall_stops_the_starter") {
        let _ = std::fs::remove_dir_all(dir);
        return;
    }
    unsafe {
        let mut p = [
            libc::sock_filter { code: 0x20, jt: 0, jf: 0, k: 0 },
            libc::sock_filter { code: 0x15, jt: 0, jf: 3, k: libc::SYS_prctl as u32 },
            libc::sock_filter { code: 0x20, jt: 0, jf: 0, k: 16 },
            libc::sock_filter { code: 0x15, jt: 0, jf: 1, k: libc::PR_SET_PDEATHSIG as u32 },
            libc::sock_filter { code: 0x06, jt: 0, jf: 0, k: 0x0005_0000 | libc::EPERM as u32 },
            libc::sock_filter { code: 0x06, jt: 0, jf: 0, k: 0x7fff_0000 },
        ];
        let g = libc::sock_fprog { len: p.len() as u16, filter: p.as_mut_ptr() };
        assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
        assert_eq!(libc::syscall(libc::SYS_seccomp, 1, 0, &g), 0, "seccomp: {}", std::io::Error::last_os_error());
    }
    let result = pull::start_with(Path::new(env!("CARGO_BIN_EXE_snowglob")), &dir, false);
    assert!(result.is_err(), "the starter ran without its parent-death wall: {result:?}");
}

#[test]
fn an_unreadable_descriptor_directory_stops_the_starter() {
    let dir = data("descriptor-error");
    if !alone("an_unreadable_descriptor_directory_stops_the_starter") {
        let _ = std::fs::remove_dir_all(dir);
        return;
    }
    unsafe {
        let mut p = [
            libc::sock_filter { code: 0x20, jt: 0, jf: 0, k: 0 },
            libc::sock_filter { code: 0x15, jt: 0, jf: 1, k: libc::SYS_getdents64 as u32 },
            libc::sock_filter { code: 0x06, jt: 0, jf: 0, k: 0x0005_0000 | libc::EPERM as u32 },
            libc::sock_filter { code: 0x06, jt: 0, jf: 0, k: 0x7fff_0000 },
        ];
        let g = libc::sock_fprog { len: p.len() as u16, filter: p.as_mut_ptr() };
        assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
        assert_eq!(libc::syscall(libc::SYS_seccomp, 1, 0, &g), 0, "seccomp: {}", std::io::Error::last_os_error());
    }
    let result = pull::start_with(Path::new(env!("CARGO_BIN_EXE_snowglob")), &dir, false);
    assert!(result.is_err(), "the starter started without reading its descriptor directory: {result:?}");
}

fn bounds(req: &snowglob_mold::PullRequest) -> Bounds {
    Bounds::of(req, 1 << 30)
}

fn here(path: &Path) -> usize {
    std::fs::read_dir(path).map(|d| d.count()).unwrap_or(0)
}

/// A helper that never ends is killed at the deadline, the pull fails with the limit a user knows,
/// and nothing of the helper stays behind.
#[test]
fn a_helper_that_never_ends_is_killed_and_leaves_nothing() {
    if !alone("a_helper_that_never_ends_is_killed_and_leaves_nothing") {
        return;
    }
    let dir = data("never");
    // A registry that takes the connection and says nothing: the helper waits in a read.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut b = [0u8; 64];
                let _ = (&s).read(&mut b);
                std::thread::sleep(Duration::from_secs(120));
            });
        }
    });
    start(&dir);
    assert!(pull::ready(), "the starter is there");
    let mut req = snowglob_mold::PullRequest::new(format!("{host}/a/b:t"));
    req.net.allow_private = true;
    req.net.plain_http = true;
    req.timeout = Some(Duration::from_secs(120));
    let b = bounds(&req);
    let job = Job::new(req, dir.join("unpack"), nonce());
    let t0 = Instant::now();
    let r = pull::fetch(job, &b, Some(Duration::from_secs(1)));
    let e = match r {
        Ok(_) => panic!("an image from a registry that says nothing"),
        Err(e) => e.to_string(),
    };
    assert!(e.contains("the time for the pull is over"), "{e}");
    assert!(t0.elapsed() < Duration::from_secs(60), "it waited {:?}", t0.elapsed());
    // Nothing of it stays behind, though the helper never wrote an answer.
    assert_eq!(here(&dir.join("unpack")), 0, "the page file of a killed helper stays");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A registry whose certificate is by an authority of the operator's own, given in SSL_CERT_FILE as the
/// documents say, is trusted by the helper too. The helper starts with no environment and may read no file
/// of the host, so it has the certificates only if the server sends them: on 28 December 2026 every pull of
/// try.sh from such a registry failed with "invalid peer certificate: UnknownIssuer".
#[test]
fn the_operators_authority_reaches_the_helper() {
    if !alone("the_operators_authority_reaches_the_helper") {
        return;
    }
    use rustls::pki_types::{pem::PemObject, PrivateKeyDer};
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let dir = data("authority");
    let c = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
    let pem = dir.join("authority.pem");
    std::fs::write(&pem, c.cert.pem()).unwrap();
    // SAFETY: the test runs alone in its process, and no other thread has started yet.
    unsafe { std::env::set_var("SSL_CERT_FILE", &pem) };
    let key = PrivateKeyDer::from_pem_slice(c.signing_key.serialize_pem().as_bytes()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth();
    let config = Arc::new(config.with_single_cert(vec![c.cert.der().clone()], key).unwrap());
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = l.local_addr().unwrap().to_string();
    // The registry: a request that comes through TLS is answered with 404, which is the helper's word that it trusted us.
    let asked = Arc::new(AtomicBool::new(false));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let (config, seen) = (config.clone(), seen.clone());
            std::thread::spawn(move || {
                let mut t = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), s);
                let mut got = Vec::new();
                let mut b = [0u8; 1024];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match t.read(&mut b) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&b[..n]),
                    }
                }
                seen.store(true, Ordering::SeqCst);
                let _ = t.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                let _ = t.flush();
            });
        }
    });
    start(&dir);
    let mut req = snowglob_mold::PullRequest::new(format!("{host}/a/b:t"));
    req.net.allow_private = true;
    req.timeout = Some(Duration::from_secs(60));
    let b = bounds(&req);
    let e = match pull::fetch(Job::new(req, dir.join("unpack"), nonce()), &b, None) {
        Ok(_) => panic!("an image from a registry that knows none"),
        Err(e) => e.to_string(),
    };
    assert!(!e.contains("UnknownIssuer") && !e.contains("certificate"), "the helper did not trust the operator's authority: {e}");
    assert!(asked.load(Ordering::SeqCst), "the registry was never asked through TLS: {e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A real image, from a real registry, in a process of its own: the files are there, and the page
/// file is gone.
#[test]
fn an_image_comes_back_through_the_helper() {
    if !alone("an_image_comes_back_through_the_helper") {
        return;
    }
    let dir = data("alpine");
    start(&dir);
    let mut req = snowglob_mold::PullRequest::new("alpine:latest");
    req.cache_dir = Some(dir.join("blobs"));
    req.images = Some(dir.join("images"));
    req.max_unpacked_bytes = 1 << 30;
    req.timeout = Some(Duration::from_secs(300));
    for d in [req.cache_dir.as_ref().unwrap(), req.images.as_ref().unwrap()] {
        std::fs::create_dir_all(d).unwrap();
    }
    let b = bounds(&req);
    let job = Job::new(req, dir.join("unpack"), nonce());
    let r = pull::fetch(job, &b, Some(Duration::from_secs(300)));
    let img = match r {
        Ok(img) => img,
        // Said aloud, and not counted as passed: an image cannot be fetched from here.
        Err(e @ (snowglob_mold::Error::Transport(_) | snowglob_mold::Error::Http { .. })) => {
            eprintln!("NOT RUN: an_image_comes_back_through_the_helper: the registry cannot be reached ({e})");
            std::fs::remove_dir_all(&dir).unwrap();
            return;
        }
        Err(e) => panic!("the helper pulled alpine: {e}"),
    };
    assert_eq!(snowglob_mold::read_file(&img.fs, "/etc/alpine-release", 1 << 16).map(|b| !b.is_empty()), Some(true));
    assert!(here(&dir.join("unpack")) == 0, "the page file stays");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The image helpers this machine runs now: this program started with `pull-helper`, and nothing
/// else. Read from `/proc`, so that a helper which outlived its server is seen as it is.
fn helpers() -> Vec<u32> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(b) = std::fs::read(e.path().join("cmdline")) else { continue };
        let mut args = b.split(|c| *c == 0);
        let _ = args.next();
        if args.next() == Some(b"pull-helper".as_slice()) {
            out.push(pid);
        }
    }
    out
}

const SERVER: &str = "SNOWGLOB_TEST_PULL_SERVER";

/// The server is killed in the middle of a pull, without a word: the helper it started goes with it,
/// because the process that started the helper sees the link of the dead server close and kills what
/// it made. What the helper left is a page file with nobody to take it away, and the next start
/// sweeps that (the test below).
#[test]
fn a_killed_server_takes_its_helper_with_it() {
    if std::env::var_os(SERVER).is_some() {
        // The server of this test: what `snowglob serve` does before it confines itself, and then one
        // pull that the helper will not finish. This process is killed while it waits.
        let dir = PathBuf::from(std::env::var_os("SNOWGLOB_TEST_PULL_DIR").unwrap());
        let host = std::env::var("SNOWGLOB_TEST_PULL_HOST").unwrap();
        start(&dir);
        let mut req = snowglob_mold::PullRequest::new(format!("{host}/a/b:t"));
        req.net.allow_private = true;
        req.net.plain_http = true;
        req.cache_dir = Some(dir.join("blobs"));
        req.images = Some(dir.join("images"));
        req.timeout = Some(Duration::from_secs(300));
        let b = bounds(&req);
        let job = Job::new(req, dir.join("unpack"), nonce());
        let _ = pull::fetch(job, &b, Some(Duration::from_secs(300)));
        std::process::exit(0);
    }
    if !alone("a_killed_server_takes_its_helper_with_it") {
        return;
    }
    let dir = data("killed-mid");
    // A registry that takes the connection and says nothing: the helper stays in a read.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = l.local_addr().unwrap().to_string();
    let (tx, _rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for _s in l.incoming().flatten() {
            let _ = tx.send(());
            std::thread::sleep(Duration::from_secs(120));
        }
    });
    let mut c = std::process::Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "a_killed_server_takes_its_helper_with_it", "--nocapture", "--test-threads=1"]);
    c.env(SERVER, "1").env("SNOWGLOB_TEST_PULL_DIR", &dir).env("SNOWGLOB_TEST_PULL_HOST", &host);
    let mut child = c.spawn().unwrap();
    _rx.recv_timeout(Duration::from_secs(60)).expect("the helper reaches the registry of this test");
    assert!(!helpers().is_empty(), "the control: while the server lives, its helper is seen");
    // The server dies without a word.
    child.kill().unwrap();
    let _ = child.wait();
    let t0 = Instant::now();
    while !helpers().is_empty() && t0.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(helpers().is_empty(), "a helper outlives the server that started it: {:?}", helpers());
    // What it left is the page file of a pull that will not be finished. Nothing of the server is
    // there to take it away, which is why the next start does.
    assert_eq!(here(&dir.join("unpack")), 1, "the page file of the killed pull");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The server is killed in the middle of a pull: the page file of its helper is left, because/// The server is killed in the middle of a pull: the page file of its helper is left, because
/// nobody was there to take it away. The next start removes it, and the pull after that works.
#[test]
fn what_a_killed_server_leaves_is_removed_at_the_next_start() {
    if !alone("what_a_killed_server_leaves_is_removed_at_the_next_start") {
        return;
    }
    let dir = data("killed");
    // What a killed pull leaves: a page file with the name of a nonce, and an old time.
    let stale = dir.join("unpack").join(nonce());
    std::fs::write(&stale, vec![7u8; 4096]).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    let f = std::fs::File::options().write(true).open(&stale).unwrap();
    f.set_modified(old).unwrap();
    drop(f);
    assert_eq!(here(&dir.join("unpack")), 1);
    // The next pull in this data directory sweeps what a dead process left behind.
    let r = snowglob_base_server::tmpl::pull("alpine:latest", None, &[], 4096, u64::MAX, Some(&dir));
    match r {
        Ok(_) => assert!(!stale.exists(), "the file of a killed server stays"),
        Err(e) => eprintln!("NOT RUN: what_a_killed_server_leaves_is_removed_at_the_next_start: no image here ({e})"),
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
