//! What a guest and a client can make the server write into its log. The log is on the host's disk and an operator reads it: one
//! machine that crashes in a loop may neither fill it nor hide the others in it. Once it was 25 GB a day.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// 1 MB in an hour is this much in the minute that all counts are for.
const MINUTE: usize = (1 << 20) / 60;

fn field(c: &mut Client, path: &str, a: &str, b: &str) -> u64 {
    let (st, j) = c.call("GET", path, b"").unwrap();
    assert_eq!(st, 200);
    let j = J::parse(&j).unwrap();
    let j = if a.is_empty() { &j } else { j.get(a) };
    j.get(b).u64().unwrap_or_else(|| panic!("no {b} in {j}"))
}
/// Ask for `cmd` again and again until `end`; how often it ran, how often it was refused with 429, the longest wait it was told.
fn insist(s: &Server, id: &str, cmd: &str, end: &AtomicBool) -> (u64, u64, u64) {
    let (mut c, mut n) = (s.client(), (0, 0, 0));
    let q = format!("{{\"command\":{},\"create_if_missing\":true}}", J::from(cmd));
    while !end.load(Relaxed) {
        let Ok((st, b)) = c.call("POST", &format!("/v1/sessions/{id}/exec"), q.as_bytes()) else {
            c = s.client();
            continue;
        };
        match st {
            429 => {
                // A key may only ask so often, and the neighbour has the same one.
                std::thread::sleep(Duration::from_millis(10));
                n.1 += 1;
                n.2 = n.2.max(J::parse(&b).unwrap().get("retry_after_s").u64().unwrap());
            }
            _ => n.0 += 1,
        }
    }
    n
}

