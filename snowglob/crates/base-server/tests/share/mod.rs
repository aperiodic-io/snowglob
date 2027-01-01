//! The share of the server's disk that a session and a key may have. Who fills it up is refused, with the reason, and nobody else
//! notices; what was acknowledged stays, and what was refused is not there after a crash. The control is the same without a limit.
use super::disk::sizes;
use super::*;

const KIB: u64 = 1024;

fn server(name: &str, mode: &'static str, session_mib: u32, key_mib: u32) -> Server {
    let mut s = Server::new(name, really(mode));
    s.crash();
    start(&mut s, session_mib, key_mib);
    s
}
fn start(s: &mut Server, session_mib: u32, key_mib: u32) {
    s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
        c.args(["--session-stored-mib", &session_mib.to_string(), "--key-stored-mib", &key_mib.to_string()]);
    });
}
fn call(c: &mut Client, m: &str, p: &str, b: &[u8]) -> (u16, String) {
    let (st, b) = c.call(m, &format!("/v1/{p}"), b).unwrap();
    (st, String::from_utf8_lossy(&b).into_owned())
}
fn put(c: &mut Client, id: &str, f: &str, n: usize) -> (u16, String) {
    let b: Vec<u8> = (0..n).map(|i| (i / 4096) as u8 | 1).collect();
    call(c, "PUT", &format!("sessions/{id}/files?path={f}"), &b)
}
/// Upload until it is refused, and say how much went in, in MiB, and why no more.
fn fill(c: &mut Client, id: &str, most: usize) -> (usize, String) {
    for n in 0..most {
        let (st, said) = put(c, id, &format!("b{n}"), 1 << 20);
        if st != 200 {
            assert_eq!(st, 507, "{said}");
            return (n, said);
        }
        settled(c, id);
    }
    (most, String::new())
}
/// With a log of inputs a session holds its records and then its machine. A checkpoint decides which.
fn settled(c: &mut Client, id: &str) {
    assert_eq!(call(c, "POST", &format!("sessions/{id}/park"), b"").0, 200);
    std::thread::sleep(Duration::from_millis(20));
}
fn soon(mut ok: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !ok() {
        assert!(t0.elapsed() < Duration::from_secs(5), "not within 5 s");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn stored_kib(c: &mut Client, id: &str) -> u64 {
    let j = J::parse(call(c, "GET", &format!("sessions/{id}"), b"").1.as_bytes()).unwrap();
    j.get("session").get("stored_kib").u64().unwrap()
}

fn session(name: &str, mode: &'static str) {
    let mut s = server(name, mode, 8, 0);
    let c = &mut s.client();
    exec(c, "good", "append /work/f one").unwrap();
    exec(c, "big", "append /work/f kept").unwrap();
    let (n, said) = fill(c, "big", 20);
    assert!((3..=8).contains(&n) && said.contains("this session holds") && said.contains("8.0 MiB"), "{n}: {said}");
    // Nothing that makes it more; but commands, so that it can clean up.
    for (what, b) in [("fork", ""), ("branch", "{\"name\":\"x\"}")] {
        let (st, said) = call(c, "POST", &format!("sessions/big/{what}"), b.as_bytes());
        assert!(st == 507 && said.contains("this session holds"), "{what}: {st} {said}");
    }
    soon(|| exec(c, "big", "append /work/f 1").is_ok());
    // They may not go on for ever either.
    let much = "x".repeat(700_000);
    let mut stored = 0;
    let said = loop {
        match exec(c, "big", &format!("append /work/x{stored} {much}")) {
            Ok(r) => assert_eq!(r.0, 0),
            Err(e) => break e.to_string(),
        }
        settled(c, "big");
        stored += 1;
        assert!(stored < 9, "it takes more than its share");
    };
    assert!(said.contains("507") && said.contains("on the server's disk"), "{said}");
    // Nobody else notices.
    let t0 = Instant::now();
    for i in 0..20 {
        assert_eq!(exec(c, "good", &format!("append /work/g{i} two")).unwrap().0, 0);
    }
    assert_eq!(put(c, "good", "y", 1 << 20).0, 200);
    assert_eq!(call(c, "POST", "sessions/good/fork", b"{\"session_id\":\"copy\"}").0, 200);
    exec(c, "new", "append /work/f x").unwrap();
    assert!(t0.elapsed() < Duration::from_secs(3), "others wait: {:?}", t0.elapsed());
    // Nothing pretends to be stored that is not.
    assert!(exec(c, "big", "append /work/f lost").unwrap_err().to_string().contains("this session needs"));
    assert!(stored_kib(c, "big") <= 8 * KIB, "{}", stored_kib(c, "big"));
    s.crash();
    start(&mut s, 8, 0);
    let c = &mut s.client();
    assert_eq!(exec(c, "good", "cat /work/g19").unwrap().1, "two");
    let f = c.call("GET", "/v1/sessions/big/files?path=f", b"").unwrap();
    assert_eq!((f.0, String::from_utf8(f.1).unwrap().as_str()), (200, "kept1"));
    for i in 0..stored {
        assert_eq!(c.call("GET", &format!("/v1/sessions/big/files?path=x{i}"), b"").unwrap().1.len(), much.len(), "x{i} was acknowledged");
    }
    assert_eq!(c.call("GET", &format!("/v1/sessions/big/files?path=x{stored}"), b"").unwrap().0, 404, "that was refused");
    // It cleans up by itself, and all is as before.
    exec(c, "big", "rm /work/b0;rm /work/b1;rm /work/b2").unwrap();
    assert_eq!(put(c, "big", "b0", 1 << 20).0, 200);
    // Also straight from a state that was refused.
    let (_, said) = fill(c, "big", 20);
    assert!(said.contains("this session holds"));
    while exec(c, "big", &format!("append /work/z {much}")).is_ok() {}
    exec(c, "big", "rm /work/b0;rm /work/b1;rm /work/b2;rm /work/z").unwrap();
    assert_eq!(put(c, "big", "b0", 1 << 20).0, 200);
    assert_eq!(call(c, "DELETE", "sessions/big", b"").0, 200);
    assert_eq!(put(c, "good", "z", 1 << 20).0, 200);
    s.crash();
    start(&mut s, 8, 0);
    assert_eq!(s.client().call("GET", "/v1/sessions/big", b"").unwrap().0, 404);
    assert!(!log_of(&s.dir).contains("panicked"), "{}", log_of(&s.dir));
    control(&mut s);
}
/// Without a limit the same goes through, so it was the limit that refused it.
fn control(s: &mut Server) {
    // Asked to stop, for once: it writes the last checkpoints, also of those that are full.
    unsafe { libc::kill(s.child.id() as i32, libc::SIGTERM) };
    soon(|| s.child.try_wait().unwrap().is_some());
    start(s, 0, 0);
    let c = &mut s.client();
    call(c, "POST", "sessions", b"{\"session_id\":\"good\"}");
    assert_eq!(fill(c, "good", 12).0, 12, "something else refuses it");
}
#[test]
fn a_session_that_fills_its_share_delta() {
    session("share-d", "delta");
}
#[test]
fn a_session_that_fills_its_share_tree() {
    session("share-t", "tree");
}

/// A limit in the request can only be lower, and holds for copies.
#[test]
fn a_share_by_request() {
    let s = server("share-q", "delta", 8, 0);
    let c = &mut s.client();
    let made = |c: &mut Client, id: &str, n: u32| {
        call(c, "POST", "sessions", format!("{{\"session_id\":\"{id}\",\"limits\":{{\"stored_mib\":{n}}}}}").as_bytes()).0
    };
    assert_eq!((made(c, "low", 4), made(c, "high", 400)), (200, 200));
    let (low, high) = (fill(c, "low", 20).0, fill(c, "high", 20).0);
    assert!((2..=4).contains(&low) && (5..=8).contains(&high), "{low} {high}");
}

fn key(name: &str, mode: &'static str) {
    let mut s = server(name, mode, 0, 10);
    let (other, a_id) = {
        let l = Limits { rps: 1e9, burst: 1e9, in_flight: 1000, max_keys: 10 };
        let a = Auth::open(Some(&s.dir), "local", l).unwrap();
        let other = a.add("other", false, None).0;
        a.save().unwrap();
        (other, a.all().iter().find(|k| k.label == "test").unwrap().id.clone())
    };
    let addr = format!("127.0.0.1:{}", s.port);
    let (c, o) = (&mut s.client(), &mut Client::new(&addr, &other).unwrap());
    exec(o, "theirs", "append /work/f x").unwrap();
    exec(c, "old", "append /work/f kept").unwrap();
    let mut n = 0;
    let said = loop {
        let id = format!("a{n}");
        let (st, said) = call(c, "POST", "sessions", format!("{{\"session_id\":\"{id}\"}}").as_bytes());
        if st == 507 {
            break said;
        }
        assert_eq!(st, 200, "{said}");
        let (st, said) = put(c, &id, "b", 1 << 20);
        if st == 507 {
            break said;
        }
        settled(c, &id);
        n += 1;
        assert!(n < 20, "it takes more than its share");
    };
    assert!((4..=10).contains(&n) && said.contains(&a_id) && said.contains("10.0 MiB"), "{n}: {said}");
    // All of its sessions, whatever they hold; they can be read, and work goes on in the last fifth.
    assert!(put(c, "old", "b", 1 << 20).1.contains(&a_id));
    assert_eq!(call(c, "POST", "sessions/old/fork", b"").0, 507);
    soon(|| exec(c, "old", "append /work/f +").is_ok());
    // A copy of somebody else's session is its own too.
    assert_eq!(call(c, "POST", "sessions/theirs/fork", b"").0, 507);
    // Not the other key's, nor what another key does with its own copy.
    assert_eq!(fill(o, "theirs", 2).0, 2);
    assert_eq!(call(o, "POST", "sessions/theirs/fork", b"{\"session_id\":\"copy\"}").0, 200);
    let disk = J::parse(call(o, "GET", "disk", b"").1.as_bytes()).unwrap();
    let held = |j: &J, id: &str| {
        j.get("keys").arr().iter().find(|k| k.get("key_id").str() == Some(id)).map(|k| k.get("stored_kib").u64().unwrap())
    };
    let before = held(&disk, &a_id).unwrap();
    assert!((4 * KIB..=10 * KIB).contains(&before), "{disk}");
    // It survives a restart.
    s.crash();
    start(&mut s, 0, 10);
    let (c, o) = (&mut s.client(), &mut Client::new(&addr, &other).unwrap());
    for i in 0..n {
        settled(c, &format!("a{i}"));
    }
    let look = |o: &mut Client| J::parse(call(o, "GET", "disk", b"").1.as_bytes()).unwrap();
    let disk = look(o);
    let after = held(&disk, &a_id).unwrap();
    assert!(after.abs_diff(before) <= KIB, "{before} before, {after} after: {disk}");
    assert!(put(c, "old", "b", 1 << 20).1.contains(&a_id));
    // Deleting makes room.
    for i in 0..n {
        assert_eq!(call(c, "DELETE", &format!("sessions/a{i}"), b"").0, 200);
    }
    soon(|| put(c, "old", "b", 1 << 20).0 == 200);
    assert_eq!(exec(c, "old", "cat /work/f").unwrap().1, "kept+");
    // A session whose origin is gone still holds what it shares: nobody gets around the limit by copying and deleting in turns.
    let mut last = "old".to_string();
    let mut round = 0;
    loop {
        if put(c, &last, &format!("r{round}"), 1 << 20).0 == 507 {
            break;
        }
        settled(c, &last);
        let next = format!("c{round}");
        if call(c, "POST", &format!("sessions/{last}/fork"), format!("{{\"session_id\":\"{next}\"}}").as_bytes()).0 == 507 {
            break;
        }
        assert_eq!(call(c, "DELETE", &format!("sessions/{last}"), b"").0, 200);
        (last, round) = (next, round + 1);
        assert!(round < 20, "it holds more than its share by copying");
    }
    control(&mut s);
}
#[test]
fn a_key_that_fills_its_share_delta() {
    key("keys-d", "delta");
}
#[test]
fn a_key_that_fills_its_share_tree() {
    key("keys-t", "tree");
}
/// A log can be cut only up to the oldest record that somebody still needs. A session that is not stored any more must not be the one
/// that needs it for ever, or its neighbours' records would fill the disk.
#[test]
fn a_full_session_does_not_hold_the_log() {
    let mut s = server("share-l", "delta", 8, 0);
    if s.mode == "tree" {
        return does_not_apply("a tree has no such log");
    }
    let c = &mut s.client();
    exec(c, "big", "append /work/f kept").unwrap();
    exec(c, "good", "append /work/f x").unwrap();
    fill(c, "big", 20);
    let much = "x".repeat(700_000);
    while exec(c, "big", &format!("append /work/x {much}")).is_ok() {}
    let log = |s: &Server| sizes(&s.dir).iter().filter(|f| f.0.starts_with("wal-0")).map(|f| f.1).sum::<u64>() >> 20;
    for _ in 0..60 {
        assert_eq!(put(c, "good", "same", 1 << 20).0, 200);
        // It tries again and again, too.
        assert!(exec(c, "big", "append /work/f lost").is_err());
    }
    let t0 = Instant::now();
    while log(&s) > 8 {
        assert!(t0.elapsed() < Duration::from_secs(8), "{} MiB of log: {:?}", log(&s), sizes(&s.dir));
        // Checkpoints are asked for as the log goes on.
        exec(c, "good", "append /work/f x").unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    s.crash();
    start(&mut s, 8, 0);
    let c = &mut s.client();
    assert_eq!(exec(c, "big", "cat /work/f").unwrap().1, "kept");
    assert_eq!(c.call("GET", "/v1/sessions/big/files?path=b0", b"").unwrap().1.len(), 1 << 20);
    // What it held after its last checkpoint counts as before.
    assert!(put(c, "big", "more", 1 << 20).1.contains("this session holds"));
}
/// The first state of a session can be beyond its share too (the first point of #209): it is refused like any other, and the session
/// may not hold the log because of it, or its neighbours' records would fill the disk. Refusing it while nothing of the session was
/// stored yet left a checkpoint with no state to fall back on, and 194 MiB of log (a review of #231). The state it was made with is
/// stored then. MiB of log, at most 8 if it is cut.
fn log_after_a_refused_first_state(name: &str, plant: Option<&str>) -> u64 {
    let mut s = Server::new(name, really("delta"));
    s.crash();
    s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
        c.args(["--session-stored-mib", "4"]).envs(plant.map(|p| (p, "1")));
    });
    let c = &mut s.client();
    exec(c, "good", "append /work/f x").unwrap();
    // Made by the command itself, as in the report: its first state holds 6 MiB, in one request of at most 8.
    let e = exec(c, "big", &format!("write /work/x {}", "x".repeat(6 << 20))).unwrap_err().to_string();
    assert!(e.contains("507") && e.contains("this session needs"), "{e}");
    let log = |s: &Server| sizes(&s.dir).iter().filter(|f| f.0.starts_with("wal-0")).map(|f| f.1).sum::<u64>() >> 20;
    for _ in 0..60 {
        assert_eq!(put(c, "good", "same", 1 << 20).0, 200);
    }
    let t0 = Instant::now();
    while log(&s) > 8 && t0.elapsed() < Duration::from_secs(8) {
        // Checkpoints are asked for as the log goes on.
        exec(c, "good", "append /work/f x").unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    let left = log(&s);
    s.crash();
    start(&mut s, 4, 0);
    let c = &mut s.client();
    assert_eq!(c.call("GET", "/v1/sessions/big/files?path=x", b"").unwrap().0, 404, "it was refused");
    assert_eq!(exec(c, "big", "append /work/f +").unwrap().0, 0);
    assert_eq!(exec(c, "good", "cat /work/f").unwrap().0, 0);
    left
}
#[test]
fn a_first_state_beyond_the_share_does_not_hold_the_log() {
    if really("delta") == "tree" {
        return does_not_apply("a tree has no such log");
    }
    let left = log_after_a_refused_first_state("share-first", None);
    assert!(left <= 8, "{left} MiB of log");
}
/// The control: refused without a state before it (PK_NOMADESTATE=1), the same session holds the log.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "the control, needs the feature hostile: check.sh, step controls")]
fn a_refused_first_state_without_one_before_it_is_noticed() {
    if really("delta") == "tree" {
        return does_not_apply("a tree has no such log");
    }
    let left = log_after_a_refused_first_state("share-first-c", Some("PK_NOMADESTATE"));
    assert!(left > 8, "the log was cut all the same: {left} MiB");
}

/// Whatever a session was made by, its first state is not acknowledged beyond the share and refused a request later (#209). What it is
/// told is so from the first command on, it can clean up, and a crash shows what was acknowledged and nothing else.
fn first_state(name: &str, mode: &'static str, session_mib: u32, key_mib: u32, needs: &str) {
    let mut s = server(name, mode, session_mib, key_mib);
    let much = format!("write /work/x {}", "x".repeat(6 << 20));
    let c = &mut s.client();
    exec(c, "parent", "append /work/p theirs").unwrap();
    for id in ["made", "again"] {
        assert_eq!(call(c, "POST", "sessions", format!("{{\"session_id\":\"{id}\",\"env\":{{\"E\":\"{id}\"}}}}").as_bytes()).0, 200);
    }
    assert_eq!(call(c, "POST", "sessions/parent/fork", b"{\"session_id\":\"copy\"}").0, 200);
    let refused = |c: &mut Client, id: &str| {
        for cmd in [&*much, "append /work/f lost"] {
            let said = exec(c, id, cmd).unwrap_err().to_string();
            assert!(said.contains("507") && said.contains(needs), "{id}: {said}");
        }
        assert!(stored_kib(c, id) <= 2 * KIB, "{id} holds {} KiB", stored_kib(c, id));
    };
    for id in ["big", "made", "copy"] {
        refused(c, id);
    }
    // Checkpoints of what was refused store what was there before, also when they come first after it.
    settled(c, "made");
    s.crash();
    start(&mut s, session_mib, key_mib);
    let c = &mut s.client();
    let get = |c: &mut Client, id: &str, f: &str| c.call("GET", &format!("/v1/sessions/{id}/files?path={f}"), b"").unwrap();
    for id in ["big", "made", "copy"] {
        for f in ["x", "f"] {
            assert_eq!(get(c, id, f).0, 404, "{id}: {f} was refused");
        }
    }
    assert_eq!(get(c, "copy", "p").1, b"theirs");
    // One that only its making is known of, after a start.
    refused(c, "again");
    for id in ["big", "made", "copy", "again"] {
        refused(c, id);
        // It can clean up, and what it is told then stays.
        assert_eq!(exec(c, id, "rm /work/x;rm /work/f;append /work/g kept").unwrap().0, 0, "{id}");
    }
    s.crash();
    start(&mut s, session_mib, key_mib);
    let c = &mut s.client();
    for id in ["big", "made", "copy", "again"] {
        assert_eq!((get(c, id, "x").0, get(c, id, "g").1), (404, b"kept".to_vec()), "{id}");
    }
    assert_eq!(get(c, "copy", "p").1, b"theirs");
    assert!(!log_of(&s.dir).contains("panicked"), "{}", log_of(&s.dir));
    // The control: without a limit the same command goes through.
    s.crash();
    start(&mut s, 0, 0);
    let c = &mut s.client();
    assert_eq!(exec(c, "big", &much).unwrap().0, 0, "something else refuses it");
}
#[test]
fn a_first_state_beyond_the_share_of_the_session() {
    first_state("share-1s", "delta", 4, 0, "this session needs");
}
#[test]
fn a_first_state_beyond_the_share_of_the_key() {
    first_state("share-1k", "delta", 0, 5, "the sessions of");
}
#[test]
fn a_first_state_beyond_the_share_tree() {
    first_state("share-1t", "tree", 4, 0, "this session needs");
}
