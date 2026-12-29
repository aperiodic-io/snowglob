//! Review of pull request 101: a server started as root (supported: `serve::may_write` says what
//! root keeps) forks the starter of image helpers before `serve::confine`, and `Role::Starter`
//! skips `no_capabilities`. The helper it starts runs `confine_helper`, which drops none either.
//! So the process that parses a stranger's archive keeps every capability of root, and Landlock
//! does not cover what they allow: the host's name, clock, network setup, modules, reboot.
//! The test confines itself as a helper does and must find no capability left.
//! Changed in the repair: the helper's filter ends it at `sethostname`, which counts as refused; the capabilities are said first.
fn cap_eff() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix("CapEff:")).map_or(0, |v| u64::from_str_radix(v.trim(), 16).unwrap_or(0))
}

fn as_helper(drop_root: bool) -> (u64, i32) {
    let mut fds = [0i32; 2];
    // SAFETY: valid array.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    // SAFETY: the child only writes to the pipe and ends with _exit.
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        if drop_root {
            unsafe { libc::setuid(65534) };
        }
        let dir = std::env::temp_dir().join(format!("snowglob-review4-root-{}", unsafe { libc::getpid() }));
        std::fs::create_dir_all(&dir).unwrap();
        let ok = matches!(
            snowglob_base_server::sandbox::pull::confine_helper(
                &dir,
                None,
                None,
                &snowglob_base_server::sandbox::pull::Limits { cpu_seconds: 60 }
            ),
            Ok(true)
        );
        let caps = if ok { cap_eff() } else { u64::MAX };
        // Said before the call below, which the helper's filter answers by ending it (repair of A and B1).
        unsafe { libc::write(fds[1], caps.to_le_bytes().as_ptr().cast(), 8) };
        // The host's name set to what it is: harmless, and allowed only with CAP_SYS_ADMIN.
        let mut name = [0u8; 65];
        unsafe { libc::gethostname(name.as_mut_ptr().cast(), 64) };
        let n = name.iter().position(|&b| b == 0).unwrap_or(0);
        let r = unsafe { libc::sethostname(name.as_ptr().cast(), n) };
        unsafe { libc::write(fds[1], r.to_le_bytes().as_ptr().cast(), 4) };
        unsafe { libc::_exit(0) };
    }
    unsafe { libc::close(fds[1]) };
    let mut b = [0u8; 12];
    assert_eq!(unsafe { libc::read(fds[0], b.as_mut_ptr().cast(), 8) }, 8);
    let said = unsafe { libc::read(fds[0], b[8..].as_mut_ptr().cast(), 4) };
    let mut st = 0;
    unsafe { libc::waitpid(pid, &mut st, 0) };
    // A helper that its filter ended at the call did not set the name either: -1, as a refusal.
    let set = match said {
        4 => i32::from_le_bytes(b[8..].try_into().unwrap()),
        _ if libc::WIFSIGNALED(st) && libc::WTERMSIG(st) == libc::SIGSYS => -1,
        _ => panic!("the helper ended otherwise: {st:#x}"),
    };
    (u64::from_le_bytes(b[..8].try_into().unwrap()), set)
}

#[test]
#[ignore = "needs root: run with --include-ignored as root"]
fn a_helper_of_a_root_server_keeps_no_capability() {
    assert_eq!(unsafe { libc::geteuid() }, 0, "needs root");
    // The control: as another user the same check finds nothing, so it can tell.
    let (c, r) = as_helper(true);
    assert!(c == 0 && r != 0, "control: caps {c:x}, sethostname {r}");
    let (caps, set) = as_helper(false);
    assert!(
        caps == 0 && set != 0,
        "the confined helper of a root server keeps capabilities {caps:#x}, and sethostname succeeds ({set} == 0)"
    );
}
