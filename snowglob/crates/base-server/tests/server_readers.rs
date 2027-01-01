//! How long an answer may wait for who reads it (`pace` of crates/base-edge), on every way from the server to a client: an HTTP
//! reply, a stream, a published port and the Unix socket.
#[allow(dead_code, unused_imports)]
mod serving;
use serving::*;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// So long the readers below are slow. One below the least rate is given up after 60 s and what its bytes earn it: at a quarter of
/// the rate 80 s.
const SLOW_FOR: Duration = Duration::from_secs(105);
/// A quarter of the least rate, and four times it. All are slower than what is sent, so all keep the server waiting all the time.
const TOO_SLOW: usize = 4 << 10;
const STEADY: usize = 64 << 10;
/// A little above the least rate.
const JUST: usize = 20 << 10;

/// Takes `rate` bytes a second while the others are slow, and then the rest at once. All that came.
fn read_at(mut s: impl Read + AsRawFd, rate: usize) -> Vec<u8> {
    let (t, mut all, mut b) = (Instant::now(), vec![], [0; 4096]);
    while t.elapsed() < SLOW_FOR {
        if all.len() as f64 >= rate as f64 * t.elapsed().as_secs_f64() {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        match s.read(&mut b) {
            Ok(n) if n > 0 => all.extend_from_slice(&b[..n]),
            _ => return all,
        }
    }
    // A small window makes the rest take minutes on some kernels.
    window(&s, 1 << 20);
    // The end, or an error: the server has closed it, or has nothing more.
    let mut b = vec![0; 1 << 20];
    while let Ok(n @ 1..) = s.read(&mut b) {
        all.extend_from_slice(&b[..n]);
    }
    all
}
fn window(s: &impl AsRawFd, n: libc::c_int) {
    // SAFETY: an open socket, and an option of the size given.
    let r = unsafe { libc::setsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVBUF, (&raw const n).cast(), 4) };
    assert_eq!(r, 0);
}
/// With a small window, so that what is not read stays with the server.
fn narrow(s: &TcpStream) {
    window(s, 16 << 10);
}
fn post(s: &Server, path: &str, body: &str) -> TcpStream {
    let mut t = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    t.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let (key, n) = (&s.key, body.len());
    let q =
        format!("POST {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nAuthorization: Bearer {key}\r\nContent-Length: {n}\r\n\r\n{body}");
    t.write_all(q.as_bytes()).unwrap();
    t
}
/// A session with a file of a MiB, and the command that shows it `n` times.
fn much(s: &Server, name: &str, n: usize) -> String {
    let mut c = s.client();
    exec(&mut c, name, "echo made").unwrap();
    let (st, b) = c.call("PUT", &format!("/v1/sessions/{name}/files?path=big"), &vec![b'x'; 1 << 20]).unwrap();
    assert_eq!(st, 200, "{}", String::from_utf8_lossy(&b));
    vec!["cat /work/big"; n].join(";")
}
/// So many MiB for a reader at this rate: more than it takes while it is slow and the host's buffers hold, and not much more, since
/// the rest has to be read as well.
fn mib(rate: usize) -> usize {
    if rate >= STEADY {
        14
    } else {
        7
    }
}
fn ends_with(b: &[u8], what: &str) -> bool {
    String::from_utf8_lossy(&b[b.len().saturating_sub(1000)..]).contains(what)
}

