//! The broker against servers that the test starts on 127.0.0.1, with a resolver that lies on demand.
#[path = "../../not_run.rs"]
mod not_run;

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned};
use snowglob_net::audit::{verify, Audit};
use snowglob_net::broker::{Broker, Resolver};
use snowglob_net::ca::Ca;
use snowglob_net::proto::{Frames, Message, ToBroker, ToWorker};
use snowglob_net::Operator;

const ACCES: i32 = 13;
const NO_ROOM: i32 = 99;
const KEY: &str = "sk-very-secret-0123456789";

/// Each lookup of a name takes the next answer; the last one stays.
#[derive(Default)]
struct Fake {
    answers: Mutex<HashMap<String, Vec<Vec<IpAddr>>>>,
    asked: AtomicUsize,
    /// Lookups of names that begin with "slow." wait while this is set.
    slow: AtomicBool,
}
impl Fake {
    fn set(&self, name: &str, answers: &[&[&str]]) {
        let l = answers.iter().map(|a| a.iter().map(|s| s.parse().unwrap()).collect()).collect();
        self.answers.lock().unwrap().insert(name.into(), l);
    }
}
impl Resolver for Fake {
    fn lookup(&self, name: &str) -> std::io::Result<Vec<IpAddr>> {
        self.asked.fetch_add(1, SeqCst);
        while name.starts_with("slow.") && self.slow.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut m = self.answers.lock().unwrap();
        let l = m.get_mut(name).ok_or(ErrorKind::NotFound)?;
        Ok(if l.len() > 1 { l.remove(0) } else { l[0].clone() })
    }
}

