//! What review4_outlives.rs and its control share.
use snowglob_base_server::sandbox::pull;
use std::time::Duration;

/// What is left of a helper that tried to start a process and was ended: whether that process is
/// alive, how many files appeared after the end, and whether it reached 127.0.0.1.
pub fn left_of_a_helper(what: &str) -> (bool, usize, usize, bool) {
    let dir = std::env::temp_dir().join(format!("snowglob-review4-outlive-{what}-{}", std::process::id()));
    let unpack = dir.join("unpack");
    std::fs::create_dir_all(&unpack).unwrap();
    // As the starter makes it: a root server's helper is another user, who may write here all the same.
    pull::share(&[&unpack]).unwrap();
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let mut fds = [0i32; 2];
    // SAFETY: a valid array of two.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    // SAFETY: the child does only what is written here and ends with _exit.
    let helper = unsafe { libc::fork() };
    if helper == 0 {
        // What the starter does between fork and exec.
        unsafe { libc::setpgid(0, 0) };
        let walls = pull::confine_helper(&unpack, None, None, &pull::Limits { cpu_seconds: 60 });
        if !matches!(walls, Ok(true)) {
            unsafe { libc::_exit(3) };
        }
        // What a hostile archive would make it do, after its walls.
        let g = unsafe { libc::fork() };
        if g == 0 {
            for i in 0..100 {
                std::thread::sleep(Duration::from_millis(50));
                let reached = std::net::TcpStream::connect(("127.0.0.1", port)).is_ok();
                let _ = std::fs::write(unpack.join(format!("left-{i}")), if reached { b"reached" as &[u8] } else { b"no" });
            }
            unsafe { libc::_exit(0) };
        }
        let b = g.to_le_bytes();
        unsafe { libc::write(fds[1], b.as_ptr().cast(), 4) };
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    unsafe { libc::close(fds[1]) };
    let mut b = [0u8; 4];
    // SAFETY: four bytes into four.
    let n = unsafe { libc::read(fds[0], b.as_mut_ptr().cast(), 4) };
    let grandchild = (n == 4).then(|| i32::from_le_bytes(b));
    std::thread::sleep(Duration::from_millis(200));
    // The starter's STOP.
    let st = pull::end(helper);
    if grandchild.is_none() {
        assert!(libc::WIFSIGNALED(st) && libc::WTERMSIG(st) == libc::SIGSYS, "the helper ended otherwise, before its fork: {st:#x}");
    }
    let after = std::fs::read_dir(&unpack).unwrap().count();
    std::thread::sleep(Duration::from_millis(800));
    let later = std::fs::read_dir(&unpack).unwrap().count();
    let alive = grandchild.is_some_and(|g| unsafe { libc::kill(g, 0) } == 0);
    let reached = std::fs::read(unpack.join("left-0")).map(|v| v == b"reached").unwrap_or(false);
    if let Some(g) = grandchild {
        unsafe { libc::kill(g, libc::SIGKILL) };
        unsafe { libc::waitpid(g, std::ptr::null_mut(), libc::WNOHANG) };
    }
    let _ = std::fs::remove_dir_all(&dir);
    (alive, after, later, reached)
}
