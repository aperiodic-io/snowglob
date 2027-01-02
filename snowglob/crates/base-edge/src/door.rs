//! Connections that have not sent a whole request wait here, thousands of them on one thread, so that nobody can
//! keep the threads that work from the others by sending slowly or nothing. Idle ones come back here too.
use std::collections::{BTreeSet, HashMap};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::http::{error_response, whole, PEEK};
use crate::util::lock;
use snowglob_dome::foreign::{Foreign, Strict};

/// A request must be complete within this time of the connection's start or its first byte.
const REQUEST_TIME: Duration = Duration::from_secs(10);
const IDLE_TIME: Duration = Duration::from_secs(120);

/// A connection between requests.
pub struct Client {
    pub s: Foreign<TcpStream>,
    /// Requests answered so far.
    pub served: u64,
    /// It has shown a valid key.
    pub known: bool,
    /// It has shown a key that is no good, and counts as one without a key until it shows a good one.
    pub wrong: bool,
    /// Its place among those without a key, while a thread works for it (`http::Pool`).
    pub place: Option<crate::http::Place>,
}
/// Whose connections go first when there is no room, and of which source.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum From {
    /// No key, was served, wants nothing now.
    Idle(u64),
    /// No key and no request yet.
    New(u64),
    Known,
}
struct Waiting {
    c: Client,
    from: From,
    /// It has sent something.
    begun: bool,
    /// Bytes without the end of the head.
    seen: usize,
    until: Instant,
}
#[derive(Default)]
struct Room {
    next: u64,
    all: HashMap<u64, Waiting>,
    /// The oldest first.
    from: HashMap<From, BTreeSet<u64>>,
}
impl Room {
    fn remove(&mut self, id: u64) -> Option<Waiting> {
        let w = self.all.remove(&id)?;
        if let Some(ids) = self.from.get_mut(&w.from) {
            ids.remove(&id);
            if ids.is_empty() {
                self.from.remove(&w.from);
            }
        }
        Some(w)
    }
    /// Who goes when there is no room: the oldest from the source with the most.
    fn victim(&self) -> Option<u64> {
        let kind = |f: &From| match f {
            From::Idle(_) => 2,
            From::New(_) => 1,
            From::Known => 0,
        };
        self.from.iter().max_by_key(|f| (kind(f.0), f.1.len()))?.1.first().copied()
    }
}
pub struct Door {
    ep: OwnedFd,
    room: Mutex<Room>,
    max: usize,
}
impl Door {
    /// Room for `max` connections. `start` puts its thread behind the filter, `ready` for each that has sent a whole request, with
    /// the bytes that were looked at.
    pub fn open(max: usize, start: fn() -> Strict, ready: impl Fn(Client, &[u8]) + Send + 'static) -> std::io::Result<Arc<Door>> {
        // SAFETY: a plain call and a new descriptor.
        let ep = unsafe {
            let fd = libc::epoll_create1(libc::EPOLL_CLOEXEC);
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(fd)
        };
        let d = Arc::new(Door { ep, room: Default::default(), max: max.max(1) });
        let w = Arc::downgrade(&d);
        std::thread::Builder::new().name("door".into()).spawn(move || {
            let strict = start();
            let mut buf = vec![0; PEEK];
            let mut swept = Instant::now();
            while let Some(d) = w.upgrade() {
                d.look(&mut buf, strict, &ready);
                if swept.elapsed() > Duration::from_millis(500) {
                    swept = Instant::now();
                    d.sweep();
                }
            }
        })?;
        Ok(d)
    }
    pub fn wait(&self, c: Client) {
        let from = match (c.known, c.served) {
            (true, _) => From::Known,
            (_, 0) => From::New(c.s.source()),
            _ => From::Idle(c.s.source()),
        };
        let until = Instant::now() + if c.served > 0 { IDLE_TIME } else { REQUEST_TIME };
        let mut r = lock(&self.room);
        while r.all.len() >= self.max {
            let Some(id) = r.victim() else { break };
            r.remove(id);
        }
        let id = r.next;
        r.next += 1;
        if c.s.watch(&self.ep, id) {
            r.all.insert(id, Waiting { c, from, begun: false, seen: 0, until });
            r.from.entry(from).or_default().insert(id);
        }
    }
    fn look(&self, buf: &mut [u8], strict: Strict, ready: &dyn Fn(Client, &[u8])) {
        let mut evs = [libc::epoll_event { events: 0, u64: 0 }; 64];
        // SAFETY: room for as many events as the array has.
        let n = unsafe { libc::epoll_wait(self.ep.as_raw_fd(), evs.as_mut_ptr(), evs.len() as i32, 500) };
        for e in &evs[..n.max(0) as usize] {
            let id = e.u64;
            let mut r = lock(&self.room);
            let Some(w) = r.all.get_mut(&id) else { continue };
            let n = match w.c.s.peek(buf, strict) {
                Ok(n) if n > 0 => n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => continue,
                _ => {
                    r.remove(id);
                    continue;
                }
            };
            if !std::mem::replace(&mut w.begun, true) {
                w.until = w.until.min(Instant::now() + REQUEST_TIME);
            }
            if !whole(&buf[..n], &mut w.seen) {
                if e.events & (libc::EPOLLRDHUP | libc::EPOLLHUP | libc::EPOLLERR) as u32 != 0 {
                    r.remove(id);
                }
                continue;
            }
            let Some(w) = r.remove(id) else { continue };
            drop(r);
            w.c.s.forget(&self.ep);
            ready(w.c, &buf[..n]);
        }
    }
    /// End those that took too long.
    fn sweep(&self) {
        let now = Instant::now();
        let mut r = lock(&self.room);
        let old: Vec<u64> = r.all.iter().filter(|w| w.1.until < now).map(|w| *w.0).collect();
        for id in old {
            let Some(w) = r.remove(id) else { continue };
            if w.begun {
                w.c.s.say(&error_response(408, "request timed out", None));
            }
        }
    }
}
