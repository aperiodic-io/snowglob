//! A disk that fails, is full, is slow or lies. What was acknowledged is there, nothing is acknowledged before it is durable, and once
//! the disk is well again the server goes on without anybody's help.
use super::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};

mod each;
mod search;
use snowglob_storage::model;

const N: usize = 4;
/// What each session was asked to append, and whether that was acknowledged.
type Told = Vec<Vec<(u32, bool)>>;

fn with_failing_disk(name: &str, mode: &'static str) -> (Server, Failing) {
    let mut s = Server::new(name, really(mode));
    s.crash();
    let bad = Failing::new(&s.dir.with_extension("lib"));
    s.child = Server::start_with(&s.dir, s.port, s.mode, |c| bad.command(c));
    (s, bad)
}
/// Append numbers in every session until `end`. How long the slowest answer took, and how many calls were acknowledged.
fn append(s: &Server, told: &mut Told, end: Instant) -> (Duration, usize) {
    let (addr, key) = (format!("127.0.0.1:{}", s.port), &s.key);
    std::thread::scope(|t| {
        let one = |i: usize, told: &mut Vec<(u32, bool)>| {
            let (mut slowest, mut good) = (Duration::ZERO, 0);
            while Instant::now() < end {
                let k = told.len() as u32;
                let t0 = Instant::now();
                let r = Client::new(&addr, key).and_then(|mut c| exec(&mut c, &format!("s{i}"), &format!("append /work/f {k},")));
                slowest = slowest.max(t0.elapsed());
                let ok = r.is_ok_and(|r| r.0 == 0);
                good += ok as usize;
                told.push((k, ok));
                if !ok {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            (slowest, good)
        };
        let l: Vec<_> = told.iter_mut().enumerate().map(|(i, told)| t.spawn(move || one(i, told))).collect();
        l.into_iter().map(|h| h.join().unwrap()).fold((Duration::ZERO, 0), |a, b| (a.0.max(b.0), a.1 + b.1))
    })
}
/// It acknowledges again. How fast is a matter of the host: more than 20 in 300 ms was too much to ask of a busy one.
fn goes_on(s: &Server, told: &mut Told) {
    let (t0, mut good) = (Instant::now(), 0);
    while good <= 20 {
        assert!(t0.elapsed() < Duration::from_secs(20), "{good} acknowledged since the disk is well: {}", log_of(&s.dir));
        good += append(s, told, after(300)).1;
    }
}
fn check(s: &Server, told: &Told) {
    for (i, told) in told.iter().enumerate() {
        // Refusals are quick, and those just before this may have used up what the key may ask in a second.
        let read = (0..50).find_map(|_| match exec(&mut s.client(), &format!("s{i}"), "cat /work/f") {
            Err(e) if e.to_string().contains("rate limit") => {
                std::thread::sleep(Duration::from_millis(100));
                None
            }
            r => Some(r.unwrap().1),
        });
        right(&read.expect("still too many requests"), told, &format!("s{i}"));
    }
}
fn after(ms: u64) -> Instant {
    Instant::now() + Duration::from_millis(ms)
}
fn healthy(s: &Server) {
    let t0 = Instant::now();
    assert_eq!(s.client().call("GET", "/healthz", b"").unwrap().0, 200);
    assert!(t0.elapsed() < Duration::from_secs(1), "the server itself took {:?}", t0.elapsed());
}

fn fails_and_gets_well(name: &str, mode: &'static str) {
    if !fail::POSSIBLE {
        return does_not_apply("a static server takes no faults");
    }
    let (mut s, bad) = with_failing_disk(name, mode);
    let mut told: Told = vec![vec![]; N];
    while told.iter().flatten().filter(|t| t.1).count() <= 20 {
        append(&s, &mut told, after(300));
    }
    // Longer than a request waits for it, and then short failures now and then.
    for ms in [7000, 300, 300] {
        bad.set(Call::Write, 1);
        bad.set(Call::Sync, 1);
        // What is under way may have been written before.
        std::thread::sleep(Duration::from_millis(50));
        let (slowest, good) = append(&s, &mut told, after(ms));
        assert_eq!(good, 0, "acknowledged, and nothing can have been written");
        assert!(slowest < Duration::from_secs(12), "an answer took {slowest:?}");
        healthy(&s);
        bad.set(Call::Write, 0);
        bad.set(Call::Sync, 0);
        let t0 = Instant::now();
        // Each refusal once, with the times of its first and its last.
        let mut why: Vec<(String, u128, u128)> = vec![];
        while let Err(e) = exec(&mut s.client(), "s0", "cat /work/f") {
            let (e, at) = (e.to_string(), t0.elapsed().as_millis());
            match why.last_mut() {
                Some(w) if w.0 == e => w.2 = at,
                _ => why.push((e, at, at)),
            }
            assert!(at < 5000, "the disk is well again, the server is not: {why:?}\n{}", log_of(&s.dir));
            std::thread::sleep(Duration::from_millis(20));
        }
        check(&s, &told);
        goes_on(&s, &mut told);
        check(&s, &told);
    }
    let log = log_of(&s.dir);
    assert!(log.contains("nothing is acknowledged") && log.contains("goes on"), "an operator learns nothing: {log}");
    // Some fail, and the server is killed in the middle of it.
    for round in 0..4 {
        bad.set(Call::Write, 30);
        bad.set(Call::Sync, 8);
        append(&s, &mut told, after(400));
        if round % 2 == 0 {
            bad.set(Call::Sync, 1);
            append(&s, &mut told, after(100));
        }
        s.crash();
        bad.set(Call::Write, 0);
        bad.set(Call::Sync, 0);
        s.child = Server::start_with(&s.dir, s.port, s.mode, |c| bad.command(c));
        check(&s, &told);
    }
    let failed = [Call::Write, Call::Sync].map(|c| bad.count(c).1);
    assert!(failed.iter().sum::<u64>() > 10, "the disk hardly failed: {failed:?}");
    assert!(!log_of(&s.dir).contains("panicked"), "a panic");
}
#[test]
fn a_disk_fails_and_gets_well_delta() {
    fails_and_gets_well("disk-d", "delta");
}
#[test]
fn a_disk_fails_and_gets_well_tree() {
    fails_and_gets_well("disk-t", "tree");
}

/// The disk stalls, and so much waits for it that the memory for that is full. Then who wants to store something waits, but nobody
/// else: a load balancer that gets no answer from /healthz takes the server away from all of its clients.
#[test]
fn who_stores_nothing_waits_for_nobody() {
    if !fail::POSSIBLE {
        return does_not_apply("a static server takes no faults");
    }
    let (mut s, bad) = with_failing_disk("held", "delta");
    if s.mode == "tree" {
        // Its size is fixed when it is made, and the usual one has no room for so much.
        s.crash();
        std::fs::remove_dir_all(s.dir.join("store")).unwrap();
        // And the mark that there was one, or the start refuses a store that is missing, as it should.
        std::fs::remove_file(s.dir.join("has-store")).unwrap();
        s.child = Server::start_with(&s.dir, s.port, s.mode, |c| bad.command(c.env("STORE_MIB", "1024")));
    }
    for i in 0..21 {
        assert_eq!(exec(&mut s.client(), &format!("s{i}"), "append /work/f mine").unwrap().0, 0);
    }
    // One key may have 64 requests under way, which is a little less than the memory there is. So this takes two.
    let l = Limits { rps: 1e9, burst: 1e9, in_flight: 1000, max_keys: 10 };
    let a = Auth::open(Some(&s.dir), "local", l).unwrap();
    let other = a.add("other", false, None).0;
    a.save().unwrap();
    let addr = format!("127.0.0.1:{}", s.port);
    let keys = [&*other, &*s.key];
    bad.set(Call::Slow, 6000);
    let data = vec![b'x'; 1_000_000];
    // What a key may ask in a second is not what this is about.
    let ask = |key: &str, method: &str, path: &str, body: &[u8]| loop {
        let t0 = Instant::now();
        match Client::new(&addr, key).unwrap().call(method, path, body).unwrap().0 {
            429 => std::thread::sleep(Duration::from_millis(100)),
            st => return (st, t0.elapsed()),
        }
    };
    let waits = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|t| {
        for i in 0..90 {
            let (ask, data, keys) = (&ask, &data, &keys);
            t.spawn(move || assert_eq!(ask(keys[i % 2], "PUT", &format!("/v1/sessions/s{}/files?path=big{i}", i % 20), data).0, 200));
            std::thread::sleep(Duration::from_millis(15));
        }
        // These come when nothing more fits.
        for i in 0..4 {
            let (ask, waits, keys) = (&ask, &waits, &keys);
            t.spawn(move || {
                assert_eq!(ask(keys[i % 2], "POST", "/v1/sessions", format!("{{\"session_id\":\"new{i}\"}}").as_bytes()).0, 200);
                waits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            });
        }
        std::thread::sleep(Duration::from_millis(500));
        let (mut slowest, t0) = ((Duration::ZERO, ""), Instant::now());
        while t0.elapsed() < Duration::from_secs(2) {
            for (what, path) in [("health", "/healthz"), ("the list", "/v1/sessions"), ("a file", "/v1/sessions/s20/files?path=f")] {
                let (st, took) = ask(&s.key, "GET", path, b"");
                slowest = slowest.max((took, what));
                assert_eq!(st, 200, "{what}");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let through = waits.load(std::sync::atomic::Ordering::Relaxed);
        bad.set(Call::Slow, 0);
        println!("slowest {slowest:?}");
        assert_eq!(through, 0, "the disk was not slow enough: this shows nothing");
        assert!(slowest.0 < Duration::from_secs(1), "{slowest:?}");
    });
}

/// The ports of a copy are open before its record is on the disk. If that fails, its client hears 507, and nobody would ever close them.
/// What cleans up is the same for both stores.
#[test]
fn a_fork_that_is_not_stored_leaves_no_ports() {
    if really("delta") == "tree" {
        return super::does_not_apply("the moment at which the records are stored can't be found from outside");
    }
    let (s, bad) = with_failing_disk("forkports", "delta");
    assert_eq!(exec(&mut s.client(), "a", "append /work/f 1,; serve 7777").unwrap().0, 0);
    let before = listening(s.child.id());
    // First the state that the copies share is stored, with some flushes, then their records. The disk takes nothing more after one flush,
    // after two and so on, until it is the records that fail.
    for n in 1..10 {
        bad.set(Call::After, n);
        let (code, b) = s.client().call("POST", "/v1/sessions/a/fork", b"{\"count\":3}").unwrap();
        bad.set(Call::After, 0);
        bad.set(Call::Write, 0);
        println!("{n}: {code} {}", String::from_utf8_lossy(&b));
        let b = String::from_utf8_lossy(&b).into_owned();
        assert!(code == 507, "the disk failed too late, {n}: {code} {b}");
        let t0 = Instant::now();
        while listening(s.child.id()) != before {
            assert!(t0.elapsed() < Duration::from_secs(5), "{b}: open: {:?}, before the fork {before:?}", listening(s.child.id()));
            std::thread::sleep(Duration::from_millis(20));
        }
        healthy(&s);
        if b.contains("could not be stored; nothing") {
            return;
        }
    }
    panic!("it never failed at the records");
}
/// The control of the test above: copies that are only forgotten when their records fail (PK_FORKKEEPS=1), as point 5 of the second
/// outside review found it, leave their ports open, and the test says so. It runs again in a child, whose server takes the switch.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn without_the_deletion_a_fork_leaves_its_ports() {
    if really("delta") == "tree" {
        return super::does_not_apply("the test it controls doesn't apply with tree");
    }
    let run = |fault: bool| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if fault {
            c.env("PK_FORKKEEPS", "1");
        }
        let out = c.args(["--exact", "disk::a_fork_that_is_not_stored_leaves_no_ports"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        println!("{fault}: {}", text.lines().find(|l| l.contains("panicked") || l.contains("test result")).unwrap_or(""));
        (out.status.success() && text.contains("1 passed"), text.contains("open: "))
    };
    assert_eq!(run(false), (true, false), "without the fault");
    assert_eq!(run(true), (false, true), "with it");
}
/// "There is no such session" is an answer too: whoever hears it takes a deletion for done, and after a crash the session would be back.
fn deletion(name: &str, mode: &'static str) {
    let (mut s, bad) = with_failing_disk(name, mode);
    for n in ["a", "b"] {
        assert_eq!(exec(&mut s.client(), n, "append /work/f 1,").unwrap().0, 0);
    }
    bad.set(Call::Write, 1);
    bad.set(Call::Sync, 1);
    std::thread::sleep(Duration::from_millis(50));
    let ask = |s: &Server, how: &str, path: &str| {
        let (code, b) = s.client().call(how, path, b"").unwrap();
        (code, String::from_utf8_lossy(&b).into_owned())
    };
    // Two at once: the second finds a machine that is deleted already, and must not say so either.
    let both = std::thread::scope(|t| {
        let l = [0, 1].map(|_| t.spawn(|| ask(&s, "DELETE", "/v1/sessions/a").0));
        l.map(|h| h.join().unwrap())
    });
    assert_eq!(both, [507, 507], "nothing can have been stored");
    for (how, path) in [("DELETE", "/v1/sessions/a"), ("GET", "/v1/sessions/a/files?path=f"), ("GET", "/v1/sessions")] {
        let (code, b) = ask(&s, how, path);
        assert_eq!(code, 507, "{how} {path} tells of a deletion that is not on the disk: {b}");
    }
    // The others are not held up by it, and a name that never was is not there.
    healthy(&s);
    assert_eq!(ask(&s, "GET", "/v1/sessions/b/files?path=f").0, 200);
    assert_eq!(ask(&s, "DELETE", "/v1/sessions/never").0, 404);
    bad.set(Call::Write, 0);
    bad.set(Call::Sync, 0);
    let t0 = Instant::now();
    while ask(&s, "DELETE", "/v1/sessions/a").0 != 404 {
        assert!(t0.elapsed() < Duration::from_secs(5), "the disk is well again: {}", log_of(&s.dir));
        std::thread::sleep(Duration::from_millis(20));
    }
    // Killed at that very moment.
    s.crash();
    s.restart();
    let l = ask(&s, "GET", "/v1/sessions").1;
    assert!(!l.contains("\"a\"") && l.contains("\"b\""), "a deleted session is back: {l}");
}
/// A copy whose deletion is not on the disk yet comes back after a crash, so what it was made from may not go before. It did: the copy
/// was "damaged" then, though it was never deleted, its name was taken, and no copy that nobody needs was cleared away any more.
fn deleted_too_early(name: &str, mode: &'static str) {
    let (mut s, bad) = with_failing_disk(name, mode);
    assert_eq!(exec(&mut s.client(), "a", "append /work/f 1,").unwrap().0, 0);
    let ask = |s: &Server, how: &str, path: &str, body: &str| {
        let (code, b) = s.client().call(how, &format!("/v1/sessions/{path}"), body.as_bytes()).unwrap();
        (code, String::from_utf8_lossy(&b).into_owned())
    };
    let r = ask(&s, "POST", "a/fork", "{\"session_id\":\"copy\"}");
    assert_eq!(r.0, 200, "{}", r.1);
    bad.set(Call::Write, 1);
    bad.set(Call::Sync, 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(ask(&s, "DELETE", "copy", "").0, 507, "nothing can have been stored");
    // Once a second the server looks for copies that nobody needs.
    std::thread::sleep(Duration::from_millis(2500));
    s.crash();
    bad.set(Call::Write, 0);
    bad.set(Call::Sync, 0);
    s.restart();
    let r = exec(&mut s.client(), "copy", "cat /work/f").unwrap();
    assert_eq!((r.0, r.1.as_str()), (0, "1,"), "{}", log_of(&s.dir));
    // And now it can go, for good.
    assert_eq!(ask(&s, "DELETE", "copy", "").0, 200);
    s.crash();
    s.restart();
    assert_eq!(ask(&s, "GET", "copy", "").0, 404);
}
#[test]
fn a_copy_that_is_not_deleted_yet_keeps_its_template_delta() {
    deleted_too_early("early-d", "delta");
}
#[test]
fn a_copy_that_is_not_deleted_yet_keeps_its_template_tree() {
    deleted_too_early("early-t", "tree");
}
#[test]
fn a_deletion_is_told_when_it_is_stored_delta() {
    deletion("gone-d", "delta");
}
#[test]
fn a_deletion_is_told_when_it_is_stored_tree() {
    deletion("gone-t", "tree");
}

/// The last thing that was acknowledged is gone from the log, and nothing stands behind it that could tell. After a pause a second file
/// can. The control: without that file the server starts, and the work is missing without a word.
fn the_last_batch_is_missed(name: &str, mode: &'static str) {
    if really(mode) == "tree" {
        return super::does_not_apply("the store has no such log");
    }
    let mut s = Server::new(name, mode);
    let mut told: Told = vec![vec![]; N];
    append(&s, &mut told, after(200));
    std::thread::sleep(Duration::from_millis(1500));
    let logs = |s: &Server| {
        let mut l: Vec<_> = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.path()).collect();
        l.retain(|p| p.file_name().unwrap().to_str().unwrap().starts_with("wal-0"));
        l.sort();
        l
    };
    let written = |b: &[u8]| b.iter().rposition(|x| *x != 0).map_or(0, |n| n + 1);
    let files = |s: &Server| {
        let mut l: Vec<_> =
            std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| (e.file_name(), e.metadata().map(|m| m.len()).ok())).collect();
        l.retain(|f| f.0.to_str().unwrap().starts_with("s-"));
        l.sort();
        l
    };
    // The file of a session says how far the log was, too. So none may be written after the last command, or the control finds that out as
    // well. That command is what makes the server write one if the session has done enough by then; right after that it has not.
    let mut tries = 0;
    let (log, at, g) = loop {
        let (log, sessions) = (logs(&s).pop().unwrap(), files(&s));
        let at = written(&std::fs::read(&log).unwrap());
        assert_eq!(exec(&mut s.client(), "s0", &format!("append /work/g{tries} last")).unwrap().0, 0);
        std::thread::sleep(Duration::from_millis(1500));
        if files(&s) == sessions {
            break (log, at, format!("cat /work/g{tries}"));
        }
        tries += 1;
        assert!(tries < 5, "each command makes the server write the session's file");
    };
    s.crash();
    // With it goes what the server itself may have written since then.
    logs(&s).into_iter().filter(|l| *l > log).for_each(|l| std::fs::remove_file(l).unwrap());
    let mut b = std::fs::read(&log).unwrap();
    assert!(written(&b) > at, "the last one is in another file");
    b[at..].fill(0);
    std::fs::write(&log, b).unwrap();
    let before = everything(&s.dir);
    let start = || Command::new("timeout").arg("3").arg(Server::binary()).arg(&s.dir).arg(s.port.to_string()).arg(s.mode).output().unwrap();
    let o = start();
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && o.status.code() != Some(124) && e.contains("damaged"), "{:?} {e}", o.status);
    assert!(everything(&s.dir) == before, "it changed something");
    std::fs::remove_file(s.dir.join("wal-end")).unwrap();
    s.restart();
    let r = exec(&mut s.client(), "s0", &g);
    assert!(r.is_ok_and(|r| !r.1.contains("last")) && !log_of(&s.dir).contains("damaged"), "the control shows nothing");
}
#[test]
fn the_last_batch_is_missed_delta() {
    the_last_batch_is_missed("last-d", "delta");
}

/// The disk confirmed the file of a session and lost it, and the log before it is gone, since it was not needed any more. The session
/// must not be replaced by an empty one, or by an older one, without its client hearing of it. All others work.
#[test]
fn a_session_whose_file_is_lost_says_so() {
    if really("delta") == "tree" {
        return super::does_not_apply("the store has no such files");
    }
    for how in ["empty", "gone", "older"] {
        let mut s = Server::new(&format!("lost-{how}"), "delta");
        let raw = |s: &Server, m: &str, p: &str, b: &str| {
            let (st, b) = s.client().call(m, &format!("/v1/sessions{p}"), b.as_bytes()).unwrap();
            (st, String::from_utf8(b).unwrap())
        };
        let segments = |s: &Server| {
            let l = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap());
            l.filter(|n| n.starts_with("wal-0")).min().unwrap()
        };
        // So much is written by others that what the log had of `a` is dropped.
        let others = |s: &Server| {
            let (first, t0) = (segments(s), Instant::now());
            for i in 0.. {
                assert!(t0.elapsed() < Duration::from_secs(60), "the log is never cut");
                exec(&mut s.client(), "b", &format!("append /work/f {i},")).unwrap();
                if i % 50 == 0 {
                    raw(s, "POST", "/b/park", "");
                    if segments(s) != first {
                        break;
                    }
                }
            }
        };
        let files = |s: &Server| {
            let mut l: Vec<_> = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.path()).collect();
            l.retain(|p| p.file_name().unwrap().to_str().unwrap().starts_with("s-"));
            l
        };
        let mut of_a = vec![];
        for k in ["one", "two"] {
            exec(&mut s.client(), "a", &format!("append /work/f {k},")).unwrap();
            raw(&s, "POST", "/a/park", "");
            let t0 = Instant::now();
            while files(&s).is_empty() || k == "two" && files(&s).contains(&of_a[0]) {
                assert!(t0.elapsed() < Duration::from_secs(20), "it is never stored");
            }
            of_a.push(files(&s).remove(0));
            std::fs::copy(&of_a[of_a.len() - 1], s.dir.with_extension(k)).unwrap();
        }
        others(&s);
        others(&s);
        s.crash();
        let now = files(&s).into_iter().find(|p| p.with_extension("") == of_a[1].with_extension("")).unwrap();
        match how {
            "empty" => std::fs::write(&now, "").unwrap(),
            "gone" => std::fs::remove_file(&now).unwrap(),
            _ => drop(std::fs::copy(s.dir.with_extension("one"), &now).unwrap()),
        }
        for round in 0..3 {
            s.restart();
            let e = exec(&mut s.client(), "a", "cat /work/f").map_err(|e| e.to_string());
            assert!(e.as_ref().is_err_and(|e| e.contains("damaged")), "{how} {round}: {e:?} {}", log_of(&s.dir));
            assert_eq!((raw(&s, "GET", "/a", "").0, raw(&s, "POST", "", "{\"session_id\":\"a\"}").0), (409, 409));
            assert!(raw(&s, "GET", "", "").1.contains("\"damaged\":[\"a\"]"));
            assert!(exec(&mut s.client(), "b", "cat /work/f").unwrap().1.starts_with("0,"));
            // It is still known after as much again was written: the log is not cut past `a` any more, since a damaged session's
            // files are left alone, and so is what completes them (a_damaged_session_keeps_what_the_log_has_of_it).
            for i in 0..200 {
                exec(&mut s.client(), "b", &format!("append /work/g {i},")).unwrap();
            }
            raw(&s, "POST", "/b/park", "");
            s.crash();
        }
        // What can be done, each tried with the same damaged directory.
        let all = s.dir.with_extension("copy");
        let copy = |from: &std::path::Path, to: &std::path::Path| {
            let _ = std::fs::remove_dir_all(to);
            assert!(Command::new("cp").arg("-a").arg(from).arg(to).status().unwrap().success());
        };
        copy(&s.dir, &all);
        // The file is put back.
        std::fs::copy(s.dir.with_extension("two"), &now).unwrap();
        s.restart();
        assert_eq!(exec(&mut s.client(), "a", "cat /work/f").unwrap().1, "one,two,");
        s.crash();
        copy(&all, &s.dir);
        // The operator goes on with what there is.
        s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
            c.arg("--accept-loss");
        });
        for _ in 0..2 {
            assert_eq!(exec(&mut s.client(), "a", "cat /work/f").unwrap().1, if how == "older" { "one," } else { "" });
            assert!(!raw(&s, "GET", "", "").1.contains("\"damaged\""));
            s.crash();
            // And from then on without being told so.
            s.restart();
        }
        s.crash();
        copy(&all, &s.dir);
        // The client gives it up.
        s.restart();
        assert_eq!(raw(&s, "DELETE", "/a", "").0, 200);
        assert_eq!(raw(&s, "GET", "/a", "").0, 404);
        exec(&mut s.client(), "a", "append /work/f new,").unwrap();
        s.crash();
        s.restart();
        assert_eq!(exec(&mut s.client(), "a", "cat /work/f").unwrap().1, "new,");
        assert!(!raw(&s, "GET", "", "").1.contains("\"damaged\""));
        for k in ["one", "two"] {
            let _ = std::fs::remove_file(s.dir.with_extension(k));
        }
        let _ = std::fs::remove_dir_all(all);
    }
}

