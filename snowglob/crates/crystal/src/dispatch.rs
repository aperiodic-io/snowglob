//! System call numbers (asm-generic) and tracing.
use crate::guest::Reach;
use snowglob_fs::{Errno, ROOT};

use crate::guest::Iov;
use crate::kern::{Res, BLOCK, DONE, K};
use crate::state::*;
use crate::time::Limit;
use crate::vfs::*;
use crate::Event;

macro_rules! table {
    ($k:ident, $a:ident; $($n:literal $name:ident => $e:expr,)*) => {
        #[inline]
        fn call(&mut self, nr: u64, $a: [u64; 6]) -> Res {
            let $k = self;
            match nr { $($n => $e,)* #[cfg(feature = "native")] 2000..=2999 => $k.amd64_only(nr - 2000, $a), _ => Err(Errno::ENOSYS) }
        }
        fn name(nr: u64) -> &'static str {
            match nr { $($n => stringify!($name),)* _ => "?" }
        }
    };
}

impl K<'_> {
    #[inline]
    pub fn dispatch(&mut self, nr: u64, a: [u64; 6]) -> Res {
        // Changing the list of mappings, or copying it, takes time in proportion to its length. So
        // does replacing the list of file locks.
        match nr {
            214..=216 | 220 | 222 | 226 | 233 | 435 => self.cpu.icount += self.mm().vmas().len() as u64 / 2,
            25 | 32 => self.cpu.icount += self.m.locks.len() as u64 / 2,
            // Addresses are looked up among all sockets.
            200 | 203 | 206 if nr != 206 || a[4] != 0 => self.cpu.icount += self.m.socks.len() as u64 / 2,
            107..=111 => self.cpu.icount += self.proc().timers.len() as u64 / 4,
            _ => {}
        }
        self.call(nr, a)
    }
    table! { k, a;
        // files
        17 getcwd => k.sys_getcwd(a[0], a[1]),
        19 eventfd2 => k.sys_eventfd(a[0], a[1] as u32),
        20 epoll_create1 => k.sys_epoll_create(a[0] as u32),
        21 epoll_ctl => k.sys_epoll_ctl(a[0], a[1], a[2], a[3]),
        22 epoll_pwait => {
            k.timeout(|k| Ok(k.ms_timeout(a[3] as i32)))?;
            k.sys_epoll_wait(a[0], a[1], a[2], a[4], a[5])
        },
        23 dup => k.sys_dup(a[0], 0, false),
        24 dup3 => k.sys_dup3(a[0], a[1], a[2]),
        25 fcntl => k.sys_fcntl(a[0], a[1] as u32 as u64, a[2]),
        26 inotify_init1 => k.sys_inotify_init(a[0] as u32),
        27 inotify_add_watch => k.sys_inotify_add(a[0], a[1], a[2] as u32),
        28 inotify_rm_watch => k.sys_inotify_rm(a[0], a[1] as u32),
        29 ioctl => k.sys_ioctl(a[0], a[1] as u32, a[2]),
        30 ioprio_set => k.sys_ioprio(true, a[0], a[1], a[2]),
        31 ioprio_get => k.sys_ioprio(false, a[0], a[1], 0),
        32 flock => k.sys_flock(a[0], a[1]),
        33 mknodat => k.sys_mknodat(a[0], a[1], a[2], a[3]),
        34 mkdirat => k.sys_mkdirat(a[0], a[1], a[2]),
        35 unlinkat => k.sys_unlinkat(a[0], a[1], a[2]),
        36 symlinkat => k.sys_symlinkat(a[0], a[1], a[2]),
        37 linkat => k.sys_linkat(a[0], a[1], a[2], a[3], a[4]),
        38 renameat => k.sys_renameat2(a[0], a[1], a[2], a[3], 0),
        39 umount2 => k.sys_umount(a[0], a[1]),
        40 mount => k.sys_mount(a[0], a[1], a[2], a[3], a[4]),
        41 pivot_root => k.sys_pivot_root(a[0], a[1]),
        43 statfs => { let l = k.at_path(k.at_cwd(), a[0], 0)?; k.sys_statfs(l, a[1]) },
        44 fstatfs => { let l = k.fd_loc(a[0]).or_else(|e| if e == Errno::ENOTDIR { Ok(Loc::fs(NO_MOUNT, ROOT)) } else { Err(e) })?; k.sys_statfs(l, a[1]) },
        45 truncate => k.sys_truncate(a[0], a[1]),
        46 ftruncate => k.sys_ftruncate(a[0], a[1]),
        47 fallocate => { k.sys_fallocate(a[0], a[1], a[2], a[3])?; if k.file(a[0])?.1.flags & O_DSYNC != 0 { k.m.emit(Event::Sync) } Ok(0) },
        48 faccessat => k.sys_faccessat(a[0], a[1], a[2], 0),
        49 chdir => { let l = k.at_path(k.at_cwd(), a[0], 0)?; k.set_cwd(l) },
        50 fchdir => { let l = k.fd_loc(a[0])?; k.set_cwd(l) },
        51 chroot => k.sys_chroot(a[0]),
        52 fchmod => { k.not_path(a[0])?; if let Some(f) = k.unnamed(a[0]) { return k.set_own(f, u64::MAX, u64::MAX, Some(a[1])) } let i = k.sys_fd_ino(a[0])?; k.chmod(i, a[1]) },
        53 fchmodat => { if let Some(f) = k.unnamed_at(a[0], a[1], 0)? { return k.set_own(f, u64::MAX, u64::MAX, Some(a[2])) } let i = k.at_ino_rw(a[0], a[1], 0)?; k.chmod(i, a[2]) },
        54 fchownat => { if a[4] & !0x1100 != 0 { return Err(Errno::EINVAL); }; if let Some(f) = k.unnamed_at(a[0], a[1], a[4])? { return k.set_own(f, a[2], a[3], None) } let i = k.at_ino_rw(a[0], a[1], a[4])?; k.chown(i, a[2], a[3]) },
        55 fchown => { k.not_path(a[0])?; if let Some(f) = k.unnamed(a[0]) { return k.set_own(f, a[1], a[2], None) } let i = k.sys_fd_ino(a[0])?; k.chown(i, a[1], a[2]) },
        56 openat => k.sys_openat(a[0], a[1], a[2] as u32, a[3] as u32),
        57 close => k.sys_close(a[0]),
        59 pipe2 => k.sys_pipe2(a[0], a[1] as u32),
        61 getdents64 => k.sys_getdents(a[0], a[1], a[2], false),
        62 lseek => k.sys_lseek(a[0], a[1], a[2]),
        63 read => { let f = k.fd(a[0])?; k.read_file(f, &user(a[1], a[2])?, None) },
        64 write => { let f = k.fd(a[0])?; k.write_file(f, &user(a[1], a[2])?, None, false) },
        65 readv => { let f = k.fd(a[0])?; k.may_read(f, None)?; let v = k.iov(a[1], a[2])?; if v.len() == 0 { Ok(0) } else { k.read_file(f, &v, None) } },
        66 writev => { let f = k.fd(a[0])?; let v = k.iov(a[1], a[2])?; if v.len() == 0 && k.is_sock(f) { Ok(0) } else { k.write_file(f, &v, None, false) } },
        67 pread64 => { offset(a[3])?; let f = k.fd(a[0])?; k.read_file(f, &user(a[1], a[2])?, Some(a[3])) },
        68 pwrite64 => { offset(a[3])?; let f = k.fd(a[0])?; k.write_file(f, &user(a[1], a[2])?, Some(a[3]), false) },
        69 preadv => { offset(a[3])?; let f = k.fd(a[0])?; k.may_read(f, Some(a[3]))?; let v = k.iov(a[1], a[2])?; if v.len() == 0 { Ok(0) } else { k.read_file(f, &v, Some(a[3])) } },
        70 pwritev => { offset(a[3])?; let f = k.fd(a[0])?; let v = k.iov(a[1], a[2])?; k.write_file(f, &v, Some(a[3]), false) },
        71 sendfile => k.sys_sendfile(a[0], a[1], a[2], 0, a[3], None),
        72 pselect6 => k.sys_pselect(a[0], [a[1], a[2], a[3]], Limit::Timespec(a[4]), a[5]),
        73 ppoll => k.sys_ppoll(a[0], a[1], Limit::Timespec(a[2]), a[3], a[4]),
        74 signalfd4 => k.sys_signalfd(a[0], a[1], a[2], a[3] as u32),
        76 splice => k.sys_splice(a[0], a[1], a[2], a[3], a[4], a[5]),
        77 tee => k.sys_tee(a[0], a[1], a[2], a[3]),
        78 readlinkat => k.sys_readlinkat(a[0], a[1], a[2], a[3]),
        79 newfstatat => k.sys_fstatat(a[0], a[1], a[2], a[3]),
        80 fstat => { let f = k.fd(a[0])?; let s = k.stat_file(f)?; k.put_stat(a[1], &s) },
        81 sync => { k.m.emit(Event::Sync); Ok(0) },
        82 fsync => k.sys_fsync(a[0]),
        83 fdatasync => k.sys_fsync(a[0]),
        84 sync_file_range => {
            let f = k.file(a[0])?.1;
            if (a[1] | a[2]) as i64 <= -1 || a[1].wrapping_add(a[2]) as i64 <= -1 || a[3] > 7 { return Err(Errno::EINVAL) }
            if !matches!(f.kind, FileKind::Reg | FileKind::Dir) { return Err(Errno::ESPIPE) }
            k.sys_fsync(a[0])
        },
        85 timerfd_create => k.sys_timerfd_create(a[0], a[1] as u32),
        86 timerfd_settime => k.sys_timerfd_settime(a[0], a[1], a[2], a[3]),
        87 timerfd_gettime => k.sys_timerfd_gettime(a[0], a[1]),
        88 utimensat => k.sys_utimensat(a[0], a[1], a[2], a[3]),
        223 fadvise64 => {
            if matches!(k.file(a[0])?.1.kind, FileKind::Pipe(..)) { return Err(Errno::ESPIPE) }
            if a[3] > 5 || a[2] as i64 <= -1 { return Err(Errno::EINVAL) }
            Ok(0)
        },
        267 syncfs => { k.not_path(a[0])?; k.m.emit(Event::Sync); Ok(0) },
        276 renameat2 => k.sys_renameat2(a[0], a[1], a[2], a[3], a[4]),
        279 memfd_create => k.sys_memfd(a[0], a[1]),
        285 copy_file_range => k.sys_sendfile(a[2], a[0], a[1], a[3], a[4], Some(a[5])),
        286 preadv2 => {
            // As Linux's readv: an offset below -1 first, then the descriptor, then its places; none of them read nothing, before the flags.
            if (a[3] as i64) < -1 { return Err(Errno::EINVAL) }
            let f = k.fd(a[0])?; k.may_read(f, (a[3] as i64 != -1).then_some(a[3]))?; let v = k.iov(a[1], a[2])?;
            if v.len() == 0 { return Ok(0) }
            let reg = k.seekable(f, a[3])?;
            // HIPRI, DSYNC and SYNC change nothing for reading; nor does NOWAIT for a file, which is in memory.
            if a[5] & !(7 | if reg { 8 } else { 0 }) != 0 { return Err(Errno::ENOTSUP) }
            k.read_file(f, &v, (a[3] as i64 != -1).then_some(a[3]))
        },
        287 pwritev2 => {
            let f = k.fd(a[0])?; let v = k.iov(a[1], a[2])?;
            // HIPRI, DSYNC, SYNC and NOAPPEND, which musl's pwrite asks for.
            k.seekable(f, a[3])?;
            if a[5] & !0x27 != 0 { return Err(Errno::ENOTSUP) }
            let r = k.write_file(f, &v, (a[3] as i64 != -1).then_some(a[3]), a[5] & 0x20 != 0)?;
            if a[5] & 6 != 0 { k.m.emit(Event::Sync) }
            Ok(r)
        },
        291 statx => k.sys_statx(a[0], a[1], a[2], a[3], a[4]),
        436 close_range => k.sys_close_range(a[0], a[1], a[2]),
        439 faccessat2 => if a[3] & !0x1300 != 0 { Err(Errno::EINVAL) } else { k.sys_faccessat(a[0], a[1], a[2], a[3]) },
        441 epoll_pwait2 => {
            k.timeout(|k| k.rel_timeout(Limit::Timespec(a[3])))?;
            k.sys_epoll_wait(a[0], a[1], a[2], a[4], a[5])
        },
        452 fchmodat2 => {
            if a[3] & !0x1100 != 0 { return Err(Errno::EINVAL) }
            let i = k.at_ino_rw(a[0], a[1], a[3])?;
            if k.m.fs.stat(i)?.kind == snowglob_fs::Kind::Symlink { return Err(Errno::ENOTSUP) }
            k.chmod(i, a[2])
        },
        // Linux copies the name and the value before it looks for the file.
        5 setxattr => { let (n, v) = k.new_xattr(&a)?; k.at_ino(AT_FDCWD as i64 as u64, a[0], 0)?; k.write_xattr(&n, Some(&v)) },
        6 lsetxattr => { let (n, v) = k.new_xattr(&a)?; k.at_ino(AT_FDCWD as i64 as u64, a[0], 0x100)?; k.write_xattr(&n, Some(&v)) },
        7 fsetxattr => { let (n, v) = k.new_xattr(&a)?; k.xattr_file(a[0])?; k.write_xattr(&n, Some(&v)) },
        8 getxattr => { let n = k.xattr_name(a[1])?; k.at_ino(AT_FDCWD as i64 as u64, a[0], 0)?; Err(no_xattr(&n)) },
        9 lgetxattr => { let n = k.xattr_name(a[1])?; k.at_ino(AT_FDCWD as i64 as u64, a[0], 0x100)?; Err(no_xattr(&n)) },
        10 fgetxattr => { let n = k.xattr_name(a[1])?; k.xattr_file(a[0])?; Err(no_xattr(&n)) },
        11 listxattr => k.at_ino(AT_FDCWD as i64 as u64, a[0], 0).map(|_| 0),
        12 llistxattr => k.at_ino(AT_FDCWD as i64 as u64, a[0], 0x100).map(|_| 0),
        13 flistxattr => k.xattr_file(a[0]).map(|_| 0),
        14 removexattr => { let n = k.xattr_name(a[1])?; k.at_ino(AT_FDCWD as i64 as u64, a[0], 0)?; k.write_xattr(&n, None) },
        15 lremovexattr => { let n = k.xattr_name(a[1])?; k.at_ino(AT_FDCWD as i64 as u64, a[0], 0x100)?; k.write_xattr(&n, None) },
        16 fremovexattr => { let n = k.xattr_name(a[1])?; k.xattr_file(a[0])?; k.write_xattr(&n, None) },
        // processes
        90 capget => k.sys_capget(a[0], a[1]),
        91 capset => k.sys_capset(a[0], a[1]),
        92 personality => {
            let old = k.proc().persona;
            if a[0] as u32 != u32::MAX { k.proc_mut().persona = a[0] as u32; }
            Ok(old as u64)
        },
        93 exit => k.sys_exit(a[0], false),
        94 exit_group => k.sys_exit(a[0], true),
        95 waitid => k.sys_waitid(a[0], a[1], a[2], a[3], a[4]),
        96 set_tid_address => { k.task_mut().clear_tid = a[0]; Ok(k.vp(k.m.cur) as u64) },
        98 futex => k.sys_futex(a[0], a[1], a[2] as u32, a[3], a[4], a[5] as u32),
        99 set_robust_list => {
            if a[1] != 24 { return Err(Errno::EINVAL) }
            k.task_mut().robust = a[0];
            Ok(0)
        },
        100 get_robust_list => {
            let t = if a[0] == 0 { k.m.cur } else { k.rp(a[0] as u32)? };
            let t = k.m.tasks.get(t).ok_or(Errno::ESRCH)?;
            let head = t.robust;
            if !k.may_access(k.m.procs.get(t.pid).ok_or(Errno::ESRCH)?, &t.creds, true) { return Err(Errno::EPERM) }
            k.put_u64(a[1], head)?;
            k.put_u64(a[2], 24)?;
            Ok(0)
        },
        101 nanosleep => k.sys_nanosleep(1, 0, a[0]),
        102 getitimer => if a[0] < 3 && a[1] == 0 { Err(Errno::EFAULT) } else { k.sys_setitimer(a[0], u64::MAX, a[1]) },
        103 setitimer => k.sys_setitimer(a[0], a[1], a[2]),
        107 timer_create => k.sys_timer_create(a[0], a[1], a[2]),
        108 timer_gettime => k.sys_timer_gettime(a[0], a[1]),
        109 timer_getoverrun => k.sys_timer_getoverrun(a[0]),
        110 timer_settime => k.sys_timer_settime(a[0], a[1], a[2], a[3]),
        111 timer_delete => k.sys_timer_delete(a[0]),
        112 clock_settime => k.sys_clock_settime(a[0], a[1]),
        113 clock_gettime => k.sys_clock_gettime(a[0], a[1]),
        171 adjtimex => k.sys_adjtimex(a[0]),
        266 clock_adjtime => k.sys_clock_adjtime(a[0], a[1]),
        170 settimeofday => k.sys_settimeofday(a[0], a[1]),
        114 clock_getres => k.sys_clock_getres(a[0], a[1]),
        115 clock_nanosleep => k.sys_nanosleep(a[0], a[1], a[2]),
        116 syslog => if a[0] == 10 { Ok(0) } else { Err(Errno::EPERM) },
        118 sched_setparam => k.sys_setscheduler(a[0], None, a[1]),
        119 sched_setscheduler => k.sys_setscheduler(a[0], Some(a[1] as u32), a[2]),
        120 sched_getscheduler => k.sys_getscheduler(a[0], None),
        121 sched_getparam => k.sys_getscheduler(a[0], Some(a[1])),
        122 sched_setaffinity => k.sys_affinity(true, a[0], a[1], a[2]),
        123 sched_getaffinity => k.sys_affinity(false, a[0], a[1], a[2]),
        124 sched_yield => { k.m.slice_end = k.m.slice_end.min(k.cpu.icount); Ok(0) },
        125 sched_get_priority_max => match a[0] { 1 | 2 => Ok(99), 0 | 3 | 5 | 6 => Ok(0), _ => Err(Errno::EINVAL) },
        126 sched_get_priority_min => match a[0] { 1 | 2 => Ok(1), 0 | 3 | 5 | 6 => Ok(0), _ => Err(Errno::EINVAL) },
        127 sched_rr_get_interval => {
            k.sys_getscheduler(a[0], None)?;
            // Only SCHED_RR has a time to run, and nobody can have that here. For the others Linux says zero, or their slice of 2 or 3 ms where
            // its timer is faster than that. Our quantum is counted in instructions, not in time.
            k.put_ts(a[1], 0)?;
            Ok(0)
        },
        129 kill => { let me = k.pid(); if !(0..=64).contains(&(a[1] as i32)) { return Err(Errno::EINVAL) } let t = k.rp_signed(a[0] as i32)?; k.m.kill_target(t, a[1] as i32, Some(me))?; Ok(0) },
        130 tkill => k.sys_tgkill(i32::MIN, a[0] as i32, a[1] as i32, None),
        131 tgkill => k.sys_tgkill(a[0] as i32, a[1] as i32, a[2] as i32, None),
        132 sigaltstack => k.sys_sigaltstack(a[0], a[1]),
        133 rt_sigsuspend => k.sys_sigsuspend(a[0], a[1]),
        134 rt_sigaction => k.sys_sigaction(a[0], a[1], a[2], a[3]),
        135 rt_sigprocmask => k.sys_sigprocmask(a[0], a[1], a[2], a[3]),
        136 rt_sigpending => k.sys_sigpending(a[0], a[1]),
        137 rt_sigtimedwait => k.sys_sigtimedwait(a[0], a[1], a[2], a[3]),
        138 rt_sigqueueinfo => k.sys_sigqueue(a[0] as i32, None, a[1] as i32, a[2]),
        139 rt_sigreturn => k.sigreturn(),
        140 setpriority => k.sys_priority(true, a[0], a[1], a[2]),
        141 getpriority => k.sys_priority(false, a[0], a[1], 0),
        143 setregid => k.sys_setreid(true, a[0], a[1]),
        144 setgid => k.sys_setid(true, a[0]),
        145 setreuid => k.sys_setreid(false, a[0], a[1]),
        146 setuid => k.sys_setid(false, a[0]),
        147 setresuid => k.sys_setres(false, [a[0], a[1], a[2]]),
        148 getresuid => k.sys_getres(false, [a[0], a[1], a[2]]),
        149 setresgid => k.sys_setres(true, [a[0], a[1], a[2]]),
        150 getresgid => k.sys_getres(true, [a[0], a[1], a[2]]),
        151 setfsuid => k.set_fs_id(false, a[0] as u32),
        152 setfsgid => k.set_fs_id(true, a[0] as u32),
        153 times => {
            let (t, c) = (k.cpu_time() / 10_000_000, k.proc().child_cpu / 10_000_000);
            if a[0] != 0 {
                for (i, v) in [t, 0, c, 0].into_iter().enumerate() { k.put_u64(a[0].wrapping_add(i as u64 * 8), v)?; }
            }
            Ok(k.now() / 10_000_000)
        },
        154 setpgid => k.sys_setpgid(a[0], a[1]),
        155 getpgid => k.other_proc(a[0]).map(|p| k.vp(p.pgid) as u64),
        156 getsid => k.other_proc(a[0]).map(|p| k.vp(p.sid) as u64),
        157 setsid => k.sys_setsid(),
        158 getgroups => k.sys_getgroups(a[0], a[1]),
        159 setgroups => k.sys_setgroups(a[0], a[1]),
        160 uname => k.sys_uname(a[0]),
        161 sethostname => k.sys_sethostname(a[0], a[1]),
        163 getrlimit => if a[0] < 16 && a[1] == 0 { Err(Errno::EFAULT) } else { k.sys_prlimit(0, a[0], 0, a[1]) },
        164 setrlimit => k.sys_prlimit(0, a[0], a[1], 0),
        165 getrusage => k.sys_getrusage(a[0] as i32, a[1]),
        166 umask => {
            let f = k.task().fsc;
            let f = k.m.fscs.get_mut(f).ok_or(Errno::EINVAL)?;
            Ok(std::mem::replace(&mut f.umask, a[0] as u32 & 0o777) as u64)
        },
        167 prctl => k.sys_prctl(a[0], [a[1], a[2], a[3], a[4]]),
        168 getcpu => {
            if a[0] != 0 { k.put_u32(a[0], k.cpu_id())?; }
            if a[1] != 0 { k.put_u32(a[1], 0)?; }
            Ok(0)
        },
        169 gettimeofday => k.sys_gettimeofday(a[0], a[1]),
        172 getpid => Ok(k.fork_id()),
        173 getppid => Ok(k.vp(k.proc().ppid) as u64),
        174 getuid => Ok(k.vuid(k.creds().ruid()) as u64),
        175 geteuid => Ok(k.vuid(k.creds().cred().uid) as u64),
        176 getgid => Ok(k.vgid(k.creds().rgid()) as u64),
        177 getegid => Ok(k.vgid(k.creds().cred().gid) as u64),
        178 gettid => Ok(k.vp(k.m.cur) as u64),
        179 sysinfo => {
            let mut b = [0u8; 112];
            // Rounded up, as Linux does.
            let up = k.now().div_ceil(1_000_000_000);
            let free = k.m.free_frames() as u64 * 4096;
            let l = k.m.loads(k.cpu.icount).map(|l| (l * 65536.0) as u64);
            for (o, v) in [(0, up), (8, l[0]), (16, l[1]), (24, l[2]), (32, k.m.mem_limit as u64 * 4096), (40, free), (80, k.m.tasks.len() as u64)] {
                b[o..o + 8].copy_from_slice(&v.to_le_bytes());
            }
            b[104] = 1;
            k.put(a[0], &b)?;
            Ok(0)
        },
        220 clone => k.sys_clone(a[0], a[1], a[2], a[3], a[4]),
        435 clone3 => k.sys_clone3(a[0], a[1]),
        221 execve => k.sys_execve(AT_FDCWD as i64 as u64, a[0], a[1], a[2], 0),
        260 wait4 => k.sys_wait4(a[0] as i32, a[1], a[2], a[3]),
        261 prlimit64 => k.sys_prlimit(a[0], a[1], a[2], a[3]),
        240 rt_tgsigqueueinfo => k.sys_sigqueue(a[0] as i32, Some(a[1] as i32), a[2] as i32, a[3]),
        278 getrandom => {
            if a[2] & !7 != 0 || a[2] & 6 == 6 { return Err(Errno::EINVAL) }
            k.random(a[0], a[1])
        },
        281 execveat => k.sys_execve(a[0], a[1], a[2], a[3], a[4]),
        // The other CPUs of a native machine take no part in this.
        283 membarrier => if a[1] != 0 { Err(Errno::EINVAL) } else if a[0] == 0 || !cfg!(feature = "native") { Ok(0) } else { Err(Errno::EINVAL) },
        434 pidfd_open => {
            if a[1] as u32 & !O_NONBLOCK != 0 || a[0] as i32 <= 0 { return Err(Errno::EINVAL) }
            let p = k.rp(a[0] as u32)?;
            // A thread is there, but no process has its number.
            k.m.procs.get(p).ok_or(if k.m.tasks.get(p).is_some() { Errno::ENOENT } else { Errno::ESRCH })?;
            k.new_fd(FileKind::Pidfd(p), O_RDWR | a[1] as u32 & O_NONBLOCK, 0, true)
        },
        424 pidfd_send_signal => {
            k.fd(a[0])?;
            if a[3] != 0 { return Err(Errno::EINVAL) }
            // A folder of /proc stands for its process too.
            let p = match k.file(a[0])?.1.kind { FileKind::Pidfd(p) | FileKind::ProcDir(P::Pid(p)) => p, _ => return Err(Errno::EBADF) };
            k.m.procs.get(p).ok_or(Errno::ESRCH)?;
            // Only down or within one's own namespace.
            let seen = k.vp(p);
            if seen == 0 { return Err(Errno::EINVAL) }
            if a[2] != 0 {
                if k.get_u32(a[2])? != a[1] as u32 { return Err(Errno::EINVAL) }
                // It takes numbers as the caller sees them.
                return k.sys_sigqueue(seen as i32, None, a[1] as i32, a[2]);
            }
            let me = k.pid();
            k.m.kill_target(p as i32, a[1] as i32, Some(me))?;
            Ok(0)
        },
        // POSIX message queues
        180 mq_open => k.sys_mq_open(a[0], a[1], a[2], a[3]),
        181 mq_unlink => k.sys_mq_unlink(a[0]),
        182 mq_timedsend => k.sys_mq_timedsend(a[0], a[1], a[2], a[3], a[4]),
        183 mq_timedreceive => k.sys_mq_timedreceive(a[0], a[1], a[2], a[3], a[4]),
        184 mq_notify => k.sys_mq_notify(a[0], a[1]),
        185 mq_getsetattr => k.sys_mq_getsetattr(a[0], a[1], a[2]),
        438 pidfd_getfd => {
            if a[2] != 0 { return Err(Errno::EINVAL) }
            let p = match k.file(a[0])?.1.kind { FileKind::Pidfd(p) => p, _ => return Err(Errno::EBADF) };
            let file = {
                let target = k.m.procs.get(p).ok_or(Errno::ESRCH)?;
                // The same right as ptrace attach with the real ids (PTRACE_MODE_ATTACH_REALCREDS). Linux asks it first, also of
                // a process that ended and is not yet reaped.
                if !k.may_access(target, k.m.creds_of(target), true) { return Err(Errno::EPERM) }
                if target.exit.is_some() { return Err(Errno::ESRCH) }
                k.m.shown_fdt(target, 0).ok_or(Errno::ESRCH)?.fds.get(a[1] as u32 as usize).copied().flatten().map(|f| f.file).ok_or(Errno::EBADF)?
            };
            k.m.files.get(file).ok_or(Errno::EBADF)?;
            k.m.hold_file(file);
            k.install(file, 0, true)
        },
        // memory
        186 msgget => k.sys_msgget(a[0], a[1]),
        187 msgctl => k.sys_msgctl(a[0], a[1], a[2]),
        188 msgrcv => k.sys_msgrcv(a[0], a[1], a[2], a[3], a[4]),
        189 msgsnd => k.sys_msgsnd(a[0], a[1], a[2], a[3]),
        190 semget => k.sys_semget(a[0], a[1], a[2]),
        191 semctl => k.sys_semctl(a[0], a[1], a[2], a[3]),
        192 semtimedop => k.sys_semop(a[0], a[1], a[2], a[3]),
        193 semop => k.sys_semop(a[0], a[1], a[2], 0),
        194 shmget => k.sys_shmget(a[0], a[1], a[2]),
        195 shmctl => k.sys_shmctl(a[0], a[1], a[2]),
        196 shmat => k.sys_shmat(a[0], a[1], a[2]),
        197 shmdt => k.sys_shmdt(a[0]),
        214 brk => k.sys_brk(a[0]),
        215 munmap => k.sys_munmap(a[0], a[1]),
        216 mremap => k.sys_mremap(a[0], a[1], a[2], a[3], a[4]),
        222 mmap => k.sys_mmap(a[0], a[1], a[2], a[3], a[4], a[5]),
        226 mprotect => k.sys_mprotect(a[0], a[1], a[2]),
        227 msync => k.sys_msync(a[0], a[1], a[2]),
        228 mlock => k.sys_mlock(a[0], a[1], true, true),
        229 munlock => k.sys_mlock(a[0], a[1], false, false),
        230 mlockall => k.sys_mlockall(a[0], false),
        231 munlockall => k.sys_mlockall(0, true),
        232 mincore => k.sys_mincore(a[0], a[1], a[2]),
        284 mlock2 => if a[2] & !1 != 0 { Err(Errno::EINVAL) } else { k.sys_mlock(a[0], a[1], true, a[2] == 0) },
        233 madvise => k.sys_madvise(a[0], a[1], a[2]),
        // sockets
        198 socket => k.sys_socket(a[0], a[1] as u32, a[2]),
        199 socketpair => k.sys_socketpair(a[0], a[1] as u32, a[2], a[3]),
        200 bind => k.sys_bind(a[0], a[1], a[2]),
        201 listen => k.sys_listen(a[0], a[1]),
        202 accept => k.sys_accept(a[0], a[1], a[2], 0),
        203 connect => k.sys_connect(a[0], a[1], a[2]),
        204 getsockname => k.sys_sockname(a[0], a[1], a[2], false),
        205 getpeername => k.sys_sockname(a[0], a[1], a[2], true),
        206 sendto => k.sys_sendto(a[0], a[1], a[2], a[3], a[4], a[5]),
        207 recvfrom => k.sys_recvfrom(a[0], a[1], a[2], a[3], a[4], a[5]),
        208 setsockopt => k.sys_setsockopt(a[0], a[1], a[2], a[3], a[4]),
        209 getsockopt => k.sys_getsockopt(a[0], a[1], a[2], a[3], a[4]),
        210 shutdown => k.sys_shutdown(a[0], a[1]),
        211 sendmsg => k.sys_sendmsg(a[0], a[1], a[2]),
        212 recvmsg => k.sys_recvmsg(a[0], a[1], a[2]),
        242 accept4 => k.sys_accept(a[0], a[1], a[2], a[3] as u32),
        243 recvmmsg => { if a[4] != 0 { k.get_ts(a[4])?; } k.sys_mmsg(a[0], a[1], a[2], a[3], false) },
        269 sendmmsg => k.sys_mmsg(a[0], a[1], a[2], a[3], true),
        // declined on purpose; callers fall back
        293 rseq => Err(Errno::ENOSYS),
        270 process_vm_readv => k.sys_process_vm_readv(a),
        437 openat2 => Err(Errno::ENOSYS),
        425 io_uring_setup => Err(Errno::ENOSYS),
        117 ptrace => k.sys_ptrace(a[0], a[1], a[2], a[3]),
        277 seccomp => k.sys_seccomp(a[0], a[1], a[2]),
        97 unshare => k.sys_unshare(a[0]),
        58 vhangup => Err(Errno::EPERM),
        89 acct => Err(Errno::EPERM),
        213 readahead => {
            // Files are in memory already.
            let f = k.file(a[0])?.1;
            if crate::vfs::no_read(f.flags) || matches!(f.kind, FileKind::Path(_)) { return Err(Errno::EBADF) }
            if a[2] as i64 <= -1 { return Err(Errno::EINVAL) }
            if f.kind == FileKind::Reg { Ok(0) } else { Err(Errno::EINVAL) }
        },
        268 setns => Err(Errno::EPERM),
        142 reboot => Err(Errno::EPERM),
    }

    /// ESPIPE for a place (not -1) in what has none; whether it is a file.
    fn seekable(&self, f: u32, at: u64) -> Result<bool, Errno> {
        let k = &self.m.files.get(f).ok_or(Errno::EBADF)?.kind;
        if at != u64::MAX
            && matches!(k, FileKind::Pipe(..) | FileKind::Sock(_) | FileKind::Epoll(_) | FileKind::Event(_) | FileKind::Timer(_))
        {
            return Err(Errno::ESPIPE);
        }
        Ok(*k == FileKind::Reg)
    }
    fn xattr_name(&mut self, name: u64) -> Result<Vec<u8>, Errno> {
        let n = self.get_str(name, 256, Errno::ERANGE)?;
        if n.is_empty() {
            return Err(Errno::ERANGE);
        }
        Ok(n)
    }
    /// A descriptor that is only a place (O_PATH) is none here.
    fn xattr_file(&mut self, fd: u64) -> Result<(), Errno> {
        match self.file(fd)?.1.kind {
            FileKind::Path(_) => Err(Errno::EBADF),
            _ => Ok(()),
        }
    }
    /// The name and the value in the arguments of setxattr.
    fn new_xattr(&mut self, a: &[u64; 6]) -> Result<(Vec<u8>, Vec<u8>), Errno> {
        if a[4] as u32 & !3 != 0 {
            return Err(Errno::EINVAL);
        }
        let n = self.xattr_name(a[1])?;
        if a[3] > 65536 {
            return Err(Errno::E2BIG);
        }
        let mut v = vec![0; a[3] as usize];
        self.get(a[2], &mut v)?;
        Ok((n, v))
    }
    /// Setting an attribute to `new` or removing one. None can be kept, but as on Linux whoever has no right to the names of the kernel,
    /// `security.` and `trusted.`, hears that first.
    fn write_xattr(&mut self, n: &[u8], new: Option<&[u8]>) -> Res {
        if n == b"security.capability" {
            // Revision 2 or 3 of the structure, each with its own size.
            if new.is_some_and(|v| !matches!((v.len(), v.get(3)), (20, Some(2)) | (24, Some(3)))) {
                return Err(Errno::EINVAL);
            }
            self.need(snowglob_fs::cap::SETFCAP)?;
        } else if n.starts_with(b"security.") || n.starts_with(b"trusted.") {
            self.need_in(0, snowglob_fs::cap::SYS_ADMIN)?;
        }
        match no_xattr(n) {
            Errno::ENODATA if new.is_some() => Err(Errno::ENOTSUP),
            e => Err(e),
        }
    }
    fn random(&mut self, va: u64, len: u64) -> Res {
        let all = len.min(i32::MAX as u64);
        if self.did() == 0 {
            self.note_random(all);
        }
        let (va, len) = (va.wrapping_add(self.did()), all.saturating_sub(self.did()).min(crate::io::STEP));
        let mut done = 0;
        let mut b = [0u8; 256];
        while done < len {
            let n = (len - done).min(256) as usize;
            self.m.rng.fill(&mut b[..n]);
            match self.put(va.wrapping_add(done), &b[..n]) {
                Err(e) if done == 0 => return Err(e),
                Err(_) => break,
                Ok(()) => done += n as u64,
            }
        }
        self.cpu.icount += done >> crate::kern::COPY_SHIFT;
        self.copied(done, all)
    }

    #[cold]
    pub fn count(&mut self, nr: u64, a: [u64; 6], r: &Res, ns: u64) {
        let mut name = if Self::name(nr) == "?" { format!("sys_{nr}") } else { Self::name(nr).to_string() };
        let e = match r {
            Ok(_) => 0,
            Err(BLOCK) => {
                name += " <blocks>";
                0
            }
            Err(DONE) => {
                name += " <done>";
                0
            }
            Err(e) => e.0,
        };
        if nr == 98 {
            name += &format!(" op {}", a[1] & 127)
        }
        if e != 0 && matches!(nr, 29 | 167 | 208 | 209 | 233 | 25) {
            name += &format!(" {:#x} {:#x}", a[1], if nr == 167 { a[0] } else { a[2] })
        }
        let mut c = crate::CALLS.lock().unwrap();
        let x = c.entry((name, e)).or_default();
        *x = (x.0 + 1, x.1 + ns);
    }
    #[cold]
    pub fn trace_call(&mut self, tid: u32, nr: u64, a: [u64; 6], r: &Res) {
        let mut s = format!("[{tid}] {}(", if Self::name(nr) == "?" { format!("sys_{nr}") } else { Self::name(nr).into() });
        for (i, v) in a.iter().enumerate() {
            let path = matches!(
                (nr, i),
                (33..=38 | 48 | 53 | 54 | 56 | 78 | 79 | 88 | 291 | 439 | 276, 1)
                    | (37 | 38 | 276, 3)
                    | (36, 2)
                    | (36 | 43 | 45 | 49 | 221, 0)
            );
            let sep = if i > 0 { ", " } else { "" };
            let text = if path && self.m.cur == tid { self.get_path(*v).ok() } else { None };
            s += &match text {
                Some(p) => format!("{sep}{:?}", String::from_utf8_lossy(&p)),
                None if *v < 4096 || (*v as i64) > -4096 && (*v as i64) < 0 => format!("{sep}{}", *v as i64),
                None => format!("{sep}{v:#x}"),
            };
        }
        let r = match r {
            Ok(v) if *v < 4096 => v.to_string(),
            Ok(v) => format!("{v:#x}"),
            Err(BLOCK) => "<blocks>".into(),
            Err(DONE) => "<done>".into(),
            Err(e) => format!("{e}"),
        };
        eprintln!("{s}) = {r}");
    }
}

/// One buffer of the caller. Linux looks first whether all of it can be memory of a program at all.
pub fn user(va: u64, len: u64) -> Result<Iov, Errno> {
    va.checked_add(len).filter(|&e| len == 0 || e <= snowglob_flurry::VA_LIMIT).ok_or(Errno::EFAULT)?;
    Ok(Iov::one(va, len))
}
fn offset(at: u64) -> Result<(), Errno> {
    if at > i64::MAX as u64 {
        Err(Errno::EINVAL)
    } else {
        Ok(())
    }
}
/// There are no extended attributes: every name is absent, unknown namespaces are refused.
fn no_xattr(n: &[u8]) -> Errno {
    if [&b"user."[..], b"trusted.", b"security."].contains(&n) {
        return Errno::EINVAL;
    }
    let known = [&b"user."[..], b"trusted.", b"security.", b"system.posix_acl_"].iter().any(|p| n.starts_with(p));
    if known {
        Errno::ENODATA
    } else {
        Errno::ENOTSUP
    }
}
