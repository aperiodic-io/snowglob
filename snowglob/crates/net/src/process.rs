//! The broker as a program: `broker [--allow-no-landlock] [--user UID[:GID]] [--closed PORT] OPERATOR.json STATE-DIR` with the link to the worker as
//! standard input. Whoever starts guests starts one for each tenant, before it confines itself, and waits
//! for [`ToWorker::Hello`](crate::proto::ToWorker). The state directory gets the audit log, the counters and
//! the certificate authority.
use std::fs::{File, TryLockError};
use std::io;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::audit::{verify_files, Audit};
use crate::broker::{Broker, System};
use crate::ca::Ca;
use crate::ledger::Ledger;
use crate::{sandbox, Operator};

const USAGE: &str =
    "usage: broker [--allow-no-landlock] [--user UID[:GID]] [--closed PORT] OPERATOR.json STATE-DIR   (standard input: a Unix socket to the worker)
       broker verify AUDIT.jsonl";
/// The operator accepts that there is no Landlock. The first argument, if it is there.
pub const LAX: &str = "--allow-no-landlock";
pub const AUDIT: &str = "audit.jsonl";
/// How long the last broker of this directory may take to end.
const TAKE_OVER: Duration = Duration::from_secs(5);

/// Start a broker. `program` holds the program and the arguments that lead to [`main`]; they are followed
/// by the broker's own. `closed` is the port where whoever serves the guests listens. Returns our end of the link: when it closes, the broker ends.
pub fn start(
    program: &[&str],
    user: Option<(u32, u32)>,
    closed: Option<u16>,
    operator: &Path,
    state: &Path,
) -> io::Result<(UnixStream, Child)> {
    let (ours, theirs) = UnixStream::pair()?;
    let mut c = Command::new(program[0]);
    c.args(&program[1..]);
    if let Some((u, g)) = user {
        c.arg("--user").arg(format!("{u}:{g}"));
    }
    if let Some(p) = closed {
        c.arg("--closed").arg(p.to_string());
    }
    // The environment may hold keys of the server; the broker needs only where certificates are.
    c.env_clear().envs(["SSL_CERT_FILE", "SSL_CERT_DIR"].iter().filter_map(|k| Some((*k, std::env::var_os(k)?))));
    let child = c.arg(operator).arg(state).stdin(OwnedFd::from(theirs)).stdout(io::stderr()).spawn()?;
    Ok((ours, child))
}

/// Run with these arguments (without the program's name). Returns the exit status.
pub fn main(args: &[String]) -> i32 {
    let lax = args.first().is_some_and(|a| a == LAX);
    let r = match &args[lax as usize..] {
        [v, p] if v == "verify" => verify_files(Path::new(p))
            .map(|(n, first)| println!("{n} lines, first is number {first}, chain intact"))
            .map_err(|e| e.to_string()),
        _ => options(&args[lax as usize..]).and_then(|(user, closed, op, state)| run(user, closed, Path::new(op), Path::new(state), lax)),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("broker: {e}");
            1
        }
    }
}
type Wanted<'a> = (Option<(u32, u32)>, Option<u16>, &'a str, &'a str);
fn options(mut args: &[String]) -> Result<Wanted<'_>, String> {
    let (mut who, mut closed) = (None, None);
    loop {
        match args {
            [o, v, rest @ ..] if o == "--user" => (who, args) = (Some(user(v)?), rest),
            [o, v, rest @ ..] if o == "--closed" => (closed, args) = (Some(v.parse().map_err(|_| USAGE)?), rest),
            [op, state] if !op.starts_with('-') => return Ok((who, closed, op, state)),
            _ => return Err(USAGE.into()),
        }
    }
}
fn user(s: &str) -> Result<(u32, u32), String> {
    let (u, g) = s.split_once(':').unwrap_or((s, s));
    match (u.parse(), g.parse()) {
        (Ok(u @ 1..), Ok(g @ 1..)) => Ok((u, g)),
        _ => Err(format!("--user {s}: two numbers above 0, UID:GID")),
    }
}

