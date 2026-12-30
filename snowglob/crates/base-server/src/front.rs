//! The front process of a server with several tenants.
//!
//! Every tenant has a directory, a key file and a worker process, so that neither a memory error
//! nor speculative execution in one tenant's process can reveal another tenant's data. Which tenant a connection is for is found
//! in crates/base-edge (`snowglob_base_edge::front`, where the tags of cookies are explained too); here the front hands the connection itself
//! to that tenant's worker. Later requests on the connection never pass through here.
//!
//! Workers are started by a small process of its own, the starter, which has no other task. So the front, which
//! listens to anybody, has no right to start programs, and workers do not inherit its filter: with the native engine
//! they could not live under one. The starter hears nothing but names of tenants.
use snowglob_glint::say;
use std::collections::HashMap;
use std::io::{self, Write};
use std::net::TcpStream;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::foreign::Foreign;
use crate::http::Pool;
use crate::util::{lock, random};
pub use snowglob_base_edge::front::{tag, tenant_dir, Tenants, TAG};

struct Worker {
    link: UnixStream,
    started: Instant,
    /// How many before this one ended soon after their start, one after the other.
    row: u32,
}
struct Front {
    tenants: Tenants,
    workers: Mutex<HashMap<String, Arc<Mutex<Option<Worker>>>>>,
    /// One question and its answer at a time.
    starter: Mutex<UnixStream>,
}