/// Each way with a reader that is too slow and one that is slow but steady, all at the same time. The first takes something every
/// few seconds, so no limit on one write ends it. And two streams that take long because of their command, not of their reader.
#[test]
fn who_reads_too_slowly_is_given_up_and_who_keeps_up_is_not() {
    let sock = std::env::temp_dir().join(format!("snowglob-readers-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let s = Server::new_with("readers", "delta", |c| _ = c.env("FAKE_SOCKET", &sock));
    // What came, and if it was all.
    type Case<'a> = Box<dyn Fn(usize, &str) -> (usize, bool) + Send + Sync + 'a>;
    let reply = |rate, name: &str| {
        let cmd = much(&s, name, 7);
        let t = post(&s, &format!("/v1/sessions/{name}/exec"), &format!("{{\"command\":\"{cmd}\"}}"));
        narrow(&t);
        let b = read_at(t, rate);
        (b.len(), b.len() > 7 << 20 && b.ends_with(b"}"))
    };
    let stream = |rate, name: &str| {
        let cmd = much(&s, name, mib(rate));
        let t = post(&s, &format!("/v1/sessions/{name}/exec/stream"), &format!("{{\"command\":\"{cmd}\"}}"));
        narrow(&t);
        let b = read_at(t, rate);
        (b.len(), b.len() > mib(rate) << 20 && ends_with(&b, "\"type\":\"exit\"") && b.ends_with(b"0\r\n\r\n"))
    };
    let port = |rate, name: &str| {
        exec(&mut s.client(), name, "serve 80").unwrap();
        let at = services(&s, name).get("services").arr()[0].get("tap_port").u64().unwrap() as u16;
        let mut t = TcpStream::connect(("127.0.0.1", at)).unwrap();
        t.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        narrow(&t);
        let mut m = vec![b'x'; mib(rate) << 20];
        m[..8].copy_from_slice(b"unsynced");
        *m.last_mut().unwrap() = b'\n';
        t.write_all(&m).unwrap();
        let b = read_at(t, rate);
        (b.len(), b == m)
    };
    let socket = |rate, _: &str| {
        let mut t = UnixStream::connect(&sock).unwrap();
        t.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut line = vec![];
        while !line.ends_with(b"\n") {
            let mut b = [0];
            t.read_exact(&mut b).unwrap();
            line.push(b[0]);
        }
        let j = J::parse(&line).unwrap();
        let cmd = much(&s, j.get("session_id").str().unwrap(), 7);
        t.write_all(format!("{{\"id\":7,\"op\":\"exec\",\"command\":\"{cmd}\"}}\n").as_bytes()).unwrap();
        let b = read_at(t, rate);
        (b.len(), b.len() > 7 << 20 && b.ends_with(b"}\n"))
    };
    let ways: [(&str, Case); 4] =
        [("reply", Box::new(reply)), ("stream", Box::new(stream)), ("port", Box::new(port)), ("socket", Box::new(socket))];
    std::thread::scope(|t| {
        // Read as it comes, for longer than a reader may keep the server waiting: its age is no reason to end it.
        let long = ["few", "much"].map(|name| {
            let s = &s;
            t.spawn(move || {
                let cmd = if name == "few" { "echo x".into() } else { much(s, name, 1) };
                exec(&mut s.client(), name, "echo made").unwrap();
                let (cmd, n) = (vec![format!("{cmd};sleep 1500"); 60].join(";"), if name == "few" { 60 } else { 60 << 20 });
                let t = Instant::now();
                let b = read_at(
                    post(s, &format!("/v1/sessions/{name}/exec/stream"), &format!("{{\"command\":\"{cmd}\",\"timeout_ms\":300000}}")),
                    1 << 30,
                );
                let whole = b.iter().filter(|c| **c == b'x').count() >= n && ends_with(&b, "\"exit_code\":0") && b.ends_with(b"0\r\n\r\n");
                (name, t.elapsed(), b.len(), whole)
            })
        });
        let all: Vec<_> = ways
            .iter()
            .flat_map(|(way, f)| [(way, f, "slow", TOO_SLOW), (way, f, "steady", STEADY), (way, f, "just", JUST)])
            .map(|(way, f, who, rate)| t.spawn(move || (way, who, f(rate, &format!("{way}-{who}")))))
            .collect();
        let mut wrong = vec![];
        for r in all {
            let (way, who, (n, whole)) = r.join().unwrap();
            eprintln!("{way}: the {who} reader got {n} bytes, whole: {whole}");
            if whole != (who != "slow") {
                wrong.push(format!("{way}: the {who} reader got {n} bytes, whole: {whole}"));
            }
        }
        for r in long {
            let (name, took, n, whole) = r.join().unwrap();
            eprintln!("a long stream of {name}: {n} bytes in {took:?}, whole: {whole}");
            if !whole || took < Duration::from_secs(80) {
                wrong.push(format!("a long stream of {name}: {n} bytes in {took:?}, whole: {whole}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    });
    let _ = std::fs::remove_file(&sock);
}

/// Small answers on one connection that follow each other at once count together, as one large one does.
#[test]
fn many_small_replies_have_one_limit_together() {
    const N: usize = 40_000;
    let s = Server::new("readers-many", "delta");
    exec(&mut s.client(), "one", "echo made").unwrap();
    let t = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    t.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    narrow(&t);
    let q = format!("GET /v1/sessions HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\n\r\n", s.key).repeat(N);
    let mut w = t.try_clone().unwrap();
    // It ends with the connection, or when everything is asked.
    let ask = std::thread::spawn(move || _ = w.write_all(q.as_bytes()));
    let b = read_at(t, TOO_SLOW);
    ask.join().unwrap();
    let n = String::from_utf8_lossy(&b).matches("HTTP/1.1 200").count();
    eprintln!("{n} replies, {} bytes", b.len());
    assert!(n > 100 && n < N, "{n} of {N} replies");
}

/// The same on the Unix socket, whose reading thread writes some answers itself: whoever is given up there takes the session along.
#[test]
fn a_client_of_the_socket_that_is_given_up_leaves_no_session() {
    let sock = std::env::temp_dir().join(format!("snowglob-readers-gone-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let s = Server::new_with("readers-gone", "delta", |c| _ = c.env("FAKE_SOCKET", &sock));
    let there = |name: &str| s.client().call("GET", &format!("/v1/sessions/{name}"), b"").unwrap().0 == 200;
    let all: Vec<_> = [None, Some(Duration::from_secs(2))]
        .map(|every| {
            let mut t = UnixStream::connect(&sock).unwrap();
            let mut line = vec![];
            while !line.ends_with(b"\n") {
                let mut b = [0];
                t.read_exact(&mut b).unwrap();
                line.push(b[0]);
            }
            let name = J::parse(&line).unwrap().get("session_id").str().unwrap().to_string();
            assert!(there(&name), "the control: a session that is there is seen");
            let mut w = t.try_clone().unwrap();
            std::thread::spawn(move || _ = w.write_all(&b"x\n".repeat(400_000)));
            // One reads nothing, the other an answer every 2 s.
            if let Some(d) = every {
                let mut r = t.try_clone().unwrap();
                std::thread::spawn(move || {
                    while r.read(&mut [0; 36]).is_ok_and(|n| n > 0) {
                        std::thread::sleep(d);
                    }
                });
            }
            (every, name, t)
        })
        .into();
    std::thread::sleep(Duration::from_secs(80));
    let left: Vec<_> = all.iter().filter(|(_, name, _)| there(name)).map(|(every, ..)| every).collect();
    all.iter().for_each(|(_, _, t)| _ = t.shutdown(std::net::Shutdown::Both));
    let _ = std::fs::remove_file(&sock);
    assert!(left.is_empty(), "sessions left of those who read every {left:?}");
}