/// A session that a start finds damaged keeps what the log has of it. One read of its file was stale (all zeros), so the start refuses
/// it and leaves the file alone under another name. Until 30 December 2026 the log was cut past it anyway, since only sessions that run
/// held the log: when the file came back (put back by hand, or its new name lost with the power), the session opened without what it
/// had been told was stored after the file. Found by each.rs (Stale, a read of a checkpoint).
#[test]
fn a_damaged_session_keeps_what_the_log_has_of_it() {
    if really("delta") == "tree" {
        return super::does_not_apply("the store has no such files");
    }
    let mut s = Server::new("damaged-log", "delta");
    let raw = |s: &Server, m: &str, p: &str| s.client().call(m, &format!("/v1/sessions{p}"), b"").unwrap().0;
    let files = |s: &Server| {
        let mut l: Vec<_> = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.path()).collect();
        l.retain(|p| p.file_name().unwrap().to_str().unwrap().starts_with("s-"));
        l
    };
    let segments = |s: &Server| {
        let l = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap());
        l.filter(|n| n.starts_with("wal-0")).min().unwrap()
    };
    // Another session writes until the log is cut past `past`, or `most` times: how often it wrote.
    let others = |s: &Server, past: &str, most: u64| {
        let t0 = Instant::now();
        for i in 0..most {
            assert!(t0.elapsed() < Duration::from_secs(120), "too slow");
            exec(&mut s.client(), "b", &format!("append /work/f {i},")).unwrap();
            if i % 50 == 0 {
                raw(s, "POST", "/b/park");
                if *segments(s) > *past {
                    return i;
                }
            }
        }
        most
    };
    exec(&mut s.client(), "a", "append /work/f one,").unwrap();
    raw(&s, "POST", "/a/park");
    let t0 = Instant::now();
    while files(&s).is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(20), "it is never stored");
    }
    let file = files(&s).remove(0);
    // Nothing of `a` from before its file is in the log any more.
    let now = {
        let l = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap());
        l.filter(|n| n.starts_with("wal-0")).max().unwrap()
    };
    let took = others(&s, &now, 100_000);
    assert!(took < 100_000, "the log is never cut");
    // Told, and in the log only.
    exec(&mut s.client(), "a", "append /work/f two,").unwrap();
    s.crash();
    let newest = {
        let l = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap());
        l.filter(|n| n.starts_with("wal-0")).max().unwrap()
    };
    let kept = std::fs::read(&file).unwrap();
    // As a stale read gives it: zeros.
    std::fs::write(&file, vec![0; kept.len()]).unwrap();
    s.restart();
    assert!(exec(&mut s.client(), "a", "cat /work/f").is_err_and(|e| e.to_string().contains("damaged")), "{}", log_of(&s.dir));
    // As much again, and more: so far the log would be cut beyond where `two` was, if `a` didn't hold it.
    others(&s, &newest, 3 * took + 100);
    s.crash();
    // The file is there again as it was, under its name.
    for p in files(&s).into_iter().filter(|p| p.with_extension("") == file.with_extension("")) {
        std::fs::remove_file(p).unwrap();
    }
    std::fs::write(&file, &kept).unwrap();
    s.restart();
    let now = exec(&mut s.client(), "a", "cat /work/f").map(|r| r.1).map_err(|e| e.to_string());
    assert!(
        now.as_deref() == Ok("one,two,") || now.as_ref().is_err_and(|e| e.contains("damaged")),
        "the session opened without what it was told was stored: {now:?}"
    );
    assert_eq!(now.as_deref(), Ok("one,two,"), "its file is back, and the log still has the rest");
}

