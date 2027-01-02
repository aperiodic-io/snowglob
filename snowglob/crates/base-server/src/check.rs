//! What this host offers us, found out by trying it: `snowglob check`, and before a server starts.
//!
//! Each question is asked in a child process of its own, since most answers cannot be taken back (a filter, file rules)
//! and some end the process. A version number proves nothing: distributions add features to old kernels, and
//! containers take them away from new ones.
use std::fmt;
use std::io;

use libc::*;

pub mod settings;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Is {
    Works,
    Slower,
    Limited,
    /// A wall between guests and the host is missing. Only the operator can accept that.
    Open,
    Impossible,
    /// It can't be tried without something that another line calls impossible: that one says what to do.
    Untried,
    /// A setting of the host that leaves more open than snowglob needs (`settings`). Never a reason not to start.
    Advice,
}
pub struct Finding {
    pub is: Is,
    pub what: &'static str,
    /// Why, and what to do about it. Empty if there is nothing to say.
    pub why: String,
}
impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let is = match self.is {
            Is::Works => "works",
            Is::Slower => "slower",
            Is::Limited => "limited",
            Is::Open => "NO WALL",
            Is::Impossible => "IMPOSSIBLE",
            Is::Untried => "not tried",
            Is::Advice => "advice",
        };
        write!(f, "{is:<11} {}{}{}", self.what, if self.why.is_empty() { "" } else { ": " }, self.why)
    }
}
fn finding(is: Is, what: &'static str, why: impl Into<String>) -> Finding {
    Finding { is, what, why: why.into() }
}
fn errno() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}
/// Runs `f` in a child and returns its answer, or the signal that ended it as a negative number. `NO_CHILD`: there was none.
/// No other thread may run, since the child gets a copy of locks that others hold.
const NO_CHILD: i32 = 5000;
fn ask_inner(f: impl FnOnce() -> Result<i32, i32>) -> Result<i32, i32> {
    // SAFETY: a copy of a process with one thread may do what the original may. 20 s are plenty even on an emulated host.
    unsafe {
        let mut p = [0; 2];
        if pipe2(p.as_mut_ptr(), O_CLOEXEC) != 0 {
            return Err(NO_CHILD);
        }
        let pid = fork();
        if pid == 0 {
            alarm(20);
            // A panic, too, must end here and not in a copy of our caller.
            let v = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Err(-SIGABRT));
            let (value, error) = match v {
                Ok(v) => (v, 0),
                Err(e) => (0, e),
            };
            let answer = [value, error];
            write(p[1], answer.as_ptr().cast(), 8);
            _exit(0);
        }
        close(p[1]);
        let (mut answer, mut st) = ([0i32; 2], 0);
        let n = if pid > 0 { read(p[0], answer.as_mut_ptr().cast(), 8) } else { -1 };
        close(p[0]);
        if pid < 0 {
            return Err(NO_CHILD);
        }
        waitpid(pid, &mut st, 0);
        if n != 8 {
            return Err(-WTERMSIG(st).max(1));
        }
        if answer[1] != 0 {
            Err(answer[1])
        } else {
            Ok(answer[0])
        }
    }
}
fn ask(f: impl FnOnce() -> i32) -> i32 {
    match ask_inner(|| Ok(f())) {
        Ok(v) => v,
        Err(e) => e,
    }
}
fn ask_io(f: impl FnOnce() -> io::Result<i32>) -> io::Result<i32> {
    match ask_inner(|| f().map_err(|e| e.raw_os_error().unwrap_or(1))) {
        Ok(v) => Ok(v),
        Err(NO_CHILD) => Err(io::Error::other(NONE_LEFT)),
        Err(e) if e < 0 => Err(io::Error::other(format!("trying it ended with signal {}", -e))),
        Err(e) => Err(io::Error::from_raw_os_error(e)),
    }
}
const NONE_LEFT: &str =
    "no process could be started to try it. The limit of processes (ulimit -u, pids.max of the control group) or of open files is used up";
/// `ENOSYS` and the like in words that say who is to blame.
fn because(e: i32) -> String {
    let e = match e {
        NO_CHILD => return NONE_LEFT.into(),
        ENOSYS => return "this kernel does not have it, or a container's seccomp profile hides it".into(),
        EPERM | EACCES => return "it is forbidden here, by a container's seccomp profile or by a setting of the host".into(),
        e if e < 0 => return format!("trying it ended with signal {}", -e),
        e => io::Error::from_raw_os_error(e),
    };
    e.to_string()
}