struct World {
    link: UnixStream,
    frames: Frames,
    dns: Arc<Fake>,
    dir: PathBuf,
    ca: String,
    next: u64,
    /// Everything the worker, and so the guest, ever got.
    seen: Vec<u8>,
    broker: Option<std::thread::JoinHandle<std::io::Result<()>>>,
    /// The disk of the audit log has no room to spare.
    short: Arc<AtomicBool>,
    /// Making sure of a line of the audit log waits while this is set.
    slow_disk: Arc<AtomicBool>,
}
impl World {
    fn new(operator: &str) -> World {
        World::with(operator, RootCertStore::empty())
    }
    fn with(operator: &str, roots: RootCertStore) -> World {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("snowglob-net-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("key");
        std::fs::write(&key, format!("{KEY}\n")).unwrap();
        std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let op = Operator::parse(&operator.replace("KEYFILE", key.to_str().unwrap())).unwrap();
        let dns = Arc::new(Fake::default());
        let ca = Ca::load_or_create(&dir).unwrap();
        let short = Arc::new(AtomicBool::new(false));
        let no = short.clone();
        let slow_disk = Arc::new(AtomicBool::new(false));
        let slow = slow_disk.clone();
        let audit = Audit::keeping(&dir.join("audit"), op.audit).unwrap().with_room(move |_| !no.load(SeqCst)).with_sync(move |f| {
            while slow.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            f.sync_data()
        });
        let b = Broker::new(op, dns.clone(), audit, Some(ca), roots).unwrap();
        let (link, other) = UnixStream::pair().unwrap();
        link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let broker = Some(std::thread::spawn(move || b.run(other)));
        let mut w = World { link, frames: Frames::default(), dns, dir, ca: String::new(), next: 1, seen: vec![], broker, short, slow_disk };
        let ToWorker::Hello { certificate, operator } = w.recv() else { panic!() };
        assert!(!operator.contains(KEY) && Operator::without_keys(&operator).is_ok());
        w.ca = certificate;
        w
    }
    fn send(&mut self, m: ToBroker) {
        let mut b = Vec::new();
        m.encode(&mut b);
        self.link.write_all(&b).unwrap();
    }
    /// What comes, or none if nothing does for 300 ms.
    fn unless_quiet(&mut self, b: &mut [u8]) -> Option<usize> {
        self.link.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let t = Instant::now();
        let n = loop {
            match self.link.read(b) {
                // See `recv`; the wait begins anew.
                Err(e) if e.kind() == ErrorKind::Interrupted && t.elapsed().as_millis() < 300 => {}
                n => break n.ok(),
            }
        };
        self.link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        n
    }
    fn recv(&mut self) -> ToWorker {
        let mut b = [0; 65536];
        loop {
            if let Some(m) = self.frames.take::<ToWorker>().unwrap() {
                return m;
            }
            // With a time limit on it, a read ends when the process was stopped for a moment, too.
            let n = match self.link.read(&mut b) {
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                n => n.expect("the broker says nothing"),
            };
            assert!(n > 0, "the broker hung up");
            self.seen.extend(&b[..n]);
            self.frames.push(&b[..n]);
        }
    }
    /// The next message about this connection; an earlier one may still be ending.
    fn about(&mut self, conn: u64) -> ToWorker {
        loop {
            let m = self.recv();
            match m {
                ToWorker::Opened { conn: c, .. }
                | ToWorker::Data { conn: c, .. }
                | ToWorker::Fin { conn: c }
                | ToWorker::Reset { conn: c, .. }
                | ToWorker::Sent { conn: c, .. }
                    if c != conn => {}
                m => return m,
            }
        }
    }
    fn session(&mut self, id: u64, policy: &str) {
        self.send(ToBroker::Session { id, label: format!("s{id}"), policies: vec![policy.into()] });
        assert_eq!(self.recv(), ToWorker::Ready { id, error: String::new() });
    }
    /// The new connection, or an errno.
    fn open_as(&mut self, session: u64, host: &str, port: u16) -> Result<u64, i32> {
        let conn = self.next;
        self.next += 1;
        self.send(ToBroker::Open { conn, session, host: host.into(), port });
        match self.about(conn) {
            ToWorker::Opened { errno: 0, .. } => Ok(conn),
            ToWorker::Opened { errno, .. } => Err(errno),
            m => panic!("{m:?}"),
        }
    }
    fn open(&mut self, host: &str, port: u16) -> Result<u64, i32> {
        self.open_as(1, host, port)
    }
    fn data(&mut self, conn: u64, data: &[u8]) {
        self.send(ToBroker::Data { conn, data: data.into() });
    }
    /// Data until the connection ends: what came, and the reason if it was reset.
    fn drain(&mut self, conn: u64) -> (Vec<u8>, Option<String>) {
        let mut all = Vec::new();
        loop {
            match self.about(conn) {
                ToWorker::Data { data, .. } => {
                    self.send(ToBroker::Taken { conn, n: data.len() as u32 });
                    all.extend(data);
                }
                ToWorker::Fin { .. } => return (all, None),
                ToWorker::Reset { why, .. } => return (all, Some(why)),
                ToWorker::Sent { .. } => {}
                m => panic!("{m:?}"),
            }
        }
    }
    fn audit(&self) -> Vec<serde_json::Value> {
        let t = std::fs::read(self.dir.join("audit")).unwrap();
        verify(&t).unwrap();
        String::from_utf8(t).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
    /// End it and read what it wrote until then.
    fn end(mut self) -> Vec<serde_json::Value> {
        let _ = self.link.shutdown(std::net::Shutdown::Both);
        self.broker.take().unwrap().join().expect("the broker panicked").unwrap();
        self.audit()
    }
    /// Lines of one kind: name and error.
    fn logged(&self, kind: &str) -> Vec<(String, String)> {
        let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
        self.audit().iter().filter(|l| l["kind"] == kind).map(|l| (s(&l["name"]), s(&l["error"]))).collect()
    }
}
impl Drop for World {
    fn drop(&mut self) {
        let _ = self.link.shutdown(std::net::Shutdown::Both);
        // A broker that never ends is one of the faults to be found: then nobody waits for it.
        if !std::thread::panicking() {
            if let Some(b) = self.broker.take() {
                b.join().expect("the broker panicked").unwrap();
            }
            std::fs::remove_dir_all(&self.dir).unwrap();
        }
    }
}

/// Wait until `n` is `want`; the other side counts on a thread of its own.
fn reaches(n: &AtomicUsize, want: usize) -> bool {
    let t = Instant::now();
    while n.load(SeqCst) < want && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    n.load(SeqCst) == want
}
/// A server that runs `f` for each connection and counts them.
fn serve(f: impl Fn(TcpStream) + Send + Sync + 'static) -> (u16, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (port, n) = (l.local_addr().unwrap().port(), Arc::new(AtomicUsize::new(0)));
    let (m, f) = (n.clone(), Arc::new(f));
    std::thread::spawn(move || {
        for s in l.incoming() {
            m.fetch_add(1, SeqCst);
            let (s, f) = (s.unwrap(), f.clone());
            std::thread::spawn(move || f(s));
        }
    });
    (port, n)
}
fn echo(mut s: TcpStream) {
    let mut b = [0; 4096];
    while let Ok(n @ 1..) = s.read(&mut b) {
        let _ = s.write_all(&b[..n]);
    }
}
fn op(more: &str) -> String {
    format!(r#"{{"allow":[{{"host":"*.example.com","ports":[PORT],"plain":true}}],"permit_host":["127.0.0.1:PORT"]{more}}}"#)
}
fn all(port: u16) -> String {
    format!(r#"{{"allow":[{{"host":"*.example.com","ports":[{port}],"plain":true}}]}}"#)
}

/// A session the worker must not send: the broker cannot read it, and stops. This is why the worker checks the size first.
#[test]
fn a_session_larger_than_a_frame_ends_the_broker() {
    let mut w = World::new(&op("").replace("PORT", "1"));
    let big = format!("{{\"allow\":[]{}}}", " ".repeat(snowglob_net::proto::BODY_MAX));
    assert!(!snowglob_net::proto::session_fits(std::slice::from_ref(&big)));
    let mut b = Vec::new();
    ToBroker::Session { id: 1, label: "s1".into(), policies: vec![big] }.encode(&mut b);
    // It may hang up before all of it is written.
    let _ = w.link.write_all(&b);
    let mut b = [0; 64];
    assert!(matches!(w.link.read(&mut b), Ok(0) | Err(_)), "the broker goes on");
    let ended = w.broker.take().unwrap().join().unwrap();
    assert!(ended.is_err(), "{ended:?}");
}
#[test]
fn relays_both_ways_and_half_closes() {
    let (port, _) = serve(|mut s| {
        let mut b = Vec::new();
        s.read_to_end(&mut b).unwrap();
        b.reverse();
        s.write_all(&b).unwrap();
    });
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    let c = w.open("A.example.com", port).unwrap();
    w.data(c, b"abc");
    w.send(ToBroker::Fin { conn: c });
    assert_eq!(w.drain(c), (b"cba".to_vec(), None));
    std::thread::sleep(Duration::from_millis(50));
    let l = w.audit();
    let close = l.iter().find(|l| l["kind"] == "close").unwrap();
    assert_eq!((&close["bytes_in"], &close["bytes_out"], &close["error"]), (&3.into(), &3.into(), &"".into()));
    assert_eq!(l[0]["kind"], "open");
    assert_eq!((&l[0]["ip"], &l[0]["session"]), (&"127.0.0.1".into(), &"s1".into()));
}

#[test]
fn what_no_rule_allows_is_refused_without_a_lookup() {
    let (port, n) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("evil.org", &[&["127.0.0.1"]]);
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    for (h, p) in [
        ("evil.org", port),
        ("example.com", port),
        ("a.b.example.com", port),
        ("a.example.com", port ^ 1),
        ("127.0.0.1", port),
        ("::1", port),
        ("::ffff:127.0.0.1", port),
        ("", port),
        ("a.example.com\0", port),
        ("127.1", port),
    ] {
        assert_eq!(w.open(h, p), Err(ACCES), "{h}");
    }
    assert_eq!(w.open_as(2, "a.example.com", port), Err(ACCES), "a session nobody registered");
    assert_eq!((w.dns.asked.load(SeqCst), n.load(SeqCst)), (0, 0));
    assert_eq!(w.logged("deny").len(), 10);
}

#[test]
fn names_that_lead_to_blocked_addresses() {
    let (port, n) = serve(echo);
    // Nothing private is permitted here.
    let mut w = World::new(&op("").replace("PORT", &port.to_string()).replace("127.0.0.1", "10.9.9.9"));
    w.session(1, &all(port));
    for a in [
        "127.0.0.1",
        "127.8.8.8",
        "::1",
        "::ffff:127.0.0.1",
        "64:ff9b::7f00:1",
        "0.0.0.0",
        "::",
        "10.0.0.1",
        "172.16.0.1",
        "192.168.1.1",
        "100.64.0.1",
        "169.254.169.254",
        "::ffff:169.254.169.254",
        "fe80::1",
        "fd00:ec2::254",
        "168.63.129.16",
        "100.100.100.200",
        "192.0.0.192",
        "224.0.0.1",
        "255.255.255.255",
        "198.18.0.1",
    ] {
        w.dns.set("a.example.com", &[&[a]]);
        assert_eq!(w.open("a.example.com", port), Err(ACCES), "{a}");
    }
    assert_eq!(n.load(SeqCst), 0);
    assert!(w.logged("open").is_empty());
    assert!(w.logged("deny").iter().all(|d| d.1 == "address is blocked"));
}

#[test]
fn of_mixed_answers_only_the_good_one_is_used() {
    let (port, n) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["169.254.169.254", "127.0.0.2", "::1", "127.0.0.1", "10.0.0.1"]]);
    w.session(1, &all(port));
    assert!(w.open("a.example.com", port).is_ok());
    assert!(reaches(&n, 1));
    let ips: Vec<_> = w.audit().iter().map(|l| l["ip"].as_str().unwrap().to_string()).collect();
    assert_eq!(ips, ["127.0.0.1"]);
}

#[test]
fn dns_that_changes_its_answer_gains_nothing() {
    let (port, n) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"], &["127.0.0.2"], &["169.254.169.254"], &["127.0.0.1"]]);
    w.session(1, &all(port));
    let r: Vec<_> = (0..4).map(|_| w.open("a.example.com", port).err()).collect();
    assert_eq!(r, [None, Some(ACCES), Some(ACCES), None]);
    assert_eq!(w.dns.asked.load(SeqCst), 4, "one lookup per connection");
    assert!(reaches(&n, 2));
}

#[test]
fn a_redirect_is_a_connection_like_any_other() {
    let (port, _) = serve(|mut s| {
        let _ = s.read(&mut [0; 4096]);
        let _ = s.write_all(b"HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/latest/meta-data/\r\nContent-Length: 0\r\n\r\n");
    });
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.dns.set("inside.example.com", &[&["169.254.169.254"]]);
    w.session(1, &all(port));
    let c = w.open("a.example.com", port).unwrap();
    w.data(c, b"GET / HTTP/1.1\r\n\r\n");
    assert!(String::from_utf8(w.drain(c).0).unwrap().contains("Location: http://169.254.169.254"));
    // What the client would do next.
    assert_eq!(w.open("169.254.169.254", 80), Err(ACCES));
    assert_eq!(w.open("inside.example.com", port), Err(ACCES));
}

#[test]
fn other_failures_look_like_themselves() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    assert_eq!(w.open("a.example.com", port), Err(111));
    assert_eq!(w.open("missing.example.com", port), Err(113));
}

// ---- TLS ----

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}
/// A server certificate for `name`, and the root store that trusts it.
fn certificate(name: &str) -> (Arc<ServerConfig>, RootCertStore) {
    let c = rcgen::generate_simple_self_signed(vec![name.to_string()]).unwrap();
    let key = PrivateKeyDer::from_pem_slice(c.signing_key.serialize_pem().as_bytes()).unwrap();
    let s = ServerConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap().with_no_client_auth();
    let mut roots = RootCertStore::empty();
    roots.add(c.cert.der().clone()).unwrap();
    (Arc::new(s.with_single_cert(vec![c.cert.der().clone()], key).unwrap()), roots)
}
/// The guest's side of TLS over the link.
struct Guest<'a> {
    w: &'a mut World,
    conn: u64,
    buf: Vec<u8>,
    end: Option<Option<String>>,
}
impl Read for Guest<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        while self.buf.is_empty() && self.end.is_none() {
            match self.w.about(self.conn) {
                ToWorker::Data { data, .. } => self.buf = data,
                ToWorker::Fin { .. } => self.end = Some(None),
                ToWorker::Reset { why, .. } => self.end = Some(Some(why)),
                _ => {}
            }
        }
        if let (true, Some(Some(why))) = (self.buf.is_empty(), &self.end) {
            return Err(std::io::Error::other(why.clone()));
        }
        let n = b.len().min(self.buf.len());
        b[..n].copy_from_slice(&self.buf[..n]);
        self.buf.drain(..n);
        Ok(n)
    }
}
impl Write for Guest<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.w.data(self.conn, b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
/// Speak TLS as `name` over an open connection, send `req`, return the whole answer.
fn tls(w: &mut World, conn: u64, name: &str, sni: bool, roots: RootCertStore, req: &str) -> Result<String, String> {
    let mut cfg = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    cfg.enable_sni = sni;
    let c = ClientConnection::new(Arc::new(cfg), name.to_string().try_into().unwrap()).unwrap();
    let mut s = StreamOwned::new(c, Guest { w, conn, buf: vec![], end: None });
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut out = String::new();
    s.read_to_string(&mut out).map_err(|e| format!("{e} after {out:?}"))?;
    Ok(out)
}
fn tls_server(
    cfg: Arc<ServerConfig>,
    got: Arc<Mutex<Vec<u8>>>,
    answer: impl Fn(&str) -> String + Send + Sync + 'static,
) -> (u16, Arc<AtomicUsize>) {
    serve(move |s| {
        let mut s = StreamOwned::new(ServerConnection::new(cfg.clone()).unwrap(), s);
        let (mut b, mut req) = ([0; 4096], Vec::new());
        // Up to the end of the head and of the body it announces, or to "END". Who answers and closes before that resets the
        // connection under a guest that is still sending.
        let whole = |r: &[u8]| {
            let r = String::from_utf8_lossy(r);
            let Some((head, body)) = r.split_once("\r\n\r\n") else { return false };
            let n = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok());
            body.len() >= n.unwrap_or(0)
        };
        while !whole(&req) && !req.ends_with(b"END") {
            match s.read(&mut b) {
                Ok(n @ 1..) => req.extend(&b[..n]),
                _ => return,
            }
        }
        got.lock().unwrap().extend(&req);
        let _ = s.write_all(answer(&String::from_utf8_lossy(&req)).as_bytes());
        s.conn.send_close_notify();
        let _ = s.flush();
    })
}

