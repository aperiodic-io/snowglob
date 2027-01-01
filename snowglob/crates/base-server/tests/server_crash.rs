//! End-to-end tests against a real server process running the scripted guest, on one subject:
//! what a crash of a guest, of the server or of the host takes, and what it leaves.
//! What all of them share is in serving/mod.rs. Until December 2026 they were one file, tests/server.rs.
#[allow(dead_code, unused_imports)]
mod serving;
use serving::*;
mod log;

/// Kill the server at random moments while clients write; everything acknowledged must be there
/// afterwards, in order, with at most the one write in flight on top.
fn crash_loop(name: &str, mode: &'static str, rounds: u32) {
    crash_loop_looking(name, mode, rounds, &[], |_, _| ());
}
/// The same, with these variables for each server, and `look` sees the data directory after each restart.
fn crash_loop_looking(name: &str, mode: &'static str, rounds: u32, env: &[(&str, &str)], mut look: impl FnMut(u32, &std::path::Path)) {
    let more = |c: &mut std::process::Command| {
        c.envs(env.iter().copied());
    };
    let mut s = Server::new_with(name, mode, more);
    const N: usize = 3;
    let acked: Vec<Arc<Mutex<u32>>> = (0..N).map(|_| Arc::default()).collect();
    let mut total = 0;
    for round in 0..rounds {
        let ts: Vec<_> = (0..N)
            .map(|i| {
                let (mut c, a) = (s.client(), acked[i].clone());
                std::thread::spawn(move || loop {
                    let n = *a.lock().unwrap() + 1;
                    // With pages kept, another file in turn as well: a page that one state leaves alone and the next one changes.
                    let more = if mode.starts_with("kept-") { format!("; append /work/g{} {n},", n % 2) } else { String::new() };
                    match exec(&mut c, &format!("s{i}"), &format!("append /work/f {n},{more}")) {
                        Ok(r) => {
                            assert_eq!(r.0, 0, "{r:?}");
                            *a.lock().unwrap() = n;
                        }
                        // The server died. The write may or may not have happened.
                        Err(_) => return,
                    }
                })
            })
            .collect();
        let mut r = [0u8; 1];
        std::fs::File::open("/dev/urandom").unwrap().read_exact(&mut r).unwrap();
        std::thread::sleep(Duration::from_millis(20 + r[0] as u64));
        s.crash();
        ts.into_iter().for_each(|t| t.join().unwrap());
        s.restart_with(more);
        let mut c = s.client();
        for (i, a) in acked.iter().enumerate() {
            let (_, got) = exec(&mut c, &format!("s{i}"), "cat /work/f").unwrap();
            let got: Vec<u32> = got.split_terminator(',').map(|n| n.parse().unwrap()).collect();
            let mut a = a.lock().unwrap();
            let want: Vec<u32> = (1..=got.len() as u32).collect();
            assert_eq!(got, want, "round {round} session {i}: out of order or repeated");
            assert!(
                got.len() as u32 >= *a && got.len() as u32 <= *a + 1,
                "round {round} session {i}: acknowledged {a}, found {}",
                got.len()
            );
            *a = got.len() as u32;
        }
        look(round, &s.dir);
        total = acked.iter().map(|a| *a.lock().unwrap()).sum();
    }
    // A loop that never wrote anything would prove nothing.
    assert!(total > rounds * 3, "only {total} writes in {rounds} rounds");
    eprintln!("{mode}: {rounds} kills, {total} acknowledged writes, none lost");
}
fn rounds() -> u32 {
    std::env::var("SNOWGLOB_CRASH_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(12)
}
#[test]
fn kill_9_loses_nothing_tree() {
    crash_loop("tree", "tree", rounds());
}
#[test]
fn kill_9_loses_nothing_delta() {
    crash_loop("delta", "delta", rounds());
}
/// The same with a machine that hands over only the pages that changed. Then a checkpoint that was frozen earlier has pages under numbers
/// that the log doesn't know, and is of use only with the log up to the newest state (b9cd85f): before, a kill just after it lost the session.
/// `--durability acked` lets what programs send go out before it is stored, but not the answers of the API.
#[test]
fn kill_9_loses_nothing_acked() {
    crash_loop("acked", "acked", rounds());
}
/// The bytes of the log in `dir`, and where its oldest segment begins.
fn wal_of(dir: &std::path::Path) -> (u64, u64) {
    let segs: Vec<(u64, u64)> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let at = u64::from_str_radix(e.file_name().to_str()?.strip_prefix("wal-")?, 16).ok()?;
            Some((at, e.metadata().map_or(0, |m| m.len())))
        })
        .collect();
    (segs.iter().map(|s| s.1).sum(), segs.iter().map(|s| s.0).min().unwrap_or(0))
}
/// A server that is killed again and again, each time within a second of its start, must still cut its log. Before, the log was cut
/// only after a second, and in a loop of 1000 kills it grew to 8.3 GB, which every start read into memory: each start took longer and
/// more memory than the one before.
#[test]
fn a_server_killed_again_and_again_cuts_its_log() {
    if let Err(e) = log_after_kills("acked-cut", &[]) {
        panic!("{e}");
    }
}
/// The control: with the first cut a second after the start, as before, the log grows.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn a_server_that_cuts_late_is_noticed() {
    let e = log_after_kills("acked-late", &[("PK_CUTLATE", "1")]).expect_err("the control found nothing");
    assert!(e.contains("the log grows from kill to kill"), "{e}");
}
/// 40 kills in acked mode, or SNOWGLOB_CRASH_ROUNDS if more. Each round adds some MiB to the log (6.5 on average in December 2026):
/// in the second half its oldest segment must have moved, and the log stays below 16 MiB. Before, it began at 0 for ever and was at
/// 254 MiB after the 40th start; with a cut at most every 20 ms in the first seconds, 1.2 to 5.6 MiB on average and 17 at most in
/// 200 kills; as now, 0.6 on average and 2.7 at most.
fn log_after_kills(name: &str, env: &[(&str, &str)]) -> Result<(), String> {
    let (mut logs, n) = (vec![], rounds().max(40) as usize);
    crash_loop_looking(name, "acked", n as u32, env, |_, dir| logs.push(wal_of(dir)));
    let kib: Vec<u64> = logs.iter().map(|l| l.0 >> 10).collect();
    eprintln!("{name}: log after each start, KiB: {kib:?}");
    if logs[n / 2..].iter().all(|l| l.1 == logs[n / 2 - 1].1) || logs.iter().any(|l| l.0 > 16 << 20) {
        return Err(format!("the log grows from kill to kill: {kib:?} KiB, the oldest at {:#x}", logs[n - 1].1));
    }
    Ok(())
}
#[test]
fn kill_9_loses_nothing_delta_pages_kept() {
    crash_loop("delta-kept", "kept-delta", rounds());
}

