//! The process that owns the host's sockets. One thread moves bytes; each new connection is made on a
//! thread of its own, because resolving and connecting block.
use rustls::{ClientConfig, RootCertStore};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use crate::audit::{object, Audit, Most, No, Sure, MANY};
use crate::ca::{provider, Ca};
use crate::dial::Dial;
pub use crate::dial::{Resolver, System};
use crate::filter::{Cut, Filter, Note, Out};
use crate::ledger::Ledger;
use crate::limits::Usage;
use crate::policy::{Effective, Mode, Operator, Policy};
use crate::proto::{Frames, Message, ToBroker, ToWorker, UNSENT_MAX};
use crate::{Name, Refused, Target};

/// Stop reading from a server while the guest has not taken this much.
const WINDOW: usize = 1 << 20;
/// Stop reading from all servers while the worker is this far behind.
const LINK_MAX: usize = 4 << 20;
/// The worker must wait for `Sent`; one that lets more pile up is broken. Twice, for what filters add.
const UP_MAX: usize = 2 * UNSENT_MAX;
/// Sessions that a worker may announce, and the bytes of their labels and policies: it runs guests, and what it says is
/// not to be trusted. A server has at most as many sessions (`Config::max_sessions`).
pub const SESSIONS_MAX: usize = 100_000;
pub const TEXTS_MAX: usize = 64 << 20;
const HELLO: Duration = Duration::from_secs(10);
const DIALS_MAX: usize = 256;
/// Of those, what one session may have; the others of the tenant keep room. The default limits of a session allow fewer.
const DIALS_ONE: usize = DIALS_MAX / 4;

pub struct Broker {
    op: Arc<Operator>,
    resolver: Arc<dyn Resolver>,
    audit: Arc<Mutex<Audit>>,
    ca: Option<Ca>,
    tls: Arc<ClientConfig>,
    ledger: Ledger,
}
impl Broker {
    /// `ca` is needed if guests use secrets over TLS. `roots` judge the servers of hosts with a secret.
    pub fn new(op: Operator, resolver: Arc<dyn Resolver>, audit: Audit, ca: Option<Ca>, roots: RootCertStore) -> Result<Broker, String> {
        let b = ClientConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().map_err(|e| e.to_string())?;
        let mut tls = b.with_root_certificates(roots).with_no_client_auth();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Broker { op: Arc::new(op), resolver, audit: Arc::new(Mutex::new(audit)), ca, tls: Arc::new(tls), ledger: Ledger::forgetful() })
    }
    /// Keep the byte counters there, across restarts.
    pub fn counting(self, ledger: Ledger) -> Broker {
        Broker { ledger, ..self }
    }
    /// The certificates this host trusts.
    pub fn system_roots() -> RootCertStore {
        let mut r = RootCertStore::empty();
        r.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        r
    }
    /// Serve one worker until it closes the link. All connections end with it.
    pub fn run(self, link: UnixStream) -> io::Result<()> {
        link.set_nonblocking(true)?;
        let (wake, waker) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        waker.set_nonblocking(true)?;
        let (tx, rx) = mpsc::channel();
        let now = Instant::now();
        let mut total = Usage::new(self.op.total, now);
        self.ledger.restore(None, &mut total, now);
        let mut to_worker = Vec::new();
        let certificate = self.ca.as_ref().map_or(String::new(), |c| c.certificate().into());
        ToWorker::Hello { certificate, operator: self.op.text().into() }.encode(&mut to_worker);
        Loop {
            b: self,
            link,
            frames: Frames::default(),
            to_worker,
            wake,
            waker: Arc::new(waker),
            tx,
            rx,
            dials: 0,
            sessions: BTreeMap::new(),
            labels: BTreeSet::new(),
            texts: 0,
            conns: BTreeMap::new(),
            last_conn: 0,
            total,
        }
        .run()
    }
}