/// What a missing scope means, for the check and for the start of a server.
pub const NO_SCOPE: &str =
    "one wall of two: the filter of system calls keeps a server that a guest has taken over from ending others of its \
     user, the servers of other tenants too. The second wall, Landlock's scope for signals, needs Linux 6.12";
/// Whether `only_our_own` keeps a signal from our caller, who is older than the child that tries. Only before other threads run.
pub fn signals_stay_at_home() -> io::Result<bool> {
    // SAFETY: plain calls; signal 0 only asks.
    ask_io(|| {
        let own = crate::sandbox::only_our_own()?;
        Ok((own && unsafe { kill(getppid(), 0) } != 0) as i32)
    })
    .map(|v| v == 1)
}
const SIGNALS: &str = "other processes of this user are out of reach of signals";
const LANDLOCK: &str = "files of this user stay out of reach of a server that a guest has taken over (Landlock)";
const CALLS: &str = "our own process gives up most system calls before a guest runs (seccomp)";
const CHILDREN: &str = "we can start processes";
/// Nothing else can be tried without it: every question is asked in a child.
fn no_children(v: &[Finding]) -> bool {
    v.iter().any(|f| f.what == CHILDREN)
}
fn untried(what: &'static str, needs: &str) -> Finding {
    finding(Is::Untried, what, format!("it needs {needs}, see the line that says IMPOSSIBLE"))
}
/// A filter may forbid it to somebody who has nothing to give up (drop_caps in stub.c, `no_capabilities` in sandbox.rs).
fn give_up_capabilities() -> i32 {
    let (h, mut has) = ([0x2008_0522u32, 0], [0u32; 6]);
    // SAFETY: both live across the calls and have the size of this version.
    unsafe {
        if syscall(SYS_capget, &h, &mut has) < 0 || has != [0; 6] && syscall(SYS_capset, &h, &[0u32; 6]) < 0 {
            return errno();
        }
    }
    0
}
/// The Landlock calls, with rules for what a server and the processes that it starts first have rules for: a host that refuses one
/// (`landlock_add_rule`) lets no server start (#274). Nothing but Landlock is asked here, so that no other failure is blamed on it.
/// 0: they hold. -1: they don't. Otherwise why there are none, as `landlock_finding` takes it.
fn landlock_tried() -> i32 {
    use crate::sandbox::{host_files, Role};
    use snowglob_dome::walls::{Lock, CHANGE, EXECUTE, READ};
    let no = |e: io::Error| e.raw_os_error().unwrap_or(EIO);
    match snowglob_net::walls::version() {
        Ok(0) => {
            // SAFETY: as in `walls::version`.
            unsafe { syscall(444, std::ptr::null::<u8>(), 0usize, 1u32) };
            return errno();
        }
        Ok(_) => {}
        Err(e) => return no(e),
    }
    let (run, ca) = (crate::front::ourselves(), std::env::var_os("SSL_CERT_FILE").map(std::path::PathBuf::from));
    let read = [Role::Helpers, Role::Server].into_iter().flat_map(host_files);
    let mut files: Vec<(&std::path::Path, u64)> = read.map(|p| (p, READ)).collect();
    files.extend(ca.as_deref().map(|p| (p, READ)));
    files.extend(run.iter().map(|p| (&**p, READ | EXECUTE)));
    // In the place of the data directory, which the check doesn't know: a directory that every host has. Nothing is written there.
    files.push((std::path::Path::new("/proc"), CHANGE));
    // Rules that the kernel refused are not rules that don't hold: the start stops there, with or without the flag.
    match (Lock { files: Some(&files), ..Lock::default() }).close().map_err(no) {
        // The version is there and a later call isn't: a filter hides it. That is no kernel without Landlock, which the flag would accept.
        Err(ENOSYS | EOPNOTSUPP) => EPERM,
        Err(e) => e,
        // SAFETY: a constant path.
        Ok(_) if unsafe { open(c"/".as_ptr(), O_RDONLY | O_DIRECTORY) } < 0 => 0,
        Ok(_) => -1,
    }
}
/// The walls around our own process. `--no-sandbox` leaves them out. `needs`: what was found out before.
fn walls(needs: &[Finding]) -> Vec<Finding> {
    let mut v = vec![];
    let none = no_children(needs);
    let r = if none { NO_CHILD } else { ask(landlock_tried) };
    let landlock = if none { untried(LANDLOCK, "a process to try it in") } else { landlock_finding(r) };
    // The filter goes up last, after the rules for files and without capabilities, and what stops before it is not the filter's failure.
    v.push(if none {
        untried(CALLS, "a process to try it in")
    } else if landlock.is == Is::Impossible {
        untried(CALLS, "Landlock")
    } else if ask(give_up_capabilities) != 0 {
        untried(CALLS, "capset")
    } else {
        let r = ask(|| {
            let Ok(_) = crate::sandbox::process(crate::sandbox::Role::Server, &[], &[]) else { return errno().max(1) };
            // SAFETY: ends this child, if the filter holds.
            unsafe { ptrace(PTRACE_TRACEME, 0, 0, 0) };
            0
        });
        match r {
            r if r == -SIGSYS => finding(Is::Works, CALLS, ""),
            0 => finding(Is::Impossible, CALLS, "the filter was accepted but does not hold"),
            e => finding(Is::Impossible, CALLS, because(e)),
        }
    });
    v.push(landlock);
    if r == 0 {
        match signals_stay_at_home() {
            Ok(true) => {}
            Ok(false) => v.push(finding(Is::Limited, SIGNALS, NO_SCOPE)),
            Err(e) => v.push(finding(Is::Impossible, SIGNALS, because(e.raw_os_error().unwrap_or(1)))),
        }
    }
    // SAFETY: a plain call.
    if unsafe { geteuid() } == 0 {
        v.push(finding(
            Is::Limited,
            "started as root",
            "it gives up all rights of root before a guest runs, so its data directory has to belong to root. Better give snowglob a user of \
             its own, as the systemd unit and the container image do; or put this before the command: setpriv --reuid UID --regid GID --clear-groups",
        ));
    }
    v
}
/// What `snowglob check` and a starting server say about the Landlock wall, from the answer trying it gave. Kept apart from
/// the trying so the words can be read in a test. A container that refuses the Landlock calls outright (EPERM) is told to
/// let those three calls through. `--allow-no-landlock` accepts only a kernel without Landlock (`ENOSYS`, `EOPNOTSUPP`): where
/// the calls are refused, or the rules are, a server does not start with it either, so the check says impossible.
fn landlock_finding(r: i32) -> Finding {
    let allow = "Pass --allow-no-landlock to run without this wall";
    match r {
        0 => finding(Is::Works, LANDLOCK, ""),
        EOPNOTSUPP => finding(
            Is::Open,
            LANDLOCK,
            format!("the kernel has it, but it is switched off: add landlock to the list in the boot parameter lsm=. {allow}"),
        ),
        -1 => finding(Is::Open, LANDLOCK, format!("the rules were accepted but do not hold. {allow}")),
        EPERM | EACCES => finding(
            Is::Impossible,
            LANDLOCK,
            "a container's seccomp profile is refusing the Landlock calls (landlock_create_ruleset, landlock_add_rule, \
             landlock_restrict_self: syscalls 444, 445, 446 on amd64). Let those three through: with Docker, run under \
             --security-opt seccomp=profile.json that names them; under Kubernetes, a securityContext.seccompProfile that \
             allows them. --allow-no-landlock is not the fix here: it would run every guest without this wall.",
        ),
        ENOSYS | NO_CHILD => finding(Is::Open, LANDLOCK, format!("{}; it needs Linux 5.13. {allow}", because(r))),
        // `--allow-no-landlock` accepts a kernel without Landlock, never rules that one with it refuses.
        e => finding(
            Is::Impossible,
            LANDLOCK,
            format!("the kernel has it, but refused the rules: {}. --allow-no-landlock does not cover that", because(e)),
        ),
    }
}