/// The same for a session whose file is read but whose records can't be taken at a start (planted: as with a fault of the decoder that a
/// later version repairs). Its records after the file complete it: each image adds the pages it changed. The log must keep all of them,
/// not only those from its last record on, or the session opens without some of what it was told was stored.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn a_session_that_fails_to_open_keeps_what_completes_its_file() {
    if really("delta") == "tree" {
        return super::does_not_apply("the store has no such files");
    }
    let mut s = Server::new("fails-to-open", "delta");
    let raw = |s: &Server, m: &str, p: &str| s.client().call(m, &format!("/v1/sessions{p}"), b"").unwrap().0;
    let segments = |s: &Server| -> Vec<String> {
        let mut l: Vec<_> = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        l.retain(|n| n.starts_with("wal-0"));
        l.sort();
        l
    };
    let files =
        |s: &Server| std::fs::read_dir(&s.dir).unwrap().flatten().filter(|e| e.file_name().to_str().unwrap().starts_with("s-")).count();
    // Another session writes until the oldest segment is past `past`, or `most` times: how often it wrote.
    let others = |s: &Server, past: &str, most: u64| {
        let t0 = Instant::now();
        for i in 0..most {
            assert!(t0.elapsed() < Duration::from_secs(180), "too slow");
            exec(&mut s.client(), "b", &format!("append /work/f {i},")).unwrap();
            if i % 50 == 0 {
                raw(s, "POST", "/b/park");
                if *segments(s)[0] > *past {
                    return i;
                }
            }
        }
        most
    };
    exec(&mut s.client(), "a", "append /work/f one,").unwrap();
    raw(&s, "POST", "/a/park");
    let t0 = Instant::now();
    while files(&s) == 0 {
        assert!(t0.elapsed() < Duration::from_secs(20), "it is never stored");
    }
    // After the file, in the log only: `two` in one segment, `three` in a later one.
    exec(&mut s.client(), "a", "append /work/f two,").unwrap();
    let two = segments(&s).last().unwrap().clone();
    let t0 = Instant::now();
    let mut i = 0;
    while *segments(&s).last().unwrap() == two {
        assert!(t0.elapsed() < Duration::from_secs(120), "the log never gets a new segment");
        exec(&mut s.client(), "b", &format!("append /work/f {i},")).unwrap();
        i += 1;
    }
    exec(&mut s.client(), "a", "append /work/f three,").unwrap();
    s.crash();
    s.restart_with(|c| {
        c.env("SNOWGLOB_PLANT_OPEN_FAILS", "a");
    });
    assert!(exec(&mut s.client(), "a", "cat /work/f").is_err_and(|e| e.to_string().contains("damaged")), "{}", log_of(&s.dir));
    // So much that the segment of `two` would go, if `a` didn't hold it.
    others(&s, &two, 20_000);
    s.crash();
    // Its records can be taken again.
    s.restart();
    let now = exec(&mut s.client(), "a", "cat /work/f").map(|r| r.1).map_err(|e| e.to_string());
    assert!(
        now.as_deref() == Ok("one,two,three,") || now.as_ref().is_err_and(|e| e.contains("damaged")),
        "the session opened without some of what it was told was stored: {now:?}"
    );
    assert_eq!(now.as_deref(), Ok("one,two,three,"), "its records are back, and the log still has all of them");
}