/// `append` syncs like a database does. What a client was shown after it, in a stream or by reading the file, was promised, also
/// while the command still runs; and without anybody looking it is safe about a second later.
fn synced_then_shown(name: &str, mode: &'static str) {
    for how in ["stream", "file", "nobody"] {
        let mut s = Server::new(&format!("{name}-{how}"), mode);
        let mut c = s.client();
        exec(&mut c, "a", "echo made").unwrap();
        for round in 1..=3 {
            // It goes on for long, so that no end of a command saves anything.
            let body = "{\"command\":\"append /work/f x; echo stored; sleep 600000\"}";
            let q = format!(
                "POST /v1/sessions/a/exec/stream HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
                s.key,
                body.len()
            );
            let mut sock = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            sock.write_all(q.as_bytes()).unwrap();
            match how {
                "stream" => {
                    let (mut seen, mut b) = (vec![], [0; 4096]);
                    while !seen.windows(6).any(|w| w == b"stored") {
                        let n = sock.read(&mut b).unwrap();
                        assert!(n > 0, "the stream ended: {}", String::from_utf8_lossy(&seen));
                        seen.extend_from_slice(&b[..n]);
                    }
                }
                "file" => {
                    let t = Instant::now();
                    while s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap().1.len() != round {
                        assert!(t.elapsed() < Duration::from_secs(20), "the file never had it");
                    }
                }
                _ => std::thread::sleep(Duration::from_millis(2500)),
            }
            s.crash();
            s.restart();
            let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap();
            assert_eq!(String::from_utf8_lossy(&b), "x".repeat(round), "{how}, crash {round}");
            // The old command still waits there.
            let _ = s.client().call("POST", "/v1/sessions/a/interrupt", b"");
        }
    }
}
/// A machine that waits for its turn to be stored (`may_store`) loses nothing that a client was told: that is stored before the
/// answer, in the request, and doesn't wait for a turn. SNOWGLOB_STORE_HELD=1 gives no turn at all, while a command nobody looks at
/// would be stored. The control, SNOWGLOB_STORE_HELD=all, lets the answers wait too: what was answered is lost.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn a_store_that_waits_for_its_turn_loses_nothing_answered() {
    for mode in ["delta", "tree", "acked"] {
        assert_eq!(answered_after_a_crash(mode, "1"), "1,2,3,4,5,", "{mode}: answered, and lost");
        assert_ne!(answered_after_a_crash(mode, "all"), "1,2,3,4,5,", "{mode}: the control lost nothing");
    }
}
fn answered_after_a_crash(mode: &'static str, held: &str) -> String {
    let mut s = Server::new(&format!("turn-{mode}-{held}"), mode);
    s.crash();
    s.child = Server::start_with(&s.dir, s.port, mode, |c| {
        c.env("SNOWGLOB_STORE_HELD", held);
    });
    let mut c = s.client();
    for n in 1..=5 {
        assert_eq!(exec(&mut c, "a", &format!("append /work/f {n},")).unwrap().0, 0);
    }
    // Something nobody looks at: it would be stored after 2 s, and waits for a turn.
    let body = "{\"command\":\"append /work/g x; sleep 600000\"}";
    let q = format!(
        "POST /v1/sessions/a/exec/stream HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
        s.key,
        body.len()
    );
    let mut sock = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    sock.write_all(q.as_bytes()).unwrap();
    std::thread::sleep(Duration::from_millis(3000));
    s.crash();
    s.restart();
    let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap();
    String::from_utf8_lossy(&b).into_owned()
}
/// What a crash may take back is never a guess: a session says under which durability it runs.
#[test]
fn a_session_says_its_durability() {
    for mode in ["delta", "acked"] {
        let s = Server::new(&format!("says-{mode}"), mode);
        exec(&mut s.client(), "a", "echo made").unwrap();
        let (_, b) = s.client().call("GET", "/v1/sessions/a", b"").unwrap();
        let b = String::from_utf8_lossy(&b);
        assert!(b.contains(&format!("\"durability\":\"{mode}\"")), "{mode}: {b}");
    }
}
/// With `--durability acked` a program's output after its `fsync` goes out at once, as on Linux with a disk cache that lies; with
/// `delta` it waits until that state is stored. SNOWGLOB_STORE_HELD=1 stores nothing that nobody waits for, so a crash then takes back
/// exactly what the mode lets go unstored: in `acked` the synced write that the stream showed, in `delta` nothing.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn acked_shows_what_was_synced_before_it_is_stored() {
    let gone = "{\"ok\":false,\"error\":\"/work/f: no such file\"}";
    for (mode, kept) in [("delta", "x"), ("acked", gone)] {
        let mut s = Server::new(&format!("early-{mode}"), mode);
        s.crash();
        s.child = Server::start_with(&s.dir, s.port, mode, |c| {
            c.env("SNOWGLOB_STORE_HELD", "1");
        });
        exec(&mut s.client(), "a", "echo made").unwrap();
        let body = "{\"command\":\"append /work/f x; echo stored; sleep 600000\"}";
        let q = format!(
            "POST /v1/sessions/a/exec/stream HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
            s.key,
            body.len()
        );
        let mut sock = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        sock.write_all(q.as_bytes()).unwrap();
        let (mut seen, mut b) = (vec![], [0; 4096]);
        while !seen.windows(6).any(|w| w == b"stored") {
            let n = sock.read(&mut b).unwrap();
            assert!(n > 0, "{mode}: the stream ended: {}", String::from_utf8_lossy(&seen));
            seen.extend_from_slice(&b[..n]);
        }
        s.crash();
        s.restart();
        let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap();
        assert_eq!(String::from_utf8_lossy(&b), kept, "{mode}: what the stream showed after the sync");
    }
}
/// What the API answers waits for the store in `acked` as with `delta` (HTTP_API.md). A read of a file that the guest wrote and
/// synced is such an answer: after it, a crash may not take the write back. Found by review: `acked` read "x", then "no such file".
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn acked_reads_only_what_is_stored() {
    for mode in ["delta", "acked"] {
        let mut s = Server::new(&format!("read-{mode}"), mode);
        s.crash();
        s.child = Server::start_with(&s.dir, s.port, mode, |c| {
            c.env("SNOWGLOB_STORE_HELD", "1");
        });
        exec(&mut s.client(), "a", "echo made").unwrap();
        let body = "{\"command\":\"append /work/f x; echo stored; sleep 600000\"}";
        let q = format!(
            "POST /v1/sessions/a/exec/stream HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
            s.key,
            body.len()
        );
        let mut sock = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        sock.write_all(q.as_bytes()).unwrap();
        let (mut seen, mut b) = (vec![], [0; 4096]);
        while !seen.windows(6).any(|w| w == b"stored") {
            let n = sock.read(&mut b).unwrap();
            assert!(n > 0, "{mode}: the stream ended: {}", String::from_utf8_lossy(&seen));
            seen.extend_from_slice(&b[..n]);
        }
        let (_, read) = s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap();
        let read = String::from_utf8_lossy(&read).into_owned();
        s.crash();
        s.restart();
        let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap();
        assert_eq!(String::from_utf8_lossy(&b), read, "{mode}: the API read it before the crash, and the crash took it back");
    }
}
/// Linux writes out by itself what nobody synced, after about half a minute (here: 2 s). A machine that is busy all the time and
/// one that rests with a command still open must not wait for the end of anything.
#[test]
fn what_nobody_synced_is_stored_in_time() {
    for mode in ["delta", "tree"] {
        for then in ["spin", "sleep 600000"] {
            let mut s = Server::new(&format!("late-{mode}-{}", &then[..4]), mode);
            let mut c = s.client();
            exec(&mut c, "a", "echo made").unwrap();
            let body = format!("{{\"command\":\"write /work/f x; {then}\"}}");
            let q = format!(
                "POST /v1/sessions/a/exec/stream HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
                s.key,
                body.len()
            );
            let mut sock = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
            sock.write_all(q.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(4000));
            s.crash();
            s.restart();
            let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap();
            assert_eq!(String::from_utf8_lossy(&b), "x", "{mode}, {then}");
        }
    }
}
#[test]
fn what_was_synced_and_shown_survives_delta() {
    synced_then_shown("shown-d", "delta");
}
#[test]
fn what_was_synced_and_shown_survives_tree() {
    synced_then_shown("shown-t", "tree");
}

