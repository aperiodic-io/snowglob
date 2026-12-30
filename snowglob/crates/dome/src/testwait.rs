//! For tests that start processes: waits with a deadline, so a child that never comes fails with a message naming
//! what was waited for, instead of hanging the whole run. And a file lock for tests that need a quiet machine:
//! they take it before they fork, so no two of them run at once and a copy made by `fork` never waits for a lock
//! that another test's thread holds.
#![allow(dead_code)]

use std::io::Read;
use std::io::Write;
use std::time::{Duration, Instant};

/// How long a test waits for a child or a subprocess before it says what it waited for and fails. Long enough
/// that a slow host does not trip it, short enough that a hang is found in minutes, not hours.
pub const DEADLINE: Duration = Duration::from_secs(120);

/// Waits for the child `pid` to end, at most `deadline`. Panics with what it waited for when the deadline passes.
/// Returns the status word, as `waitpid` gives it.
///
/// SAFETY: `pid` must be a child of this process that has not been waited for.
pub unsafe fn wait_pid(pid: libc::pid_t, what: &str, deadline: Duration) -> libc::c_int {
    let start = Instant::now();
    let mut st: libc::c_int = 0;
    loop {
        // SAFETY: as above; `st` is a valid pointer.
        let r = unsafe { libc::waitpid(pid, &mut st, libc::WNOHANG) };
        if r == pid {
            return st;
        }
        if r < 0 {
            panic!("waiting for {what} (pid {pid}): waitpid: {}", std::io::Error::last_os_error());
        }
        if start.elapsed() >= deadline {
            // The child may be stuck on a lock a thread held at fork, or on a call nobody answers. Say which child,
            // and what of it is still there, so the next look starts somewhere.
            let stack = std::fs::read_to_string(format!("/proc/{pid}/stack")).unwrap_or_default();
            let wchan = std::fs::read_to_string(format!("/proc/{pid}/wchan")).unwrap_or_default();
            let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
            let state = status.lines().find(|l| l.starts_with("State:")).unwrap_or("?");
            panic!(
                "waiting for {what} (pid {pid}) past {deadline:?}: {state}; wchan: {}; stack:\n{stack}",
                wchan.trim()
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Runs `cmd` to an end, at most `deadline`, capturing its output. Panics with what it waited for when the
/// deadline passes. Returns the output, as `Command::output` gives it.
///
/// The child is given its own process group and ended whole at the deadline, so a grandchild that holds the
/// pipes open cannot keep the wait going past it. The pipes are drained on threads of their own while the child
/// runs, so a full pipe never blocks the child, and at the deadline every reader is left behind rather than
/// waited for.
pub fn run_with_deadline(cmd: &mut std::process::Command, what: &str, deadline: Duration) -> std::process::Output {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("starting {what}: {e}"));
    // Drain the pipes on threads of their own: a child that fills a pipe blocks on write until somebody reads,
    // and the read here would not start until after the wait below.
    let mut out_pipe = child.stdout.take().unwrap();
    let mut err_pipe = child.stderr.take().unwrap();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= deadline {
                    // End the whole group: a child of the child may hold the pipes, and the readers above would
                    // wait for it. They are left behind; their ends of the pipes close when the group dies.
                    // SAFETY: the group is the child's own, started above.
                    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                    let _ = child.wait();
                    panic!("waiting for {what} (pid {}) past {deadline:?}", child.id());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("waiting for {what}: {e}"),
        }
    };
    // The child has ended. Its own ends of the pipes are closed, so the readers finish at the latest when every
    // process of the group is gone. A grandchild outside the group (it left it) could still hold a pipe; give the
    // readers a moment and take what they have, rather than wait forever.
    let out = join_with_deadline(out_thread, what, Duration::from_secs(5));
    let err = join_with_deadline(err_thread, what, Duration::from_secs(5));
    std::process::Output { status, stdout: out, stderr: err }
}

/// Waits for a reader thread to finish, at most `deadline`. Returns what it read; on the deadline, the thread is
/// left behind and an empty output is returned rather than a hang.
fn join_with_deadline(thread: std::thread::JoinHandle<Vec<u8>>, what: &str, deadline: Duration) -> Vec<u8> {
    let start = Instant::now();
    while !thread.is_finished() {
        if start.elapsed() >= deadline {
            eprintln!("waiting for the output of {what} past {deadline:?}; going on without the rest");
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    thread.join().unwrap_or_default()
}

/// Reads exactly `buf.len()` bytes from `fd`, at most `deadline`. Panics with what it waited for when the
/// deadline passes. The descriptor is put in non-blocking mode for the read and left as it was found.
///
/// SAFETY: `fd` must be a valid descriptor open for reading.
pub unsafe fn read_with_deadline(fd: libc::c_int, buf: &mut [u8], what: &str, deadline: Duration) {
    // SAFETY: a plain fcntl on a valid descriptor.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 {
        panic!("reading {what}: fcntl(F_GETFL): {}", std::io::Error::last_os_error());
    }
    // SAFETY: a plain fcntl on a valid descriptor.
    if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        panic!("reading {what}: fcntl(F_SETFL): {}", std::io::Error::last_os_error());
    }
    let start = Instant::now();
    let mut read = 0usize;
    while read < buf.len() {
        // SAFETY: the buffer is valid for the remaining length.
        let n = unsafe { libc::read(fd, buf[read..].as_mut_ptr().cast(), buf.len() - read) };
        if n > 0 {
            read += n as usize;
            continue;
        }
        if n == 0 {
            panic!("reading {what}: end of file after {read} of {} bytes", buf.len());
        }
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EAGAIN) {
            if start.elapsed() >= deadline {
                // SAFETY: a plain fcntl on a valid descriptor.
                unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };
                panic!("reading {what} past {deadline:?}: {read} of {} bytes read", buf.len());
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        // SAFETY: a plain fcntl on a valid descriptor.
        unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };
        panic!("reading {what}: {err}");
    }
    // SAFETY: a plain fcntl on a valid descriptor.
    unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };
}

/// A file lock that serializes the tests that take it: one at a time in this process and in every other process
/// on this host that takes the same lock. A test that forks and must not catch another thread holding a lock
/// takes this first, and says in its name why.
///
/// The lock file is in the temp directory, named for what it serializes. It is left there: taking it again is
/// what the next test does.
pub struct Serial(std::fs::File);

impl Serial {
    /// Takes the lock named `what`, waiting at most `deadline`. Panics with what it waited for when the deadline
    /// passes: another test that took it did not let go, and the message names both.
    pub fn take(what: &str, deadline: Duration) -> Serial {
        use std::os::fd::AsRawFd;
        let path = std::env::temp_dir().join(format!("snowglob-dome-test-{what}.lock"));
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap_or_else(|e| panic!("taking the lock for {what} at {}: {e}", path.display()));
        let start = Instant::now();
        loop {
            // SAFETY: a plain flock on a file this process opened.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                let _ = file.set_len(0);
                let _ = writeln!(file, "pid {}", std::process::id());
                return Serial(file);
            }
            if start.elapsed() >= deadline {
                let holder = std::fs::read_to_string(&path).unwrap_or_default();
                panic!("waiting for the lock for {what} past {deadline:?}; holder: {}", holder.trim());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
