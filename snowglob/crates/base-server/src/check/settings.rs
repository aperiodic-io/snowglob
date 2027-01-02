//! Host settings that narrow what the server relies on: advice of `snowglob check`, never a reason for it to fail.
//!
//! The server needs none of these open. Each one narrows the kernel that every process of the host can reach, this server's
//! included, beyond the walls that the server builds around itself. What each needs and why: docs/OPERATING.md, "Host settings".
//!
//! Each answer comes from what the host says in /proc and /sys and, where we hold no capability, from trying it in a child: what
//! we may do there, every other user without capabilities may do too. With a capability (root) a trial would only say what we may,
//! so then the settings alone count. A setting that the kernel doesn't have is quiet, except Yama's and Landlock's.
//! The decision (`advice`) is a pure function of what was read (`Host`), so that it can be tested with any values.
use std::path::Path;

use libc::{c_long, EACCES, ENOSYS, EPERM};

use super::{ask, finding, Finding, Is};

/// What was read and tried. `None`: not there to read, or not tried.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Host {
    /// We hold a capability (CapEff), so no trial was made.
    pub privileged: bool,
    pub perf_event_paranoid: Option<i64>,
    /// Tried: perf accepted an event of our own process that counts in the kernel too.
    pub perf_kernel: Option<bool>,
    /// Tried: perf's uprobe type let us past its check of capabilities (without placing anything).
    pub uprobe_perf: Option<bool>,
    /// Mode and owner of uprobe_events in tracefs.
    pub uprobe_events: Option<(u32, u32)>,
    /// Landlock's version; 0 if it is missing or switched off.
    pub landlock: Option<i32>,
    pub max_user_namespaces: Option<i64>,
    pub unprivileged_userns_clone: Option<i64>,
    pub apparmor_restrict_unprivileged_userns: Option<i64>,
    /// Tried: a new user namespace and, in it, a new UTS namespace, which takes a capability there.
    pub userns: Option<bool>,
    pub unprivileged_bpf_disabled: Option<i64>,
    /// Tried: the kernel took a BPF program of two instructions.
    pub bpf: Option<bool>,
    pub kptr_restrict: Option<i64>,
    /// Read: the first address in /proc/kallsyms is not zero.
    pub kallsyms: Option<bool>,
    pub dmesg_restrict: Option<i64>,
    /// Tried: syslog told us the size of the kernel's log, which it tells whoever may read it.
    pub dmesg: Option<bool>,
    pub ptrace_scope: Option<i64>,
    pub unprivileged_userfaultfd: Option<i64>,
    /// Tried: userfaultfd without UFFD_USER_MODE_ONLY.
    pub userfaultfd: Option<bool>,
    /// Mode and owner of /dev/userfaultfd.
    pub dev_userfaultfd: Option<(u32, u32)>,
}

pub const PERF: &str = "host setting kernel.perf_event_paranoid";
pub const UPROBES: &str = "host setting: who may place uprobes";
pub const LANDLOCK: &str = "host setting: Landlock's version";
pub const USERNS: &str = "host setting: user namespaces for users without capabilities";
pub const BPF: &str = "host setting kernel.unprivileged_bpf_disabled";
pub const KPTR: &str = "host setting kernel.kptr_restrict";
pub const DMESG: &str = "host setting kernel.dmesg_restrict";
pub const PTRACE: &str = "host setting kernel.yama.ptrace_scope";
pub const USERFAULTFD: &str = "host setting vm.unprivileged_userfaultfd";
const MORE: &str = "docs/OPERATING.md, \"Host settings\", says more";

/// Writable by somebody other than root: an owner other than root, or the bit for the group or for others.
fn others_write((mode, owner): (u32, u32)) -> bool {
    owner != 0 || mode & 0o022 != 0
}
fn now(v: Option<i64>) -> String {
    v.map_or_else(String::new, |v| format!(" (it is {v})"))
}

