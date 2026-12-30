//! End-to-end tests against a real server process running the scripted guest, on one subject:
//! a stop of the server in order and in the middle of work, and clients that leave.
//! What all of them share is in serving/mod.rs. Until December 2026 they were one file, tests/server.rs.
#[allow(dead_code, unused_imports)]
mod serving;
use serving::*;

/// Only a crash may take back what a service told its clients. A server that is stopped in order saves it, also when nothing but
/// a client on the network has moved the machine since its last checkpoint.
fn a_stop_in_order_keeps_everything(name: &str, mode: &'static str) {
    let mut s = Server::new(name, mode);
    assert_eq!(exec(&mut s.client(), "svc", "serve 5432").unwrap().0, 0);
    let mut want = String::new();
    for round in 0..3 {
        // From the second round on the start before has read a checkpoint that covers the whole log.
        let (_, b) = s.client().call("GET", "/v1/sessions/svc/services", b"").unwrap();
        let port = J::parse(&b).unwrap().get("services").arr()[0].get("tap_port").u64().unwrap() as u16;
        let mut t = TcpStream::connect(("127.0.0.1", port)).unwrap();
        t.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let m = format!("unsynced {round}\n");
        t.write_all(m.as_bytes()).unwrap();
        let mut b = vec![0; m.len()];
        t.read_exact(&mut b).unwrap();
        assert_eq!(b, m.as_bytes());
        want += &m;
        // SAFETY: a signal to our own child, which has not been waited for.
        unsafe { libc::kill(s.child.id() as i32, libc::SIGTERM) };
        assert!(s.child.wait().unwrap().success());
        s.restart();
    }
    // Only now: a request like this one leaves a record in the log, and with it the machine would have been saved anyway.
    let (_, b) = s.client().call("GET", "/v1/sessions/svc/files?path=log", b"").unwrap();
    assert_eq!(String::from_utf8(b).unwrap(), want, "{mode}");
}
#[test]
fn a_stop_in_order_keeps_everything_delta() {
    a_stop_in_order_keeps_everything("stop-d", "delta");
}
#[test]
fn a_stop_in_order_keeps_everything_tree() {
    a_stop_in_order_keeps_everything("stop-t", "tree");
}

/// At a stop in order each machine's last state is saved, one after the other. A machine whose save fails there (the encoder or the
/// disk panics: SNOWGLOB_SAVE_FAILS=a plants it in the save of `a`) loses its own, and only its own: the other machines' are still to come.
/// The control, SNOWGLOB_SAVE_FAILS=a!, takes the guard away: then `b` loses what its client was told.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn a_save_that_fails_at_the_stop_costs_nobody_else() {
    for mode in ["delta", "tree"] {
        assert_eq!(told_after_a_failed_save(mode, "a"), "unsynced b\n", "{mode}: b lost what it had told");
        assert_ne!(told_after_a_failed_save(mode, "a!"), "unsynced b\n", "{mode}: the control lost nothing");
    }
}
/// What `b`'s client was told, after a stop in which the save of `a` failed.
fn told_after_a_failed_save(mode: &'static str, plant: &str) -> String {
    let mut s = Server::new(&format!("save-{mode}-{}", plant.len()), mode);
    for m in ["a", "b"] {
        assert_eq!(exec(&mut s.client(), m, "serve 5432").unwrap().0, 0);
    }
    s.crash();
    s.child = Server::start_with(&s.dir, s.port, mode, |c| {
        c.env("SNOWGLOB_SAVE_FAILS", plant);
    });
    // `a` was made first, and is saved first.
    for m in ["a", "b"] {
        let (_, b) = s.client().call("GET", &format!("/v1/sessions/{m}/services"), b"").unwrap();
        let port = J::parse(&b).unwrap().get("services").arr()[0].get("tap_port").u64().unwrap() as u16;
        let mut t = TcpStream::connect(("127.0.0.1", port)).unwrap();
        t.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        // Not synced by the machine: only the save at the stop keeps it.
        let msg = format!("unsynced {m}\n");
        t.write_all(msg.as_bytes()).unwrap();
        let mut back = vec![0; msg.len()];
        t.read_exact(&mut back).unwrap();
        assert_eq!(back, msg.as_bytes());
    }
    term(&mut s, 1);
    s.restart();
    let (_, b) = s.client().call("GET", "/v1/sessions/b/files?path=log", b"").unwrap();
    String::from_utf8(b).unwrap()
}