/// The same with `--store tree`: contents that only one session has, or the copy that it is based on, can't be read. Its name stays taken, nothing
/// that it needs is given up, and with the contents back it is as it was. All others work.
#[test]
fn a_session_whose_pages_are_lost_says_so_tree() {
    for of in ["a", "fork"] {
        let mut s = Server::new(&format!("pages-{of}"), "tree");
        let raw = |s: &Server, m: &str, p: &str, b: &str| {
            let (st, b) = s.client().call(m, &format!("/v1/sessions{p}"), b.as_bytes()).unwrap();
            (st, String::from_utf8(b).unwrap())
        };
        const MARK: &str = "nobody-else-says-this";
        exec(&mut s.client(), "b", "append /work/f fine").unwrap();
        if of == "fork" {
            exec(&mut s.client(), "first", &format!("append /work/f {MARK}")).unwrap();
            assert!(raw(&s, "POST", "/first/fork", "{\"session_id\":\"a\"}").0 < 300);
            assert_eq!(raw(&s, "DELETE", "/first", "").0, 200);
        } else {
            exec(&mut s.client(), "a", &format!("append /work/f {MARK}")).unwrap();
        }
        // Until SUPER says that it was stored, lost contents look like those of a write that was under way.
        std::thread::sleep(Duration::from_millis(300));
        s.crash();
        let data = s.dir.join("store/data");
        let good = std::fs::read(&data).unwrap();
        let mut bad = good.clone();
        let mut n = 0;
        for p in bad.chunks_mut(4096).filter(|p| p.windows(MARK.len()).any(|w| w == MARK.as_bytes())) {
            p[4000] ^= 1;
            n += 1;
        }
        assert!(n > 0, "the text is nowhere");
        std::fs::write(&data, &bad).unwrap();
        for round in 0..3 {
            s.restart();
            let e = exec(&mut s.client(), "a", "cat /work/f").map_err(|e| e.to_string());
            assert!(e.as_ref().is_err_and(|e| e.contains("damaged")), "{of} {round}: {e:?} {}", log_of(&s.dir));
            assert_eq!((raw(&s, "GET", "/a", "").0, raw(&s, "POST", "", "{\"session_id\":\"a\"}").0), (409, 409));
            assert!(raw(&s, "GET", "", "").1.contains("\"damaged\":[\"a\"]"));
            assert_eq!(exec(&mut s.client(), "b", "cat /work/f").unwrap().1, "fine");
            // Once a second the server gives up copies that nobody needs.
            std::thread::sleep(Duration::from_millis(1500));
            s.crash();
        }
        let all = s.dir.with_extension("copy");
        let copy = |from: &std::path::Path, to: &std::path::Path| {
            let _ = std::fs::remove_dir_all(to);
            assert!(Command::new("cp").arg("-a").arg(from).arg(to).status().unwrap().success());
        };
        copy(&s.dir, &all);
        // The contents are put back.
        for (i, (g, b)) in good.chunks(4096).zip(bad.chunks(4096)).enumerate().filter(|x| x.1 .0 != x.1 .1) {
            assert_ne!(g, b);
            std::os::unix::fs::FileExt::write_all_at(&std::fs::File::options().write(true).open(&data).unwrap(), g, i as u64 * 4096)
                .unwrap();
        }
        s.restart();
        assert_eq!(exec(&mut s.client(), "a", "cat /work/f").unwrap().1, MARK, "{of}");
        s.crash();
        // The operator goes on without it, once and for all; and the client gives it up.
        for accept in [true, false] {
            copy(&all, &s.dir);
            s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
                if accept {
                    c.arg("--accept-loss");
                }
            });
            if !accept {
                assert_eq!(raw(&s, "DELETE", "/a", "").0, 200);
            }
            assert_eq!(raw(&s, "GET", "/a", "").0, 404);
            for _ in 0..2 {
                exec(&mut s.client(), "a", "append /work/f new,").unwrap();
                s.crash();
                s.restart();
                assert!(!raw(&s, "GET", "", "").1.contains("\"damaged\""));
            }
            assert_eq!(exec(&mut s.client(), "a", "cat /work/f").unwrap().1, "new,new,", "{of}, accepted: {accept}");
            s.crash();
        }
        let _ = std::fs::remove_dir_all(all);
    }
}
/// A store that lost a file is refused, and nothing new is put beside it or in its place.
#[test]
fn a_store_without_one_of_its_files_is_left_alone_tree() {
    for lost in ["SUPER", "END", "data", "log-0", "log-1", ""] {
        let mut s = Server::new("store-lost", "tree");
        exec(&mut s.client(), "a", "append /work/f one").unwrap();
        s.crash();
        let p = s.dir.join("store").join(lost);
        if lost.is_empty() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) }.unwrap();
        let names = || {
            let l = [s.dir.clone(), s.dir.join("store")].into_iter().filter_map(|d| std::fs::read_dir(d).ok());
            let mut l: Vec<_> = l.flatten().flatten().map(|e| e.path()).collect();
            l.sort();
            l
        };
        let before = names();
        let o = Command::new("timeout").arg("5").arg(Server::binary()).arg(&s.dir).arg(s.port.to_string()).arg(s.mode).output().unwrap();
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(!o.status.success() && o.status.code() != Some(124) && e.contains("missing"), "{lost}: {:?} {e}", o.status);
        assert_eq!(names(), before, "{lost}");
    }
}

