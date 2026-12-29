//! Try a policy with ordinary clients, without a machine: an HTTP proxy that does what the worker will do.
//!
//!     cargo run -p snowglob-net --example proxy -- OPERATOR.json SESSION.json STATE-DIR [PORT]
//!     HTTPS_PROXY=http://127.0.0.1:PORT pip download six
//!
//! Names go through [`Names`], as for a guest: a query, a made-up address, then `Open` with the name
//! behind it. `STATE-DIR` gets the audit log and the certificate authority (`ca.crt`).
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

use snowglob_net::proto::{Frames, Message, ToBroker, ToWorker, UNSENT_MAX};
use snowglob_net::{audit::Audit, broker, ca::Ca, Effective, Names, Operator, Policy, Target};

type Conns = Arc<Mutex<HashMap<u64, mpsc::Sender<ToWorker>>>>;

struct Worker {
    link: Mutex<UnixStream>,
    conns: Conns,
    names: Mutex<Names>,
    policy: Effective,
    next: Mutex<u64>,
}
impl Worker {
    fn send(&self, m: ToBroker) {
        let mut b = Vec::new();
        m.encode(&mut b);
        self.link.lock().unwrap().write_all(&b).expect("the broker is gone");
    }
    /// What a guest's resolver and `connect` do.
    fn lookup(&self, host: &str) -> Option<String> {
        if host.parse::<IpAddr>().is_ok() {
            return Some(host.into());
        }
        let mut q = vec![0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        for l in host.split('.') {
            q.push(l.len() as u8);
            q.extend(l.bytes());
        }
        q.extend([0, 0, 1, 0, 1]);
        let mut names = self.names.lock().unwrap();
        let a = names.answer(&q, |n| self.policy.knows(n))?;
        if let Some(name) = a.denied {
            self.send(ToBroker::Denied { session: 1, name });
            return None;
        }
        let ip = <[u8; 4]>::try_from(a.packet.get(a.packet.len() - 4..)?).ok()?;
        match names.target(IpAddr::V4(ip.into()))? {
            Target::Name(n) => Some(n.as_str().into()),
            Target::Ip(_) => None,
        }
    }
    fn client(&self, s: TcpStream) -> std::io::Result<()> {
        let mut r = BufReader::new(s.try_clone()?);
        let mut line = String::new();
        r.read_line(&mut line)?;
        let mut w = line.split(' ');
        let (method, url) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
        let connect = method == "CONNECT";
        let at = url.strip_prefix("http://").unwrap_or(url).split('/').next().unwrap_or("");
        let (host, port) = at.rsplit_once(':').unwrap_or((at, "80"));
        let mut head =
            format!("{method} {} HTTP/1.1\r\n", url.strip_prefix(&format!("http://{at}")).filter(|p| !p.is_empty()).unwrap_or("/"));
        loop {
            let mut l = String::new();
            r.read_line(&mut l)?;
            head.push_str(&l);
            if l.trim_end().is_empty() {
                break;
            }
        }
        let refuse = |why: &str| {
            eprintln!("{at}: {why}");
            write!(&s, "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        };
        let Some(host) = self.lookup(host) else { return refuse("name not allowed") };
        let (tx, rx) = mpsc::channel();
        let conn = {
            // Numbers must arrive in order.
            let mut next = self.next.lock().unwrap();
            *next += 1;
            self.conns.lock().unwrap().insert(*next, tx);
            self.send(ToBroker::Open { conn: *next, session: 1, host, port: port.parse().unwrap_or(0) });
            *next
        };
        match rx.recv() {
            Ok(ToWorker::Opened { errno: 0, .. }) => {}
            m => return refuse(&format!("{m:?}")),
        }
        let first = if connect { 0 } else { head.len() };
        if connect {
            write!(&s, "HTTP/1.1 200 OK\r\n\r\n")?;
        } else {
            self.send(ToBroker::Data { conn, data: head.into_bytes() });
        }
        let unsent = (Mutex::new(first), Condvar::new());
        std::thread::scope(|t| {
            t.spawn(|| {
                let mut b = [0; 32 << 10];
                while let Ok(n @ 1..) = r.read(&mut b) {
                    let room = |u: &mut usize| *u + n > UNSENT_MAX;
                    let g = unsent.1.wait_timeout_while(unsent.0.lock().unwrap(), Duration::from_secs(600), room);
                    *g.unwrap().0 += n;
                    self.send(ToBroker::Data { conn, data: b[..n].into() });
                }
                self.send(ToBroker::Fin { conn });
            });
            for m in rx {
                match m {
                    ToWorker::Data { data, .. } if (&s).write_all(&data).is_ok() => {
                        self.send(ToBroker::Taken { conn, n: data.len() as u32 })
                    }
                    ToWorker::Sent { n, .. } => {
                        *unsent.0.lock().unwrap() -= n as usize;
                        unsent.1.notify_one();
                    }
                    m => {
                        if let ToWorker::Reset { why, .. } = m {
                            eprintln!("{at}: {why}");
                        }
                        break;
                    }
                }
            }
            let _ = s.shutdown(Shutdown::Both);
        });
        self.conns.lock().unwrap().remove(&conn);
        self.send(ToBroker::Cut { conn });
        Ok(())
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let [_, op, session, dir, rest @ ..] = &a[..] else { panic!("usage: proxy OPERATOR.json SESSION.json STATE-DIR [PORT]") };
    let text = std::fs::read_to_string(session).unwrap();
    let policy = Effective::new(Arc::new(Operator::load(Path::new(op)).unwrap()), Policy::parse(&text).unwrap()).unwrap();
    let ca = Ca::load_or_create(Path::new(dir)).unwrap();
    let audit = Audit::open(&Path::new(dir).join("audit.jsonl")).unwrap();
    let b = broker::Broker::new(
        Operator::load(Path::new(op)).unwrap(),
        Arc::new(broker::System),
        audit,
        Some(ca),
        broker::Broker::system_roots(),
    );
    let (link, other) = UnixStream::pair().unwrap();
    std::thread::spawn(move || b.unwrap().run(other).unwrap());

    let conns = Conns::default();
    let (mut rd, c2) = (link.try_clone().unwrap(), conns.clone());
    std::thread::spawn(move || {
        let (mut f, mut b) = (Frames::default(), vec![0; 64 << 10]);
        while let Ok(n @ 1..) = rd.read(&mut b) {
            f.push(&b[..n]);
            while let Some(m) = f.take::<ToWorker>().unwrap() {
                let (ToWorker::Opened { conn, .. }
                | ToWorker::Data { conn, .. }
                | ToWorker::Fin { conn }
                | ToWorker::Reset { conn, .. }
                | ToWorker::Sent { conn, .. }) = m
                else {
                    eprintln!("{m:?}");
                    continue;
                };
                if let Some(c) = c2.lock().unwrap().get(&conn) {
                    let _ = c.send(m);
                }
            }
        }
    });
    let w = Arc::new(Worker { link: Mutex::new(link), conns, names: Mutex::default(), policy, next: Mutex::new(0) });
    w.send(ToBroker::Session { id: 1, label: "proxy".into(), policies: vec![text] });
    let l = TcpListener::bind(("127.0.0.1", rest.first().map_or(0, |p| p.parse().unwrap()))).unwrap();
    println!("http://{}", l.local_addr().unwrap());
    for s in l.incoming().flatten() {
        let w = w.clone();
        std::thread::spawn(move || w.client(s));
    }
}