#[test]
fn a_crashing_guest_harms_nobody() {
    let s = Server::new("panic", "delta");
    let mut c = s.client();
    exec(&mut c, "good", "append /work/f 1").unwrap();
    exec(&mut c, "bad", "append /work/f 1").unwrap();
    let _ = exec(&mut c, "bad", "panic");
    let mut c = s.client();
    assert_eq!(exec(&mut c, "good", "cat /work/f").unwrap().1, "1");
    assert_eq!(exec(&mut c, "bad", "cat /work/f").unwrap().1, "1");
}

/// Without a state to go back to, a machine that crashes is deleted. Its client hears that it is gone, so it may not be back after a
/// restart, and nobody may wait at its ports.
fn a_crash_without_history_is_a_deletion(name: &str, mode: &'static str) {
    let mut s = Server::new(name, really(mode));
    let alone = listening(s.child.id());
    exec(&mut s.client(), "good", "append /work/f 1").unwrap();
    exec(&mut s.client(), "bad", "append /work/f 1; serve 7777").unwrap();
    // What could be undone is in memory only.
    s.crash();
    s.restart();
    let port = *listening(s.child.id()).iter().find(|p| !alone.contains(p)).expect("its service is there after a restart");
    let mut t = TcpStream::connect(("127.0.0.1", port)).unwrap();
    t.write_all(b"panic\n").unwrap();
    let state = |s: &Server| {
        let (st, b) = s.client().call("GET", "/v1/sessions", b"").unwrap();
        (st, String::from_utf8_lossy(&b).contains("\"bad\""))
    };
    let t0 = Instant::now();
    while state(&s) != (200, false) || listening(s.child.id()) != alone {
        assert!(t0.elapsed() < Duration::from_secs(10), "{:?}, ports {:?}, at first {alone:?}", state(&s), listening(s.child.id()));
        std::thread::sleep(Duration::from_millis(20));
    }
    for _ in 0..2 {
        s.crash();
        s.restart();
        assert_eq!(state(&s), (200, false), "a machine that was reported as gone is back: {}", log_of(&s.dir));
        assert_eq!(exec(&mut s.client(), "good", "cat /work/f").unwrap().1, "1");
    }
}
#[test]
fn a_crash_without_history_is_a_deletion_delta() {
    a_crash_without_history_is_a_deletion("nohist-d", "delta");
}
#[test]
fn a_crash_without_history_is_a_deletion_tree() {
    a_crash_without_history_is_a_deletion("nohist-t", "tree");
}
/// The control of the two above: a crash without history that ends the session without a record of it, and leaves its ports
/// (PK_CRASHNOREC=1, or only the record with PK_CRASHNOREC=record), as point 6 of the second outside review found it. The test runs again in a child, whose servers take the switch.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn without_the_record_a_crashed_session_is_noticed() {
    let run = |fault: Option<&str>| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if let Some(how) = fault {
            c.env("PK_CRASHNOREC", how);
            // Without its record a deletion shows only until the log is cut past the session: then nothing is left of it to come
            // back. Right after a start the cut comes as soon as the sessions found are stored, often within the few ms between the
            // crash and the kill, and the fault went unnoticed (6 of 30 runs). With the cut once a second (PK_CUTLATE) the kill
            // comes first: 0 of 300. The plant leaves the file, too (`Hub::forget`).
            if how == "record" {
                c.env("PK_CUTLATE", "1");
            }
        }
        let out = c.args(["--exact", "a_crash_without_history_is_a_deletion_delta"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        println!("{fault:?}: {}", text.lines().find(|l| l.contains("panicked") || l.contains("test result")).unwrap_or(""));
        (out.status.success() && text.contains("1 passed"), text.contains("reported as gone is back"))
    };
    assert_eq!(run(None), (true, false), "without the fault");
    assert!(!run(Some("1")).0, "with it");
    // Its ports closed, only the record missing (a review): then the check after the restart is what notices.
    assert_eq!(run(Some("record")), (false, true), "with only the record missing");
}

