//! The Unix socket: one JSON object per line, each an operation on the connection's own session.
use super::*;
use snowglob_base_edge::pace::Pace;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

/// So many requests of one client of the socket are worked on at a time, so many of all, and each client may always have a few.
const OPS: [usize; 3] = [64, 1024, 4];
/// So many more of one client if they are interrupts: they end what the others wait for.
const STOPS: usize = 8;
/// One of a number of places, until it is dropped.
struct Held(Arc<AtomicUsize>);
impl Held {
    /// And how many were taken before.
    fn new(n: &Arc<AtomicUsize>) -> (Held, usize) {
        let before = n.fetch_add(1, SeqCst);
        (Held(n.clone()), before)
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}
/// One JSON object per line. Every connection has a session of its own; there are at most `max`.
pub fn serve_socket(api: Arc<Api>, l: std::os::unix::net::UnixListener, max: usize) {
    let (clients, ops) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    loop {
        let Ok(s) = Foreign::accept_unix(&l) else {
            // Out of descriptors, most likely; do not spin.
            std::thread::sleep(Duration::from_millis(5));
            continue;
        };
        let (place, before) = Held::new(&clients);
        if before >= max {
            s.say(b"{\"ready\":false,\"error\":\"too many clients at once\"}\n");
            continue;
        }
        let (api, ops) = (api.clone(), ops.clone());
        // The one that reads may not start threads, and the one that starts them reads nothing.
        let _ = std::thread::Builder::new().name("socket-start".into()).spawn(move || {
            let _place = place;
            let (jobs, wanted) = mpsc::channel::<Job>();
            let r = std::thread::Builder::new().name("socket".into()).spawn(move || {
                let strict = crate::sandbox::guest_thread();
                if let Err(e) = socket_session(&api, s.open(strict), jobs, &ops) {
                    say!("", "socket", "snowglob: socket client: {e}");
                }
            });
            if let Err(e) = r {
                say!("", "socket", "snowglob: socket client: {e}");
            }
            for job in wanted {
                let (give, take) = mpsc::channel::<Job>();
                let r = std::thread::Builder::new().name("socket-op".into()).spawn(move || {
                    crate::sandbox::guest_thread();
                    if let Ok(job) = take.recv() {
                        job(true)
                    }
                });
                match r {
                    Ok(_) => _ = give.send(job),
                    Err(_) => job(false),
                }
            }
        });
    }
}
/// The client's end, and how it reads: the lock is for whole lines.
struct Line {
    s: UnixStream,
    reads: Mutex<Reads>,
}
#[derive(Default)]
struct Reads {
    pace: Pace,
    /// When the last answer was written.
    last: Option<Instant>,
}
/// After so long without an answer that waits to be written, what its reader was behind is forgotten.
const QUIET: Duration = Duration::from_secs(1);
impl Line {
    fn say(&self, j: &J) -> std::io::Result<()> {
        let mut g = lock(&self.reads);
        if g.last.is_some_and(|t| t.elapsed() > QUIET) {
            g.pace = Pace::default();
        }
        let r = write(&self.s, format!("{j}\n").as_bytes(), &mut g.pace);
        g.last = Some(Instant::now());
        r
    }
}
/// Write all of it. A client that reads too slowly loses its connection, and with it the session.
fn write(s: &UnixStream, b: &[u8], pace: &mut Pace) -> std::io::Result<()> {
    let mut at = 0;
    while at < b.len() {
        let (t, rest) = (Instant::now(), &b[at..]);
        // SAFETY: the bytes are there.
        let n = unsafe { libc::send(s.as_raw_fd(), rest.as_ptr().cast(), rest.len(), libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL) };
        if n >= 0 {
            at += n as usize;
        } else {
            let e = std::io::Error::last_os_error();
            match e.kind() {
                std::io::ErrorKind::Interrupted => continue,
                std::io::ErrorKind::WouldBlock => {}
                _ => return Err(e),
            }
            let mut p = libc::pollfd { fd: s.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
            // SAFETY: one entry, ours. Not for longer than a second: there may be room before the host says so.
            unsafe { libc::poll(&mut p, 1, 1000) };
        }
        pace.waited(t.elapsed(), n.max(0) as usize);
        if pace.late() {
            let _ = s.shutdown(std::net::Shutdown::Both);
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "it reads too slowly"));
        }
    }
    Ok(())
}
/// Does what a client asked for and answers; with `false` it only says that there is no thread for it.
type Job = Box<dyn FnOnce(bool) + Send>;
fn socket_session(api: &Arc<Api>, s: UnixStream, jobs: mpsc::Sender<Job>, all: &Arc<AtomicUsize>) -> std::io::Result<()> {
    // One descriptor: this thread may not make another.
    let out = Arc::new(Line { s, reads: Mutex::default() });
    let cell = match api.create(Create::plain(), None) {
        Ok((c, _)) => c,
        Err(e) => return out.say(&obj! {"ready" => false, "error" => e.1}),
    };
    let r = socket_requests(api, &cell, &out, jobs, all);
    // However it ended: nobody else can reach it.
    let _ = api.delete_session(&cell.name);
    r
}
fn socket_requests(
    api: &Arc<Api>,
    cell: &Arc<Cell>,
    out: &Arc<Line>,
    jobs: mpsc::Sender<Job>,
    all: &Arc<AtomicUsize>,
) -> std::io::Result<()> {
    use std::io::{BufRead, BufReader};
    out.say(&obj! {"ready" => true, "session_id" => cell.name.as_str(), "fs_disk" => J::Null})?;
    let mine = Arc::new(AtomicUsize::new(0));
    let mut r = BufReader::new(&out.s);
    loop {
        let mut line = Vec::new();
        if (&mut r).take(crate::http::MAX_BODY as u64).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.len() == crate::http::MAX_BODY && !line.ends_with(b"\n") {
            // What follows would be taken for the next request.
            out.say(&obj! {"ok" => false, "error" => format!("a request is too long: at most {} bytes", crate::http::MAX_BODY)})?;
            break;
        }
        let Some(q) = door::socket::line(&line) else {
            out.say(&obj! {"ok" => false, "error" => "invalid JSON"})?;
            continue;
        };
        let ((own, before), (one, others)) = (Held::new(&mine), Held::new(all));
        if !(before < OPS[2] || before < OPS[0] && others < OPS[1] || q.interrupt() && before < OPS[0] + STOPS) {
            out.say(&obj! {"ok" => false, "error" => "too many requests at once", "id" => q.id().clone()})?;
            continue;
        }
        // One thread per request, so that an interrupt can overtake the command it stops.
        let (api, cell, out) = (api.clone(), cell.clone(), out.clone());
        let t0 = Instant::now();
        let (id, op) = q.into_parts();
        let job: Job = Box::new(move |go| {
            let _held = (own, one);
            let r = if go { op.and_then(|op| socket_op(&api, &cell, op, t0)) } else { fail(503, "too many requests at once") };
            let mut j = match r {
                Ok(mut j) => {
                    if j.get("ok") == &J::Null {
                        j.push("ok", true);
                    }
                    j
                }
                Err(e) => obj! {"ok" => false, "error" => e.1},
            };
            j.push("id", id);
            let _ = out.say(&j);
        });
        if jobs.send(job).is_err() {
            break;
        }
    }
    Ok(())
}
fn socket_op(api: &Api, cell: &Arc<Cell>, op: SocketOp, t0: Instant) -> Result<J, Fail> {
    match op {
        SocketOp::Exec(c) => {
            api.room(cell, false)?;
            Ok(api.done_json(&cell.name, api.run(cell, call(c), false, t0)?).0)
        }
        SocketOp::Interrupt => api.ask(cell, Msg::Interrupt),
        SocketOp::Services => api.ask(cell, Msg::Services),
        SocketOp::Status => api.ask(cell, Msg::Status).map(|mut j| {
            j.push("session_id", cell.name.as_str());
            j
        }),
        SocketOp::Branch(name) => api.value(cell, OpKind::Branch(name), t0).map(|r| r.1),
        SocketOp::Checkout(name, strict) => api.value(cell, OpKind::Checkout(name, strict), t0).map(|r| r.1),
        SocketOp::Undo(strict) => api.value(cell, OpKind::Undo(strict), t0).map(|r| r.1),
        SocketOp::StopService(p, which) => api.stop_service(cell, which, &p),
    }
}