/// The same if its template is gone. Whoever accepts the loss does it once, not at every start.
#[test]
fn a_session_whose_template_is_lost_says_so() {
    if really("delta") == "tree" {
        return super::does_not_apply("the store has no such files");
    }
    // From the log alone, and from its file.
    for stop in [false, true] {
        let mut s = Server::new("lost-template", "delta");
        exec(&mut s.client(), "a", "append /work/f one,").unwrap();
        if stop {
            unsafe { libc::kill(s.child.id() as i32, libc::SIGTERM) };
            assert!(s.child.wait().unwrap().success());
        }
        s.crash();
        let l = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.path());
        let l: Vec<_> = l.filter(|p| p.file_name().unwrap().to_str().unwrap().starts_with("t-")).collect();
        l.iter().for_each(|p| std::fs::remove_file(p).unwrap());
        assert!(!l.is_empty());
        for _ in 0..2 {
            s.restart();
            let e = exec(&mut s.client(), "a", "cat /work/f").map_err(|e| e.to_string());
            assert!(e.as_ref().is_err_and(|e| e.contains("damaged") && e.contains("template")), "stop {stop}: {e:?} {}", log_of(&s.dir));
            s.crash();
        }
        s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
            c.arg("--accept-loss");
        });
        assert_eq!(exec(&mut s.client(), "b", "append /work/f x").unwrap().0, 0);
        s.crash();
        s.restart();
        assert_eq!(exec(&mut s.client(), "a", "cat /work/f").unwrap().1, "", "the loss was accepted");
    }
}