struct Session {
    label: String,
    /// How long its label and policies were.
    text: usize,
    policy: Effective,
    usage: Usage,
    /// Connections that are being made.
    dials: usize,
}
struct Conn {
    session: u64,
    /// `None` until connected.
    sock: Option<TcpStream>,
    filter: Filter,
    up: Vec<u8>,
    /// How much was ever put into `up`, and how much of that the server took.
    queued: u64,
    written: u64,
    /// The guest's own bytes, in portions: how many, and the value of `written` from which they are on their
    /// way. Filters change lengths, so this cannot be read off `written`.
    owed: VecDeque<(u64, u32)>,
    /// The sum of the portions in `owed`: what the worker has sent and waits to hear of. Never more than [`UNSENT_MAX`] bytes; as
    /// no portion is empty, `owed` never has more than that many portions either.
    owing: usize,
    /// The guest is done: tell the server once `up` is empty. The second flag: done that.
    up_end: (bool, bool),
    down_end: bool,
    /// The guest closed it, and nobody reads what the server sends. It ends once `up` is empty, or with a secret once the
    /// answer is over: until then the request may wait for the TLS handshake.
    gone: bool,
    /// Bytes given to the worker that the guest has not taken.
    window: usize,
    bytes_in: u64,
    bytes_out: u64,
    since: Instant,
    last: Instant,
    target: Target,
    port: u16,
    ip: Option<IpAddr>,
    idle: Duration,
}
impl Conn {
    fn unread(&self) -> bool {
        self.gone && !matches!(self.filter, Filter::Http(_))
    }
}
/// The connection, its session, and what came of it.
type Dialed = (u64, u64, Result<(TcpStream, IpAddr), Refused>);

struct Loop {
    b: Broker,
    link: UnixStream,
    frames: Frames,
    to_worker: Vec<u8>,
    wake: UnixStream,
    waker: Arc<UnixStream>,
    tx: mpsc::Sender<Dialed>,
    rx: mpsc::Receiver<Dialed>,
    dials: usize,
    sessions: BTreeMap<u64, Session>,
    /// Of `sessions`: their labels, and the sum of their `text`.
    labels: BTreeSet<String>,
    texts: usize,
    conns: BTreeMap<u64, Conn>,
    last_conn: u64,
    total: Usage,
}

/// Close with RST, so that the server cannot take half of something for all of it.
fn reset(s: &TcpStream) {
    let l = libc::linger { l_onoff: 1, l_linger: 0 };
    // SAFETY: the option value is a valid `linger` of the size given.
    unsafe { libc::setsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_LINGER, (&raw const l).cast(), size_of::<libc::linger>() as u32) };
}
fn transient(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted)
}