#[test]
fn a_crash_loop_costs_a_few_lines_and_nobody_else() {
    let s = Server::new("log-loop", "delta");
    let mut c = s.client();
    for id in ["loop", "good"] {
        exec(&mut c, id, "append /work/f 1").unwrap();
    }
    let (end, before) = (AtomicBool::new(false), log_of(&s.dir).len());
    let (worst, done) = (AtomicU64::new(0), AtomicU64::new(0));
    let loops = std::thread::scope(|t| {
        let l = [t.spawn(|| insist(&s, "loop", "panic", &end)), t.spawn(|| insist(&s, "loop", "panic", &end))];
        t.spawn(|| {
            let mut c = s.client();
            while !end.load(Relaxed) {
                let t0 = Instant::now();
                assert_eq!(exec(&mut c, "good", "cat /work/f").unwrap().1, "1");
                worst.fetch_max(t0.elapsed().as_millis() as u64, Relaxed);
                done.fetch_add(1, Relaxed);
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        std::thread::sleep(Duration::from_secs(8));
        end.store(true, Relaxed);
        l.map(|l| l.join().unwrap())
    });
    let log = log_of(&s.dir)[before..].to_string();
    println!("ran, refused, longest wait: {loops:?}; the neighbour: {done:?} answers, slowest {worst:?} ms; log: {} bytes", log.len());
    // The attack happened, and whoever reads the log sees what and who it was.
    let crashes = field(&mut c, "/v1/sessions/loop", "session", "crashes");
    assert!(crashes >= 3, "{crashes}");
    assert_eq!(field(&mut c, "/v1/sessions/good", "session", "crashes"), 0);
    assert!(field(&mut c, "/api/console/stats", "", "crashes_total") >= crashes);
    assert!(log.contains("machine loop crashed"), "{log}");
    assert!(log.len() < MINUTE, "{} bytes in 8 s, {crashes} crashes; it ends with\n{}", log.len(), &log[log.len().saturating_sub(600)..]);
    // It is slowed down, more and more, and told for how long.
    assert!(loops.iter().any(|l| l.1 > 0), "{loops:?}");
    assert!(crashes < 40, "{crashes} crashes in 8 s");
    assert!(loops.iter().any(|l| l.2 >= 2), "{loops:?}");
    assert!(field(&mut c, "/v1/sessions/loop", "session", "rests_for_s") >= 1);
    assert!(done.load(Relaxed) > 50 && worst.load(Relaxed) < 2000, "{done:?} {worst:?}");
    // A wait ends, and nothing it had is lost. Going back needs no wait.
    let (st, _) = c.call("POST", "/v1/sessions/loop/undo", b"").unwrap();
    assert_ne!(st, 429);
    let t0 = Instant::now();
    while exec(&mut c, "loop", "cat /work/f").is_err() {
        assert!(t0.elapsed() < Duration::from_secs(35), "still refused");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The pause is no use if whoever sends enough at once gets past it.
#[test]
fn commands_of_the_same_moment_do_not_pass_the_pause() {
    let s = Server::new("log-burst", "delta");
    let mut c = s.client();
    exec(&mut c, "loop", "append /work/f 1").unwrap();
    let all = std::sync::Barrier::new(40);
    let go = || {
        let mut c = s.client();
        all.wait();
        let _ = exec(&mut c, "loop", "panic");
    };
    std::thread::scope(|t| (0..40).for_each(|_| _ = t.spawn(go)));
    let crashes = field(&mut c, "/v1/sessions/loop", "session", "crashes");
    assert!((4..10).contains(&crashes), "{crashes} of 40");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(exec(&mut c, "loop", "cat /work/f").unwrap().1, "1");
}

/// With many machines, each of which stays below its own limit.
#[test]
fn many_machines_that_crash_share_one_limit() {
    let (bytes, n) = crash_many("log-many", false);
    assert!(bytes < MINUTE, "{bytes} bytes in 6 s from {n} crashes");
}
/// The control of the test above: with the line written past the door (SNOWGLOB_SAY_ALL=1), as it once was, the same crashes fill more than
/// the log may have in a minute.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn without_the_door_many_crashes_fill_the_log() {
    let (bytes, n) = crash_many("log-many-control", true);
    assert!(bytes >= MINUTE, "the control: only {bytes} bytes in 6 s from {n} crashes");
}
/// Machines that crash, four at a time for 6 s: the bytes of the log they cost, and how many there were.
fn crash_many(name: &str, past_the_door: bool) -> (usize, u64) {
    let mut s = Server::new(name, "delta");
    if past_the_door {
        s.crash();
        s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
            c.env("SNOWGLOB_SAY_ALL", "1");
        });
    }
    let (end, before) = (AtomicBool::new(false), log_of(&s.dir).len());
    let n = AtomicU64::new(0);
    std::thread::scope(|t| {
        for w in 0..4 {
            let (s, end, n) = (&s, &end, &n);
            t.spawn(move || {
                let mut c = s.client();
                for i in 0.. {
                    if end.load(Relaxed) {
                        break;
                    }
                    if exec(&mut c, &format!("m{w}-{i}"), "panic").is_err() {
                        c = s.client();
                    }
                    n.fetch_add(1, Relaxed);
                }
            });
        }
        std::thread::sleep(Duration::from_secs(6));
        end.store(true, Relaxed);
    });
    let log = log_of(&s.dir)[before..].to_string();
    println!("{n:?} machines, {} bytes", log.len());
    assert!(n.load(Relaxed) > 200, "{n:?} are no attack");
    assert!(log.contains("machine m0-0 crashed"), "{log}");
    let bytes = log.len();
    if bytes >= MINUTE && !past_the_door {
        println!("it ends with\n{}", &log[log.len().saturating_sub(600)..]);
    }
    if !past_the_door {
        // What was left out is said at the latest when the server ends.
        // SAFETY: our own child.
        unsafe { libc::kill(s.child.id() as i32, libc::SIGTERM) };
        s.child.wait().unwrap();
        let log = log_of(&s.dir)[before..].to_string();
        assert!(log.contains(" more "), "{log}");
    }
    (bytes, n.load(Relaxed))
}

/// A guest that ends the whole process of its tenant makes a new one start. That costs lines and work, too, so it happens less and
/// less often, and the others don't notice.
#[test]
fn a_tenant_that_keeps_ending_starts_less_and_less_often() {
    let s = Server::new("log-worker", "multi");
    let key = |t: &str| {
        let d = snowglob_base_server::front::tenant_dir(&s.dir, t);
        std::fs::create_dir_all(&d).unwrap();
        let a = Auth::open(Some(&d), t, Limits { rps: 1e9, burst: 1e9, in_flight: 100, max_keys: 10 }).unwrap();
        let k = a.add("test", false, None).0;
        a.save().unwrap();
        k
    };
    let (bad, good) = (key("acme"), key("bolt"));
    let host = format!("127.0.0.1:{}", s.port);
    std::thread::sleep(Duration::from_millis(150));
    let mut g = Client::new(&host, &good).unwrap();
    exec(&mut g, "good", "append /work/f 1").unwrap();
    let kids = crate::children::children;
    let (t0, mut ended, mut served) = (Instant::now(), std::collections::HashSet::new(), 0);
    while t0.elapsed() < Duration::from_secs(9) {
        // Each worker of this tenant ends as soon as it has answered.
        if Client::new(&host, &bad).is_ok_and(|mut c| c.call("GET", "/v1/sessions", b"").is_ok_and(|r| r.0 == 200)) {
            served += 1;
        }
        for p in kids(s.child.id()).into_iter().flat_map(kids) {
            if std::fs::read_to_string(format!("/proc/{p}/cmdline")).unwrap_or_default().contains("acme") && ended.insert(p) {
                // SAFETY: a process this test started, found among the children of our own server.
                unsafe { libc::kill(p as i32, libc::SIGKILL) };
            }
        }
        assert_eq!(exec(&mut g, "good", "cat /work/f").unwrap().1, "1");
        std::thread::sleep(Duration::from_millis(20));
    }
    // After 0, 1, 3 and 7 s.
    let log = log_of(&s.dir);
    println!("{} workers ended, {served} answers, log: {} bytes", ended.len(), log.len());
    assert!((3..=5).contains(&ended.len()), "{} in 9 s", ended.len());
    assert!(log.contains("worker of tenant acme ended"), "{log}");
}