fn term(s: &mut Server, times: u32) {
    for _ in 0..times {
        // SAFETY: a signal to our own child, which has not been waited for.
        unsafe { libc::kill(s.child.id() as i32, libc::SIGTERM) };
        std::thread::sleep(Duration::from_millis(1));
    }
    let t = Instant::now();
    while s.child.try_wait().unwrap().is_none() {
        assert!(t.elapsed() < Duration::from_secs(30), "it does not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}
/// What a client was told is set stays set, after a crash and after a stop in order.
#[test]
fn a_setting_that_was_acknowledged_stays() {
    let mut bad = vec![];
    for mode in ["delta", "tree"] {
        for stop in ["crash", "term"] {
            let mut s = Server::new(&format!("set-{mode}-{stop}"), mode);
            exec(&mut s.client(), "a", "serve 7000").unwrap();
            let get = |s: &Server| services(s, "a").get("services").arr()[0].get("sleep_through_timers").to_string();
            let before = get(&s);
            let want = if before == "true" { "false" } else { "true" };
            let r =
                s.client().call("PUT", "/v1/sessions/a/services/7000", format!("{{\"sleep_through_timers\":{want}}}").as_bytes()).unwrap();
            assert_eq!(r.0, 200);
            assert_eq!(get(&s), want);
            if stop == "crash" {
                s.crash()
            } else {
                term(&mut s, 1)
            }
            s.restart();
            if get(&s) != want {
                bad.push(format!("{mode}, {stop}"));
            }
        }
    }
    assert!(bad.is_empty(), "acknowledged and forgotten: {bad:?}");
}
/// Every way to stop in order: parked, a signal twice, right after a start, a checkpoint on its way, many machines, a worker behind the front.
#[test]
fn every_stop_in_order_keeps_everything() {
    let mut bad = vec![];
    for mode in ["delta", "tree"] {
        for how in ["plain", "parked", "twice", "checkpoint", "many", "connected", "put"] {
            for round in 0..4 {
                let mut s = Server::new(&format!("stops-{mode}-{how}"), mode);
                let n = if how == "many" { 40 } else { 1 };
                for i in 0..n {
                    exec(&mut s.client(), &format!("m{i}"), "serve 7000").unwrap();
                }
                let mut open = vec![];
                for i in 0..n {
                    let name = format!("m{i}");
                    open.push(tell(&s, &name, "one"));
                    match how {
                        "parked" => assert_eq!(s.client().call("POST", &format!("/v1/sessions/{name}/park"), b"").unwrap().0, 200),
                        // Enough work for a checkpoint, and then something that is newer than it.
                        "checkpoint" => _ = exec(&mut s.client(), &name, "work 40").unwrap(),
                        "put" => {
                            assert_eq!(s.client().call("PUT", &format!("/v1/sessions/{name}/files?path=/work/p"), b"x").unwrap().0, 200)
                        }
                        _ => {}
                    }
                    open.push(tell(&s, &name, "two"));
                }
                if how != "connected" {
                    open.clear();
                }
                std::thread::sleep(Duration::from_millis([0, 3, 20, 300][round]));
                term(&mut s, if how == "twice" { 5 } else { 1 });
                s.restart();
                for i in 0..n {
                    let (_, b) = s.client().call("GET", &format!("/v1/sessions/m{i}/files?path=/work/log"), b"").unwrap();
                    if b != b"unsynced one\nunsynced two\n" {
                        bad.push(format!("{mode}, {how}, round {round}, m{i}: {:?}", String::from_utf8_lossy(&b)));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} lost: {bad:#?}", bad.len());
}
/// A stop in the middle of work: whatever was acknowledged is there, whatever was deleted is not.
#[test]
fn a_stop_in_the_middle_of_work_keeps_what_was_acknowledged() {
    let mut bad = vec![];
    for mode in ["delta", "tree"] {
        for round in 0..12u64 {
            let mut s = Server::new(&format!("mid-{mode}"), mode);
            for i in 0..4 {
                exec(&mut s.client(), &format!("d{i}"), "echo x").unwrap();
            }
            let (host, key) = (format!("127.0.0.1:{}", s.port), s.key.clone());
            let work: Vec<_> = (0..4)
                .map(|i| {
                    let (host, key) = (host.clone(), key.clone());
                    std::thread::spawn(move || {
                        let mut done = 0;
                        let Ok(mut c) = Client::new(&host, &key) else { return (0, 0, false) };
                        let mut asked = 0;
                        let gone = i == 3 && {
                            std::thread::sleep(Duration::from_millis(round * 2));
                            c.call("DELETE", "/v1/sessions/d3", b"").is_ok_and(|r| r.0 == 200)
                        };
                        loop {
                            asked += 1;
                            match exec(&mut c, &format!("w{i}"), "write /work/n x") {
                                Ok((0, _)) => done += 1,
                                _ => return (done, asked, gone),
                            }
                        }
                    })
                })
                .collect();
            std::thread::sleep(Duration::from_millis(round * 2 + 1));
            term(&mut s, 1);
            let told: Vec<_> = work.into_iter().map(|w| w.join().unwrap()).collect();
            s.restart();
            for (i, (done, asked, gone)) in told.iter().enumerate() {
                let (_, b) = s.client().call("GET", &format!("/v1/sessions/w{i}/files?path=/work/n"), b"").unwrap();
                let n = if b.iter().all(|c| *c == b'x') { b.len() } else { 0 };
                if n < *done || n > *asked {
                    bad.push(format!("{mode} {round}: w{i} acknowledged {done}, asked {asked}, has {n}"));
                }
                if *gone && s.client().call("GET", "/v1/sessions/d3", b"").unwrap().0 != 404 {
                    bad.push(format!("{mode} {round}: a deleted machine is back"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// Behind the front each tenant has a process of its own, which no signal reaches directly.
#[test]
fn a_stop_of_the_front_keeps_everything() {
    let mut s = Server::new("fstop", "multi");
    let d = snowglob_base_server::front::tenant_dir(&s.dir, "acme");
    std::fs::create_dir_all(&d).unwrap();
    let a = Auth::open(Some(&d), "acme", Limits { rps: 1e9, burst: 1e9, in_flight: 100, max_keys: 10 }).unwrap();
    s.key = a.add_with("test", false, true, None).0;
    a.save().unwrap();
    std::thread::sleep(Duration::from_millis(150));
    exec(&mut s.client(), "a", "serve 7000").unwrap();
    for round in 0..4 {
        drop(tell(&s, "a", &round.to_string()));
        term(&mut s, 1 + round);
        s.restart();
    }
    let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/log", b"").unwrap();
    assert_eq!(String::from_utf8_lossy(&b), "unsynced 0\nunsynced 1\nunsynced 2\nunsynced 3\n");
}
/// How much a crash takes back of what a service told its clients. Not a promise that is kept or broken, only the number.
#[test]
#[ignore = "a measurement"]
fn what_a_crash_takes_back() {
    for mode in ["delta", "tree"] {
        for wait in [0, 100, 1000, 1900, 2600] {
            let mut s = Server::new(&format!("back-{mode}"), mode);
            exec(&mut s.client(), "a", "serve 7000").unwrap();
            drop(tell(&s, "a", "one"));
            std::thread::sleep(Duration::from_millis(wait));
            s.crash();
            s.restart();
            let (_, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/log", b"").unwrap();
            println!(
                "{mode}, crash {wait} ms after the answer: {}",
                if b.is_empty() || b != b"unsynced one\n" { "taken back" } else { "kept" }
            );
        }
    }
}
/// Clients that leave at any moment, most of them just when their command ends, while others work in the same machine.
#[test]
fn whoever_leaves_at_the_end_harms_nobody() {
    let s = Server::new("leave-end", "delta");
    exec(&mut s.client(), "a", "echo made").unwrap();
    let s = &s;
    let bad = std::sync::Mutex::new(vec![]);
    std::thread::scope(|x| {
        for t in 0..3u64 {
            x.spawn(move || {
                for i in 0..400u64 {
                    let mut c =
                        stream(s, "a", ["echo a; echo b; sleep 1; echo c", "sleep 2", "echo x; sleep 1; echo y; echo z"][t as usize]);
                    if i % 3 > 0 {
                        c.set_read_timeout(Some(Duration::from_millis(1 + i % 7))).unwrap();
                        _ = c.read(&mut [0; 300]);
                    }
                    std::thread::sleep(Duration::from_micros(i * 13 % 4000));
                }
            });
        }
        for t in 0..2 {
            let bad = &bad;
            x.spawn(move || {
                let mut c = s.client();
                for i in 0..400 {
                    let r = loop {
                        match exec(&mut c, "a", &format!("sleep 1; echo {t}-{i}")) {
                            Err(e) if e.to_string().starts_with("429") => std::thread::sleep(Duration::from_millis(20)),
                            r => break r.unwrap(),
                        }
                    };
                    if r != (0, format!("{t}-{i}\n")) {
                        bad.lock().unwrap().push(format!("{r:?} instead of {t}-{i}"));
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{} of 800: {bad:#?}", bad.len());
}
/// Two streams of two clients: the one that waits leaves, and never runs; the one that runs goes on to its end. And the other way round.
#[test]
fn a_client_that_leaves_while_its_command_waits() {
    let s = Server::new("leave-wait", "delta");
    exec(&mut s.client(), "a", "echo made").unwrap();
    let mut first = stream(&s, "a", "sleep 20000; echo whole");
    std::thread::sleep(Duration::from_millis(300));
    let waits = stream(&s, "a", "write /work/ghost x");
    let mut third = stream(&s, "a", "echo third");
    std::thread::sleep(Duration::from_millis(300));
    drop(waits);
    for (c, want) in [(&mut first, "whole"), (&mut third, "third")] {
        c.set_read_timeout(Some(Duration::from_secs(70))).unwrap();
        let mut got = String::new();
        while !got.contains("\"exit\"") {
            let mut b = [0; 4096];
            let n = c.read(&mut b).unwrap();
            assert!(n > 0, "ended: {got}");
            got += &String::from_utf8_lossy(&b[..n]);
        }
        assert!(got.contains(want) && got.contains("\"exit_code\":0"), "{got}");
    }
    let (st, b) = s.client().call("GET", "/v1/sessions/a/files?path=/work/ghost", b"").unwrap();
    assert!(st == 404 || b.is_empty(), "the command of a client that had left was run: {st} {b:?}");
}
/// Clients that go on talking to services while the server is being stopped: whatever they were told before it was gone is there afterwards.
#[test]
fn what_is_said_during_the_stop_is_kept_too() {
    let mut bad = vec![];
    for mode in ["delta", "tree"] {
        let mut s = Server::new(&format!("during-{mode}"), mode);
        let n = 300;
        let mut c = s.client();
        for i in 0..n {
            exec(&mut c, &format!("m{i}"), "serve 7000").unwrap();
        }
        // So that each has something to store.
        (0..n).for_each(|i| drop(tell(&s, &format!("m{i}"), "x")));
        let talk: Vec<_> = (0..8)
            .map(|i| {
                let mut t = tell(&s, &format!("m{}", i * 37), "start");
                std::thread::spawn(move || {
                    let (mut said, mut b) = (0u32, [0; 64]);
                    loop {
                        let m = format!("unsynced {said}\n");
                        if t.write_all(m.as_bytes()).is_err() || t.read_exact(&mut b[..m.len()]).is_err() {
                            return said;
                        }
                        said += 1;
                    }
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(50));
        let t = Instant::now();
        term(&mut s, 1);
        let took = t.elapsed();
        let said: Vec<u32> = talk.into_iter().map(|t| t.join().unwrap()).collect();
        s.restart();
        for (i, said) in said.iter().enumerate() {
            let (_, b) = s.client().call("GET", &format!("/v1/sessions/m{}/files?path=/work/log", i * 37), b"").unwrap();
            let has = String::from_utf8_lossy(&b).lines().count() as i64 - 2;
            if has < *said as i64 {
                bad.push(format!("{mode}: m{} told {said}, has {has}", i * 37));
            }
        }
        println!("{mode}: the stop took {took:?} with {n} machines; told {said:?}");
    }
    assert!(bad.is_empty(), "{} lost: {bad:#?}", bad.len());
}
/// The same for commands: whoever comes too late is refused, or the connection ends, but nobody hears 200 of something that is gone.
#[test]
fn commands_during_the_stop_are_kept_or_refused() {
    let mut bad = vec![];
    for mode in ["delta", "tree"] {
        let mut s = Server::new(&format!("late-{mode}"), mode);
        let n = 300;
        let mut c = s.client();
        for i in 0..n {
            exec(&mut c, &format!("m{i}"), "serve 7000").unwrap();
        }
        (0..n).for_each(|i| drop(tell(&s, &format!("m{i}"), "x")));
        let port = s.port;
        let work: Vec<_> = (0..8)
            .map(|i| {
                let (mut c, key) = (s.client(), s.key.clone());
                std::thread::spawn(move || {
                    let (mut done, mut last) = (0, String::from("closed"));
                    loop {
                        // Every other time over a new connection.
                        if done % 2 == 1 {
                            match Client::new(&format!("127.0.0.1:{port}"), &key) {
                                Ok(n) => c = n,
                                Err(_) => return (done, last),
                            }
                        }
                        match c.call("POST", &format!("/v1/sessions/m{}/exec", i * 37), b"{\"command\":\"append /work/f x\"}") {
                            Ok((200, _)) => done += 1,
                            Ok((st, b)) => {
                                last = format!("{st} {}", String::from_utf8_lossy(&b));
                                return (done, last);
                            }
                            Err(_) => return (done, last),
                        }
                    }
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(100));
        term(&mut s, 1);
        let work: Vec<(usize, String)> = work.into_iter().map(|t| t.join().unwrap()).collect();
        s.restart();
        for (i, (done, last)) in work.iter().enumerate() {
            let (_, b) = s.client().call("GET", &format!("/v1/sessions/m{}/files?path=/work/f", i * 37), b"").unwrap();
            if b.len() < *done {
                bad.push(format!("{mode}: m{}: {done} times 200, has {}", i * 37, b.len()));
            }
            if last != "closed" && !last.starts_with("503") {
                bad.push(format!("{mode}: m{} heard {last}", i * 37));
            }
        }
        println!("{mode}: {work:?}");
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// What was deleted stays deleted, also when the disk won't give up its file at first and the log is cut meanwhile. That a file can't be deleted
/// is made with chattr.
#[test]
fn a_deleted_session_does_not_come_back() {
    if really("delta") == "tree" {
        return does_not_apply(
            "the store has no file for each session; for deletions there see `a_deletion_that_was_answered_survives_a_kill`",
        );
    }
    let mut bad = vec![];
    for (mode, fails, cut) in [("delta", false, true), ("delta", true, false), ("delta", true, true)] {
        let mut s = Server::new(&format!("gone-{mode}-{fails}-{cut}"), mode);
        let names = |s: &Server, p: &str| {
            let l = std::fs::read_dir(&s.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap());
            let mut l: Vec<_> = l.filter(|n| n.starts_with(p)).collect();
            l.sort();
            l
        };
        let attr = |f: &str, dir: &std::path::Path, how: &str| {
            Command::new("chattr").arg(how).arg(dir.join(f)).status().is_ok_and(|s| s.success())
        };
        let cuts = |s: &Server, n: usize| {
            for _ in 0..n {
                let (first, t0) = (names(s, "wal-0")[0].clone(), Instant::now());
                while names(s, "wal-0")[0] == first {
                    assert!(t0.elapsed() < Duration::from_secs(60), "the log is never cut");
                    (0..50).for_each(|i| drop(exec(&mut s.client(), "b", &format!("append /work/f {i},")).unwrap()));
                    s.client().call("POST", "/v1/sessions/b/park", b"").unwrap();
                }
            }
        };
        exec(&mut s.client(), "a", "append /work/f one,").unwrap();
        s.client().call("POST", "/v1/sessions/a/park", b"").unwrap();
        // Stored in a file once the log goes on without it.
        let t0 = Instant::now();
        while names(&s, "s-").is_empty() {
            assert!(t0.elapsed() < Duration::from_secs(20), "a is never stored");
            std::thread::sleep(Duration::from_millis(20));
        }
        let f = names(&s, "s-").remove(0);
        if fails && !attr(&f, &s.dir, "+i") {
            return not_run("no file here can be made one that can't be deleted");
        }
        assert_eq!(s.client().call("DELETE", "/v1/sessions/a", b"").unwrap().0, 200);
        cuts(&s, if cut { 2 } else { 0 });
        exec(&mut s.client(), "b", "append /work/f x,").unwrap();
        let told = |s: &Server| {
            J::parse(&s.client().call("GET", "/api/console/usage", b"").unwrap().1).unwrap().get("usage").get("undeleted").u64()
        };
        if fails {
            std::thread::sleep(Duration::from_millis(1500));
            if told(&s) != Some(1) {
                bad.push(format!("{mode} {cut}: the server says {:?} is left to delete", told(&s)));
            }
        }
        s.crash();
        s.restart();
        if s.client().call("GET", "/v1/sessions/a", b"").unwrap().0 != 404 {
            bad.push(format!("{mode}, the file stays: {fails}, log cut: {cut}: a is back"));
        }
        // It still can't be deleted, and that start is not the last one either.
        cuts(&s, if cut { 2 } else { 0 });
        s.crash();
        if fails {
            attr(&f, &s.dir, "-i");
        }
        s.restart();
        if s.client().call("GET", "/v1/sessions/a", b"").unwrap().0 != 404 {
            bad.push(format!("{mode}, the file stays: {fails}, log cut: {cut}: a is back after the second start"));
        }
        // Now it can.
        let t0 = Instant::now();
        while s.dir.join(&f).exists() || told(&s) != Some(0) {
            if t0.elapsed() > Duration::from_secs(10) {
                bad.push(format!("{mode} {fails} {cut}: the file is never deleted, or the server never says so: {:?}", told(&s)));
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// The server is killed at any moment after it has answered a deletion, while another session has the log cut.
#[test]
fn a_deletion_that_was_answered_survives_a_kill() {
    let mut bad = vec![];
    for mode in ["delta", "tree"] {
        let mut s = Server::new(&format!("killed-{mode}"), mode);
        let mut said = 0;
        for round in 0..24u64 {
            let (gone, quit) = (format!("d{round}"), Arc::new(AtomicBool::new(false)));
            exec(&mut s.client(), &gone, "append /work/f one,").unwrap();
            s.client().call("POST", &format!("/v1/sessions/{gone}/park"), b"").unwrap();
            let (mut c, q) = (s.client(), quit.clone());
            let busy = std::thread::spawn(move || {
                let mut n = 0;
                while !q.load(Relaxed) && exec(&mut c, "b", "append /work/f x").is_ok() {
                    n += 1;
                    if n % 40 == 0 {
                        let _ = c.call("POST", "/v1/sessions/b/park", b"");
                    }
                }
                n
            });
            std::thread::sleep(Duration::from_millis(20));
            assert_eq!(s.client().call("DELETE", &format!("/v1/sessions/{gone}"), b"").unwrap().0, 200);
            // From at once to 1.4 s: the thread that tidies up comes every second.
            std::thread::sleep(Duration::from_micros(if round == 0 { 0 } else { 50 << (round * 15 / 23) }));
            s.crash();
            quit.store(true, Relaxed);
            said += busy.join().unwrap();
            s.restart();
            let mut c = s.client();
            for r in 0..=round {
                if c.call("GET", &format!("/v1/sessions/d{r}"), b"").unwrap().0 != 404 {
                    bad.push(format!("{mode}: d{r} is back after round {round}"));
                }
            }
            let has = c.call("GET", "/v1/sessions/b/files?path=/work/f", b"").unwrap().1.len();
            if has < said {
                bad.push(format!("{mode}: b has {has} of {said} after round {round}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
/// Whoever stops a server often kills it when it takes too long, `docker stop` after 10 s. How many machines have lost something then?
#[test]
#[ignore = "a measurement"]
fn a_stop_that_is_cut_short() {
    for mode in ["delta", "tree"] {
        for after in [10, 30, 60, 100, 200, 400] {
            let mut s = Server::new(&format!("cut-{mode}"), mode);
            let n = 300;
            let mut c = s.client();
            for i in 0..n {
                exec(&mut c, &format!("m{i}"), "serve 7000").unwrap();
            }
            (0..n).for_each(|i| drop(tell(&s, &format!("m{i}"), "x")));
            // SAFETY: a signal to our own child, which has not been waited for.
            unsafe { libc::kill(s.child.id() as i32, libc::SIGTERM) };
            std::thread::sleep(Duration::from_millis(after));
            s.crash();
            s.restart();
            let mut c = s.client();
            let lost = (0..n)
                .filter(|i| c.call("GET", &format!("/v1/sessions/m{i}/files?path=/work/log"), b"").unwrap().1 != b"unsynced x\n")
                .count();
            println!("{mode}: killed {after} ms after the signal: {lost} of {n} lost something");
        }
    }
}
/// A stop with a store that is full cannot save everything. Then it says of whom, and what was acknowledged before is there.
#[test]
fn a_stop_with_a_full_store_says_so() {
    let mut s = Server::new("fullstop", "tree");
    let mut c = s.client();
    exec(&mut c, "small", "serve 7000").unwrap();
    exec(&mut c, "big", "serve 7000").unwrap();
    exec(&mut c, "big", "append /work/f kept").unwrap();
    let b: Vec<u8> = (0..1 << 20).map(|i| (i / 4096) as u8 | 1).collect();
    let put = |c: &mut Client, id: &str, f: u32| c.call("PUT", &format!("/v1/sessions/{id}/files?path=b{f}"), &b).unwrap().0;
    // The scripted guest hands over all of its pages each time, so this one needs 20 MiB of room to be stored again.
    (0..20).for_each(|f| assert_eq!(put(&mut c, "big", f), 200));
    let mut n = 0;
    while c.call("POST", "/v1/sessions", format!("{{\"session_id\":\"o{n}\"}}").as_bytes()).unwrap().0 == 200
        && put(&mut c, &format!("o{n}"), 0) == 200
    {
        n += 1;
        assert!(n < 64, "everything fits");
    }
    // It is told what the store has no room for.
    drop(tell(&s, "big", "x"));
    drop(tell(&s, "small", "x"));
    term(&mut s, 1);
    let log = log_of(&s.dir);
    assert!(log.contains("the last state of big could not be saved") && !log.contains("of small"), "{log}");
    s.restart();
    let mut c = s.client();
    let f = |c: &mut Client, p: &str| c.call("GET", &format!("/v1/sessions/big/files?path={p}"), b"").unwrap().1;
    assert_eq!(f(&mut c, "/work/f"), b"kept");
    // The control: it really was lost.
    assert_ne!(f(&mut c, "/work/log"), b"unsynced x\n");
    assert_eq!(c.call("GET", "/v1/sessions/small/files?path=/work/log", b"").unwrap().1, b"unsynced x\n");
}