mod engine {
    use super::*;
    const STOPS: &str = "system calls of guests are caught and answered by us (seccomp notifications)";
    /// SECCOMP_IOCTL_NOTIF_SET_FLAGS, SECCOMP_USER_NOTIF_FD_SYNC_WAKE_UP.
    const SET_FLAGS: c_ulong = 0x4008_2104;

    /// A filter whose notifications come to us, as each lane of a confined process has one.
    fn listener() -> i32 {
        let mut p = [sock_filter { code: (BPF_RET | BPF_K) as u16, jt: 0, jf: 0, k: 0x7fff_0000 }];
        let prog = sock_fprog { len: 1, filter: p.as_mut_ptr() };
        // SAFETY: the program outlives the call.
        unsafe {
            prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
            syscall(SYS_seccomp, 1, 8, &prog) as i32
        }
    }
    /// A child that does nothing, by a descriptor, as the parent of the confined processes makes them.
    fn child_with_handle() -> i32 {
        let mut fd = -1;
        // SAFETY: the child ends at once.
        unsafe {
            match syscall(SYS_clone, SIGCHLD | CLONE_PIDFD, 0, &mut fd, 0, 0) {
                0 => _exit(0),
                p if p < 0 => -1,
                _ => fd,
            }
        }
    }
    fn calls() -> Vec<(&'static str, &'static str, i32)> {
        let r = |r: c_long| if r < 0 { errno() } else { 0 };
        // SAFETY: plain calls on descriptors and memory of this child.
        unsafe {
            vec![
                ("clone(CLONE_PIDFD)", "5.2", ask(|| if child_with_handle() < 0 { errno() } else { 0 })),
                // The parent of the confined processes ends one that did not start.
                (
                    "pidfd_send_signal",
                    "5.1",
                    ask(|| match child_with_handle() {
                        fd if fd < 0 => 0,
                        fd => r(syscall(SYS_pidfd_send_signal, fd, SIGKILL, 0, 0)),
                    }),
                ),
                ("close_range", "5.9", ask(|| r(syscall(SYS_close_range, 1000, u32::MAX, 0)))),
                ("memfd_create", "3.17", ask(|| snowglob_flurry::host::memory_file().err().unwrap_or(0))),
                ("capset", "2.2", ask(give_up_capabilities)),
                (
                    "madvise(MADV_REMOVE)",
                    "3.5",
                    ask(|| {
                        let Ok(fd) = snowglob_flurry::host::memory_file() else { return 0 };
                        ftruncate(fd, 4096);
                        let p = mmap(std::ptr::null_mut(), 4096, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
                        r(madvise(p, 4096, MADV_REMOVE) as c_long)
                    }),
                ),
            ]
        }
    }
    /// What the native engine cannot do without, and what it is slower without.
    pub fn needs() -> Vec<Finding> {
        let mut v = vec![];
        if ask(|| 0) == NO_CHILD {
            return vec![finding(Is::Impossible, CHILDREN, NONE_LEFT)];
        }
        // SAFETY: a plain call. HWCAP2_FSGSBASE.
        if unsafe { getauxval(26) } & 2 == 0 {
            v.push(finding(
                Is::Impossible,
                "threads of guests set their own base registers (fsgsbase)",
                "needs Linux 5.9 and a processor from 2012 or later",
            ));
        }
        // What it reserves and never fills, and the descriptors of its first few processes. With less it would end
        // in the middle of its start.
        let (space, files) = (limit(RLIMIT_AS as i32), limit(RLIMIT_NOFILE as i32));
        if space < 80 << 30 {
            v.push(finding(
                Is::Impossible,
                "address space",
                format!("it is limited to {} MiB (ulimit -v or LimitAS). The engine reserves 80 GiB, which takes no memory", space >> 20),
            ));
        }
        if files < 256 {
            v.push(finding(
                Is::Impossible,
                "open files",
                format!("the limit is {files}, and nothing works below 256; raise it with ulimit -n or LimitNOFILE"),
            ));
        }
        let r = ask(|| {
            let fd = listener();
            if fd < 0 {
                return errno();
            }
            // SAFETY: a call without pointers.
            if unsafe { ioctl(fd, SET_FLAGS as _, 1u64) } == 0 {
                0
            } else {
                -1000
            }
        });
        v.push(match r {
            0 => finding(Is::Works, STOPS, ""),
            -1000 => finding(Is::Slower, STOPS, "this kernel cannot wake the other side on the same processor, so each call that we answer costs more; Linux 6.6 can"),
            EBUSY => finding(Is::Impossible, STOPS, "another program already answers system calls of this process, a container manager for example, and Linux allows one only. Start snowglob outside of it, or without its interception of calls"),
            e => finding(Is::Impossible, STOPS, format!("{}; it needs Linux 5.0", because(e))),
        });
        let code = ask(|| {
            let Ok(fd) = snowglob_flurry::host::memory_file() else { return 0 };
            // SAFETY: new mappings of a file of this child.
            unsafe {
                ftruncate(fd, 4096);
                let map = |prot| mmap(std::ptr::null_mut(), 4096, prot, MAP_SHARED, fd, 0);
                if map(PROT_READ | PROT_EXEC) == MAP_FAILED {
                    return -errno();
                }
                let p = map(PROT_READ | PROT_WRITE);
                let all = PROT_READ | PROT_WRITE | PROT_EXEC;
                if map(all) == MAP_FAILED || mprotect(p, 4096, PROT_READ | PROT_EXEC) != 0 {
                    errno()
                } else {
                    0
                }
            }
        });
        match code {
            0 => {}
            e if e < 0 => v.push(finding(Is::Impossible, "guests run code from memory files", because(-e))),
            e => v.push(finding(
                Is::Limited,
                "guests that make code while they run, such as Node and Java",
                format!(
                    "{}, so they are ended. Common causes: MemoryDenyWriteExecute=yes in a systemd unit, SELinux without execmem",
                    because(e)
                ),
            )),
        }
        if ask(|| snowglob_flurry::host::rings() as i32) != 1 {
            v.push(finding(
                Is::Impossible,
                "a guest is interrupted when its time is up",
                "the host sends no signal for each write to a pipe (F_SETSIG); it needs Linux 5.14",
            ));
        }
        for (name, since, e) in calls() {
            if e != 0 {
                let off = name == "memfd_create" && std::fs::read_to_string("/proc/sys/vm/memfd_noexec").is_ok_and(|s| s.trim() == "2");
                let why = if off {
                    "vm.memfd_noexec is 2, which forbids memory files with code; set it to 1 or 0 with sysctl".into()
                } else {
                    format!("{name} fails: {}; it needs Linux {since}", because(e))
                };
                v.push(finding(Is::Impossible, "memory and processes of guests are under our control", why));
            }
        }
        v
    }
    const TRIAL: &str = "a confined process starts, stops at a system call and hands its registers to us";
    /// What can't be tried where `before` has something impossible: every one of those is a thing that the trial needs.
    pub fn untried_after(before: &[Finding]) -> Vec<Finding> {
        let mut v = vec![];
        if no_children(before) {
            v.push(untried(STOPS, "a process to try it in"));
        }
        v.push(untried(TRIAL, "what is missing here"));
        v
    }
    /// Start a confined process for real, and learn the size of its registers from it.
    pub fn trial() -> Vec<Finding> {
        let what = TRIAL;
        // The parent of the confined processes locks itself in, too, and stops where the calls for that are refused. With our own
        // walls the line on Landlock has said so; without them (--no-sandbox) this is the only one that can.
        let r = ask(|| {
            if matches!(snowglob_net::walls::version(), Ok(0)) {
                return 0;
            }
            // Everything and no rule, as `wall` in stub.c.
            let all = snowglob_dome::walls::Lock { files: Some(&[]), listen: true, connect: true, others: true };
            all.close().map_or_else(|e| e.raw_os_error().unwrap_or(EIO), |_| 0)
        });
        if r != 0 {
            let r = if [ENOSYS, EOPNOTSUPP].contains(&r) { EPERM } else { r };
            return vec![finding(Is::Impossible, what, format!("it locks itself in with Landlock: {}", landlock_finding(r).why))];
        }
        let n = ask(|| {
            // SAFETY: a plain call; what the child prints about its failure would only repeat us.
            unsafe { dup2(open(c"/dev/null".as_ptr(), O_WRONLY), 2) };
            // As in the server: it hears by a pipe that a process is gone. `snowglob check` itself ends when nobody reads its lines any more.
            // SAFETY: a plain call.
            unsafe { signal(SIGPIPE, SIG_IGN) };
            // In the order of the server, which has to end these processes when it has locked itself in.
            crate::vm::prepare().unwrap();
            let (n, asks) = (snowglob_flurry::host::fp_size() as i32, snowglob_flurry::host::asks() as i32);
            if crate::sandbox::process(crate::sandbox::Role::Server, &[], &[]).is_ok() && !snowglob_flurry::host::ends_ours() {
                return (1 << 22) | (1 << 20) | n;
            }
            // Beyond all errors and signals.
            (1 << 20) | n | (asks << 21)
        });
        if n < 1 << 20 {
            return vec![finding(
                Is::Impossible,
                what,
                "it does not. The lines above may say why; if they do not, please report this host",
            )];
        }
        let mut v = vec![finding(Is::Works, what, format!("{} bytes of registers beyond the general ones", n & 0xf_ffff))];
        if n >> 22 & 1 == 1 {
            v.push(finding(
                Is::Impossible,
                "we can end the processes of guests",
                "the host does not let us once our own process is locked in",
            ));
        }
        if n >> 21 & 1 == 1 {
            v.push(finding(Is::Slower, "we notice when a confined process dies", "this kernel does not say so where we wait, so each stop of a guest costs one more call; newer kernels do, from about Linux 6.11"));
        }
        v
    }
}

/// How far a limit can be raised by us, and the one for address space as it is.
#[cfg(feature = "native")]
fn limit(r: i32) -> u64 {
    let mut l = rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: fills a local structure.
    unsafe { getrlimit(r as _, &mut l) };
    if r == RLIMIT_AS as i32 {
        l.rlim_cur
    } else {
        l.rlim_max
    }
}
#[cfg(not(feature = "native"))]
fn limits() -> Vec<Finding> {
    vec![]
}
#[cfg(feature = "native")]
fn limits() -> Vec<Finding> {
    #[allow(unused_mut)]
    let mut v = vec![];
    let n = |r| {
        let mut l = rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: fills a local structure.
        unsafe { getrlimit(r, &mut l) };
        l.rlim_max
    };
    // As `snowglob_flurry::host::places` with one CPU: five descriptors for each confined process, and a quarter for the rest.
    let (files, room) = (n(RLIMIT_NOFILE), n(RLIMIT_NOFILE) / 20 * 3);
    let what = "room for many programs at once";
    let few = |n: u64, why: String| if n < 1000 { finding(Is::Limited, what, why) } else { finding(Is::Works, what, "") };
    // Below that nothing works, and `engine::needs` says so.
    v.push(if files < 256 {
        untried(what, "open files")
    } else {
        few(
            room,
            format!(
                "the limit of {files} open files allows about {room} guest processes at a time; raise it with ulimit -n or LimitNOFILE"
            ),
        )
    });
    // As `snowglob_flurry::host::places` with one CPU: each has a lane and a helper, and a quarter stays for the rest. The nearest
    // `pids.max` of our control group and those above it, of version 2 or 1; a container sees its own group at the top.
    match snowglob_flurry::host::task_limit() {
        Some((tasks, name)) if tasks / 8 * 3 < 1000 => v.push(few(
            tasks / 8 * 3,
            format!("this user or container may have {tasks} threads, so about {} guest processes at a time; raise {name}", tasks / 8 * 3),
        )),
        Some(_) => {}
        None => v.push(finding(
            Is::Limited,
            what,
            "the limit of threads (ulimit -u, pids.max of the control group) can't be read, so at most 1,024 guest processes rest at a time",
        )),
    }
    let clocks = std::fs::read_to_string("/sys/devices/system/clocksource/clocksource0/available_clocksource");
    if clocks.is_ok_and(|c| !c.split_whitespace().any(|c| c == "tsc")) {
        v.push(finding(Is::Limited, "clocks of guests", "they are computed from the processor's cycle counter, which this kernel does not trust; they may run too fast, too slowly or jump"));
    }
    v
}

/// Everything there is to say. Only before other threads run. `walls`: also those around our own process.
pub fn host(sandbox: bool) -> Vec<Finding> {
    let mut v = vec![];
    v.extend(engine::needs());
    let walls = if sandbox { walls(&v) } else { vec![] };
    let stopped = v.iter().chain(&walls).any(|f| f.is == Is::Impossible);
    v.extend(if stopped { engine::untried_after(&v) } else { engine::trial() });
    // A line above on Landlock, or on the signals that it keeps at home, has said what the one on its version would.
    let said = walls.iter().any(|f| f.is != Is::Works && [LANDLOCK, SIGNALS].contains(&f.what));
    v.extend(walls);
    v.extend(limits());
    v.extend(settings::advice(&settings::read()).into_iter().filter(|f| !(said && f.what == settings::LANDLOCK)));
    v
}
/// Before a server starts: says what is slower or limited, and refuses with the reason if it cannot work. The walls are
/// left to `serve::restrict`, which builds them for good and refuses if one is missing.
pub fn before_start() -> Result<(), String> {
    #[allow(unused_mut)]
    let mut v = limits();
    v.extend(engine::needs());
    let (bad, rest): (Vec<_>, Vec<_>) = v.into_iter().partition(|f| f.is == Is::Impossible);
    rest.iter().filter(|f| ![Is::Works, Is::Untried].contains(&f.is)).for_each(|f| eprintln!("snowglob: {f}"));
    if bad.is_empty() {
        return Ok(());
    }
    Err(format!(
        "this host cannot run it; `snowglob check` says more\n{}",
        bad.iter().map(|f| f.to_string()).collect::<Vec<_>>().join("\n")
    ))
}
/// `snowglob check`. Returns the exit code: 0 if a server would start with these flags.
pub fn command(sandbox: bool, lax: bool) -> i32 {
    // SAFETY: fills a local structure.
    let u = unsafe {
        let mut u: utsname = std::mem::zeroed();
        uname(&mut u);
        u
    };
    // SAFETY: the kernel ends these strings with a zero.
    let s = |c: &[c_char]| unsafe { std::ffi::CStr::from_ptr(c.as_ptr()) }.to_string_lossy().into_owned();
    println!("{} {}, {}", s(&u.sysname), s(&u.release), s(&u.machine));
    let v = host(sandbox);
    v.iter().for_each(|f| println!("{f}"));
    let any = |is| v.iter().any(|f| f.is == is);
    let (code, end) = if any(Is::Impossible) {
        (1, "snowglob cannot run here.")
    } else if any(Is::Open) && !lax {
        (1, "snowglob does not start here unless you accept the missing wall.")
    } else if any(Is::Open) || !sandbox {
        (0, "snowglob runs here, WITHOUT a wall that it has elsewhere. Do not run strangers' code.")
    } else {
        (0, "snowglob runs here.")
    };
    println!("{end}");
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    // A container whose seccomp profile refuses the Landlock calls answers EPERM. The operator must be told to let those
    // calls through, not to run every guest without the wall: the advice names the calls and steers away from the
    // override rather than recommending it ("Pass --allow-no-landlock ..."). Control: take the `EPERM | EACCES` arm out of
    // `landlock_finding` and EPERM falls to the catch-all, which names no call and does recommend "Pass
    // --allow-no-landlock", so the `contains("landlock_create_ruleset")` and `!recommends` asserts both fail.
    #[test]
    fn a_forbidden_landlock_is_told_to_allow_the_calls_not_to_drop_the_wall() {
        let recommends = |w: &str| w.contains("Pass --allow-no-landlock");
        let f = landlock_finding(EPERM);
        assert_eq!(f.is, Is::Impossible);
        assert!(f.why.contains("landlock_create_ruleset"), "names no forbidden call: {}", f.why);
        assert!(f.why.contains("seccomp"), "does not point at the seccomp profile: {}", f.why);
        assert!(f.why.contains("Docker") && f.why.contains("Kubernetes"), "no container guidance: {}", f.why);
        assert!(f.why.contains("not the fix"), "does not steer the operator away from the override: {}", f.why);
        assert!(!recommends(&f.why), "still recommends dropping the wall: {}", f.why);
        assert_eq!(landlock_finding(EACCES).why, f.why, "EACCES should read the same as EPERM");
        // The genuinely-missing cases still offer the override, and the working case says nothing.
        assert!(recommends(&landlock_finding(EOPNOTSUPP).why), "switched-off case lost the override");
        assert!(recommends(&landlock_finding(ENOSYS).why), "old-kernel case lost the override");
        assert!(landlock_finding(0).why.is_empty(), "the working wall should say nothing");
    }
    // `--allow-no-landlock` accepts a kernel without Landlock, not rules that one with it refuses: a server refuses to start
    // then, with the flag too, so the check may neither call that a missing wall nor offer the flag for it.
    #[test]
    fn refused_rules_are_not_a_missing_wall() {
        for e in [EINVAL, ENOMEM, E2BIG, EPERM, EACCES] {
            let f = landlock_finding(e);
            assert_eq!(f.is, Is::Impossible, "{e}: {}", f.why);
            assert!(!f.why.contains("Pass --allow-no-landlock"), "{e} offers the flag: {}", f.why);
        }
    }
}