fn run(user: Option<(u32, u32)>, closed: Option<u16>, op: &Path, state: &Path, lax: bool) -> Result<(), String> {
    let at = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
    // SAFETY: a plain query.
    let root = unsafe { libc::geteuid() } == 0;
    if root && user.is_none() {
        return Err("will not run as root; give it a user of its own with --user".into());
    }
    // What only the first user may read comes first: the operator's file and the secrets.
    let file = op;
    let op = Operator::load(file)?;
    closed.map_or(Ok(()), |p| op.not_on(p)).map_err(|e| format!("{}: {e}", file.display()))?;
    let dir = prepare(state, user.filter(|_| root)).map_err(|e| at(state, e))?;
    // From here on by a relative path: the new user may not be able to pass the directories above.
    std::env::set_current_dir(&dir).map_err(|e| at(&dir, e))?;
    let state = Path::new(".");
    // SAFETY: plain queries.
    let now = unsafe { (libc::geteuid(), libc::getegid()) };
    if let (Some((u, g)), true) = (user, becomes(user, root, now)?) {
        sandbox::become_user(u, g).map_err(|e| format!("cannot become user {u}: {e}"))?;
    }
    raise_descriptor_limit();
    let _own = own(state, TAKE_OVER).map_err(|e| at(&dir, e))?;
    let ca = Ca::load_or_create(state).map_err(|e| at(&dir, e))?;
    let roots = Broker::system_roots();
    match sandbox::enter(state) {
        Ok(true) => {}
        Ok(false) if lax => eprintln!("broker: this kernel has no Landlock; files are protected by their permissions only"),
        Ok(false) => {
            return Err(format!(
                "this kernel has no Landlock, so a bug could expose every file that this user may read; pass {LAX} to accept that"
            ))
        }
        Err(e) => return Err(format!("cannot confine itself: {e}")),
    }
    let audit = Audit::keeping(&state.join(AUDIT), op.audit).map_err(|e| at(&dir.join(AUDIT), e))?;
    let ledger = Ledger::open(&state.join("usage.json")).map_err(|e| at(&dir.join("usage.json"), e))?;
    let broker = Broker::new(op, Arc::new(System), audit, Some(ca), roots)?.counting(ledger);
    // SAFETY: standard input is open and nothing else uses it: started without one, Rust's runtime opens /dev/null there before
    // main (it does so for 0, 1 and 2), so no file of ours can be taken for the link; it ends as at the end of one.
    let link = UnixStream::from(unsafe { OwnedFd::from_raw_fd(0) });
    broker.run(link).map_err(|e| format!("link to the worker: {e}"))
}

/// Whether to become `user`, for one who is `now` (user and group): root does; anybody else must be that user already.
fn becomes(user: Option<(u32, u32)>, root: bool, now: (u32, u32)) -> Result<bool, String> {
    match user {
        None => Ok(false),
        Some(_) if root => Ok(true),
        Some((u, g)) if now == (u, g) => Ok(false),
        Some((u, g)) if now.0 == u => Err(format!("it runs as user {u} with group {}, not {g}", now.1)),
        Some((u, _)) => Err(format!("only root can start it as user {u}")),
    }
}

/// Make the state directory, and give it and its files to the broker's user.
fn prepare(state: &Path, user: Option<(u32, u32)>) -> io::Result<PathBuf> {
    use std::os::unix::fs::{lchown, DirBuilderExt};
    match std::fs::DirBuilder::new().mode(0o700).create(state) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let state = state.canonicalize()?;
    if let Some((u, g)) = user {
        for e in std::fs::read_dir(&state)? {
            let e = e?;
            if e.file_type()?.is_file() {
                lchown(e.path(), Some(u), Some(g))?;
            }
        }
        lchown(&state, Some(u), Some(g))?;
    }
    Ok(state)
}
/// The broker before us may still write its counters, which we go on from. Ours until the file is closed.
fn own(state: &Path, wait: Duration) -> io::Result<File> {
    let f = File::options().create(true).truncate(false).write(true).open(state.join("lock"))?;
    let end = Instant::now() + wait;
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) if Instant::now() >= end => return Err(io::Error::other("another broker uses this directory")),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}
fn raise_descriptor_limit() {
    let mut l = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `l` is valid for both calls. If it fails, fewer connections fit; that is not an error.
    unsafe {
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut l) == 0 {
            l.rlim_cur = l.rlim_max.min(65536).max(l.rlim_cur);
            libc::setrlimit(libc::RLIMIT_NOFILE, &l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--user U:G` is a promise about both: one that isn't root and is the user but not of the group is refused, not run as another.
    #[test]
    fn a_broker_is_both_the_user_and_the_group_it_is_given() {
        assert_eq!(becomes(None, false, (5, 5)), Ok(false));
        assert_eq!(becomes(Some((7, 8)), true, (0, 0)), Ok(true));
        assert_eq!(becomes(Some((7, 8)), false, (7, 8)), Ok(false));
        assert!(becomes(Some((7, 8)), false, (6, 8)).is_err());
        assert!(becomes(Some((7, 8)), false, (7, 9)).is_err(), "run with group 9 for 8");
    }
    /// With two at a time, one would overwrite what the other counted, and a crash would give a session its budget again.
    #[test]
    fn a_directory_has_one_broker() {
        let d = std::env::temp_dir().join(format!("snowglob-own-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let first = own(&d, Duration::ZERO).unwrap();
        assert!(own(&d, Duration::from_millis(20)).is_err());
        std::thread::scope(|s| {
            let next = s.spawn(|| own(&d, Duration::from_secs(10)));
            std::thread::sleep(Duration::from_millis(30));
            drop(first);
            next.join().unwrap().unwrap();
        });
        std::fs::remove_dir_all(&d).unwrap();
    }
}