/// Seconds for each flush: everybody waits, together and not one after the other, and nobody hears of anything before it is there.
fn slow(name: &str, mode: &'static str) {
    if !fail::POSSIBLE {
        return does_not_apply("a static server takes no faults");
    }
    let (mut s, bad) = with_failing_disk(name, mode);
    let mut told: Told = vec![vec![]; N];
    append(&s, &mut told, after(200));
    bad.set(Call::Slow, 1500);
    let t0 = Instant::now();
    let (slowest, good) = append(&s, &mut told, after(100));
    assert!(good >= N, "a slow disk is no broken one");
    assert!(slowest > Duration::from_millis(1400), "acknowledged after {slowest:?}, before the disk had it");
    assert!(t0.elapsed() < Duration::from_secs(12), "{N} sessions took {:?}", t0.elapsed());
    // While somebody waits for the disk the others are served, and what was not acknowledged is not shown.
    std::thread::scope(|t| {
        t.spawn(|| exec(&mut s.client(), "s0", "append /work/g x"));
        std::thread::sleep(Duration::from_millis(100));
        healthy(&s);
        let t0 = Instant::now();
        let (_, seen) = exec(&mut s.client(), "s0", "cat /work/g").unwrap();
        assert!(seen != "x" || t0.elapsed() > Duration::from_millis(1000), "shown after {:?}", t0.elapsed());
    });
    let end = AtomicBool::new(false);
    std::thread::scope(|t| {
        let (told, s, end) = (&mut told, &s, &end);
        t.spawn(move || {
            append(s, told, after(2500));
            end.store(true, Relaxed);
        });
        std::thread::sleep(Duration::from_millis(2300));
        // Killed while they wait.
        let _ = Command::new("kill").args(["-9", &s.child.id().to_string()]).status();
    });
    s.crash();
    s.restart();
    check(&s, &told);
}
#[test]
fn a_slow_disk_delta() {
    slow("slow-d", "delta");
}
#[test]
fn a_slow_disk_tree() {
    slow("slow-t", "tree");
}

/// A disk says "done" and has not written. Nobody can see that while the server runs. After a start everything acknowledged is there,
/// or the server says that something is missing, and leaves the files as they are. It never goes on as if nothing had happened.
fn lies(name: &str, mode: &'static str) {
    if !fail::POSSIBLE {
        return does_not_apply("a static server takes no faults");
    }
    let (mut refused, mut whole) = (0, 0);
    for round in 0..40 {
        if round >= 8 && refused > 0 {
            break;
        }
        let (mut s, bad) = with_failing_disk(&format!("{name}{round}"), mode);
        let mut told: Told = vec![vec![]; N];
        append(&s, &mut told, after(100));
        let lied = bad.count(Call::Lie).1;
        bad.set(Call::Lie, 20);
        append(&s, &mut told, after(60));
        bad.set(Call::Lie, 0);
        let lied = bad.count(Call::Lie).1 - lied;
        // A lie about the very last write leaves no trace until there has been a pause: after it there has to be another one.
        goes_on(&s, &mut told);
        s.crash();
        let before = everything(&s.dir);
        let o = Command::new("timeout").arg("3").arg(Server::binary()).arg(&s.dir).arg(s.port.to_string()).arg(s.mode).output().unwrap();
        let e = String::from_utf8_lossy(&o.stderr).into_owned();
        if o.status.code() != Some(124) {
            assert!(!o.status.success() && e.contains("damaged") && e.contains(s.dir.to_str().unwrap()), "{e}");
            assert!(everything(&s.dir) == before, "it changed something");
            refused += 1;
            // Told to, it goes on with what there is: the beginning of what was done, nothing else, and nothing new is lost.
            s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
                c.arg("--accept-loss");
            });
            for _ in 0..2 {
                for (i, told) in told.iter_mut().enumerate() {
                    let Ok(got) = exec(&mut s.client(), &format!("s{i}"), "cat /work/f") else {
                        told.clear();
                        continue;
                    };
                    let n = got.1.split_terminator(',').count();
                    let all: Vec<u32> = got.1.split_terminator(',').map(|k| k.parse().unwrap()).collect();
                    assert!(all.iter().zip(told.iter()).all(|(k, t)| *k == t.0), "not the beginning: {all:?}");
                    told.truncate(n);
                }
                append(&s, &mut told, after(100));
                s.crash();
                s.restart();
                check(&s, &told);
            }
        } else {
            s.restart();
            for (i, told) in told.iter().enumerate() {
                match exec(&mut s.client(), &format!("s{i}"), "cat /work/f") {
                    Ok(r) if r.0 == 0 && !log_of(&s.dir).contains("damaged") => {
                        right(&r.1, told, &format!("round {round}, {lied} lies, s{i}"))
                    }
                    _ => assert!(log_of(&s.dir).contains("damaged") || e.contains("damaged"), "s{i} is gone without a word: {e}"),
                }
            }
            whole += 1;
        }
    }
    eprintln!("{mode}: refused {refused}, whole {whole}");
    assert!(refused > 0, "invalid, not wrong: no lie was found, this shows nothing");
}
/// All files of a directory with their contents, by name.
fn everything(dir: &std::path::Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let mut l = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            l.extend(everything(&e.path()));
        } else {
            l.push((e.path().into(), std::fs::read(e.path()).unwrap()));
        }
    }
    l.sort();
    l
}
#[test]
fn a_disk_that_lies_delta() {
    lies("lie-d", "delta");
}
#[test]
fn a_disk_that_lies_tree() {
    lies("lie-t", "tree");
}

pub fn sizes(dir: &std::path::Path) -> Vec<(String, u64)> {
    let l =
        std::fs::read_dir(dir).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into(), e.metadata().map_or(0, |m| m.len())));
    let mut l: Vec<_> = l.collect();
    l.sort();
    l
}
fn run(c: &str, a: &[&std::ffi::OsStr]) -> bool {
    Command::new(c).args(a).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}