/// What `snowglob check` says about the host's settings: one line for each setting that leaves more open than the server needs.
pub fn advice(h: &Host) -> Vec<Finding> {
    let mut v = vec![];
    let mut say = |what, why: String| v.push(finding(Is::Advice, what, format!("{why}. {MORE}")));
    if h.perf_kernel.unwrap_or(h.perf_event_paranoid.is_some_and(|p| p < 2)) {
        say(
            PERF,
            format!(
                "users without capabilities may watch the kernel with perf{}. snowglob doesn't use perf. Set it to 2; kernels that \
                 know 3 or more, as Debian's and Ubuntu's do, forbid perf to them altogether",
                now(h.perf_event_paranoid)
            ),
        );
    }
    let events = h.uprobe_events.filter(|m| others_write(*m));
    if h.uprobe_perf == Some(true) || events.is_some() {
        let who = match events {
            Some((mode, owner)) => format!("users other than root (uprobe_events in tracefs has mode {mode:o} and owner {owner})"),
            None => "users without capabilities (perf's uprobe type let us in)".into(),
        };
        say(
            UPROBES,
            format!(
                "{who} may place uprobes, which act in any process of the host, this server's too; on recent kernels their system \
                 calls pass every seccomp filter. snowglob doesn't use them. Keep uprobe_events writable by root alone and \
                 CAP_SYS_ADMIN to administrators"
            ),
        );
    }
    match h.landlock {
        Some(0) => say(
            LANDLOCK,
            "this kernel has no Landlock, or it is switched off, and snowglob needs it: it is the second wall around the server. \
             It needs Linux 5.13, with landlock in the boot parameter lsm=; version 6 or later is better"
                .into(),
        ),
        Some(n) if n < 6 => say(
            LANDLOCK,
            format!(
                "it is version {n}. snowglob uses what there is; from version 6 (Linux 6.12) it also keeps the server's signals and \
                 abstract sockets to itself"
            ),
        ),
        _ => {}
    }
    let userns =
        h.max_user_namespaces != Some(0) && h.unprivileged_userns_clone != Some(0) && h.apparmor_restrict_unprivileged_userns != Some(1);
    if h.userns.unwrap_or(userns && h.max_user_namespaces.is_some()) {
        say(
            USERNS,
            "users without capabilities may make a user namespace and hold capabilities in it, which reaches parts of the kernel \
             that are otherwise for root. snowglob doesn't need them (its test suite tests/native does). Where nothing else on the \
             host needs them either (rootless containers, the sandboxes of some browsers), set user.max_user_namespaces=0, or \
             kernel.apparmor_restrict_unprivileged_userns=1 on Ubuntu, or kernel.unprivileged_userns_clone=0 on Debian"
                .into(),
        );
    }
    if h.bpf.unwrap_or(h.unprivileged_bpf_disabled == Some(0)) {
        say(
            BPF,
            format!(
                "users without capabilities may load BPF programs{}. snowglob doesn't use bpf(); its filters of system calls are \
                 classic BPF, which this setting leaves alone. Set it to 2 (1 can't be undone until the next boot)",
                now(h.unprivileged_bpf_disabled)
            ),
        );
    }
    if h.kallsyms.unwrap_or(h.kptr_restrict == Some(0)) {
        say(
            KPTR,
            format!(
                "the kernel shows its addresses to users without capabilities{}. snowglob doesn't read them. Set it to 1 (2 hides \
                 them from root too)",
                now(h.kptr_restrict)
            ),
        );
    }
    if h.dmesg.unwrap_or(h.dmesg_restrict == Some(0)) {
        say(
            DMESG,
            format!("users without capabilities may read the kernel's log{}. snowglob doesn't read it. Set it to 1", now(h.dmesg_restrict)),
        );
    }
    match h.ptrace_scope {
        None => say(
            PTRACE,
            "this kernel has no Yama, so every process may attach to the others of its user with ptrace. snowglob attaches to \
             nothing; a kernel with Yama and ptrace_scope 1 or more narrows this"
                .into(),
        ),
        Some(0) => say(
            PTRACE,
            "it is 0: every process may attach to the others of its user with ptrace. snowglob attaches to nothing and runs with \
             1, 2 or 3. Set it to 1, or 2 where nobody debugs on the host (3 can't be undone until the next boot)"
                .into(),
        ),
        Some(_) => {}
    }
    let dev = h.dev_userfaultfd.filter(|m| m.0 & 0o006 != 0 || m.1 != 0);
    if h.userfaultfd.unwrap_or(h.unprivileged_userfaultfd == Some(1)) || dev.is_some() {
        let how = dev.map_or_else(String::new, |(mode, owner)| format!(" (/dev/userfaultfd has mode {mode:o} and owner {owner})"));
        say(
            USERFAULTFD,
            format!(
                "users without capabilities may handle faults that the kernel takes in their memory{how}{}. snowglob doesn't use \
                 userfaultfd. Set it to 0, which leaves them faults in their own code, and keep /dev/userfaultfd to root (mode 600)",
                now(h.unprivileged_userfaultfd)
            ),
        );
    }
    v
}