#[test]
fn tls_rules_check_the_server_name_before_the_server_sees_a_byte() {
    let (cfg, roots) = certificate("a.example.com");
    let got = Arc::new(Mutex::new(vec![]));
    let (good, _) = tls_server(cfg, got.clone(), |_| "HTTP/1.1 200 OK\r\n\r\nhi".into());
    let bytes = Arc::new(AtomicUsize::new(0));
    let b2 = bytes.clone();
    let (watch, _) = serve(move |mut s| {
        let mut b = [0; 4096];
        while let Ok(n @ 1..) = s.read(&mut b) {
            b2.fetch_add(n, SeqCst);
        }
    });
    let rule = format!(r#"{{"allow":[{{"host":"a.example.com","ports":[{good},{watch}]}}]"#);
    let mut w = World::new(&format!(r#"{rule},"permit_host":["127.0.0.1:{good}","127.0.0.1:{watch}"]}}"#));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &format!("{rule}}}"));
    let c = w.open("a.example.com", good).unwrap();
    let r = tls(&mut w, c, "a.example.com", true, roots.clone(), "GET / HTTP/1.1\r\n\r\n");
    assert_eq!(r.unwrap(), "HTTP/1.1 200 OK\r\n\r\nhi");

    let c = w.open("a.example.com", watch).unwrap();
    assert!(tls(&mut w, c, "b.example.com", true, roots.clone(), "x").unwrap_err().contains("not the name asked for"));
    let c = w.open("a.example.com", watch).unwrap();
    assert!(tls(&mut w, c, "a.example.com", false, roots, "x").unwrap_err().contains("without a server name"));
    let c = w.open("a.example.com", watch).unwrap();
    w.data(c, b"GET / HTTP/1.1\r\nHost: a.example.com\r\n\r\n");
    assert_eq!(w.drain(c).1.as_deref(), Some("not TLS"));
    let c = w.open("a.example.com", watch).unwrap();
    w.data(c, &[22, 3, 1]);
    w.send(ToBroker::Fin { conn: c });
    assert!(w.drain(c).1.is_some());
    assert_eq!(bytes.load(SeqCst), 0);
}

// ---- limits ----

#[test]
fn connection_and_rate_limits() {
    let (port, _) = serve(echo);
    let base = op(r#","limits":{"conns":2,"rate":1000,"burst":1000},"total":{"conns":3,"rate":1000}"#);
    let mut w = World::new(&base.replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    let p = all(port);
    (1..=2).for_each(|i| w.session(i, &p));
    w.session(3, &p.replacen('{', r#"{"limits":{"rate":1,"burst":2,"conns":99},"#, 1));
    let a = w.open("a.example.com", port).unwrap();
    w.open("a.example.com", port).unwrap();
    assert_eq!(w.open("a.example.com", port), Err(NO_ROOM), "two per session, whatever it asks for");
    w.open_as(2, "a.example.com", port).unwrap();
    assert_eq!(w.open_as(2, "a.example.com", port), Err(NO_ROOM), "three for the tenant");
    w.send(ToBroker::Cut { conn: a });
    let b = w.open("a.example.com", port).unwrap();
    w.send(ToBroker::Cut { conn: b });
    for _ in 0..2 {
        let c = w.open_as(3, "a.example.com", port).unwrap();
        w.send(ToBroker::Cut { conn: c });
    }
    assert_eq!(w.open_as(3, "a.example.com", port), Err(NO_ROOM), "burst of two");
}

/// The line for a new connection is on disk before it is made. While the disk takes long for that, the connections that are
/// there go on, also when the broker writes lines of its own.
#[test]
fn a_slow_disk_holds_up_only_new_connections() {
    let (port, _) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.dns.set("b.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    let (c, d) = (w.open("a.example.com", port).unwrap(), w.open("a.example.com", port).unwrap());
    w.slow_disk.store(true, SeqCst);
    let new = (w.next, w.next += 1).0;
    w.send(ToBroker::Open { conn: new, session: 1, host: "b.example.com".into(), port });
    std::thread::sleep(Duration::from_millis(200));
    // Its end has a line in the log.
    w.send(ToBroker::Cut { conn: d });
    let t = Instant::now();
    w.data(c, b"ping");
    let slow = w.slow_disk.clone();
    let fast = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        slow.store(false, SeqCst);
    });
    let echoed = loop {
        match w.recv() {
            ToWorker::Data { conn, data } if conn == c => break data,
            _ => {}
        }
    };
    let took = t.elapsed();
    fast.join().unwrap();
    assert_eq!(&*echoed, b"ping");
    assert!(took < Duration::from_secs(2), "the connection that was there waited {took:?} for the disk");
    assert!(matches!(w.about(new), ToWorker::Opened { errno: 0, .. }), "the new one is made once the disk is done");
}

/// A second connection to the same place, whose note only counts into the line of the first: it is not made before that line is on
/// disk either. Before, the first held the log until its line was sure; now it lets go first, and the second must still wait.
#[test]
fn a_repeated_connection_waits_for_the_line_it_is_counted_in() {
    let (port, _) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("b.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    w.slow_disk.store(true, SeqCst);
    let first = (w.next, w.next += 1).0;
    w.send(ToBroker::Open { conn: first, session: 1, host: "b.example.com".into(), port });
    std::thread::sleep(Duration::from_millis(300));
    let second = (w.next, w.next += 1).0;
    w.send(ToBroker::Open { conn: second, session: 1, host: "b.example.com".into(), port });
    let slow = w.slow_disk.clone();
    let t = Instant::now();
    let fast = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        slow.store(false, SeqCst);
    });
    let opened = loop {
        match w.recv() {
            ToWorker::Opened { conn, errno: 0 } if conn == first || conn == second => break t.elapsed(),
            _ => {}
        }
    };
    fast.join().unwrap();
    assert!(opened > Duration::from_secs(2), "a connection was made after {opened:?}, while no line of it was on disk");
}

/// Connections that take long to be made, as many as the broker makes at once: a session that asks for them leaves room for
/// the others.
#[test]
fn a_session_does_not_take_all_dials() {
    let (port, _) = serve(echo);
    // Limits that an operator may set; the defaults let a session have fewer connections at once than the broker dials.
    let wide = r#""conns":1000,"rate":1000,"burst":1000"#;
    let mut w = World::new(&op(&format!(r#","limits":{{{wide}}},"total":{{{wide}}}"#)).replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.dns.set("slow.example.com", &[&["127.0.0.1"]]);
    w.dns.slow.store(true, SeqCst);
    let p = all(port).replacen('{', &format!(r#"{{"limits":{{{wide}}},"#), 1);
    (1..=2).for_each(|i| w.session(i, &p));
    let slow: Vec<u64> = (0..256).map(|_| (w.next, w.next += 1).0).collect();
    slow.iter().for_each(|&conn| w.send(ToBroker::Open { conn, session: 1, host: "slow.example.com".into(), port }));
    let other = (w.next, w.next += 1).0;
    w.send(ToBroker::Open { conn: other, session: 2, host: "a.example.com".into(), port });
    let mut opened = HashMap::new();
    while opened.len() < 257 {
        if let ToWorker::Opened { conn, errno, .. } = w.recv() {
            opened.insert(conn, errno);
            if conn == other {
                w.dns.slow.store(false, SeqCst);
            }
        }
    }
    assert_eq!(opened[&other], 0, "the other session is refused");
    let refused = slow.iter().filter(|c| opened[c] != 0).count();
    assert!(refused > 0 && refused < 256, "{refused} of the slow ones refused");
}

#[test]
fn byte_limits_cut_the_connection_and_stay() {
    let ended = Arc::new(Mutex::new(vec![]));
    let e = ended.clone();
    let (port, _) = serve(move |mut s| {
        let mut b = [0; 4096];
        let r = loop {
            match s.read(&mut b) {
                Ok(0) => break None,
                Ok(n) => drop(s.write_all(&b[..n])),
                Err(e) => break Some(e.kind()),
            }
        };
        e.lock().unwrap().push(r);
    });
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port).replacen('{', r#"{"limits":{"bytes_out":1000},"#, 1));
    w.session(2, &all(port).replacen('{', r#"{"limits":{"bytes_in":1000},"#, 1));
    for s in 1..=2 {
        let c = w.open_as(s, "a.example.com", port).unwrap();
        w.data(c, &[7; 900]);
        while !matches!(w.recv(), ToWorker::Data { .. }) {}
        w.data(c, &[7; 200]);
        assert_eq!(w.drain(c).1.as_deref(), Some("byte limit reached"));
        assert_eq!(w.open_as(s, "a.example.com", port), Err(NO_ROOM), "nothing is refunded");
    }
    let t = Instant::now();
    while ended.lock().unwrap().len() < 2 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    // RST: half of something must not look like all of it.
    assert_eq!(*ended.lock().unwrap(), vec![Some(ErrorKind::ConnectionReset); 2]);
    assert_eq!(w.logged("limit").len(), 2);
}

#[test]
fn idle_and_silent_connections_end() {
    let (port, _) = serve(echo);
    let rules =
        format!(r#""allow":[{{"host":"p.example.com","ports":[{port}],"plain":true}},{{"host":"t.example.com","ports":[{port}]}}]"#);
    let mut w = World::new(&format!(r#"{{{rules},"permit_host":["127.0.0.1:{port}"]}}"#));
    w.session(1, &format!(r#"{{{rules},"limits":{{"idle_ms":200}}}}"#));
    for (h, why) in [("p.example.com", "idle"), ("t.example.com", "no TLS hello in time")] {
        w.dns.set(h, &[&["127.0.0.1"]]);
        let c = w.open(h, port).unwrap();
        assert_eq!(w.drain(c).1.as_deref(), Some(why));
    }
}

#[test]
fn a_guest_that_does_not_read_stops_the_server() {
    const ALL: usize = 24 << 20;
    let (port, _) = serve(|mut s| drop(s.write_all(&vec![1; ALL])));
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    let c = w.open("a.example.com", port).unwrap();
    let mut n = 0;
    let mut b = vec![0; 1 << 20];
    while let Some(k) = w.unless_quiet(&mut b) {
        n += k;
        w.frames.push(&b[..k]);
    }
    assert!((1 << 20..(1 << 20) + (128 << 10)).contains(&n), "{n}");
    assert_eq!(w.drain(c).0.len(), ALL);
}

/// The worker must wait for `Sent` before more than `UNSENT_MAX` of a connection wait. One that sends far more breaks the
/// protocol: here over 4 GiB of it before the connection is made, more than a count of 32 bits holds. As for one that lets too much
/// pile up, the connection ends at once, before it is made and before any count went round; the broker goes on with the others.
#[test]
fn a_worker_that_sends_past_its_room_loses_the_connection() {
    let (port, _) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("slow.example.com", &[&["127.0.0.1"]]);
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    w.dns.slow.store(true, SeqCst);
    let conn = (w.next, w.next += 1).0;
    w.send(ToBroker::Open { conn, session: 1, host: "slow.example.com".into(), port });
    let mut frame = Vec::new();
    ToBroker::Data { conn, data: vec![7; snowglob_net::proto::BODY_MAX] }.encode(&mut frame);
    let n = (4usize << 30) / snowglob_net::proto::BODY_MAX + 2;
    (0..n).for_each(|_| w.link.write_all(&frame).unwrap());
    w.dns.slow.store(false, SeqCst);
    let mut told = vec![];
    let mut b = vec![0; 1 << 16];
    while let Some(k) = w.unless_quiet(&mut b) {
        assert!(k > 0, "the broker hung up");
        w.frames.push(&b[..k]);
        while let Some(m) = w.frames.take::<ToWorker>().unwrap() {
            told.push(m);
        }
    }
    assert!(
        matches!(&told[..], [ToWorker::Reset { conn: c, why }] if *c == conn && why.contains("flow control")),
        "after {n} messages of data, the broker went on with the connection: {told:?}"
    );
    let d = w.open("a.example.com", port).unwrap();
    w.data(d, b"still here");
    while !matches!(w.about(d), ToWorker::Data { data, .. } if data == b"still here") {}
    w.end();
}
/// A message of data with nothing in it: our worker never sends one, as it carries no bytes, and each would still be kept as a portion
/// that waits for `Sent`. Over 2 million of them for a connection that is still being made: the connection ends at the first, and the
/// broker goes on with the others.
#[test]
fn a_worker_that_sends_empty_data_loses_the_connection() {
    let (port, _) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("slow.example.com", &[&["127.0.0.1"]]);
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    w.dns.slow.store(true, SeqCst);
    let conn = (w.next, w.next += 1).0;
    w.send(ToBroker::Open { conn, session: 1, host: "slow.example.com".into(), port });
    // By hand: the encoder makes no frame of an empty message. The length counts the kind (4, data) and the number.
    let mut empty = 9u32.to_le_bytes().to_vec();
    empty.push(4);
    empty.extend(conn.to_le_bytes());
    let many = empty.repeat(1 << 16);
    let n = 2_100_000usize.div_ceil(1 << 16);
    (0..n).for_each(|_| w.link.write_all(&many).unwrap());
    w.dns.slow.store(false, SeqCst);
    let mut told = vec![];
    let mut b = vec![0; 1 << 16];
    while let Some(k) = w.unless_quiet(&mut b) {
        assert!(k > 0, "the broker hung up");
        w.frames.push(&b[..k]);
        while let Some(m) = w.frames.take::<ToWorker>().unwrap() {
            told.push(m);
        }
    }
    assert!(
        matches!(&told[..], [ToWorker::Reset { conn: c, .. }] if *c == conn),
        "after {} empty messages of data, the broker went on with the connection: {told:?}",
        n << 16
    );
    let d = w.open("a.example.com", port).unwrap();
    w.data(d, b"still here");
    while !matches!(w.about(d), ToWorker::Data { data, .. } if data == b"still here") {}
    w.end();
}
/// The control of the two tests above: with what the worker has under way not counted (PK_UNSENT_UNCOUNTED=1), the broker makes the
/// connection and goes on with it, and each test fails.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn with_the_room_uncounted_a_worker_past_it_is_noticed() {
    let run = |test: &str, fault: bool| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if fault {
            c.env("PK_UNSENT_UNCOUNTED", "1");
        }
        let out = c.args(["--exact", test]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        println!("{test} {fault}: {}", text.lines().find(|l| l.contains("panicked at") || l.contains("test result")).unwrap_or(""));
        (out.status.success() && text.contains("1 passed"), text.contains("went on with the connection"))
    };
    for test in ["a_worker_that_sends_past_its_room_loses_the_connection", "a_worker_that_sends_empty_data_loses_the_connection"] {
        assert_eq!(run(test, false), (true, false), "{test} without the fault");
        assert_eq!(run(test, true), (false, true), "{test} with it");
    }
}

// ---- lines of history ----

#[test]
fn cut_and_end_reset_the_server_and_numbers_are_never_reused() {
    let ended = Arc::new(Mutex::new(vec![]));
    let e = ended.clone();
    let (port, _) = serve(move |mut s| {
        let r = s.read(&mut [0; 16]).map_err(|e| e.kind());
        e.lock().unwrap().push(r);
    });
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    let a = w.open("a.example.com", port).unwrap();
    let b = w.open("a.example.com", port).unwrap();
    w.send(ToBroker::Rewind { session: 1, what: "undo".into() });
    w.send(ToBroker::Cut { conn: a });
    w.data(a, b"late");
    w.next = a;
    assert_eq!(w.open("a.example.com", port), Err(ACCES), "a used number");
    w.send(ToBroker::End { id: 1 });
    assert_eq!(w.drain(b).1.as_deref(), Some("session ended"));
    w.next = b + 1;
    assert_eq!(w.open("a.example.com", port), Err(ACCES), "no session any more");
    let t = Instant::now();
    while ended.lock().unwrap().len() < 2 && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*ended.lock().unwrap(), vec![Err(ErrorKind::ConnectionReset); 2]);
    assert_eq!(w.audit().iter().filter(|l| l["kind"] == "rewind").count(), 1);
}

/// `send` and `close` at once, as many programs end: on Linux the server gets all of it and then the end, not a reset.
#[test]
fn what_was_sent_before_a_close_arrives() {
    let got = Arc::new(Mutex::new(vec![]));
    let g = got.clone();
    let (port, _) = serve(move |mut s| {
        // More than the socket buffers hold, so that most of it is still at the broker when the guest closes.
        std::thread::sleep(Duration::from_millis(300));
        let mut b = vec![0];
        let _ = s.read_exact(&mut b);
        while b[0] == 3 && s.write_all(&[0; 65536]).is_ok() {}
        let r = s.read_to_end(&mut b).map(|_| b.len());
        g.lock().unwrap().push((b.first().copied(), r.map_err(|e| e.kind())));
    });
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    let send = |w: &mut World, k: u8, last: fn(u64) -> ToBroker| {
        let c = w.open("a.example.com", port).unwrap();
        // The worker may have no more than this under way.
        w.data(c, &vec![k; snowglob_net::proto::UNSENT_MAX]);
        w.send(last(c));
        c
    };
    send(&mut w, 1, |conn| ToBroker::Close { conn });
    let t = Instant::now();
    while got.lock().unwrap().is_empty() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(*got.lock().unwrap(), [(Some(1), Ok(snowglob_net::proto::UNSENT_MAX))]);
    // A machine that was rewound: the server must not take a part for the whole.
    send(&mut w, 2, |conn| ToBroker::Cut { conn });
    while got.lock().unwrap().len() < 2 && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got.lock().unwrap()[1].1, Err(ErrorKind::ConnectionReset));
    // One that sends without end to a guest that is gone is told so.
    let c = w.open("a.example.com", port).unwrap();
    w.data(c, &[3]);
    w.send(ToBroker::Close { conn: c });
    while got.lock().unwrap().len() < 3 && t.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(got.lock().unwrap().len(), 3, "it still sends");
    let l = w.end();
    assert_eq!((events(&l, "open"), events(&l, "close")), (3, 3));
}

#[test]
fn forks_can_only_narrow() {
    let (port, _) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.dns.set("b.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    let child = all(port).replace("*.example.com", "a.example.com");
    w.send(ToBroker::Session { id: 2, label: "fork".into(), policies: vec![all(port), child.clone()] });
    w.send(ToBroker::Session { id: 3, label: "fork of fork".into(), policies: vec![all(port), child, all(port)] });
    w.send(ToBroker::Session { id: 1, label: "again".into(), policies: vec![all(port)] });
    w.send(ToBroker::Session { id: 4, label: "none".into(), policies: vec![] });
    let errs: Vec<bool> = (0..4).map(|_| matches!(w.recv(), ToWorker::Ready { error, .. } if !error.is_empty())).collect();
    assert_eq!(errs, [false, false, true, true]);
    for s in 2..=3 {
        assert!(w.open_as(s, "a.example.com", port).is_ok());
        assert_eq!(w.open_as(s, "b.example.com", port), Err(ACCES));
    }
}

/// Connections that lines stand for: each line without `more` is one, and `more` says how many like it came after it.
fn events(l: &[serde_json::Value], kind: &str) -> u64 {
    l.iter().filter(|l| l["kind"] == kind).map(|l| l["more"].as_u64().unwrap_or(1)).sum()
}

/// A guest that connects in a loop must not fill the disk, and still nothing it did is missing.
#[test]
fn a_loop_of_connections_costs_a_few_lines() {
    let (port, n) = serve(|_| ());
    // The control: an operator who wants a line for each gets one, and the same loop costs hundreds.
    for (again, most) in [(60_000, 12), (0, u64::MAX)] {
        let more = format!(r#","limits":{{"rate":100000,"burst":100000}},"audit":{{"again_ms":{again}}}"#);
        let mut w = World::new(&op(&more).replace("PORT", &port.to_string()));
        w.dns.set("a.example.com", &[&["127.0.0.1"]]);
        w.session(1, &all(port));
        n.store(0, SeqCst);
        for _ in 0..300 {
            let c = w.open("a.example.com", port).unwrap();
            w.drain(c);
            w.send(ToBroker::Close { conn: c });
            assert_eq!(w.open("evil.org", 443), Err(ACCES));
            w.send(ToBroker::Rewind { session: 1, what: "undo".into() });
        }
        let first = w.audit();
        assert!(
            ["open", "close", "deny", "rewind"].iter().all(|k| events(&first, k) > 0),
            "the first of a kind is written at once: {first:?}"
        );
        let l = w.end();
        assert_eq!(n.load(SeqCst), 300, "the server saw another number");
        assert!((l.len() as u64) <= most && (again > 0 || l.len() >= 1200), "{} lines", l.len());
        for k in ["open", "close", "deny", "rewind"] {
            assert_eq!(events(&l, k), 300, "{k}, every {again} ms: {:?}", l.iter().filter(|l| l["kind"] == k).collect::<Vec<_>>());
        }
        if let Some(m) = l.iter().find(|l| l["kind"] == "open" && l["more"].is_u64()) {
            assert!(m["first_ms"].as_u64() < m["last_ms"].as_u64() && m["name"] == "a.example.com" && m["port"] == port, "{m}");
        }
    }
}

/// More different destinations than allowed are refused, not left out; the rest is one line with a count.
#[test]
fn different_destinations_are_limited() {
    let (port, n) = serve(echo);
    let more = r#","limits":{"rate":100000,"burst":100000,"different":20},"total":{"different":30}"#;
    let mut w = World::new(&op(more).replace("PORT", &port.to_string()));
    for i in 0..60 {
        w.dns.set(&format!("n{i}.example.com"), &[&["127.0.0.1"]]);
    }
    for (id, good) in [(1, 20), (2, 10)] {
        w.session(id, &all(port));
        let r: Vec<_> = (0..60).map(|i| w.open_as(id, &format!("n{i}.example.com"), port)).collect();
        assert_eq!(r.iter().filter(|r| r.is_ok()).count(), good, "{r:?}");
        assert!(r[good..].iter().all(|r| *r == Err(NO_ROOM)), "{r:?}");
        // One that is known already goes on.
        w.open_as(id, "n0.example.com", port).unwrap();
        // Names that are refused count too.
        assert_eq!(w.open_as(id, "evil.org", 443), Err(ACCES));
    }
    assert!(reaches(&n, 32), "{n:?}");
    let l = w.end();
    let over: Vec<_> = l.iter().filter(|l| l["error"].as_str().is_some_and(|e| e.contains("different destinations"))).collect();
    assert_eq!(over.iter().map(|l| l["more"].as_u64().unwrap_or(1)).sum::<u64>(), 40 + 1 + 50 + 1, "{over:?}");
    assert!(over.len() <= 4 && events(&l, "open") == 32, "{over:?}");
}

/// Also a connection to where the guest has been a moment ago is not made if nobody could say so.
#[test]
fn no_room_for_the_log_means_no_connection() {
    let (port, n) = serve(echo);
    let mut w = World::new(&op("").replace("PORT", &port.to_string()));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &all(port));
    w.open("a.example.com", port).unwrap();
    w.short.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(w.open("a.example.com", port), Err(ACCES));
    w.short.store(false, SeqCst);
    std::thread::sleep(Duration::from_millis(1100));
    w.open("a.example.com", port).unwrap();
    assert!(reaches(&n, 2), "{n:?}");
    let l = w.end();
    assert_eq!((events(&l, "open"), events(&l, "deny")), (2, 1), "{l:?}");
}

// ---- secrets ----

struct Sec {
    w: World,
    port: u16,
    got: Arc<Mutex<Vec<u8>>>,
    count: Arc<AtomicUsize>,
}
/// api.example.com with a secret, answered by a server with a certificate for `cert`.
fn secret(cert: &str, more: &str, answer: impl Fn(&str) -> String + Send + Sync + 'static) -> Sec {
    let (cfg, roots) = certificate(cert);
    let got = Arc::new(Mutex::new(vec![]));
    let (port, count) = tls_server(cfg, got.clone(), answer);
    let op = format!(
        r#"{{"allow":[{{"host":"api.example.com","ports":[{port}]}}],"permit_host":["127.0.0.1:{port}"],
            "secrets":[{{"name":"k","host":"api.example.com","file":"KEYFILE","port":{port}{more}}}]}}"#
    );
    let mut w = World::with(&op, roots);
    w.dns.set("api.example.com", &[&["127.0.0.1"]]);
    w.session(1, r#"{"secrets":["k"]}"#);
    w.session(2, &format!(r#"{{"allow":[{{"host":"api.example.com","ports":[{port}]}}]}}"#));
    Sec { w, port, got, count }
}
impl Sec {
    fn roots(&self) -> RootCertStore {
        let mut r = RootCertStore::empty();
        r.add(CertificateDer::from_pem_slice(self.w.ca.as_bytes()).unwrap()).unwrap();
        r
    }
    /// A request as the guest makes it, with TLS or without.
    fn ask(&mut self, clear: bool, req: &str) -> Result<String, String> {
        let port = if clear { 80 } else { self.port };
        let c = self.w.open("api.example.com", port).map_err(|e| e.to_string())?;
        if clear {
            self.w.data(c, req.as_bytes());
            let (d, why) = self.w.drain(c);
            return why.map_or(Ok(String::from_utf8(d).unwrap()), Err);
        }
        let roots = self.roots();
        tls(&mut self.w, c, "api.example.com", true, roots, req)
    }
    fn got(&self) -> String {
        String::from_utf8(self.got.lock().unwrap().clone()).unwrap()
    }
    /// The key is nowhere but at the server.
    fn check(&self) {
        let find = |b: &[u8]| b.windows(KEY.len()).any(|w| w == KEY.as_bytes());
        assert!(!find(&self.w.seen), "the worker saw the key");
        assert!(!find(&std::fs::read(self.w.dir.join("audit")).unwrap()), "the log has the key");
    }
}
const GET: &str = "GET /v1/models?q=private HTTP/1.1\r\nHost: api.example.com\r\nAuthorization: Bearer placeholder\r\n\r\n";

#[test]
fn the_server_gets_the_key_and_the_guest_does_not() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 200 OK\r\nSet-Cookie: a=b\r\nContent-Length: 5\r\n\r\nhello".into());
    for clear in [false, true] {
        let r = s.ask(clear, GET).unwrap();
        assert_eq!(r, "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello", "clear: {clear}");
        let g = std::mem::take(&mut *s.got.lock().unwrap());
        let g = String::from_utf8(g).unwrap();
        assert!(g.contains(&format!("authorization: Bearer {KEY}\r\n")) && !g.contains("placeholder"), "{g}");
    }
    s.check();
    let l = s.w.audit();
    let req = l.iter().find(|l| l["kind"] == "request").unwrap();
    assert_eq!((&req["method"], &req["path"]), (&"GET".into(), &"/v1/models".into()));
    assert!(l.iter().any(|l| l["kind"] == "close" && l["status"] == 200));
}

/// TLS says when a side is done, and rustls takes nothing more from it. One guest that went on sending held the broker for ever, and with
/// it the network of its whole tenant.
#[test]
fn who_sends_after_the_end_of_tls_stops_nobody() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello".into());
    for later in [false, true] {
        let c = s.w.open("api.example.com", s.port).unwrap();
        let cfg = ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().unwrap();
        let cfg = cfg.with_root_certificates(s.roots()).with_no_client_auth();
        let mut t = ClientConnection::new(Arc::new(cfg), "api.example.com".try_into().unwrap()).unwrap();
        let mut g = Guest { w: &mut s.w, conn: c, buf: vec![], end: None };
        while t.is_handshaking() {
            t.complete_io(&mut g).unwrap();
        }
        t.writer().write_all(GET.as_bytes()).unwrap();
        t.send_close_notify();
        let mut b = vec![];
        while t.wants_write() {
            t.write_tls(&mut b).unwrap();
        }
        // With the end, or in a message of its own.
        if later {
            g.w.data(c, &std::mem::take(&mut b));
        }
        b.extend(b"more");
        g.w.data(c, &b);
        // The answer to what came before still arrives,
        let mut out = String::new();
        StreamOwned::new(t, g).read_to_string(&mut out).unwrap();
        assert!(out.ends_with("hello"), "later: {later}, {out:?}");
        // and somebody else's connection works.
        assert!(s.ask(false, GET).unwrap().ends_with("hello"));
    }
    s.check();
}

#[test]
fn a_request_goes_out_even_if_nobody_waits_for_the_answer() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello".into());
    let c = s.w.open("api.example.com", 80).unwrap();
    // The broker's own handshake with the server has hardly begun when the guest is gone.
    s.w.data(c, GET.as_bytes());
    s.w.send(ToBroker::Close { conn: c });
    let t = Instant::now();
    while s.w.logged("close").is_empty() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(s.got().contains(&format!("authorization: Bearer {KEY}\r\n")), "{}", s.got());
    assert_eq!(s.w.logged("close").len(), 1);
    s.check();
}

#[test]
fn bodies_and_expect_continue_pass() {
    let mut s = secret("api.example.com", "", |r| format!("HTTP/1.1 200 OK\r\n\r\n{}", r.split("\r\n\r\n").nth(1).unwrap()));
    let r = s.ask(true, "POST / HTTP/1.1\r\nHost: api.example.com\r\nExpect: 100-continue\r\nContent-Length: 7\r\n\r\nbodyEND").unwrap();
    assert_eq!(r, "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nConnection: close\r\n\r\nbodyEND");
}

/// The worker runs guests: if one took it over, it can announce what it likes. The broker is the network of the whole tenant.
#[test]
fn a_worker_can_announce_only_so_many_sessions() {
    let mut w = World::new(r#"{"allow":[{"host":"example.com"}]}"#);
    let policy = format!(r#"{{"allow":[{{"host":"example.com"}}]}}{}"#, " ".repeat(200 << 10));
    let text = policy.len();
    let mut refused = None;
    for id in 1..=2 * (snowglob_net::broker::TEXTS_MAX / text) as u64 {
        w.send(ToBroker::Session { id, label: format!("s{id}"), policies: vec![policy.clone(); 4] });
        let ToWorker::Ready { id: i, error } = w.recv() else { panic!() };
        assert_eq!(i, id);
        if !error.is_empty() {
            assert!(error.contains("too much text"), "{error}");
            refused = Some(id);
            break;
        }
    }
    let n = refused.expect("a worker may announce as much as it likes");
    // Those that are there work, and one that ends makes room for another.
    w.send(ToBroker::Session { id: n + 1, label: "s1".into(), policies: vec!["{}".into()] });
    assert!(matches!(w.recv(), ToWorker::Ready { error, .. } if error.contains("label")));
    w.send(ToBroker::End { id: 1 });
    w.send(ToBroker::Session { id: n, label: "s1".into(), policies: vec![policy; 4] });
    assert_eq!(w.recv(), ToWorker::Ready { id: n, error: String::new() });
}
/// The number has a limit of its own, and the hundred thousandth is looked up as fast as the first.
#[test]
fn a_worker_can_announce_only_so_many_small_sessions() {
    let mut w = World::new("{}");
    let mut refused = 0;
    let most = snowglob_net::broker::SESSIONS_MAX as u64;
    for first in (0..most + 2000).step_by(1000) {
        let mut b = Vec::new();
        for id in first..first + 1000 {
            ToBroker::Session { id, label: format!("s{id}"), policies: vec!["{}".into()] }.encode(&mut b);
        }
        w.link.write_all(&b).unwrap();
        for _ in 0..1000 {
            let ToWorker::Ready { error, .. } = w.recv() else { panic!() };
            assert!(error.is_empty() || error.contains("too many sessions"), "{error}");
            refused += !error.is_empty() as u64;
        }
    }
    assert_eq!(refused, 2000);
}
/// Answers that nobody reads must not pile up in the broker.
#[test]
fn a_worker_that_reads_nothing_is_not_read_either() {
    let mut w = World::new("{}");
    let mut b = Vec::new();
    // Each one is refused, with an answer.
    for id in 0..10_000 {
        ToBroker::Session { id, label: "s".into(), policies: vec![] }.encode(&mut b);
    }
    w.link.set_write_timeout(Some(Duration::from_secs(1))).unwrap();
    let most = 64 << 20;
    let mut sent = 0;
    while sent < most {
        match w.link.write(&b) {
            Ok(n) => {
                sent += n;
                b.rotate_left(n);
            }
            Err(e) => {
                assert!(matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted), "{e}");
                break;
            }
        }
    }
    assert!(sent < most, "the broker keeps the answers to {sent} bytes");
    // It goes on as soon as somebody reads.
    let ToWorker::Ready { .. } = w.recv() else { panic!() };
}

#[test]
fn a_session_that_did_not_ask_gets_no_key() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 200 OK\r\n\r\n".into());
    assert_eq!(s.w.open_as(2, "api.example.com", 80), Err(ACCES));
    let c = s.w.open_as(2, "api.example.com", s.port).unwrap();
    // Its TLS goes through untouched, so it does not end at the snowglob certificate.
    let roots = s.roots();
    assert!(tls(&mut s.w, c, "api.example.com", true, roots, GET).unwrap_err().contains("certificate"));
    s.check();
}

#[test]
fn methods_and_paths_hold() {
    let mut s = secret("api.example.com", r#","methods":["POST"],"paths":["/v1/chat"]"#, |_| "HTTP/1.1 200 OK\r\n\r\nyes".into());
    let r = |m: &str, p: &str| format!("{m} {p} HTTP/1.1\r\nHost: api.example.com\r\n\r\n");
    assert!(s.ask(false, &r("POST", "/v1/chat")).unwrap().ends_with("yes"));
    s.got.lock().unwrap().clear();
    for (m, p) in [("GET", "/v1/chat"), ("POST", "/v1/keys"), ("POST", "/v1/chat/../keys"), ("TRACE", "/v1/chat")] {
        let a = s.ask(false, &r(m, p)).unwrap();
        assert!(a.starts_with("HTTP/1.1 403 ") && a.contains("snowglob: "), "{a}");
    }
    assert!(s.ask(true, &r("POST", "/v1/chat").replace("api.example.com", "evil.org")).unwrap().starts_with("HTTP/1.1 403 "));
    assert!(s.ask(true, "POST / HTTP/1.1\nHost: x\n\r\n\r\n").unwrap().starts_with("HTTP/1.1 400 "));
    assert_eq!(s.got(), "", "nothing of these reached the server");
    assert_eq!(s.w.logged("deny").len(), 6);
}

#[test]
fn a_server_without_the_right_certificate_gets_nothing() {
    let mut s = secret("evil.org", "", |_| "HTTP/1.1 200 OK\r\n\r\n".into());
    for clear in [false, true] {
        let r = s.ask(clear, GET).unwrap();
        assert!(r.starts_with("HTTP/1.1 502 ") && r.contains("certificate"), "{r}");
    }
    assert_eq!((s.count.load(SeqCst), s.got()), (2, String::new()));
}

#[test]
fn a_server_that_repeats_the_key_is_cut_off() {
    // At once, and after an innocent start.
    let mut s = secret("api.example.com", "", |r| format!("HTTP/1.1 200 OK\r\n\r\n{r}"));
    for clear in [false, true] {
        let r = s.ask(clear, GET);
        assert!(r.as_ref().is_ok_and(|r| r.starts_with("HTTP/1.1 502 ")), "{r:?}");
    }
    s.check();
    assert!(s.w.logged("deny").iter().all(|d| d.1 == "the response contains the secret"));
}

/// The key as a server writes it that passes it through two programs with escapes of two kinds is found, also where the second
/// writes the inside of the first one's escapes again; a run of escapes too long to read to its end stops the answer, whatever it
/// stands for.
#[test]
fn escapes_of_two_kinds_and_long_runs_hide_no_key() {
    let twice = KEY.replace('-', "%5Cu002d");
    // `&#45;` put into a URL by an encoder that writes `&`, `#` and `;` as escapes too.
    let inside = KEY.replace('-', "%26%2345%3B");
    let long = format!("{}/", "\\".repeat(100));
    for (answer, why) in [
        (twice, "the response contains the secret"),
        (inside, "the response contains the secret"),
        (long, "the response holds an escape too long to read"),
    ] {
        let answer = format!("HTTP/1.1 200 OK\r\n\r\n{answer}");
        let mut s = secret("api.example.com", "", move |_| answer.clone());
        for clear in [false, true] {
            match s.ask(clear, GET) {
                Ok(r) => assert!(r.starts_with("HTTP/1.1 502 ") && r.contains(why), "{r}"),
                Err(e) => assert!(e.contains(why), "{e}"),
            }
        }
        s.check();
        assert!(s.w.logged("deny").iter().any(|d| d.1.starts_with(why)), "{why}");
    }
}

/// The client would put together, or unpack, what we did not see.
#[test]
fn chunks_and_compression_hide_no_key() {
    for (answer, why) in [
        ("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 3\r\n\r\n\x1f\x01\x08", "the response is compressed"),
        ("HTTP/1.1 206 Partial Content\r\nContent-Length: 3\r\n\r\nsk-", "the response is compressed or a part"),
        (
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nd\r\nsk-very-secre\r\nc\r\nt-0123456789\r\n0\r\n\r\n",
            "the response contains",
        ),
    ] {
        let mut s = secret("api.example.com", "", move |_| answer.into());
        for clear in [false, true] {
            // Of the last one the guest may have the head already.
            match s.ask(clear, GET) {
                Ok(r) => assert!(r.starts_with("HTTP/1.1 502 ") && r.contains(why), "{r}"),
                Err(e) => assert!(e.contains(why) && !e.contains("sk-very"), "{e}"),
            }
        }
        s.check();
        assert!(s.w.logged("deny").iter().any(|d| d.1.starts_with(why)));
    }
}

#[test]
fn redirects_go_to_the_guest_and_not_after_the_key() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 302 Found\r\nLocation: https://evil.org/\r\n\r\n".into());
    assert!(s.ask(true, GET).unwrap().contains("Location: https://evil.org/"));
    assert_eq!((s.count.load(SeqCst), s.w.dns.asked.load(SeqCst)), (1, 1));
    assert_eq!(s.w.open("evil.org", 443), Err(ACCES));
}

#[test]
fn the_guests_tls_must_name_the_host() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 200 OK\r\n\r\n".into());
    for (name, sni) in [("evil.org", true), ("api.example.com", false)] {
        let c = s.w.open("api.example.com", s.port).unwrap();
        let roots = s.roots();
        assert!(tls(&mut s.w, c, name, sni, roots, GET).is_err());
    }
    assert_eq!(s.got(), "");
}

#[test]
fn blocked_addresses_stay_blocked_with_a_secret() {
    let mut s = secret("api.example.com", "", |_| String::new());
    s.w.dns.set("api.example.com", &[&["127.0.0.2"]]);
    assert_eq!(s.w.open("api.example.com", 80), Err(ACCES));
    assert_eq!(s.count.load(SeqCst), 0);
}

// ---- flow control ----

/// `Sent` must count the guest's bytes, whatever the filter makes of them, or its window would shrink
/// with every request until nothing fits.
#[test]
fn sent_adds_up_to_what_the_guest_gave() {
    let mut s = secret("api.example.com", "", |_| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".into());
    let sent = |w: &mut World, c: u64, want: usize| {
        let mut n = 0;
        while n < want {
            match w.about(c) {
                ToWorker::Sent { n: m, .. } => n += m as usize,
                ToWorker::Data { .. } => {}
                m => panic!("{m:?} after {n} of {want}"),
            }
        }
        assert_eq!(n, want);
    };
    let c = s.w.open("api.example.com", 80).unwrap();
    let head = b"POST /v1/x HTTP/1.1\r\nHost: api.example.com\r\nAuthorization: Bearer placeholder-that-is-much-longer\r\nContent-Length: 5000\r\n\r\n";
    s.w.data(c, &head[..50]);
    sent(&mut s.w, c, 50);
    s.w.data(c, &head[50..]);
    (0..4990).for_each(|_| s.w.data(c, b"x"));
    sent(&mut s.w, c, head.len() - 50 + 4990);
}
/// A server that takes nothing holds up its own connection only.
#[test]
fn a_server_that_does_not_read_stops_nobody_else() {
    let (stuck, _) = serve(|s| {
        std::thread::sleep(Duration::from_secs(30));
        drop(s);
    });
    let (port, _) = serve(echo);
    let rules = format!(r#"{{"allow":[{{"host":"*.example.com","ports":[{port},{stuck}],"plain":true}}]"#);
    let mut w = World::new(&format!(r#"{rules},"permit_host":["127.0.0.1:{port}","127.0.0.1:{stuck}"]}}"#));
    w.dns.set("a.example.com", &[&["127.0.0.1"]]);
    w.session(1, &format!("{rules}}}"));
    let c = w.open("a.example.com", stuck).unwrap();
    let (mut given, mut sent, t) = (0, 0, Instant::now());
    // Like a guest: never more than the window without an answer.
    'full: loop {
        while given - sent <= 1 << 16 {
            w.data(c, &[0; 1 << 15]);
            given += 1 << 15;
        }
        let mut b = [0; 4096];
        let Some(n) = w.unless_quiet(&mut b) else { break 'full };
        w.frames.push(&b[..n]);
        while let Some(m) = w.frames.take::<ToWorker>().unwrap() {
            let ToWorker::Sent { n, .. } = m else { panic!("{m:?}") };
            sent += n as usize;
        }
        assert!(t.elapsed() < Duration::from_secs(20) && given < 1 << 30, "it never filled up");
    }
    let t = Instant::now();
    let d = w.open("a.example.com", port).unwrap();
    w.data(d, b"still here");
    while !matches!(w.about(d), ToWorker::Data { data, .. } if data == b"still here") {}
    assert!(t.elapsed() < Duration::from_secs(2));
    // A worker that does not care for the window loses the connection, not the broker.
    (0..80).for_each(|_| w.data(c, &[0; 1 << 15]));
    assert_eq!(w.drain(c).1.as_deref(), Some("worker ignores flow control"));
}

// ---- the program ----

const UID: u32 = 54321;
struct Program {
    w: World,
    pid: u32,
}
/// Start the program in `dir`, which is its state directory's parent.
fn program(dir: &std::path::Path, operator: &str) -> Program {
    let key = dir.join("key");
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(&key, KEY).unwrap();
    std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    std::fs::write(dir.join("op.json"), operator.replace("KEYFILE", key.to_str().unwrap())).unwrap();
    // SAFETY: a plain query.
    let user = (unsafe { libc::geteuid() } == 0).then_some((UID, UID));
    let (link, mut child) =
        snowglob_net::process::start(&[env!("CARGO_BIN_EXE_snowglob-broker")], user, None, &dir.join("op.json"), &dir.join("state"))
            .unwrap();
    let pid = child.id();
    link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let broker = std::thread::spawn(move || child.wait().map(|_| ()));
    let mut w = World {
        link,
        frames: Frames::default(),
        dns: Default::default(),
        dir: dir.join("none"),
        ca: String::new(),
        next: 1,
        seen: vec![],
        broker: Some(broker),
        short: Default::default(),
        slow_disk: Default::default(),
    };
    std::fs::create_dir_all(&w.dir).unwrap();
    let ToWorker::Hello { certificate, .. } = w.recv() else { panic!() };
    w.ca = certificate;
    Program { w, pid }
}
fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("snowglob-broker-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // Closed to the broker's user, as the server's data directory may be.
    std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    d
}

/// On a host without Landlock a broker that was taken over could read every file its user may. That is the operator's to accept, as for
/// the server: it was a line in the log once, and the broker went on.
#[test]
fn without_landlock_it_starts_only_if_allowed() {
    use std::os::unix::process::CommandExt;
    let d = fresh("nolandlock");
    std::fs::write(d.join("op.json"), "{}").unwrap();
    let start = |flag: &[&str], missing: bool| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_snowglob-broker"));
        // SAFETY: a plain query.
        let user: &[&str] = if unsafe { libc::geteuid() } == 0 { &["--user", "54321"] } else { &[] };
        // An end of input is the end of the link: it stops by itself.
        c.args(flag).args(user).arg(d.join("op.json")).arg(d.join("state")).stdin(std::process::Stdio::null());
        // SAFETY: plain system calls on local data between fork and exec. The filter answers landlock_create_ruleset as an old kernel does.
        unsafe {
            c.pre_exec(move || {
                let f = |code: u16, jt: u8, jf: u8, k: u32| libc::sock_filter { code, jt, jf, k };
                let mut p =
                    [f(0x20, 0, 0, 0), f(0x15, 0, 1, 444), f(0x06, 0, 0, 0x0005_0000 | libc::ENOSYS as u32), f(0x06, 0, 0, 0x7fff_0000)];
                let g = libc::sock_fprog { len: 4, filter: p.as_mut_ptr() };
                libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
                if missing && libc::syscall(libc::SYS_seccomp, 1, 0, &g) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let o = c.output().unwrap();
        String::from_utf8_lossy(&o.stderr).into_owned()
    };
    let no = start(&[], true);
    assert!(no.contains("no Landlock") && no.contains("--allow-no-landlock") && !d.join("state/audit.jsonl").exists(), "{no}");
    let yes = start(&["--allow-no-landlock"], true);
    assert!(yes.contains("no Landlock") && !yes.contains("pass --allow") && d.join("state/audit.jsonl").exists(), "{yes}");
    let with = start(&[], false);
    assert!(!with.contains("no Landlock"), "{with}");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn the_program_is_confined_and_works() {
    let d = fresh("works");
    let (cfg, roots) = certificate("api.example.com");
    let got = Arc::new(Mutex::new(vec![]));
    let (port, _) = tls_server(cfg, got.clone(), |_| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".into());
    let mut p = program(
        &d,
        &format!(
            r#"{{"allow":[{{"host":"api.example.com","ports":[{port}]}},{{"host":"nothing.invalid"}}],"permit_host":["127.0.0.1:{port}"],
            "hosts":{{"api.example.com":["127.0.0.1"]}},"secrets":[{{"name":"k","host":"api.example.com","file":"KEYFILE","port":{port}}}]}}"#
        ),
    );
    let status = std::fs::read_to_string(format!("/proc/{}/status", p.pid)).unwrap();
    let field = |f: &str| status.lines().find_map(|l| l.strip_prefix(f)).unwrap().split_whitespace().map(String::from).collect::<Vec<_>>();
    assert_eq!((&*field("Seccomp:")[0], &*field("NoNewPrivs:")[0]), ("2", "1"));
    // SAFETY: a plain query.
    if unsafe { libc::geteuid() } == 0 {
        assert_eq!(field("Uid:"), vec![UID.to_string(); 4]);
        assert_eq!(field("Gid:"), vec![UID.to_string(); 4]);
        assert!(field("Groups:").is_empty());
        assert_eq!(field("CapEff:"), ["0000000000000000"]);
    }
    let env = std::fs::read_to_string(format!("/proc/{}/environ", p.pid)).unwrap_or_default();
    assert!(!env.contains("PATH="));
    let policy = format!(r#"{{"allow":[{{"host":"api.example.com","ports":[{port}]}},{{"host":"nothing.invalid"}}]}}"#);
    p.w.session(1, &policy);
    // TLS that passes through, on several connections, and the C library's resolver.
    for _ in 0..5 {
        let c = p.w.open("api.example.com", port).unwrap();
        assert!(tls(&mut p.w, c, "api.example.com", true, roots.clone(), "GET / HTTP/1.1\r\n\r\n").unwrap().ends_with("ok"));
    }
    assert_eq!(p.w.open("nothing.invalid", 443), Err(113));
    assert_eq!(p.w.open("169.254.169.254", 80), Err(ACCES));
    // Both sides of TLS in the broker. It does not trust this server, and says so to the guest.
    p.w.session(2, r#"{"secrets":["k"]}"#);
    let ca = CertificateDer::from_pem_slice(p.w.ca.as_bytes()).unwrap();
    let mut mine = RootCertStore::empty();
    mine.add(ca).unwrap();
    let c = p.w.open_as(2, "api.example.com", port).unwrap();
    let r = tls(&mut p.w, c, "api.example.com", true, mine, "GET / HTTP/1.1\r\nHost: api.example.com\r\n\r\n").unwrap();
    assert!(r.starts_with("HTTP/1.1 502") && r.contains("certificate"), "{r}");
    assert!(!String::from_utf8_lossy(&got.lock().unwrap()).contains(KEY));
    drop(p);
    let log = d.join("state/audit.jsonl");
    let (lines, first) = snowglob_net::audit::verify_files(&log).unwrap();
    let l: Vec<serde_json::Value> = std::fs::read_to_string(&log).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(lines == l.len() && first == 0 && l.last().unwrap()["kind"] == "stop", "{l:?}");
    assert_eq!((events(&l, "open"), events(&l, "close"), events(&l, "deny")), (6, 6, 2), "{l:?}");
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn counters_survive_the_program() {
    let d = fresh("counters");
    let (port, _) = serve(echo);
    let rule = format!(r#"{{"allow":[{{"host":"a.example.com","ports":[{port}],"plain":true}}]"#);
    let op = format!(
        r#"{rule},"permit_host":["127.0.0.1:{port}"],"hosts":{{"a.example.com":["127.0.0.1"]}},"limits":{{"bytes_out":1000000}},"audit":{{"file_bytes":500}}}}"#
    );
    let spend = |p: &mut Program, n: usize| {
        p.w.session(1, &format!("{rule}}}"));
        let c = p.w.open("a.example.com", port)?;
        p.w.data(c, &vec![0; n]);
        p.w.send(ToBroker::Fin { conn: c });
        Ok::<_, i32>(p.w.drain(c))
    };
    // A clean end is exact.
    let mut p = program(&d, &op);
    assert_eq!(spend(&mut p, 400_000).unwrap().0.len(), 400_000);
    drop(p);
    let u: serde_json::Value = serde_json::from_slice(&std::fs::read(d.join("state/usage.json")).unwrap()).unwrap();
    assert_eq!((&u["sessions"]["s1"]["bytes_out"], &u["total"]["bytes_in"]), (&400_000.into(), &400_000.into()));
    // A crash costs up to a portion, here 256 KiB, and refunds nothing.
    let mut p = program(&d, &op);
    assert_eq!(spend(&mut p, 100_000).unwrap().0.len(), 100_000);
    // SAFETY: the child is ours and its thread has not reaped it yet.
    unsafe { libc::kill(p.pid as i32, libc::SIGKILL) };
    drop(p);
    let mut p = program(&d, &op);
    assert_eq!(spend(&mut p, 600_000).unwrap().1.as_deref(), Some("byte limit reached"));
    drop(p);
    let mut p = program(&d, &op);
    assert_eq!(spend(&mut p, 1).unwrap_err(), NO_ROOM, "still used up after another restart");
    // Deleting a session ends its account.
    p.w.send(ToBroker::End { id: 1 });
    assert!(spend(&mut p, 1).is_ok());
    drop(p);
    let (_, first) = snowglob_net::audit::verify_files(&d.join("state/audit.jsonl")).unwrap();
    assert_eq!(first, 0);
    assert!(std::fs::read_dir(d.join("state")).unwrap().count() > 5, "the log was split");
    // Nobody may guess: a broken file means no network.
    std::fs::write(d.join("state/usage.json"), "{").unwrap();
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_snowglob-broker"));
    // SAFETY: a plain query.
    if unsafe { libc::geteuid() } == 0 {
        c.args(["--user", "54321"]);
    }
    let o = c.arg(d.join("op.json")).arg(d.join("state")).stdin(std::process::Stdio::null()).output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("usage.json"), "{o:?}");
    std::fs::remove_dir_all(d).unwrap();
}
#[test]
fn the_program_refuses_a_bad_start() {
    let d = fresh("start");
    std::fs::write(d.join("op.json"), r#"{"alow":[]}"#).unwrap();
    std::fs::write(d.join("ok.json"), "{}").unwrap();
    let run = |a: &[&str]| {
        let a = a.iter().map(|a| a.replace('@', d.to_str().unwrap()));
        let o =
            std::process::Command::new(env!("CARGO_BIN_EXE_snowglob-broker")).args(a).stdin(std::process::Stdio::null()).output().unwrap();
        assert!(!o.status.success());
        String::from_utf8(o.stderr).unwrap()
    };
    assert!(run(&[]).contains("usage"));
    assert!(run(&["--user", "0", "@/ok.json", "@/s"]).contains("above 0"));
    // SAFETY: a plain query.
    if unsafe { libc::geteuid() } == 0 {
        assert!(run(&["@/ok.json", "@/s"]).contains("root"));
        assert!(run(&["--user", "54321", "@/op.json", "@/s"]).contains("alow"));
    } else {
        assert!(run(&["--user", "54321", "@/ok.json", "@/s"]).contains("only root"));
    }
    assert!(!d.join("s/audit.jsonl").exists());
    std::fs::remove_dir_all(d).unwrap();
}

// ---- what waits in TLS ----

/// What the guest sends before the server has finished the handshake waits here. If it counted as sent, the worker would let more
/// follow, and a server that never finishes would fill the broker's memory.
#[test]
fn what_waits_for_the_handshake_is_not_sent() {
    let (port, _) = serve(|mut s| while s.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {});
    let op = format!(
        r#"{{"allow":[{{"host":"api.example.com","ports":[{port}]}}],"permit_host":["127.0.0.1:{port}"],
            "secrets":[{{"name":"k","host":"api.example.com","file":"KEYFILE","port":{port}}}]}}"#
    );
    let mut w = World::new(&op);
    w.dns.set("api.example.com", &[&["127.0.0.1"]]);
    w.session(1, r#"{"secrets":["k"]}"#);
    let c = w.open("api.example.com", 80).unwrap();
    w.data(c, b"POST / HTTP/1.1\r\nHost: api.example.com\r\nContent-Length: 99999999\r\n\r\n");
    (0..15).for_each(|_| w.data(c, &[7; 64 << 10]));
    // An answer to what comes later says that all of this has been looked at.
    assert!(w.open("api.example.com", 81).is_err());
    let seen = String::from_utf8_lossy(&w.seen).len();
    w.data(c, b"x");
    w.link.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let more = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.about(c)));
    assert!(more.is_err(), "nothing was sent: {more:?} after {seen}");
    // One that goes on all the same is broken.
    w.link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    (0..40).for_each(|_| w.data(c, &[7; 64 << 10]));
    assert!(matches!(w.about(c), ToWorker::Reset { why, .. } if why.contains("flow control")));
}
/// The guest has not begun its own handshake, so nothing can be passed on, and nobody would stop this server.
#[test]
fn a_server_that_speaks_first_is_cut_off() {
    let (cfg, roots) = certificate("api.example.com");
    let wrote = Arc::new(AtomicUsize::new(0));
    let n = wrote.clone();
    let (port, _) = serve(move |s| {
        let mut t = StreamOwned::new(ServerConnection::new(cfg.clone()).unwrap(), s);
        while n.load(SeqCst) < 64 << 20 && t.write_all(&[b'x'; 16 << 10]).is_ok() {
            n.fetch_add(16 << 10, SeqCst);
        }
    });
    let op = format!(
        r#"{{"allow":[{{"host":"api.example.com","ports":[{port}]}}],"permit_host":["127.0.0.1:{port}"],
            "secrets":[{{"name":"k","host":"api.example.com","file":"KEYFILE","port":{port}}}]}}"#
    );
    let mut w = World::with(&op, roots);
    w.dns.set("api.example.com", &[&["127.0.0.1"]]);
    w.session(1, r#"{"secrets":["k"]}"#);
    let c = w.open("api.example.com", port).unwrap();
    let t = Instant::now();
    while w.logged("close").is_empty() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!w.logged("close").is_empty() && wrote.load(SeqCst) < 32 << 20, "{} bytes", wrote.load(SeqCst));
    assert!(w.drain(c).1.is_some());
}

// ---- this host ----

/// Whoever opens a private network for its guests does not mean what listens on this host, though it has an address there.
#[test]
fn a_private_range_does_not_open_this_host() {
    let own = snowglob_net::addr::own_addresses().unwrap();
    let mut some = own.into_iter().filter(|a| !a.is_loopback() && a.is_ipv4());
    // The rules of the configuration below hold without one, the connections only with an address of this host.
    match some.next() {
        Some(own) => opens_only_what_is_named(own),
        None => not_run::not_run("this host has no address but 127.0.0.1, so no connection to one of its own was tried"),
    }
    the_rules_name_this_host_by_its_port();
}
fn opens_only_what_is_named(own: IpAddr) {
    let l = TcpListener::bind((own, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let rules = |more: &str| format!(r#"{{"allow":[{{"cidr":"{own}/32","ports":[{port}]}}]{more}}}"#);
    for (more, open) in [
        (String::new(), false),
        (format!(r#","permit_private":["{own}/32"]"#), false),
        (r#","permit_private":["10.0.0.0/8","172.16.0.0/12","192.168.0.0/16","100.64.0.0/10"]"#.into(), false),
        (format!(r#","permit_host":["{own}:{port}"]"#), true),
        // Another service there stays closed.
        (format!(r#","permit_host":["{own}:{}"]"#, port ^ 1), false),
        (format!(r#","permit_host":["{own}:{port}"],"deny":["{own}/32"]"#), false),
        (format!(r#","permit_host":["127.0.0.1:{port}"]"#), false),
    ] {
        let mut w = World::new(&rules(&more));
        w.session(1, &rules(""));
        assert_eq!(w.open(&own.to_string(), port).map(drop), if open { Ok(()) } else { Err(ACCES) }, "{more}");
    }
}
fn the_rules_name_this_host_by_its_port() {
    for bad in [r#"{"permit_private":["127.0.0.0/8"]}"#, r#"{"permit_private":["127.0.0.1/32"]}"#, r#"{"permit_private":["::1/128"]}"#] {
        assert!(Operator::parse(bad).unwrap_err().contains("permit_host"), "{bad}");
    }
    // An address alone would open all that listens there; and what no configuration opens is an error, not a line without effect.
    for (bad, why) in [
        ("127.0.0.1", "a port"),
        ("127.0.0.1:0", "a port"),
        ("localhost:80", "a port"),
        ("127.0.0.1/32", "a port"),
        ("169.254.169.254:80", "never"),
        ("[fd00:ec2::254]:80", "never"),
        ("168.63.129.16:80", "never"),
        ("0.0.0.0:80", "never"),
        ("[::ffff:169.254.169.254]:80", "never"),
    ] {
        let e = Operator::parse(&format!(r#"{{"permit_host":["{bad}"]}}"#)).unwrap_err();
        assert!(e.contains(bad) && e.contains(why), "{bad}: {e}");
    }
    // The ports of whoever serves the guests are closed, whichever address they are named with.
    let op = |a: &str| Operator::parse(&format!(r#"{{"permit_host":["{a}"]}}"#)).unwrap();
    assert!(op("127.0.0.1:8787").not_on(8787).unwrap_err().contains("127.0.0.1:8787") && op("10.0.0.5:8787").not_on(8787).is_err());
    assert!(op("127.0.0.1:5000").not_on(8787).is_ok());
}