impl Loop {
    fn run(mut self) -> io::Result<()> {
        let mut buf = vec![0u8; 64 << 10];
        let mut swept = Instant::now();
        loop {
            let pfd = |fd, events| libc::pollfd { fd, events, revents: 0 };
            let behind = self.to_worker.len() >= LINK_MAX;
            // Not even its messages, most of which have an answer: the worker reads on a thread of its own.
            let link_events = if behind { 0 } else { libc::POLLIN } | if self.to_worker.is_empty() { 0 } else { libc::POLLOUT };
            let mut fds = vec![pfd(self.link.as_raw_fd(), link_events), pfd(self.wake.as_raw_fd(), libc::POLLIN)];
            let mut ids = Vec::new();
            for (id, c) in &self.conns {
                let Some(s) = &c.sock else { continue };
                let read = !c.down_end && !c.unread() && !c.filter.deaf() && c.window < WINDOW && !behind;
                let events = if read { libc::POLLIN } else { 0 } | if c.up.is_empty() { 0 } else { libc::POLLOUT };
                if events != 0 {
                    fds.push(pfd(s.as_raw_fd(), events));
                    ids.push(*id);
                }
            }
            // SAFETY: `fds` is a valid array of its length, of descriptors that stay open meanwhile.
            let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, 500) };
            if n < 0 && io::Error::last_os_error().kind() != ErrorKind::Interrupted {
                return Err(io::Error::last_os_error());
            }
            if fds[1].revents != 0 {
                while self.wake.read(&mut buf).is_ok_and(|n| n > 0) {}
            }
            while let Ok((id, session, r)) = self.rx.try_recv() {
                self.dialed(id, session, r);
            }
            for (id, f) in ids.iter().zip(&fds[2..]) {
                if f.revents != 0 {
                    self.server_ready(*id, f.revents, &mut buf);
                }
            }
            if fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 && !self.read_link(&mut buf)? {
                break;
            }
            if !self.to_worker.is_empty() {
                match self.link.write(&self.to_worker) {
                    Ok(n) => drop(self.to_worker.drain(..n)),
                    Err(e) if transient(&e) => {}
                    Err(_) => break,
                }
            }
            if swept.elapsed() > Duration::from_millis(500) {
                swept = Instant::now();
                self.sweep(swept);
            }
        }
        for id in self.conns.keys().copied().collect::<Vec<_>>() {
            self.drop_conn(id, "worker gone");
        }
        self.audit().stop();
        let sessions = self.sessions.values().map(|s| (&*s.label, &s.usage));
        self.b.ledger.close(&self.total, sessions, Instant::now())
    }
    fn tell(&mut self, m: ToWorker) {
        m.encode(&mut self.to_worker);
    }
    fn audit(&self) -> std::sync::MutexGuard<'_, Audit> {
        self.b.audit.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn most(&self, s: &Session) -> Most {
        Most { one: s.usage.limits.different, all: self.total.limits.different }
    }
    /// What belongs to a connection that has its line: there are no more of them than of those. Only `open` must not go on without one.
    fn log(&self, session: u64, kind: &'static str, fields: serde_json::Value, sums: &[(&'static str, u64)]) {
        let label = self.sessions.get(&session).map_or("", |s| &s.label);
        let _ = self.audit().note(Instant::now(), label, kind, object(fields), sums, Most::default(), Sure::Best);
    }
    /// The same for what the guest can name as it likes. If those are too many different ones, only how many is noted: an error, and
    /// it must not happen.
    fn log_named(&self, session: u64, kind: &'static str, fields: serde_json::Value, sure: Sure) -> Result<(), No> {
        let Some(s) = self.sessions.get(&session) else { return Ok(()) };
        let (now, mut a) = (Instant::now(), self.audit());
        let r = if fields["error"] == MANY { Err(No::Many) } else { a.note(now, &s.label, kind, object(fields), &[], self.most(s), sure) };
        if r == Err(No::Many) {
            let _ = a.note(now, &s.label, "deny", object(json!({"error": MANY})), &[], Most::default(), Sure::Best);
        }
        r
    }
    /// Log something a guest was refused.
    fn deny(&mut self, session: u64, name: &str, port: Option<u16>, why: &str) {
        let Some(s) = self.sessions.get(&session) else { return };
        let _ = self.log_named(session, "deny", json!({"name": name, "port": port, "policy": s.policy.hash(), "error": why}), Sure::Best);
    }
    fn sweep(&mut self, now: Instant) {
        self.audit().tick(now, false);
        let late = |c: &Conn| match () {
            _ if c.sock.is_none() => None, // the dial has its own clock
            _ if c.filter.deaf() && now.duration_since(c.since) > HELLO.min(c.idle) => Some("no TLS hello in time"),
            _ if now.duration_since(c.last) > c.idle => Some("idle"),
            _ => None,
        };
        let l: Vec<_> = self.conns.iter().filter_map(|(id, c)| Some((*id, late(c)?))).collect();
        l.into_iter().for_each(|(id, why)| self.cut(id, why));
    }

    // ---- worker ----

    /// False once the worker is gone.
    fn read_link(&mut self, buf: &mut [u8]) -> io::Result<bool> {
        match self.link.read(buf) {
            Ok(0) => return Ok(false),
            Ok(n) => self.frames.push(&buf[..n]),
            Err(e) => return Ok(transient(&e)),
        }
        loop {
            match self.frames.take::<ToBroker>() {
                Ok(Some(m)) => self.message(m),
                Ok(None) => return Ok(true),
                Err(_) => return Err(io::Error::new(ErrorKind::InvalidData, "garbled message from the worker")),
            }
        }
    }
    fn message(&mut self, m: ToBroker) {
        match m {
            ToBroker::Session { id, label, policies } => {
                let error = self.session(id, label, policies).err().unwrap_or_default();
                self.tell(ToWorker::Ready { id, error });
            }
            ToBroker::End { id } => {
                // First, or their lines would not say whose they were.
                for c in self.conns.iter().filter(|c| c.1.session == id).map(|c| *c.0).collect::<Vec<_>>() {
                    self.cut(c, "session ended");
                }
                if let Some(s) = self.sessions.remove(&id) {
                    self.b.ledger.forget(&s.label);
                    self.labels.remove(&s.label);
                    self.texts -= s.text;
                }
            }
            ToBroker::Open { conn, session, host, port } => {
                if let Err(e) = self.open(conn, session, &host, port) {
                    self.deny(session, &host, Some(port), e.text());
                    self.tell(ToWorker::Opened { conn, errno: e.errno() });
                }
            }
            ToBroker::Data { conn, data } => {
                let now = Instant::now();
                if let Some(c) = self.conns.get_mut(&conn) {
                    // The control of a test (PK_UNSENT_UNCOUNTED=1) lets any amount and any number of portions through.
                    let uncounted = snowglob_flake::switch("PK_UNSENT_UNCOUNTED").is_ok();
                    // Our worker sends no message without bytes, and each would be kept as a portion: the connection ends.
                    if data.is_empty() && !uncounted {
                        return self.cut(conn, "worker sent an empty message");
                    }
                    // More than it may have under way: as for one that lets too much pile up below, the connection ends. So that no
                    // count can miss it, also for more portions than that.
                    let portions = c.owed.len();
                    let room = |o: &usize| (*o <= UNSENT_MAX && portions < UNSENT_MAX) || uncounted;
                    let Some(owing) = c.owing.checked_add(data.len()).filter(room) else {
                        return self.cut(conn, "worker ignores flow control");
                    };
                    c.owing = owing;
                    // `pass` queues what comes of them. A frame holds less than 4 GiB.
                    c.owed.push_back((u64::MAX, data.len() as u32));
                }
                self.pass(conn, now, |f, out| f.guest_sent(&data, out));
            }
            ToBroker::Fin { conn } => self.pass(conn, Instant::now(), |f, out| f.guest_end(out)),
            ToBroker::Cut { conn } => self.drop_conn(conn, "closed by the guest"),
            ToBroker::Close { conn } => match self.conns.get_mut(&conn) {
                Some(c) if c.sock.is_some() => {
                    c.gone = true;
                    self.pass(conn, Instant::now(), |f, out| f.guest_end(out));
                }
                _ => self.drop_conn(conn, "closed by the guest"),
            },
            ToBroker::Taken { conn, n } => {
                if let Some(c) = self.conns.get_mut(&conn) {
                    c.window = c.window.saturating_sub(n as usize);
                }
            }
            ToBroker::Denied { session, name } => self.deny(session, &name, None, "name not allowed"),
            ToBroker::Rewind { session, what } => {
                let _ = self.log_named(session, "rewind", json!({"what": what}), Sure::Best);
            }
        }
    }
    fn session(&mut self, id: u64, label: String, policies: Vec<String>) -> Result<(), String> {
        if self.sessions.contains_key(&id) {
            return Err("this session exists".into());
        }
        if self.labels.contains(&label) {
            return Err("a session with this label exists".into()); // their counters would mix
        }
        if self.sessions.len() >= SESSIONS_MAX {
            return Err("too many sessions".into());
        }
        let text = label.len() + policies.iter().map(String::len).sum::<usize>();
        if self.texts + text > TEXTS_MAX {
            return Err("too much text in the policies of all sessions".into());
        }
        let mut l = policies.iter().map(|p| Policy::parse(p));
        let first = l.next().ok_or("a session without a policy has no network")??;
        let policy = l.try_fold(Effective::new(self.b.op.clone(), first)?, |e, p| e.narrow(p?))?;
        let now = Instant::now();
        let mut usage = Usage::new(policy.limits(), now);
        self.b.ledger.restore(Some(&label), &mut usage, now);
        self.labels.insert(label.clone());
        self.texts += text;
        self.sessions.insert(id, Session { label, text, policy, usage, dials: 0 });
        Ok(())
    }
    fn open(&mut self, conn: u64, session: u64, host: &str, port: u16) -> Result<(), Refused> {
        let now = Instant::now();
        // Reusing a number could join two connections.
        if conn <= self.last_conn {
            return Err(Refused::NotAllowed);
        }
        self.last_conn = conn;
        let s = self.sessions.get_mut(&session).ok_or(Refused::NotAllowed)?;
        let target = match host.parse::<IpAddr>() {
            Ok(ip) => Target::Ip(crate::addr::plain(ip)),
            Err(_) => Target::Name(Name::parse(host.as_bytes()).ok_or(Refused::NotAllowed)?),
        };
        let d = s.policy.decide(&target, port)?;
        if !s.usage.may_open(now) || !self.total.may_open(now) || self.dials >= DIALS_MAX || s.dials >= DIALS_ONE {
            return Err(Refused::Limit);
        }
        if matches!(d.mode, Mode::Secret { clear: false, .. }) && self.b.ca.is_none() {
            return Err(Refused::NotAllowed);
        }
        let filter = Filter::new(&d.mode, self.b.ca.as_ref(), &self.b.tls).map_err(|_| Refused::NotAllowed)?;
        let limits = s.policy.limits();
        let dial = Dial {
            policy: s.policy.clone(),
            target: target.clone(),
            port: d.port,
            rule: d.rule,
            session: s.label.clone(),
            timeout: limits.connect(),
            most: Most { one: limits.different, all: self.total.limits.different },
        };
        let (tx, waker, resolver, audit) = (self.tx.clone(), self.waker.clone(), self.b.resolver.clone(), self.b.audit.clone());
        let t = std::thread::Builder::new().name("dial".into()).stack_size(256 << 10).spawn(move || {
            let r = dial.run(&*resolver, &audit);
            let _ = tx.send((conn, session, r));
            let _ = (&*waker).write(&[1]);
        });
        t.map_err(|_| Refused::Limit)?;
        self.dials += 1;
        s.dials += 1;
        s.usage.opened();
        self.total.opened();
        let c = Conn {
            session,
            sock: None,
            filter,
            up: Vec::new(),
            queued: 0,
            written: 0,
            owed: VecDeque::new(),
            owing: 0,
            up_end: (false, false),
            down_end: false,
            gone: false,
            window: 0,
            bytes_in: 0,
            bytes_out: 0,
            since: now,
            last: now,
            target,
            port: d.port,
            ip: None,
            idle: limits.idle(),
        };
        self.conns.insert(conn, c);
        Ok(())
    }
    fn dialed(&mut self, id: u64, session: u64, r: Result<(TcpStream, IpAddr), Refused>) {
        self.dials -= 1;
        // Also if it ended in the meantime: a session of the same number would have one less.
        if let Some(s) = self.sessions.get_mut(&session) {
            s.dials = s.dials.saturating_sub(1);
        }
        // If the guest gave up in the meantime, `r` closes the socket here.
        let Some(c) = self.conns.get_mut(&id) else {
            if let Ok((s, _)) = r {
                reset(&s);
            }
            return;
        };
        match r {
            Ok((s, ip)) => {
                let now = Instant::now();
                (c.sock, c.ip, c.since, c.last) = (Some(s), Some(ip), now, now);
                self.tell(ToWorker::Opened { conn: id, errno: 0 });
                self.pass(id, now, |f, out| f.start(out));
            }
            Err(e) => {
                let (session, name, port) = (c.session, c.target.to_string(), c.port);
                self.forget(id);
                self.deny(session, &name, Some(port), e.text());
                self.tell(ToWorker::Opened { conn: id, errno: e.errno() });
            }
        }
    }

    // ---- bytes ----

    fn server_ready(&mut self, id: u64, revents: i16, buf: &mut [u8]) {
        if revents & libc::POLLOUT != 0 {
            self.write_up(id);
        }
        let Some(c) = self.conns.get_mut(&id) else { return };
        let unread = c.unread();
        let Some(s) = &mut c.sock else { return };
        if revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) == 0 || c.down_end || unread || c.filter.deaf() || c.window >= WINDOW {
            return;
        }
        let n = match s.read(buf) {
            Ok(n) => n,
            Err(e) if transient(&e) => return,
            Err(_) => return self.cut(id, "reset by the server"),
        };
        let now = Instant::now();
        if n == 0 {
            return self.pass(id, now, |f, out| f.server_end(out));
        }
        c.bytes_in += n as u64;
        let session = c.session;
        if let Err(why) = self.count(session, now, n, 0) {
            return self.over_limit(id, why);
        }
        self.pass(id, now, |f, out| f.server_sent(&buf[..n], out));
    }
    /// Run bytes through the filter of an open connection and act on what comes out.
    fn pass(&mut self, id: u64, now: Instant, f: impl FnOnce(&mut Filter, &mut Out) -> Result<(), Cut>) {
        let Some(c) = self.conns.get_mut(&id).filter(|c| c.sock.is_some()) else { return };
        c.last = now;
        let mut out = Out::default();
        let r = f(&mut c.filter, &mut out);
        let (session, name, port) = (c.session, c.target.to_string(), c.port);
        let mut unseen = None;
        for n in out.notes {
            match n {
                Note::Request(l) => {
                    let line = json!({"name": name, "port": port, "method": l.method, "path": l.path});
                    if let Err(e) = self.log_named(session, "request", line, Sure::Written) {
                        unseen = Some(if e == No::Many { MANY } else { Refused::Audit.text() });
                    }
                }
                Note::Denied(why, l) => {
                    let what = l.map_or(name.clone(), |l| format!("{} {name}{}", l.method, l.path));
                    self.deny(session, &what, Some(port), why);
                }
            }
        }
        if let Some(why) = unseen {
            return self.cut(id, why);
        }
        let Some(c) = self.conns.get_mut(&id) else { return };
        if c.gone {
            out.down.clear();
        }
        if r.is_err() {
            // What the guest sent must not get out, an answer for the guest may.
            out.up.clear();
        }
        c.up.extend_from_slice(&out.up);
        c.queued += out.up.len() as u64;
        let mut held = 0;
        for o in c.owed.iter_mut().rev().take_while(|o| o.0 == u64::MAX) {
            if c.filter.holds() {
                held += o.1 as usize;
            } else {
                o.0 = c.queued;
            }
        }
        c.up_end.0 |= out.up_end;
        c.bytes_out += out.up.len() as u64;
        c.window += out.down.len();
        let full = c.up.len() + held > UP_MAX;
        if !out.down.is_empty() {
            self.tell(ToWorker::Data { conn: id, data: out.down });
        }
        if let Err(Cut(why)) = r {
            self.deny(session, &name, Some(port), why);
            return self.cut(id, why);
        }
        if let Err(why) = self.count(session, now, 0, out.up.len()) {
            return self.over_limit(id, why);
        }
        if full {
            return self.cut(id, "worker ignores flow control");
        }
        if out.down_end {
            self.tell(ToWorker::Fin { conn: id });
            let c = self.conns.get_mut(&id).expect("still there");
            c.down_end = true;
            if matches!(c.filter, Filter::Http(_)) {
                return self.drop_conn(id, "");
            }
        }
        self.write_up(id);
    }
    fn write_up(&mut self, id: u64) {
        let Some(c) = self.conns.get_mut(&id) else { return };
        let Some(s) = &mut c.sock else { return };
        let mut sent = 0;
        while sent < c.up.len() {
            match s.write(&c.up[sent..]) {
                Ok(n) => sent += n,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(_) => return self.cut(id, "reset by the server"),
            }
        }
        if sent > 0 {
            c.up.drain(..sent);
            c.written += sent as u64;
            c.last = Instant::now();
        }
        if c.up.is_empty() && c.up_end == (true, false) {
            c.up_end.1 = true;
            let _ = s.shutdown(Shutdown::Write);
        }
        // Dropping the socket now is `close`: the host's kernel still delivers what it has, and answers what comes later with
        // a reset.
        let done = c.up_end.1 && (c.down_end || c.gone);
        // At most `owing`, which fits: a count that would not is a broken worker's.
        let mut n = 0u32;
        while let Some(o) = c.owed.front().filter(|o| o.0 <= c.written) {
            let Some(more) = n.checked_add(o.1) else { return self.cut(id, "worker ignores flow control") };
            n = more;
            c.owing = c.owing.saturating_sub(o.1 as usize);
            c.owed.pop_front();
        }
        if n > 0 {
            self.tell(ToWorker::Sent { conn: id, n });
        }
        if done {
            let c = self.forget(id);
            self.closed(c, "");
        }
    }

    // ---- ends ----

    /// Count bytes that are about to pass. An error if they must not.
    fn count(&mut self, session: u64, now: Instant, received: usize, sent: usize) -> Result<(), &'static str> {
        let all = self.total.moved(now, received, sent);
        let s = self.sessions.get_mut(&session);
        let one = s.map(|s| (s.usage.moved(now, received, sent), s));
        let ok = all && one.as_ref().is_none_or(|o| o.0);
        let r = self.b.ledger.book(&mut self.total, one.map(|(_, s)| (&*s.label, &mut s.usage)), now);
        match r {
            _ if !ok => Err("no bytes left"),
            Err(_) => Err("counters not writable"),
            Ok(()) => Ok(()),
        }
    }
    fn over_limit(&mut self, id: u64, why: &str) {
        if let Some(c) = self.conns.get(&id) {
            self.log(c.session, "limit", json!({"name": c.target.to_string(), "error": why}), &[]);
        }
        self.cut(id, "byte limit reached");
    }
    /// Reset both sides.
    fn cut(&mut self, id: u64, why: &str) {
        if self.conns.contains_key(&id) {
            self.drop_conn(id, why);
            self.tell(ToWorker::Reset { conn: id, why: why.into() });
        }
    }
    /// Reset the server's side; the guest's is over already.
    fn drop_conn(&mut self, id: u64, why: &str) {
        let c = self.forget(id);
        if let Some(s) = c.as_ref().and_then(|c| c.sock.as_ref()) {
            reset(s);
        }
        self.closed(c, why);
    }
    fn forget(&mut self, id: u64) -> Option<Conn> {
        let c = self.conns.remove(&id)?;
        self.total.closed();
        if let Some(s) = self.sessions.get_mut(&c.session) {
            s.usage.closed();
        }
        Some(c)
    }
    fn closed(&self, c: Option<Conn>, why: &str) {
        let Some((c, ip)) = c.and_then(|c| c.ip.map(|ip| (c, ip))) else { return };
        let line = json!({"name": c.target.to_string(), "ip": ip.to_string(), "port": c.port, "status": c.filter.status(), "error": why});
        let ms = c.since.elapsed().as_millis() as u64;
        self.log(c.session, "close", line, &[("bytes_in", c.bytes_in), ("bytes_out", c.bytes_out), ("ms", ms)]);
    }
}