/// Start a worker. Returns our end of the link to it.
fn spawn(root: &Path, args: &[String], seal: &[u8; 32], tenant: &str) -> io::Result<(Child, UnixStream)> {
    let (link, theirs) = UnixStream::pair()?;
    link.set_write_timeout(Some(Duration::from_secs(10)))?;
    // Not an argument: those can be read in /proc.
    (&link).write_all(tag(seal, tenant).as_bytes())?;
    let mut c = Command::new("/proc/self/exe");
    c.arg("serve").arg("--worker").arg(tenant).arg("--data").arg(tenant_dir(root, tenant)).args(args);
    let fd = theirs.as_raw_fd();
    // SAFETY: only async-signal-safe calls between fork and exec.
    unsafe {
        c.pre_exec(move || {
            let r = if fd == 3 { libc::fcntl(3, libc::F_SETFD, 0) } else { libc::dup2(fd, 3) };
            if r < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    Ok((c.spawn()?, link))
}
/// The starter: answer each name of a tenant with the link to a new worker, until the front is gone.
fn starter(front: UnixStream, root: &Path, args: &[String], seal: &[u8; 32]) {
    let mut all: HashMap<String, Child> = HashMap::new();
    let mut b = [0; 256];
    while let Some((n, _)) = recv(&front, &mut b) {
        let Some(tenant) = std::str::from_utf8(&b[..n]).ok().filter(|t| crate::auth::valid_name(t)) else { break };
        // Its directory is free again only when the old one is gone.
        if let Some(mut c) = all.remove(tenant) {
            let _ = c.kill();
            let _ = c.wait();
        }
        let sent = match spawn(root, args, seal, tenant) {
            Ok((c, link)) => {
                all.insert(tenant.into(), c);
                send(&front, b"+", Some(link.as_raw_fd()))
            }
            Err(e) => send(&front, e.to_string().as_bytes(), None),
        };
        if sent.is_err() {
            break;
        }
    }
    for c in all.values() {
        // SAFETY: a child we have not waited for, so its id is still its own.
        unsafe { libc::kill(c.id() as i32, libc::SIGTERM) };
    }
    all.values_mut().for_each(|c| _ = c.wait());
}

impl Front {
    fn start(&self, tenant: &str) -> io::Result<Worker> {
        let s = lock(&self.starter);
        send(&s, tenant.as_bytes(), None)?;
        let mut b = [0; 256];
        match recv(&s, &mut b) {
            Some((_, Some(link))) => Ok(Worker { link: link.into(), started: Instant::now(), row: 0 }),
            Some((n, None)) => Err(io::Error::other(String::from_utf8_lossy(&b[..n]).into_owned())),
            None => Err(io::Error::other("no more workers are started")),
        }
    }
    /// Hand a connection to the tenant's worker. `start` one if there is none; otherwise the answer is whether there was one.
    fn give(&self, tenant: &str, s: &TcpStream, start: bool) -> io::Result<bool> {
        let w = lock(&self.workers).entry(tenant.into()).or_default().clone();
        let mut w = lock(&w);
        let mut row = 0;
        if let Some(x) = &mut *w {
            // Fails once the worker is gone: nobody else has the other end.
            if send(&x.link, &[1], Some(s.as_raw_fd())).is_ok() {
                return Ok(true);
            }
        }
        if !start {
            return Ok(false);
        }
        if let Some(x) = &mut *w {
            // Each start costs a recovery and lines in the log, and a guest may be the reason.
            let pause = Duration::from_secs(1 << x.row.min(5));
            if x.started.elapsed() < pause {
                return Err(io::Error::other("the worker keeps failing"));
            }
            row = if x.started.elapsed() < Duration::from_secs(120) { x.row + 1 } else { 0 };
            say!(tenant, "worker", "snowglob: worker of tenant {tenant} ended; starting another");
        }
        *w = None;
        let x = w.insert(Worker { row, ..self.start(tenant)? });
        send(&x.link, &[1], Some(s.as_raw_fd())).map(|()| true)
    }
    fn route(&self, s: TcpStream) {
        self.tenants.route(s, |t, s, start| self.give(t, s, start));
    }
}

#[repr(C, align(8))]
struct Control([u8; 32]);

pub(crate) fn send(to: &UnixStream, bytes: &[u8], fd: Option<i32>) -> io::Result<()> {
    let mut c = Control([0; 32]);
    let mut iov = libc::iovec { iov_base: bytes.as_ptr().cast_mut().cast(), iov_len: bytes.len() };
    // SAFETY: the message only refers to locals, and the control buffer holds one descriptor.
    unsafe {
        let mut m: libc::msghdr = std::mem::zeroed();
        (m.msg_iov, m.msg_iovlen) = (&mut iov, 1);
        if let Some(fd) = fd {
            (m.msg_control, m.msg_controllen) = (c.0.as_mut_ptr().cast(), libc::CMSG_SPACE(4) as _);
            let h = libc::CMSG_FIRSTHDR(&m);
            ((*h).cmsg_level, (*h).cmsg_type) = (libc::SOL_SOCKET, libc::SCM_RIGHTS);
            (*h).cmsg_len = libc::CMSG_LEN(4) as _;
            libc::CMSG_DATA(h).cast::<i32>().write_unaligned(fd);
        }
        if libc::sendmsg(to.as_raw_fd(), &m, libc::MSG_NOSIGNAL) == bytes.len() as isize {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}
/// The next message and the descriptor that came with it, if it was one; `None` when the other side is gone.
pub(crate) fn recv(from: &UnixStream, b: &mut [u8]) -> Option<(usize, Option<OwnedFd>)> {
    loop {
        let mut c = Control([0; 32]);
        let mut iov = libc::iovec { iov_base: b.as_mut_ptr().cast(), iov_len: b.len() };
        // SAFETY: as in `send`; a received descriptor is new and owned by us.
        unsafe {
            let mut m: libc::msghdr = std::mem::zeroed();
            (m.msg_iov, m.msg_iovlen) = (&mut iov, 1);
            (m.msg_control, m.msg_controllen) = (c.0.as_mut_ptr().cast(), 32);
            let n = libc::recvmsg(from.as_raw_fd(), &mut m, libc::MSG_CMSG_CLOEXEC);
            if n < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if n <= 0 {
                return None;
            }
            let mut all = vec![];
            let mut h = libc::CMSG_FIRSTHDR(&m);
            while !h.is_null() {
                if ((*h).cmsg_level, (*h).cmsg_type) == (libc::SOL_SOCKET, libc::SCM_RIGHTS) {
                    let n = ((*h).cmsg_len as usize - libc::CMSG_LEN(0) as usize) / 4;
                    let at = libc::CMSG_DATA(h).cast::<i32>();
                    all.extend((0..n).map(|i| OwnedFd::from_raw_fd(at.add(i).read_unaligned())));
                }
                h = libc::CMSG_NXTHDR(&m, h);
            }
            // Nobody who keeps to what was agreed sends two. What has no room here, the kernel closes.
            let fd = all.pop().filter(|_| all.is_empty());
            return Some((n as usize, fd));
        }
    }
}
/// The next connection from the front; `None` when the front is gone.
pub fn recv_fd(link: &UnixStream) -> Option<Foreign<TcpStream>> {
    loop {
        if let (_, Some(fd)) = recv(link, &mut [0])? {
            return Some(Foreign::new(fd.into()));
        }
    }
}

pub(crate) fn confine_starter(root: &Path, network: Option<&Path>, lax: bool) -> io::Result<()> {
    let run = ourselves();
    let run: Vec<&Path> = run.iter().map(|p| &**p).collect();
    // Brokers read their rules under what the starter may do.
    let more: Vec<&Path> = network.into_iter().collect();
    crate::serve::restrict(crate::sandbox::Role::Starter, &[root], &more, &run, lax)
}
/// What is needed to start this program again.
pub(crate) fn ourselves() -> Vec<PathBuf> {
    // Servers, their helpers and brokers are all this program. The kernel starts it with the help of the C library's loader.
    // Either file may have been replaced since we started. The loader is found by its name, so the new one counts, which the kernel
    // shows as the name of the old with a remark. We ourselves are started as /proc/self/exe, which is the old one, whatever has its name.
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let loader = maps.lines().filter_map(|l| l.find('/').map(|i| Path::new(l[i..].trim_end_matches(" (deleted)"))));
    let loader = loader.filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("ld-") || n.starts_with("ld.")));
    [Path::new("/proc/self/exe")].into_iter().chain(loader).map(PathBuf::from).collect()
}
pub(crate) fn confine_front(root: &Path, lax: bool) -> io::Result<()> {
    // Its servers are older, so it can't end them: it has no call for that anyway.
    crate::sandbox::only_our_own();
    // It looks for keys there and writes nothing. That it can read the rest of the tenants' directories too is no use to it: Landlock knows
    // no rule for all files of one name.
    crate::serve::restrict(crate::sandbox::Role::Front, &[], &[&root.join("tenants")], &[], lax)
}

/// Accept connections and distribute them until a termination signal. `args` go to every worker.
/// `network` is where the rules for the outside are. `sandbox` says whether to go on without Landlock; `None` turns the whole sandbox off.
pub fn run(
    root: PathBuf,
    listen: std::net::SocketAddr,
    max_conns: usize,
    mut args: Vec<String>,
    sandbox: Option<bool>,
    network: Option<PathBuf>,
) -> io::Result<()> {
    crate::serve::prepare();
    if sandbox.is_some() && !crate::check::signals_stay_at_home() {
        eprintln!("snowglob: {}", crate::check::NO_SCOPE);
    }
    std::fs::create_dir_all(root.join("tenants"))?;
    // Workers must know the port, so that no rule opens it to guests.
    let l = crate::serve::listen(listen)?;
    args.extend(["--listen".into(), l.local_addr()?.to_string()]);
    let (ours, theirs) = UnixStream::pair()?;
    let seal = random::<32>();
    // SAFETY: no other thread runs yet, so the child may do anything that we may.
    match unsafe { libc::fork() } {
        -1 => return Err(io::Error::last_os_error()),
        0 => {
            drop((ours, l));
            // If the host runs out of memory in spite of all limits, Linux ends the largest process of a tenant, not the front, without
            // which nobody is served. All that we start inherits this. Without /proc it is as it was.
            let _ = std::fs::write("/proc/self/oom_score_adj", "500");
            let ok = sandbox.is_none_or(|lax| confine_starter(&root, network.as_deref(), lax).is_ok());
            if ok {
                starter(theirs, &root, &args, &seal);
            }
            std::process::exit(!ok as i32);
        }
        _ => drop(theirs),
    }
    if let Some(lax) = sandbox {
        // Resolve backtrace symbols before the walls go up: after them, opening /proc/self/exe is refused,
        // and a panic would print no frames. The control of a test (SNOWGLOB_NO_PRIME=1) skips this.
        if snowglob_flake::switch("SNOWGLOB_NO_PRIME").is_err() {
            snowglob_glint::prime_backtrace();
        }
        confine_front(&root, lax)?;
    } else {
        crate::serve::reap_children();
    }
    snowglob_glint::hook();
    let watched = ours.try_clone()?;
    // Whoever comes first shouldn't wait for this, nor be told that a good key is none because somebody else is at it.
    let tenants = Tenants::new(root, seal);
    tenants.sweep();
    let f = Arc::new(Front { tenants, workers: Mutex::default(), starter: Mutex::new(ours) });
    static ENDING: AtomicBool = AtomicBool::new(false);
    std::thread::Builder::new().name("starter".into()).spawn(move || {
        let mut p = libc::pollfd { fd: watched.as_raw_fd(), events: 0, revents: 0 };
        // SAFETY: one valid entry. Without events it reports only that the other side is gone.
        while unsafe { libc::poll(&mut p, 1, -1) } < 1 {}
        if !ENDING.load(SeqCst) {
            // We cannot start another. Whoever started us can.
            eprintln!("snowglob: the process that starts workers is gone; ending");
            std::process::exit(70);
        }
    })?;
    // The first tenant's worker prints the first-run keys and answers requests without a key.
    lock(&f.workers).insert("local".into(), Arc::new(Mutex::new(Some(f.start("local")?))));
    println!("listening on http://{}", l.local_addr()?);
    let g = f.clone();
    // The rest is for links to workers, key files and accepting itself.
    let files = crate::serve::files();
    let pool = Pool::new(max_conns.min(files / 4).max(1), files / 2, crate::sandbox::route_thread, move |c, strict| {
        g.route(c.s.open(strict));
        None
    })?;
    std::thread::Builder::new().name("accept".into()).spawn(move || pool.accept(l))?;
    while !crate::serve::terminated(Duration::from_secs(5)) {
        snowglob_glint::tick();
    }
    snowglob_glint::flush();
    ENDING.store(true, SeqCst);
    let s = lock(&f.starter);
    s.shutdown(std::net::Shutdown::Write)?;
    // It ends when all workers have.
    while recv(&s, &mut [0; 256]).is_some() {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    /// Who sends more than agreed may be taken over, and each one kept is one less for everybody.
    #[test]
    fn of_several_descriptors_none_is_kept() {
        let (a, b) = UnixStream::pair().unwrap();
        // One end each of pairs of their own: the other end sees when the last copy is closed.
        let pairs: Vec<_> = (0..4).map(|_| UnixStream::pair().unwrap()).collect();
        let fds: Vec<i32> = pairs.iter().map(|p| p.0.as_raw_fd()).collect();
        for n in 1..=4u32 {
            let mut c = Control([0; 32]);
            let mut byte = [7u8];
            let mut iov = libc::iovec { iov_base: byte.as_mut_ptr().cast(), iov_len: 1 };
            // SAFETY: the message only refers to locals, and the control buffer has room for four descriptors.
            unsafe {
                let mut m: libc::msghdr = std::mem::zeroed();
                (m.msg_iov, m.msg_iovlen) = (&mut iov, 1);
                (m.msg_control, m.msg_controllen) = (c.0.as_mut_ptr().cast(), libc::CMSG_SPACE(4 * n) as _);
                let h = libc::CMSG_FIRSTHDR(&m);
                ((*h).cmsg_level, (*h).cmsg_type) = (libc::SOL_SOCKET, libc::SCM_RIGHTS);
                (*h).cmsg_len = libc::CMSG_LEN(4 * n) as _;
                std::ptr::copy_nonoverlapping(fds.as_ptr(), libc::CMSG_DATA(h).cast(), n as usize);
                assert_eq!(libc::sendmsg(a.as_raw_fd(), &m, 0), 1);
            }
            let (got, fd) = recv(&b, &mut [0; 8]).unwrap();
            assert_eq!((got, fd.is_some()), (1, n == 1), "{n} descriptors");
        }
        for (ours, theirs) in pairs {
            drop(ours);
            theirs.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            assert_eq!((&theirs).read(&mut [0]).unwrap(), 0, "somebody still has it");
        }
    }
    // The walls of the front and its starter, as `confine_front` and `confine_starter` put them up. In a forked child each, as in
    // snowglob-dome' own tests of the walls.
    /// Run the calling test again in a process where no other test runs; true there. A copy made by `fork` has only the thread that
    /// made it, but the locks as they were: if another test is just starting a thread, the copy waits for the standard library's lock forever.
    /// The C library, too, remembers per process what it read, and other tests make it read.
    fn alone_here(name: &str) -> bool {
        const ALONE: &str = "SNOWGLOB_TEST_ALONE";
        if std::env::var_os(ALONE).is_some() {
            return true;
        }
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", &format!("front::tests::{name}"), "--nocapture", "--test-threads=1"]);
        let o = c.env(ALONE, "1").output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        assert!(String::from_utf8_lossy(&o.stdout).contains("1 passed"));
        false
    }
    /// The one other thread that may exist is the harness's own, once it sleeps until the test is over.
    fn nobody_else_works() {
        // SAFETY: a plain call.
        let me = unsafe { libc::gettid() }.to_string();
        let others = || std::fs::read_dir("/proc/self/task").unwrap().flatten().filter(|t| *t.file_name() != *me).collect::<Vec<_>>();
        let t = std::time::Instant::now();
        loop {
            let all = others();
            assert!(all.len() < 2, "a copy of this process may wait forever for a lock: {} other threads", all.len());
            let state = |t: &std::fs::DirEntry| std::fs::read_to_string(t.path().join("stat"));
            let asleep = |t: &std::fs::DirEntry| state(t).is_ok_and(|s| s.rsplit(") ").next().unwrap().starts_with('S'));
            if all.iter().all(asleep) {
                return;
            }
            assert!(t.elapsed().as_secs() < 60, "the harness does not come to rest");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    const PANICKED: i32 = 99;
    /// Runs `f` in a forked child; returns the signal that ended it, or its exit code negated.
    fn child(f: impl FnOnce() -> i32) -> i32 {
        nobody_else_works();
        // SAFETY: there is no thread at work whose locks the child could need.
        unsafe {
            let pid = libc::fork();
            if pid == 0 {
                // One that hangs ends with SIGALRM; one that panics must not go on as a second test program that ends well.
                libc::alarm(300);
                libc::_exit(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(PANICKED));
            }
            let mut st = 0;
            libc::waitpid(pid, &mut st, 0);
            if libc::WIFSIGNALED(st) {
                libc::WTERMSIG(st)
            } else {
                -libc::WEXITSTATUS(st)
            }
        }
    }
    /// The front listens to anybody, and the starter to the front. Each gets by with less than a server: the front writes nothing and reaches
    /// nobody, and the starter runs our program and no other, least of all one that lies among the operator's rules.
    #[test]
    fn the_front_and_the_starter_may_do_only_their_work() {
        if !alone_here("the_front_and_the_starter_may_do_only_their_work") {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let all = std::env::temp_dir().join(format!("snowglob-front-rights-{}", std::process::id()));
        let (root, net) = (all.join("data"), all.join("rules"));
        let tenant = tenant_dir(&root, "acme");
        for d in [&tenant, &net, &root.join("network/acme")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let (keys, log) = (tenant.join("keys.json"), root.join("network/acme/log"));
        let tool = net.join("tool");
        std::fs::write(&keys, "{}").unwrap();
        std::fs::write(&log, "names that a guest asked for").unwrap();
        std::fs::copy("/bin/false", &tool).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let to = listener.local_addr().unwrap();
        let locked = snowglob_net::walls::version();
        let mut wrong = vec![];
        // What is asked, from which version of Landlock on it is forbidden, what does it, and what is right for the front and for the starter.
        type Try<'a> = &'a dyn Fn() -> bool;
        use std::path::Path;
        let read = |p: &Path| std::fs::read(p).is_ok();
        let run = |p: &Path| {
            let c = std::ffi::CString::new(p.to_str().unwrap()).unwrap();
            // SAFETY: valid strings. It only comes back if it could not start; both of the programs below end with an error.
            unsafe {
                libc::execve(c.as_ptr(), [c.as_ptr(), c"--nonsense".as_ptr(), std::ptr::null()].as_ptr(), [std::ptr::null()].as_ptr())
            };
            false
        };
        let front: [(&str, i32, Try, bool); 7] = [
            ("reads the keys", 1, &|| read(&keys), true),
            ("lists the tenants", 1, &|| std::fs::read_dir(root.join("tenants")).is_ok(), true),
            ("writes a key file", 1, &|| std::fs::File::options().append(true).open(&keys).is_ok(), false),
            ("makes a file", 1, &|| std::fs::write(tenant.join("new"), "").is_ok(), false),
            ("deletes a file", 1, &|| std::fs::remove_file(&keys).is_ok(), false),
            ("reads a broker's log", 1, &|| read(&log), false),
            ("connects to a service", 4, &|| std::net::TcpStream::connect(to).is_ok(), false),
        ];
        for (what, from, f, right) in front {
            let got = child(|| {
                confine_front(&root, true).unwrap();
                f() as i32
            });
            if got != -(right as i32) && locked >= from {
                wrong.push(format!("the front {what}: {got}"));
            }
        }
        let starter: [(&str, i32, Try, bool); 4] = [
            ("reads the rules", 1, &|| read(&net.join("tool")), true),
            ("runs a file among the rules", 1, &|| run(&tool), false),
            ("runs a program of the system", 1, &|| run(Path::new("/bin/false")), false),
            ("runs this program", 1, &|| run(&std::env::current_exe().unwrap()), true),
        ];
        for (what, from, f, right) in starter {
            let got = child(|| {
                confine_starter(&root, Some(&net), true).unwrap();
                f() as i32
            });
            if (got != 0) != right && locked >= from {
                wrong.push(format!("the starter {what}: {got}"));
            }
        }
        std::fs::remove_dir_all(&all).unwrap();
        if locked == 0 {
            crate::not_run::not_run("this kernel has no Landlock");
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