/// A copy that can be started at once. Copied by this process, it would be open for writing here, and a child that another test's
/// thread forks at that moment holds that too until it execs: starting the copy meanwhile says ETXTBSY. `cp` shares nothing.
fn copy_program(from: &std::path::Path, to: &std::path::Path) {
    assert!(Command::new("cp").arg(from).arg(to).status().unwrap().success(), "cp {from:?} {to:?}");
}

/// Whoever updates snowglob puts another file in the place of the running program. A server that goes on must still be able to start its own
/// helpers: a tenant who comes for the first time then gets a worker with a broker, as before.
#[test]
fn a_replaced_program_goes_on() {
    let dir = std::env::temp_dir().join(format!("snowglob-e2e-replaced-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("rules")).unwrap();
    let built = PathBuf::from(env!("CARGO_BIN_EXE_snowglob"));
    let (snowglob, data, log) = (dir.join("snowglob"), dir.join("data"), dir.join("log"));
    copy_program(&built, &snowglob);
    let secret = |t: &str| {
        std::fs::write(dir.join("rules").join(format!("{t}.json")), "{}").unwrap();
        let o = Command::new(&snowglob).args(["keys", "add", t, "--tenant", t, "--data"]).arg(&data).output().unwrap();
        let text = String::from_utf8_lossy(&o.stdout).to_string();
        text.split_whitespace().find(|w| w.starts_with("sg_")).unwrap_or_else(|| panic!("no key: {text}")).to_string()
    };
    let (early, late) = (secret("early"), secret("late"));
    let at = format!("127.0.0.1:{}", free_port());
    // SAFETY: a plain query.
    let user: &[&str] = if unsafe { libc::geteuid() } == 0 { &["--network-user", "54321"] } else { &[] };
    let out = || Stdio::from(std::fs::File::options().create(true).append(true).open(&log).unwrap());
    let mut server = Command::new(&snowglob);
    server.args(["serve", "--multi", "--listen", &at, "--data"]).arg(&data).arg("--network").arg(dir.join("rules")).args(user);
    let mut server = server.stdout(out()).stderr(out()).spawn().unwrap();
    let answered = |key: &str| {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(20) {
            let r = Client::new(&at, key).and_then(|mut c| c.call("GET", "/v1/sessions", b""));
            if r.is_ok_and(|(status, _)| status == 200) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    };
    let before = answered(&early);
    // As package managers and cargo do it: a new file, and its name goes over to it.
    copy_program(&built, &dir.join("new"));
    std::fs::rename(dir.join("new"), &snowglob).unwrap();
    let after = before && answered(&late);
    server.kill().unwrap();
    server.wait().unwrap();
    let said = std::fs::read_to_string(&log).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(before, "the control, a tenant before the file was replaced, got no answer: {said}");
    assert!(after, "who came after the file was replaced got no answer: {said}");
}

#[test]
fn a_crash_of_a_machine_costs_nothing_else_tree() {
    crash_then_kill("panic-t", "tree");
}
#[test]
fn a_crash_of_a_machine_costs_nothing_else_delta() {
    crash_then_kill("panic-d", "delta");
}
fn crash_then_kill(name: &str, mode: &'static str) {
    for after in [false, true] {
        let mut s = Server::new(name, mode);
        let mut c = s.client();
        exec(&mut c, "bad", "append /work/f 1").unwrap();
        exec(&mut c, "bad", "append /work/f 2").unwrap();
        // What the command did before it crashed is stored when it writes to a file, and undone all the same.
        let _ = exec(&mut c, "bad", "append /work/f x; echo a; sleep 50; panic");
        let mut c = s.client();
        assert_eq!(exec(&mut c, "bad", "cat /work/f").unwrap().1, "12");
        if after {
            exec(&mut c, "bad", "append /work/f 3").unwrap();
        }
        s.crash();
        s.restart();
        let mut c = s.client();
        let want = if after { "123" } else { "12" };
        assert_eq!(exec(&mut c, "bad", "cat /work/f").unwrap().1, want, "{}", log_of(&s.dir));
    }
}

/// The host refuses one call in a few, of every kind the server makes. That costs the request in which it happens, and nothing
/// else: no panic, no machine, nothing acknowledged, and once the host is well again everything works again at once.
fn host_calls_fail(name: &str, mode: &'static str) {
    if !fail::POSSIBLE {
        return does_not_apply("a static server takes no faults");
    }
    let mode = really(mode);
    let mut s = Server::new(name, mode);
    s.crash();
    let bad = Failing::new(&s.dir.with_extension("lib"));
    s.child = Server::start_with(&s.dir, s.port, mode, |c| bad.command(c));
    const N: usize = 4;
    let (addr, key) = (format!("127.0.0.1:{}", s.port), s.key.clone());
    let client = || Client::new(&addr, &key);
    // What each session was told, and whether it was acknowledged.
    let mut told: Vec<Vec<(u32, bool)>> = vec![vec![]; N];
    for i in 0..N {
        assert_eq!(exec(&mut client().unwrap(), &format!("s{i}"), "serve 7000").unwrap().0, 0);
    }
    let port = |n: &str| -> Option<u16> {
        let (_, b) = client().ok()?.call("GET", &format!("/v1/sessions/{n}/services"), b"").ok()?;
        J::parse(&b).ok()?.get("services").arr().first()?.get("tap_port").u64().map(|p| p as u16)
    };
    let echo = |n: &str| -> std::io::Result<()> {
        let mut t = TcpStream::connect(("127.0.0.1", port(n).ok_or(std::io::ErrorKind::NotFound)?))?;
        t.set_read_timeout(Some(Duration::from_secs(5)))?;
        t.write_all(b"hello\n")?;
        let mut b = [0; 6];
        t.read_exact(&mut b)?;
        assert_eq!(&b, b"hello\n");
        Ok(())
    };
    // Work until `end`; how many calls went well, how many did not.
    let forks = Mutex::new(vec![]);
    let work = |i: usize, told: &mut Vec<(u32, bool)>, end: Instant, disk: bool| -> [u32; 2] {
        let mut n = [0; 2];
        let mut count = |ok: bool| n[!ok as usize] += 1;
        let (mut c, mut kept) = (None, 0);
        while Instant::now() < end {
            let Some(c) = c.as_mut().filter(|_| !told.len().is_multiple_of(7)) else {
                c = client().ok();
                told.push((0, false));
                continue;
            };
            let k = told.len() as u32;
            let r = exec(c, &format!("s{i}"), &format!("append /work/f {k},"));
            count(r.is_ok());
            told.push((k, r.is_ok_and(|r| r.0 == 0)));
            if k.is_multiple_of(5) {
                let f = format!("f{i}-{k}");
                let r = c.call("POST", &format!("/v1/sessions/s{i}/fork"), format!("{{\"session_id\":\"{f}\"}}").as_bytes());
                let ok = r.is_ok_and(|r| r.0 == 200);
                count(ok);
                if let (true, Ok(r)) = (ok, exec(c, &f, "cat /work/f")) {
                    right(&r.1, told, &f);
                }
                if ok && kept < 6 {
                    kept += 1;
                    forks.lock().unwrap().push(f);
                } else {
                    let _ = c.call("DELETE", &format!("/v1/sessions/{f}"), b"");
                }
            }
            if k % 5 == 1 {
                let r = echo(&format!("s{i}"));
                // Refused is fine, silence is not. If the log has failed, silence is right: nothing may be said.
                assert!(disk || !r.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock), "a connection hangs");
                count(r.is_ok());
            }
        }
        n
    };
    let calls = [
        (Call::Open, 20),
        (Call::Create, 20),
        (Call::Rename, 10),
        (Call::Allocate, 1),
        (Call::Thread, 2),
        (Call::Accept, 5),
        (Call::Watch, 5),
        (Call::Wait, 10),
    ];
    for (c, rate) in calls {
        bad.set(c, rate);
    }
    let end = Instant::now() + Duration::from_secs(8);
    let sums: Vec<_> = std::thread::scope(|t| {
        let l: Vec<_> = told.iter_mut().enumerate().map(|(i, told)| t.spawn(move || work(i, told, end, false))).collect();
        // More requests at once than there are threads for.
        for i in 0..20 {
            let c = client();
            t.spawn(move || c.and_then(|mut c| exec(&mut c, &format!("x{i}"), "sleep 1000")));
        }
        l.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (c, _) in calls {
        bad.set(c, 0);
    }
    let counts: Vec<_> = calls.iter().map(|(c, _)| (*c, bad.count(*c))).collect();
    eprintln!("{mode}: {sums:?} calls went well and not; {counts:?}");
    assert!(s.child.try_wait().unwrap().is_none(), "the server is gone");
    assert!(!log_of(&s.dir).contains("panicked"), "a panic");
    let check = |told: &[Vec<(u32, bool)>]| {
        for (i, told) in told.iter().enumerate() {
            right(&exec(&mut client().unwrap(), &format!("s{i}"), "cat /work/f").unwrap().1, told, &format!("s{i}"));
            echo(&format!("s{i}")).unwrap();
            let f = format!("after{i}");
            assert_eq!(fork(&mut client().unwrap(), &format!("s{i}"), &format!("{{\"session_id\":\"{f}\"}}")).0, 200);
            right(&exec(&mut client().unwrap(), &f, "cat /work/f").unwrap().1, told, &f);
            assert_eq!(client().unwrap().call("DELETE", &format!("/v1/sessions/{f}"), b"").unwrap().0, 200);
        }
    };
    check(&told);
    // Copies made while the host had no sockets for their services have them now.
    let l = std::mem::take(&mut *forks.lock().unwrap());
    assert!(l.len() > 8, "only {l:?}");
    l.iter().for_each(|n| echo(n).unwrap_or_else(|e| panic!("the service of {n}: {e}\n{}", log_of(&s.dir))));
    // The store opens few files.
    let few = |c: Call| mode == "tree" && matches!(c, Call::Open | Call::Create | Call::Rename | Call::Allocate);
    for (c, (all, failed)) in counts {
        assert!(failed > 0 || few(c), "{c:?} was called {all} times and never failed: this test shows nothing about it");
    }
    // Now the disk itself. Nobody knows what a failed sync has written: it is written again, elsewhere if need be, until that
    // succeeds, and the server goes on by itself. What was acknowledged is there.
    for _ in 0..2 {
        bad.set(Call::Write, 60);
        bad.set(Call::Sync, 10);
        let end = Instant::now() + Duration::from_millis(700);
        std::thread::scope(|t| told.iter_mut().enumerate().for_each(|(i, told)| drop(t.spawn(move || work(i, told, end, true)))));
        assert!(s.child.try_wait().unwrap().is_none(), "the server is gone");
        bad.set(Call::Write, 0);
        bad.set(Call::Sync, 0);
        let t0 = Instant::now();
        while exec(&mut client().unwrap(), "s0", "cat /work/f").is_err() {
            assert!(t0.elapsed() < Duration::from_secs(2), "the disk is well again, the server is not: {}", log_of(&s.dir));
            std::thread::sleep(Duration::from_millis(20));
        }
        check(&told);
        s.crash();
        s.child = Server::start_with(&s.dir, s.port, mode, |c| bad.command(c));
        check(&told);
    }
    assert!(!log_of(&s.dir).contains("panicked"), "a panic");
    assert!(
        bad.count(Call::Write).1 + bad.count(Call::Sync).1 > 5,
        "the disk never failed the log: {:?} {:?}",
        bad.count(Call::Write),
        bad.count(Call::Sync)
    );
}
#[test]
fn a_failing_host_costs_only_the_request_delta() {
    host_calls_fail("fail-d", "delta");
}
#[test]
fn a_failing_host_costs_only_the_request_tree() {
    host_calls_fail("fail-w", "tree");
}
/// What changes a session without a command of its client, or beside its files, is stored before anybody sees it: each is done and
/// seen, the server is killed at once, and it must still be so.
#[test]
fn what_the_host_changes_is_stored() {
    for mode in ["delta", "tree"] {
        let raw = |s: &Server, cmd: &str| {
            let body = format!("{{\"command\":\"{cmd}\"}}");
            let q = format!(
                "POST /v1/sessions/a/exec HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{body}",
                s.key,
                body.len()
            );
            let mut c = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
            c.write_all(q.as_bytes()).unwrap();
            c
        };
        let file = |s: &Server| String::from_utf8(s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap().1).unwrap();
        let until = |s: &Server, want: &str| {
            let t = Instant::now();
            while file(s) != want {
                assert!(t.elapsed() < Duration::from_secs(20), "{mode}: {want} never came, but {}", file(s));
            }
        };
        let kill = |s: &mut Server| {
            s.crash();
            s.restart();
        };
        let mut s = Server::new(&format!("host-{mode}"), mode);
        let post = |s: &Server, p: &str, b: &str| s.client().call("POST", &format!("/v1/sessions{p}"), b.as_bytes()).unwrap();
        // A setting of a service.
        exec(&mut s.client(), "svc", "serve 80").unwrap();
        for on in [true, false, true] {
            let r =
                s.client().call("PUT", "/v1/sessions/svc/services/80", format!("{{\"sleep_through_timers\":{on}}}").as_bytes()).unwrap();
            assert_eq!(r.0, 200);
            kill(&mut s);
            let (_, b) = s.client().call("GET", "/v1/sessions/svc/services", b"").unwrap();
            let j = J::parse(&b).unwrap();
            assert_eq!(j.get("services").arr()[0].get("sleep_through_timers"), &J::Bool(on), "{mode}: {j}");
        }
        // A command that takes too long is ended.
        exec(&mut s.client(), "a", "append /work/f 1").unwrap();
        let r = post(&s, "/a/exec", "{\"command\":\"write /work/f 2; sleep 600000\",\"timeout_ms\":200}");
        assert!(String::from_utf8_lossy(&r.1).contains("timed out"), "{mode}: {r:?}");
        kill(&mut s);
        assert_eq!(file(&s), "12", "{mode}: a command that took too long");
        // A machine crashes and goes back a step, and whoever asked has gone.
        drop(raw(&s, "append /work/f x; sleep 300; panic"));
        until(&s, "12x");
        until(&s, "12");
        kill(&mut s);
        assert_eq!(file(&s), "12", "{mode}: a crash of the machine");
        // Undo.
        exec(&mut s.client(), "a", "append /work/f 3").unwrap();
        assert_eq!(post(&s, "/a/undo", "{}").0, 200);
        kill(&mut s);
        assert_eq!(file(&s), "12", "{mode}: undo");
        // No CPU time is left.
        assert_eq!(post(&s, "", "{\"session_id\":\"few\",\"limits\":{\"cpu_s\":1}}").0, 200);
        let r = post(&s, "/few/exec", "{\"command\":\"write /work/g 1; spin\"}");
        assert!(String::from_utf8_lossy(&r.1).contains("CPU time"), "{mode}: {}", String::from_utf8_lossy(&r.1));
        kill(&mut s);
        assert_eq!(s.client().call("GET", "/v1/sessions/few/files?path=/work/g", b"").unwrap().1, b"1", "{mode}: no CPU time left");
    }
}

/// The files of sessions that the server has open: those with a name in its directory, and those without one any more.
fn session_files_open(s: &Server) -> (usize, usize) {
    let fds = std::fs::read_dir(format!("/proc/{}/fd", s.child.id())).unwrap().flatten();
    let links = fds.filter_map(|f| Some(std::fs::read_link(f.path()).ok()?.to_str()?.to_string()));
    let ours: Vec<String> = links.filter(|l| l.starts_with(&format!("{}/s-", s.dir.display()))).collect();
    let gone = ours.iter().filter(|l| l.ends_with(" (deleted)")).count();
    (ours.len() - gone, gone)
}
/// The names of the sessions' files. Each checkpoint has a new one.
fn session_files(s: &Server) -> Vec<String> {
    let names = std::fs::read_dir(&s.dir).unwrap().flatten().map(|f| f.file_name().into_string().unwrap());
    let mut l: Vec<String> = names.filter(|n| n.starts_with("s-") && !n.ends_with(".tmp")).collect();
    l.sort();
    l
}
/// A session read back at a start leaves its pages in its file until somebody looks at them. Once a checkpoint has replaced that file,
/// it is closed all the same: its pages are read from the new one. Before, each such session held a second descriptor and the disk of a
/// file without a name for as long as the server ran. The same with a copy that shares the pages, whose original is deleted. After
/// each crash every page is what it was, also those that were written from one file to the next and never looked at.
#[test]
fn a_file_that_a_checkpoint_replaced_is_closed() {
    if really("delta") == "tree" {
        return does_not_apply("the store has no such files");
    }
    let mut s = Server::new("replaced-file", "kept-delta");
    let want: Vec<u8> = (0..200u32).flat_map(|i| (i + 1).to_le_bytes().repeat(1024)).collect();
    // A command, and the checkpoint that comes of it.
    let stored = |s: &Server, name: &str| {
        let before = session_files(s);
        let t = Instant::now();
        loop {
            exec(&mut s.client(), name, "append /work/f x").unwrap();
            if session_files(s).iter().any(|f| !before.contains(f)) {
                return;
            }
            assert!(t.elapsed() < Duration::from_secs(20), "no checkpoint");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let closed = |s: &Server, when: &str| {
        let t = Instant::now();
        // The file loses its name just before it is closed.
        while session_files_open(s).1 > 0 {
            assert!(t.elapsed() < Duration::from_secs(5), "{when}: open and without a name: {}", session_files_open(s).1);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let whole = |s: &Server, name: &str, when: &str| {
        let (st, got) = s.client().call("GET", &format!("/v1/sessions/{name}/files?path=/work/unread"), b"").unwrap();
        assert!(st == 200 && got == want, "{when}: {name} has other pages");
    };
    exec(&mut s.client(), "a", "echo made").unwrap();
    assert!(s.client().call("PUT", "/v1/sessions/a/files?path=/work/unread", &want).unwrap().0 < 300);
    stored(&s, "a");
    s.crash();
    s.restart();
    assert!(session_files_open(&s).0 > 0, "the control: nothing is left in the file");
    for round in 0..3 {
        stored(&s, "a");
        closed(&s, &format!("checkpoint {round}"));
        assert!(session_files_open(&s).0 > 0, "the control: nothing is left in the new file");
    }
    s.crash();
    s.restart();
    whole(&s, "a", "after a crash");
    // The copy has the same pages, still in the original's file.
    assert_eq!(fork(&mut s.client(), "a", "{\"session_id\":\"b\"}").0, 200);
    stored(&s, "a");
    closed(&s, "a checkpoint of the original");
    assert_eq!(s.client().call("DELETE", "/v1/sessions/a", b"").unwrap().0, 200);
    stored(&s, "b");
    closed(&s, "a checkpoint of the copy, the original deleted");
    s.crash();
    s.restart();
    whole(&s, "b", "the copy after a crash");
}

/// A copy that nobody uses keeps at most one file without a name open, however often its original is stored: the one that has all the
/// pages they shared at the start. A checkpoint takes over all pages of a file or none. With the copy gone, the last one is closed too.
#[test]
fn an_idle_copy_keeps_one_replaced_file_open() {
    if really("delta") == "tree" {
        return does_not_apply("the store has no such files");
    }
    let mut s = Server::new("idle-copy", "kept-delta");
    const ROUNDS: usize = 30;
    exec(&mut s.client(), "a", "echo made").unwrap();
    // Not a whole page, so that what is added to it changes it.
    for i in 0..ROUNDS + 5 {
        let (st, _) = s.client().call("PUT", &format!("/v1/sessions/a/files?path=/work/{i}/unread"), &[i as u8 + 1; 4000]).unwrap();
        assert!(st < 300);
    }
    // A command, and the checkpoints that come of it and of those after it.
    let stored = |s: &Server, command: &str| {
        let before = session_files(s);
        exec(&mut s.client(), "a", command).unwrap();
        let t = Instant::now();
        while session_files(s).iter().all(|f| before.contains(f)) {
            assert!(t.elapsed() < Duration::from_secs(20), "no checkpoint");
            exec(&mut s.client(), "a", "append /work/f x").unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    stored(&s, "append /work/f x");
    s.crash();
    s.restart();
    assert!(session_files_open(&s).0 > 0, "the control: nothing is left in the file");
    assert_eq!(fork(&mut s.client(), "a", "{\"session_id\":\"b\"}").0, 200);
    let mut most = 0;
    for i in 0..ROUNDS {
        // Another page each time, which the copy still has as it was.
        stored(&s, &format!("append /work/{i}/unread y"));
        std::thread::sleep(Duration::from_millis(20));
        most = most.max(session_files_open(&s).1);
    }
    assert_eq!(most, 1, "files without a name that were open at once, after {ROUNDS} checkpoints beside an idle copy");
    for i in [0, ROUNDS - 1, ROUNDS + 4] {
        let (_, got) = s.client().call("GET", &format!("/v1/sessions/b/files?path=/work/{i}/unread"), b"").unwrap();
        assert!(got == [i as u8 + 1; 4000], "the copy has another page {i}");
    }
    assert_eq!(s.client().call("DELETE", "/v1/sessions/b", b"").unwrap().0, 200);
    let t = Instant::now();
    while session_files_open(&s).1 > 0 {
        assert!(t.elapsed() < Duration::from_secs(20), "open without a name, and the copy is gone");
        stored(&s, "append /work/f x");
    }
    s.crash();
    s.restart();
    for i in 0..ROUNDS + 5 {
        let (_, got) = s.client().call("GET", &format!("/v1/sessions/a/files?path=/work/{i}/unread"), b"").unwrap();
        assert!(got[..4000] == [i as u8 + 1; 4000] && got.len() == 4000 + (i < ROUNDS) as usize, "page {i} after a crash");
    }
}