/// A number in a file, as /proc/sys has them.
fn num(p: &Path) -> Option<i64> {
    std::fs::read_to_string(p).ok()?.trim().parse().ok()
}
fn mode(p: &Path) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(p).ok()?;
    Some((m.mode() & 0o7777, m.uid()))
}
/// What the files under `root` say ("/" on a host), without trying anything.
pub fn read_from(root: &Path) -> Host {
    let sys = |p: &str| num(&root.join("proc/sys").join(p));
    let caps = std::fs::read_to_string(root.join("proc/self/status")).ok().and_then(|s| {
        let l = s.lines().find_map(|l| l.strip_prefix("CapEff:"))?.trim().to_string();
        u64::from_str_radix(&l, 16).ok()
    });
    let kallsyms = std::fs::read_to_string(root.join("proc/kallsyms")).ok().and_then(|s| {
        let first = s.split_whitespace().next()?;
        Some(u64::from_str_radix(first, 16).ok()? != 0)
    });
    let tracefs = ["sys/kernel/tracing/uprobe_events", "sys/kernel/debug/tracing/uprobe_events"];
    Host {
        privileged: caps != Some(0),
        perf_event_paranoid: sys("kernel/perf_event_paranoid"),
        uprobe_events: tracefs.iter().find_map(|p| mode(&root.join(p))),
        max_user_namespaces: sys("user/max_user_namespaces"),
        unprivileged_userns_clone: sys("kernel/unprivileged_userns_clone"),
        apparmor_restrict_unprivileged_userns: sys("kernel/apparmor_restrict_unprivileged_userns"),
        unprivileged_bpf_disabled: sys("kernel/unprivileged_bpf_disabled"),
        kptr_restrict: sys("kernel/kptr_restrict"),
        // With a capability we see them whatever others see.
        kallsyms: kallsyms.filter(|_| caps == Some(0)),
        dmesg_restrict: sys("kernel/dmesg_restrict"),
        ptrace_scope: sys("kernel/yama/ptrace_scope"),
        unprivileged_userfaultfd: sys("vm/unprivileged_userfaultfd"),
        dev_userfaultfd: mode(&root.join("dev/userfaultfd")),
        ..Host::default()
    }
}