struct Off(PathBuf);
impl Drop for Off {
    fn drop(&mut self) {
        let _ = Command::new("umount").arg("-l").arg(&self.0).status();
    }
}
/// Put what a server that has ended left behind on a file system of its own. `None`: we may not mount one.
fn small_disk(s: &Server) -> Option<Off> {
    let keep = s.dir.with_extension("keep");
    let _ = std::fs::remove_dir_all(&keep);
    std::fs::rename(&s.dir, &keep).unwrap();
    std::fs::create_dir(&s.dir).unwrap();
    let mounted =
        run("mount", &["-t".as_ref(), "tmpfs".as_ref(), "-o".as_ref(), "size=160m,mode=700".as_ref(), "tmpfs".as_ref(), s.dir.as_ref()]);
    let off = mounted.then(|| Off(s.dir.clone()));
    assert!(run("cp", &["-a".as_ref(), keep.join(".").as_ref(), s.dir.as_ref()]));
    let _ = std::fs::remove_dir_all(&keep);
    off
}
/// A file system of its own that somebody else fills. Until there is room nothing is acknowledged but deletions, which make it.
fn full(name: &str, mode: &'static str) {
    let mut s = Server::new(name, really(mode));
    s.crash();
    let off = small_disk(&s);
    let mounted = off.is_some();
    if mounted && s.mode == "tree" {
        // A server was killed while it made its store. What it left must not take the room of the next try.
        for e in std::fs::read_dir(&s.dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("store")) {
            std::fs::remove_dir_all(e.path()).unwrap();
        }
        // It is written when the store is there.
        std::fs::remove_file(s.dir.join("has-store")).unwrap();
        std::fs::create_dir(s.dir.join("store.new-1")).unwrap();
        std::fs::write(s.dir.join("store.new-1/data"), vec![1; 100 << 20]).unwrap();
    }
    s.restart();
    if !mounted {
        return super::not_run("no right to mount a file system that can be full");
    }
    let mut told: Told = vec![vec![]; N];
    append(&s, &mut told, after(200));
    for i in 0..20 {
        let data = vec![b'a' + i; 500_000];
        assert_eq!(s.client().call("POST", "/v1/sessions", format!("{{\"session_id\":\"big{i}\"}}").as_bytes()).unwrap().0, 200);
        assert_eq!(s.client().call("PUT", &format!("/v1/sessions/big{i}/files?path=x"), &data).unwrap().0, 200);
    }
    // With --store files deleting a session makes room at once only if it has a file of its own: the log can be cut only when what
    // the other sessions did is stored elsewhere, and that needs room too.
    let stored = || std::fs::read_dir(&s.dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("s-")).count();
    let t0 = Instant::now();
    while s.mode != "tree" && stored() < 20 + N {
        for id in (0..20).map(|i| format!("big{i}")).chain((0..N).map(|i| format!("s{i}"))) {
            assert_eq!(s.client().call("POST", &format!("/v1/sessions/{id}/park"), b"").unwrap().0, 200);
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "only {} sessions are stored", stored());
        std::thread::sleep(Duration::from_millis(100));
    }
    let other = s.dir.join("others");
    let fill = || {
        let mut f = std::fs::File::options().create(true).append(true).open(&other).unwrap();
        while f.write_all(&[1; 4096]).is_ok() {}
    };
    for round in 0..2 {
        // Who else uses the disk takes every byte again and again.
        let end = after(3000);
        std::thread::scope(|t| {
            t.spawn(|| {
                while Instant::now() < end {
                    fill();
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            append(&s, &mut told, end);
        });
        healthy(&s);
        if round == 1 {
            break;
        }
        // It comes back on a full disk too, and shows what it has.
        s.crash();
        fill();
        s.restart();
        healthy(&s);
        for (i, told) in told.iter().enumerate() {
            let (code, got) = s.client().call("GET", &format!("/v1/sessions/s{i}/files?path=f"), b"").unwrap();
            // Or it says that there is something it can't store yet and therefore doesn't show.
            assert!(code == 200 || code == 507, "{}", String::from_utf8_lossy(&got));
            if code == 200 {
                right(&String::from_utf8(got).unwrap(), told, &format!("s{i}, disk still full"));
            }
        }
        std::fs::remove_file(&other).unwrap();
        let t0 = Instant::now();
        while !exec(&mut s.client(), "s0", "cat /work/f").is_ok_and(|r| r.0 == 0) {
            assert!(t0.elapsed() < Duration::from_secs(5), "there is room again, the server does not see it: {}", log_of(&s.dir));
            std::thread::sleep(Duration::from_millis(20));
        }
        check(&s, &told);
        goes_on(&s, &mut told);
    }
    // Full, and nobody makes room but the one who deletes sessions. In delta mode more may have to be written before that than there
    // is room for. Then the server says so, and goes on when somebody else makes room.
    let mut t0 = Instant::now();
    let mut helped = false;
    let mut help = || {
        if s.mode == "delta" && !helped && t0.elapsed() > Duration::from_secs(12) {
            assert!(log_of(&s.dir).contains("deleting sessions does not help. Make room"), "nobody is told: {}", log_of(&s.dir));
            let f = std::fs::File::options().write(true).open(&other).unwrap();
            f.set_len(f.metadata().unwrap().len() - (40 << 20)).unwrap();
            println!("an operator had to make room");
            (helped, t0) = (true, Instant::now() - Duration::from_secs(12));
        }
        t0.elapsed()
    };
    for i in 0..20 {
        loop {
            let (code, b) = s.client().call("DELETE", &format!("/v1/sessions/big{i}"), b"").unwrap();
            match code {
                // The second is the answer to one that was tried again, and it waits for the disk like the first.
                200 | 404 => break,
                // 429: those who were refused just now have asked very often. Neither is a deletion.
                507 | 429 => {}
                _ => panic!("{code} {}", String::from_utf8_lossy(&b)),
            }
            assert!(help() < Duration::from_secs(20), "nothing can be deleted: {}", log_of(&s.dir));
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    while !exec(&mut s.client(), "s0", "append /work/other x").is_ok_and(|r| r.0 == 0) {
        assert!(help() < Duration::from_secs(30), "twenty sessions deleted, and still no room: {}\n{:?}", log_of(&s.dir), sizes(&s.dir));
        std::thread::sleep(Duration::from_millis(100));
    }
    check(&s, &told);
    s.crash();
    s.restart();
    check(&s, &told);
    let l = s.client().call("GET", "/v1/sessions", b"").unwrap().1;
    assert!(!String::from_utf8_lossy(&l).contains("big"), "a deleted session is back: {}", String::from_utf8_lossy(&l));
    assert!(!log_of(&s.dir).contains("panicked"), "a panic");
}
/// The store has no room for what a machine did, and says so. Then others fail as well, more of them than it tells apart. The first
/// must not count as stored for that: somebody would read what the next crash takes away.
#[test]
fn a_state_that_was_never_stored_is_not_forgotten() {
    let mut s = Server::new("never", "tree");
    s.crash();
    s.child = Server::start_with(&s.dir, s.port, s.mode, |c| {
        c.env("SNOWGLOB_FAKE_LOST", "8");
    });
    let mut n = 1u64;
    let mut data = |len: usize| -> Vec<u8> {
        let mut next = || {
            n = n.wrapping_mul(0xd134_2543_de82_ef95).wrapping_add(1);
            (n >> 56) as u8
        };
        (0..len).map(|_| next()).collect()
    };
    let c = &mut s.client();
    let mut put = |id: &str, path: &str, len: usize| c.call("PUT", &format!("/v1/sessions/{id}/files?path={path}"), &data(len)).unwrap().0;
    assert_eq!(exec(&mut s.client(), "a", "append /work/f x").unwrap().0, 0);
    assert_eq!(exec(&mut s.client(), "b", "append /work/f x").unwrap().0, 0);
    // The scripted guest writes all of a machine anew beside what it was. So `a` finds no room from half of the store on, and `b` from half
    // of the rest on, long before the store counts as full: then a file would be refused before anything is done, and nothing be lost.
    let first = (0..80).find(|i| put("a", &format!("new{i}"), 1 << 20) == 507).expect("there is always room");
    let path = format!("/v1/sessions/a/files?path=new{first}");
    let read = || s.client().call("GET", &path, b"").unwrap().0;
    assert_eq!(read(), 507, "it is not stored");
    // What `c` stores in between keeps the lost positions apart: next to each other they are one entry of the list.
    let mut lost = |i: &i32| {
        assert_eq!(exec(&mut s.client(), "c", "append /work/f x").unwrap().0, 0);
        put("b", &format!("more{i}"), 1 << 20) == 507
    };
    let more = (0..80).filter(|i| lost(i)).count();
    assert!(more > 20, "only {more} others were lost");
    assert_eq!(read(), 507, "it is shown and still not stored");
    s.crash();
    s.restart();
    assert_eq!(s.client().call("GET", &path, b"").unwrap().0, 404);
    // Not by a command: with more than half of the store `a` has no room for another state.
    assert_eq!(s.client().call("GET", "/v1/sessions/a/files?path=/work/f", b"").unwrap(), (200, b"x".to_vec()));
}
/// The same with room for a single stretch: all between two states that were lost counts as lost too, also states of other sessions, which
/// are stored. Whoever waits for one just then is told that it is not, wrongly but harmlessly. Never the other way round: what neighbours
/// were told is there after a crash, and none of them is stuck. Another tenant has a server of its own, and so a list of its own.
#[test]
fn neighbours_of_lost_states_lose_nothing() {
    // As much room as there is by default: then nobody is refused for another.
    assert_eq!(neighbours_of_lost(100_000), 0);
    neighbours_of_lost(1);
}
fn neighbours_of_lost(max: usize) -> usize {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    let mut s = Server::new(&format!("between{max}"), "tree");
    s.crash();
    let port = s.port;
    s.child = Server::start_with(&s.dir, port, s.mode, |c| {
        c.env("SNOWGLOB_FAKE_LOST", max.to_string());
    });
    let put = |s: &Server, id: &str, f: &str, b: &[u8]| s.client().call("PUT", &format!("/v1/sessions/{id}/files?path={f}"), b).unwrap().0;
    let get = |s: &Server, id: &str, f: &str| s.client().call("GET", &format!("/v1/sessions/{id}/files?path={f}"), b"").unwrap();
    let ids = ["big", "n0", "n1", "n2", "n3"];
    ids.iter().for_each(|id| assert_eq!(exec(&mut s.client(), id, "append /work/f one").unwrap().0, 0));
    // The scripted guest writes all of a machine anew beside what it was. So this one is refused from half of the store on, and the others
    // have the other half: whatever they are refused is for the list of what was lost.
    let much: Vec<u8> = (0..1 << 20).map(|i| (i / 4096) as u8 | 1).collect();
    assert!((0..80).any(|f| put(&s, "big", &format!("b{f}"), &much) == 507), "there is always room");
    let (stop, refused) = (AtomicBool::new(false), AtomicU32::new(0));
    let told: Vec<Vec<(String, bool)>> = std::thread::scope(|t| {
        t.spawn(|| {
            for i in (0..).take_while(|_| !stop.load(Relaxed)) {
                assert_eq!(put(&s, "big", "f", format!("{i}").as_bytes()), 507, "it is not stored");
                refused.fetch_add(1, Relaxed);
            }
        });
        let all: Vec<_> = ids[1..]
            .iter()
            .map(|id| {
                let s = &s;
                t.spawn(move || {
                    let one = |i: u32| match put(s, id, &format!("f{i}"), id.as_bytes()) {
                        200 => (format!("f{i}"), true),
                        507 => (format!("f{i}"), false),
                        c => panic!("{c}"),
                    };
                    (0..200).map(one).collect()
                })
            })
            .collect();
        let told = all.into_iter().map(|t| t.join()).collect::<Vec<_>>();
        stop.store(true, Relaxed);
        told.into_iter().map(|t| t.unwrap()).collect()
    });
    let wrongly = told.iter().flatten().filter(|t| !t.1).count();
    println!("{max}: {} times refused; {wrongly} of 800 answers to neighbours were a 507 for what is stored", refused.load(Relaxed));
    assert!(refused.load(Relaxed) > 3 && wrongly < 400);
    for (id, told) in ids[1..].iter().zip(&told) {
        assert_eq!(put(&s, id, "last", b"x"), 200, "{id} is stuck");
        // What it was refused counts as stored since it is shown.
        assert!(told.iter().all(|(f, _)| get(&s, id, f) == (200, id.as_bytes().to_vec())));
    }
    assert_eq!(get(&s, "big", "f").0, 507, "it is shown and not stored");
    s.crash();
    s.restart();
    for (id, told) in ids[1..].iter().zip(&told) {
        assert!(told.iter().all(|(f, _)| get(&s, id, f) == (200, id.as_bytes().to_vec())), "{id} lost what it was told");
    }
    wrongly
}
#[test]
fn a_full_disk_delta() {
    full("full-d", "delta");
}
#[test]
fn a_full_disk_tree() {
    full("full-t", "tree");
}
/// One command can write more than the last free bytes, and the checkpoints that would let the log be cut need room too. So work
/// ends while there is still some, and what stores nothing goes on.
#[test]
fn work_ends_before_the_disk_is_full() {
    let mut s = Server::new("nearly", really("delta"));
    if s.mode == "tree" {
        return does_not_apply("a tree has all of its room from the start");
    }
    s.crash();
    let off = small_disk(&s);
    s.restart();
    if off.is_none() {
        return not_run("no right to mount a file system that can be full");
    }
    let c = &mut s.client();
    for id in ["a", "gone"] {
        assert_eq!(exec(c, id, "append /work/f x").unwrap().0, 0);
    }
    // What the server sets aside for itself is there.
    std::thread::sleep(Duration::from_millis(300));
    let other = s.dir.join("others");
    let mut f = std::fs::File::create(&other).unwrap();
    while f.write_all(&[1; 4096]).is_ok() {}
    f.set_len(f.metadata().unwrap().len() - (6 << 20)).unwrap();
    let t0 = Instant::now();
    let said = loop {
        match exec(c, "a", "append /work/f y") {
            Err(e) => break e.to_string(),
            Ok(_) => assert!(t0.elapsed() < Duration::from_secs(5), "work goes on until nothing fits any more"),
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(said.contains("507") && said.contains("nearly full"), "{said}");
    let mut left = std::fs::File::create(s.dir.join("left")).unwrap();
    left.write_all(&[1; 4 << 20]).expect("it did not end before the disk was full");
    std::fs::remove_file(s.dir.join("left")).unwrap();
    healthy(&s);
    let j = b"{\"command\":\"cat /etc/hostname\",\"ephemeral\":true}";
    assert_eq!(c.call("POST", "/v1/sessions/none/exec", j).unwrap().0, 200, "it stores nothing");
    assert_eq!(c.call("GET", "/v1/sessions/a/files?path=f", b"").unwrap().0, 200);
    assert_eq!(c.call("DELETE", "/v1/sessions/gone", b"").unwrap().0, 200);
    // It starts like that too.
    s.crash();
    s.restart();
    let c = &mut s.client();
    assert!(exec(c, "a", "append /work/f z").unwrap_err().to_string().contains("507"));
    drop(f);
    std::fs::remove_file(&other).unwrap();
    let t0 = Instant::now();
    while exec(c, "a", "append /work/f z").is_err() {
        assert!(t0.elapsed() < Duration::from_secs(5), "there is room again, the server does not see it: {}", log_of(&s.dir));
        std::thread::sleep(Duration::from_millis(20));
    }
    let got = exec(c, "a", "cat /work/f").unwrap().1;
    assert!(got.starts_with("xy") && got.ends_with('z') || got == "xz", "{got}");
}