/// A system call with plain numbers; `Err` holds errno. Pointers among `a` are the caller's to keep valid.
fn call(nr: c_long, a: [usize; 5]) -> Result<c_long, i32> {
    // SAFETY: the callers pass numbers, or pointers to memory of theirs that lives across the call.
    let r = unsafe { libc::syscall(nr, a[0], a[1], a[2], a[3], a[4]) };
    if r < 0 {
        Err(super::errno())
    } else {
        Ok(r)
    }
}
/// 1 if it worked, 0 if it was refused, 2 if the answer says neither.
fn worked(r: Result<c_long, i32>) -> i32 {
    match r {
        Ok(_) => 1,
        Err(EACCES | EPERM | ENOSYS) => 0,
        Err(_) => 2,
    }
}
fn answer(v: i32) -> Option<bool> {
    match v {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}
/// perf_event_attr of size 112 (PERF_ATTR_SIZE_VER5) as words: type, config, flags (word 5), config1 (word 7).
fn perf_event(kind: u32, config: u64, flags: u64, config1: u64) -> [u64; 16] {
    let mut a = [0u64; 16];
    (a[0], a[1], a[5], a[7]) = (u64::from(kind) | 112 << 32, config, flags, config1);
    a
}
/// PERF_FLAG_FD_CLOEXEC. The trial of the kernel's events passes it and that of uprobes doesn't, so that a test can answer each.
pub const PERF_CLOEXEC: usize = 8;

/// The trials, each in a child. Only without capabilities: then what we may, everybody may.
fn tried(root: &Path, mut h: Host) -> Host {
    // A software event (the CPU's clock) of this process, which counts in the kernel too (exclude_kernel is 0; exclude_hv, bit 6, set).
    let attr = perf_event(1, 0, 1 << 6, 0);
    h.perf_kernel =
        answer(ask(|| worked(call(libc::SYS_perf_event_open, [attr.as_ptr() as usize, 0, usize::MAX, usize::MAX, PERF_CLOEXEC]))));
    // No path (config1 0): past its check of capabilities, the uprobe type answers EINVAL and places nothing.
    let kind = std::fs::read_to_string(root.join("sys/bus/event_source/devices/uprobe/type")).ok().and_then(|t| t.trim().parse().ok());
    h.uprobe_perf = kind.and_then(|kind| {
        let attr = perf_event(kind, 0, 1 << 5 | 1 << 6, 0);
        answer(ask(|| match call(libc::SYS_perf_event_open, [attr.as_ptr() as usize, 0, usize::MAX, usize::MAX, 0]) {
            Err(libc::EINVAL) => 1,
            r => worked(r),
        }))
    });
    h.userns = answer(ask(|| {
        let new = |what| call(libc::SYS_unshare, [what as usize, 0, 0, 0, 0]);
        match new(libc::CLONE_NEWUSER) {
            Ok(_) => worked(new(libc::CLONE_NEWUTS)),
            r => worked(r),
        }
    }));
    // BPF_PROG_LOAD of a socket filter: r0 = 0, exit.
    let (insns, license) = ([0xb7u64, 0x95], c"GPL");
    let mut attr = [0u64; 16];
    (attr[0], attr[1], attr[2]) = (1 | 2 << 32, insns.as_ptr() as u64, license.as_ptr() as u64);
    h.bpf = answer(ask(|| worked(call(libc::SYS_bpf, [5, attr.as_ptr() as usize, 128, 0, 0]))));
    // SYSLOG_ACTION_SIZE_BUFFER, which dmesg_restrict keeps from those who may not read the log.
    h.dmesg = answer(ask(|| worked(call(libc::SYS_syslog, [10, 0, 0, 0, 0]))));
    h.userfaultfd = answer(ask(|| worked(call(libc::SYS_userfaultfd, [libc::O_CLOEXEC as usize, 0, 0, 0, 0]))));
    h
}

/// What this host has and allows. Only before other threads run, as the rest of the check.
pub fn read() -> Host {
    let root = Path::new("/");
    let mut h = read_from(root);
    h.landlock = snowglob_net::walls::version().ok();
    if h.privileged {
        h
    } else {
        tried(root, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host on which every setting is as OPERATING.md advises.
    fn narrow() -> Host {
        Host {
            privileged: false,
            perf_event_paranoid: Some(2),
            perf_kernel: Some(false),
            uprobe_perf: Some(false),
            uprobe_events: Some((0o600, 0)),
            landlock: Some(6),
            max_user_namespaces: Some(0),
            unprivileged_userns_clone: None,
            apparmor_restrict_unprivileged_userns: None,
            userns: Some(false),
            unprivileged_bpf_disabled: Some(2),
            bpf: Some(false),
            kptr_restrict: Some(1),
            kallsyms: Some(false),
            dmesg_restrict: Some(1),
            dmesg: Some(false),
            ptrace_scope: Some(1),
            unprivileged_userfaultfd: Some(0),
            userfaultfd: Some(false),
            dev_userfaultfd: Some((0o600, 0)),
        }
    }
    fn said(h: &Host) -> Vec<&'static str> {
        advice(h).iter().map(|f| f.what).collect()
    }

    /// Each setting that is left open gets its line, with the sysctl to set, and no other line comes with it; a host where all are
    /// narrow hears nothing. Control: drop one `say` from `advice` and its case finds no line.
    #[test]
    fn each_open_setting_is_advised_alone_and_a_narrow_host_hears_nothing() {
        assert!(advice(&narrow()).is_empty(), "{:?}", said(&narrow()));
        let cases: Vec<(&str, fn(&mut Host), &str)> = vec![
            (PERF, |h| (h.perf_event_paranoid, h.perf_kernel) = (Some(1), Some(true)), "Set it to 2"),
            (UPROBES, |h| h.uprobe_perf = Some(true), "uprobe_events"),
            (UPROBES, |h| h.uprobe_events = Some((0o620, 0)), "mode 620"),
            (UPROBES, |h| h.uprobe_events = Some((0o600, 1000)), "owner 1000"),
            (LANDLOCK, |h| h.landlock = Some(5), "version 5"),
            (LANDLOCK, |h| h.landlock = Some(0), "no Landlock"),
            (USERNS, |h| (h.max_user_namespaces, h.userns) = (Some(1000), Some(true)), "user.max_user_namespaces=0"),
            (BPF, |h| (h.unprivileged_bpf_disabled, h.bpf) = (Some(0), Some(true)), "Set it to 2"),
            (KPTR, |h| (h.kptr_restrict, h.kallsyms) = (Some(0), Some(true)), "Set it to 1"),
            (DMESG, |h| (h.dmesg_restrict, h.dmesg) = (Some(0), Some(true)), "Set it to 1"),
            (PTRACE, |h| h.ptrace_scope = Some(0), "Set it to 1"),
            (PTRACE, |h| h.ptrace_scope = None, "no Yama"),
            (USERFAULTFD, |h| (h.unprivileged_userfaultfd, h.userfaultfd) = (Some(1), Some(true)), "Set it to 0"),
            (USERFAULTFD, |h| h.dev_userfaultfd = Some((0o666, 0)), "mode 666"),
        ];
        for (what, open, words) in cases {
            let mut h = narrow();
            open(&mut h);
            let v = advice(&h);
            assert_eq!(said(&h), [what], "{what}");
            assert!(v[0].why.contains(words) && v[0].why.contains("OPERATING.md"), "{what}: {}", v[0].why);
            assert_eq!(v[0].is, Is::Advice);
            assert!(v[0].to_string().starts_with("advice "), "{}", v[0]);
        }
    }

    /// Where a trial was made, it decides: the setting can say one thing and an LSM or a patched kernel another. Without a trial
    /// (with a capability, or where it gave no answer), the setting decides.
    #[test]
    fn a_trial_decides_and_the_setting_stands_in_for_it() {
        let open = |f: fn(&mut Host)| {
            let mut h = narrow();
            f(&mut h);
            said(&h)
        };
        // The setting is open, the trial was refused: quiet.
        assert!(open(|h| h.perf_event_paranoid = Some(-1)).is_empty());
        assert!(open(|h| h.unprivileged_bpf_disabled = Some(0)).is_empty());
        assert!(open(|h| h.kptr_restrict = Some(0)).is_empty());
        assert!(open(|h| h.dmesg_restrict = Some(0)).is_empty());
        assert!(open(|h| h.unprivileged_userfaultfd = Some(1)).is_empty());
        assert!(open(|h| h.max_user_namespaces = Some(1000)).is_empty());
        // The setting is narrow, the trial worked: said.
        assert_eq!(open(|h| h.perf_kernel = Some(true)), [PERF]);
        assert_eq!(open(|h| h.userns = Some(true)), [USERNS]);
        // No trials: the settings.
        let untried = |f: fn(&mut Host)| {
            let mut h = narrow();
            (h.privileged, h.perf_kernel, h.uprobe_perf, h.userns, h.bpf, h.kallsyms, h.dmesg, h.userfaultfd) =
                (true, None, None, None, None, None, None, None);
            f(&mut h);
            said(&h)
        };
        assert!(untried(|_| {}).is_empty());
        assert_eq!(untried(|h| h.perf_event_paranoid = Some(1)), [PERF]);
        assert!(untried(|h| h.perf_event_paranoid = Some(3)).is_empty());
        assert_eq!(untried(|h| h.unprivileged_bpf_disabled = Some(0)), [BPF]);
        assert!(untried(|h| h.unprivileged_bpf_disabled = Some(1)).is_empty());
        assert_eq!(untried(|h| h.kptr_restrict = Some(0)), [KPTR]);
        assert_eq!(untried(|h| h.dmesg_restrict = Some(0)), [DMESG]);
        assert_eq!(untried(|h| h.unprivileged_userfaultfd = Some(1)), [USERFAULTFD]);
        // User namespaces are closed by any of the three settings that a kernel may have.
        assert_eq!(untried(|h| h.max_user_namespaces = Some(1000)), [USERNS]);
        assert!(untried(|h| (h.max_user_namespaces, h.unprivileged_userns_clone) = (Some(1000), Some(0))).is_empty());
        assert!(untried(|h| (h.max_user_namespaces, h.apparmor_restrict_unprivileged_userns) = (Some(1000), Some(1))).is_empty());
        // A kernel without the setting at all has nothing there to open.
        assert!(untried(|h| (h.perf_event_paranoid, h.unprivileged_bpf_disabled, h.max_user_namespaces) = (None, None, None)).is_empty());
    }

    /// The files of a host as `read_from` reads them, in a directory of the test's: the values reach the fields, and a value that
    /// isn't a number or a file that isn't there is `None`.
    #[test]
    fn the_settings_are_read_from_proc_and_sys() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("snowglob-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let put = |p: &str, v: &str| {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, v).unwrap();
        };
        put("proc/self/status", "Name:\tx\nCapInh:\t0000000000000000\nCapEff:\t0000000000000000\n");
        put("proc/sys/kernel/perf_event_paranoid", "-1\n");
        put("proc/sys/kernel/kptr_restrict", "0\n");
        put("proc/sys/kernel/dmesg_restrict", "1\n");
        put("proc/sys/kernel/yama/ptrace_scope", "3\n");
        put("proc/sys/kernel/unprivileged_bpf_disabled", "0\n");
        put("proc/sys/user/max_user_namespaces", "125195\n");
        put("proc/sys/kernel/apparmor_restrict_unprivileged_userns", "1\n");
        put("proc/sys/vm/unprivileged_userfaultfd", "what\n");
        put("proc/kallsyms", "ffffffff81000000 T _text\n");
        put("sys/kernel/tracing/uprobe_events", "");
        std::fs::set_permissions(root.join("sys/kernel/tracing/uprobe_events"), std::fs::Permissions::from_mode(0o622)).unwrap();
        let h = read_from(&root);
        assert!(!h.privileged);
        assert_eq!(h.perf_event_paranoid, Some(-1));
        assert_eq!(h.kptr_restrict, Some(0));
        assert_eq!(h.kallsyms, Some(true));
        assert_eq!(h.dmesg_restrict, Some(1));
        assert_eq!(h.ptrace_scope, Some(3));
        assert_eq!(h.unprivileged_bpf_disabled, Some(0));
        assert_eq!(h.max_user_namespaces, Some(125195));
        assert_eq!(h.apparmor_restrict_unprivileged_userns, Some(1));
        assert_eq!((h.unprivileged_userns_clone, h.unprivileged_userfaultfd, h.dev_userfaultfd), (None, None, None));
        assert_eq!(h.uprobe_events.map(|m| m.0), Some(0o622));
        // What was read, decided: each of the open ones, and nothing that was tried, since nothing was.
        assert_eq!(said(&h), [PERF, UPROBES, BPF, KPTR]);
        // A capability: the addresses we see say nothing about others, and later no trials are made.
        put("proc/self/status", "CapEff:\t000001ffffffffff\n");
        let h = read_from(&root);
        assert!(h.privileged && h.kallsyms.is_none());
        std::fs::remove_file(root.join("proc/self/status")).unwrap();
        assert!(read_from(&root).privileged, "unknown capabilities are taken for some");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
