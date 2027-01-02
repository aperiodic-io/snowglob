//! POSIX message queues: named, with priorities, living in an IPC namespace, with the errnos and checks of Linux's
//! `ipc/mqueue.c`. What guests put in them is memory of the machine, counted like the bytes of pipes and System V queues,
//! and each queue is charged to the RLIMIT_MSGQUEUE of the user who made it. A queue outlives the descriptors that opened
//! it until `mq_unlink`, or until its namespace is gone; then it goes when the last one closes.
use crate::guest::Reach;
use snowglob_fs::{cap, Errno, Kind, Stat};

use crate::kern::{Machine, Res, K};
use crate::net::MSG_COST;
use crate::state::*;
use crate::vfs::{O_ACCMODE, O_APPEND, O_CREAT, O_EXCL, O_NONBLOCK, O_RDWR, O_WRONLY};
use crate::Pid;

/// Limits, as Linux's /proc/sys/fs/mqueue/ says by default.
const MSG_MAX: i64 = 10;
const MSGSIZE_MAX: i64 = 8192;
const QUEUES_MAX: usize = 256;
/// What not even CAP_SYS_RESOURCE goes beyond.
pub(crate) const HARD_MSGMAX: i64 = 65536;
pub(crate) const HARD_MSGSIZEMAX: i64 = 16 << 20;
/// Priorities are below this.
pub(crate) const PRIO_MAX: u32 = 32768;
/// struct mq_attr: eight longs, of which four are used.
const ATTR_LEN: usize = 64;
/// sigev_notify as the kernel reads it: 0 is a signal, 1 is none, 2 is a cookie sent to a netlink socket (SIGEV_THREAD,
/// which glibc builds on one: the socket's number in sigev_signo, the cookie in sigev_value.sival_ptr).
pub(crate) const SIGEV_SIGNAL: u32 = 0;
pub(crate) const SIGEV_NONE: u32 = 1;
pub(crate) const SIGEV_THREAD: u32 = 2;
/// si_code of a notification from a message queue.
const SI_MESGQ: i32 = -3;
/// RLIMIT_MSGQUEUE.
const RLIMIT: usize = 12;
/// What `fstat` says is its size.
pub(crate) const FILE_SIZE: u64 = 80;

/// What a queue of these limits counts for against RLIMIT_MSGQUEUE, as Linux computes it: all it could hold, a message
/// header each, and a node for each priority.
fn charge(max_msgs: i64, max_msgsize: i64) -> u64 {
    let n = max_msgs as u64;
    n.saturating_mul(max_msgsize as u64).saturating_add(n * 48 + n.min(PRIO_MAX as u64) * 48)
}

impl PosixMsgQ {
    /// What `fstat` says of the queue at `id`: all descriptors of it are one inode.
    pub(crate) fn stat(&self, id: u32) -> Stat {
        let t = self.times.2 as i64 * 1_000_000_000;
        Stat {
            // Apart from the numbers of pipes, sockets and other files without a name.
            ino: id as u64 | 1 << 42 | 1 << 40,
            kind: Kind::File,
            mode: self.mode,
            nlink: !self.unlinked as u32,
            uid: self.uid,
            gid: self.gid,
            rdev: 0,
            size: FILE_SIZE,
            pages: 0,
            atime: t,
            mtime: t,
            ctime: t,
        }
    }
    /// Whether this could be a queue that the calls made; a saved machine is not believed.
    pub(crate) fn sound(&self) -> bool {
        (1..=255).contains(&self.name.len())
            && !self.name.contains(&b'/')
            && self.mode <= 0o7777
            && (1..=HARD_MSGMAX).contains(&self.max_msgs)
            && (1..=HARD_MSGSIZEMAX).contains(&self.max_msgsize)
            && self.msgs.len() <= self.max_msgs as usize
            && self.msgs.iter().all(|(p, d)| *p < PRIO_MAX && d.len() <= self.max_msgsize as usize)
            && self.msgs.iter().zip(self.msgs.iter().skip(1)).all(|(a, b)| a.0 >= b.0)
            && Some(self.bytes) == self.msgs.iter().try_fold(0usize, |n, m| n.checked_add(m.1.len()))
            && (!self.unlinked || self.refs > 0)
            && match self.notify {
                None => self.notify_pid == 0,
                Some(MqNotify::Signal(sig, _)) => (0..=64).contains(&sig) && self.notify_pid != 0,
                Some(MqNotify::NoNotify) => self.notify_pid != 0,
                Some(MqNotify::Thread(_, serial, _)) => serial != 0 && self.notify_pid != 0,
            }
    }
}

impl Machine {
    /// A process closed a descriptor of `file`: if it is of a queue that it asked to hear from, that ends, as on Linux.
    pub(crate) fn mq_flush(&mut self, pid: Pid, file: u32) {
        let Some(&FileKind::PosixMsgQ(id)) = self.files.get(file).map(|f| &f.kind) else { return };
        if self.posix_msgqs.get(id).is_some_and(|q| q.notify_pid == pid) {
            let thread = self.posix_msgqs.get(id).and_then(|q| match q.notify {
                Some(MqNotify::Thread(sock, serial, cookie)) => Some((sock, serial, cookie)),
                _ => None,
            });
            if let Some((sock, serial, cookie)) = thread {
                self.mq_notify_socket(sock, serial, &cookie, 2);
            }
            if let Some(q) = self.posix_msgqs.get_mut(id) {
                (q.notify, q.notify_pid) = (None, 0);
            }
        }
    }
    /// The process runs another program now, which asked for nothing: the slot stays taken until the next message into an
    /// empty queue, and no signal comes, as on Linux.
    pub(crate) fn mq_exec(&mut self, pid: Pid) {
        for id in self.posix_msgqs.iter().filter(|q| q.1.notify_pid == pid).map(|q| q.0).collect::<Vec<_>>() {
            if let Some(q) = self.posix_msgqs.get_mut(id) {
                q.notify = q.notify.map(|n| match n {
                    MqNotify::Signal(_, _) => MqNotify::Signal(0, 0),
                    other => other,
                });
            }
        }
    }
    /// The queue is gone, or nobody can reach it any more.
    pub(crate) fn mq_remove(&mut self, id: u32) {
        self.posix_msgqs.remove(id);
        self.mq_wake(id);
    }
    fn mq_wake(&mut self, id: u32) {
        self.wake(Chan::MqR(id));
        self.wake(Chan::MqRecv(id));
        self.wake(Chan::MqW(id));
    }
    /// Send a cookie to a netlink socket, as Linux does for SIGEV_THREAD: the message goes into the socket's own queue,
    /// with the last byte set to `status` (1: a message arrived, 2: the registration was removed). A socket gone or
    /// reused since the registration is left alone.
    pub(crate) fn mq_notify_socket(&mut self, sock: u32, serial: u64, cookie: &[u8; 32], status: u8) {
        let Some(s) = self.socks.get(sock) else { return };
        if s.serial != serial || s.family != crate::netlink::NETLINK {
            return;
        }
        self.weigh();
        if !self.message_fits(cookie.len(), self.socks.get(sock).map_or(0, |s| s.rq_bytes)) {
            return;
        }
        let mut data = cookie.to_vec();
        data[31] = status;
        let s = self.socks.get_mut(sock).unwrap();
        s.rq_bytes += data.len() + MSG_COST;
        s.rq.push_back(Msg { data, from: Addr::None, files: vec![], cred: (0, 0, 0), way: Default::default(), owner: (0, 0) });
        s.rgen += 1;
        self.wake(Chan::SockR(sock));
    }
}

impl K<'_> {
    /// The IPC namespace of the caller.
    fn mq_ns(&self) -> u32 {
        self.proc().ns.ipc
    }
    /// The user namespace that owns the caller's IPC namespace, for capability checks.
    fn mq_ns_user(&self) -> u32 {
        let ns = self.mq_ns();
        self.m.ipcs.get(ns).map_or(0, |n| n.user)
    }
    /// Read a queue name, with the errnos of Linux's lookup of one name. The C library strips the leading slash before the
    /// call, so a slash that arrives here is one too many.
    fn mq_name(&mut self, at: u64) -> Result<Vec<u8>, Errno> {
        let n = self.get_path(at)?;
        match &n[..] {
            b"" => Err(Errno::ENOENT),
            b"." | b".." => Err(Errno::EACCES),
            _ if n.contains(&b'/') => Err(Errno::EACCES),
            _ if n.len() > 255 => Err(Errno::ENAMETOOLONG),
            _ => Ok(n),
        }
    }
    /// The queue of an open file.
    fn mq_of(&self, fd: u64) -> Result<(u32, &PosixMsgQ, u32), Errno> {
        let f = self.file(fd)?.1;
        let FileKind::PosixMsgQ(q) = f.kind else { return Err(Errno::EBADF) };
        Ok((q, self.m.posix_msgqs.get(q).ok_or(Errno::EBADF)?, f.flags))
    }
    /// Whether the caller may open the queue with access mode `acc`. The mode of the queue counts only when it is opened;
    /// afterwards the access mode of the descriptor does.
    fn mq_permit(&self, q: &PosixMsgQ, acc: u32) -> Result<(), Errno> {
        if acc == O_ACCMODE {
            return Err(Errno::EINVAL);
        }
        let want = [4, 2, 6][acc as usize];
        let c = self.files_as();
        let shift = if c.uid == q.uid {
            6
        } else if c.in_group(q.gid) {
            3
        } else {
            0
        };
        // As for a file: a capability counts only over an owner and group that the caller's user namespace knows.
        let s = q.stat(0);
        if q.mode >> shift & want == want || c.has_over(cap::DAC_OVERRIDE, &s) || want == 4 && c.has_over(cap::DAC_READ_SEARCH, &s) {
            Ok(())
        } else {
            Err(Errno::EACCES)
        }
    }
    /// One more open file of the queue, if the caller may have it.
    pub(crate) fn mq_reopen(&mut self, id: u32, acc: u32) -> Result<(), Errno> {
        self.mq_permit(self.m.posix_msgqs.get(id).ok_or(Errno::ENOENT)?, acc)?;
        let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::ENOENT)?;
        q.refs = q.refs.checked_add(1).ok_or(Errno::ENFILE)?;
        Ok(())
    }
    /// Look a queue up by name in the caller's IPC namespace.
    fn mq_by_name(&self, name: &[u8]) -> Option<(u32, &PosixMsgQ)> {
        let ns = self.mq_ns();
        self.m.posix_msgqs.iter().find(|(_, q)| q.ns == ns && !q.unlinked && q.name == name)
    }
    /// struct mq_attr from the caller: flags, maxmsg, msgsize.
    fn get_mq_attr(&mut self, at: u64) -> Result<(i64, i64, i64), Errno> {
        let mut b = [0u8; ATTR_LEN];
        self.get(at, &mut b)?;
        let l = |o: usize| i64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        Ok((l(0), l(8), l(16)))
    }

    // ---- the calls ----

    pub fn sys_mq_open(&mut self, name: u64, oflag: u64, mode: u64, attr: u64) -> Res {
        let attr = if attr != 0 { Some(self.get_mq_attr(attr)?) } else { None };
        let name = self.mq_name(name)?;
        // Other flags, O_TRUNC among them, mean nothing here, as on Linux.
        let oflag = oflag as u32;
        let flags = oflag & (O_ACCMODE | O_NONBLOCK | O_APPEND);
        if let Some((q, _)) = self.mq_by_name(&name) {
            if oflag & (O_CREAT | O_EXCL) == O_CREAT | O_EXCL {
                return Err(Errno::EEXIST);
            }
            self.mq_reopen(q, oflag & O_ACCMODE)?;
            return self.new_obj(FileKind::PosixMsgQ(q), flags, true);
        }
        if oflag & O_CREAT == 0 {
            return Err(Errno::ENOENT);
        }
        let ns = self.mq_ns();
        // Queues of all namespaces together are memory of the machine: a short message always fits an empty one.
        if self.m.no_more_queues() {
            return Err(Errno::ENFILE);
        }
        // Unlinked queues count until they are gone.
        if self.m.posix_msgqs.iter().filter(|(_, q)| q.ns == ns).count() >= QUEUES_MAX {
            return Err(Errno::ENOSPC);
        }
        let (mut max_msgs, mut max_msgsize) = (MSG_MAX, MSGSIZE_MAX);
        if let Some((_, msgs, size)) = attr {
            let may = self.capable_in(0, cap::SYS_RESOURCE);
            let (top_msgs, top_size) = if may { (HARD_MSGMAX, HARD_MSGSIZEMAX) } else { (MSG_MAX, MSGSIZE_MAX) };
            if !(1..=top_msgs).contains(&msgs) || !(1..=top_size).contains(&size) {
                return Err(Errno::EINVAL);
            }
            (max_msgs, max_msgsize) = (msgs, size);
        }
        // RLIMIT_MSGQUEUE, one sum for each real user over the queues it made: what is gone is no longer in it.
        let payer = self.creds().ruid();
        let used = self.m.posix_msgqs.iter().filter(|q| q.1.payer == payer);
        let used = used.fold(0u64, |n, (_, q)| n.saturating_add(charge(q.max_msgs, q.max_msgsize)));
        let limit = self.proc().rlimits.get(RLIMIT).map_or(u64::MAX, |r| r.0);
        if used.saturating_add(charge(max_msgs, max_msgsize)) > limit {
            return Err(Errno::EMFILE);
        }
        let mode = mode as u32 & 0o7777 & !self.fsc().umask;
        let c = self.files_as();
        let (uid, gid) = (c.uid, c.gid);
        let q = PosixMsgQ {
            name,
            ns,
            uid,
            gid,
            mode,
            msgs: Default::default(),
            bytes: 0,
            max_msgs,
            max_msgsize,
            notify: None,
            notify_pid: 0,
            times: (0, 0, self.wall() / 1_000_000_000),
            unlinked: false,
            refs: 1,
            payer,
            gens: (0, 0),
        };
        let id = self.m.posix_msgqs.insert(q);
        self.new_obj(FileKind::PosixMsgQ(id), flags, true).inspect_err(|_| self.m.mq_remove(id))
    }

    pub fn sys_mq_unlink(&mut self, name: u64) -> Res {
        let name = self.mq_name(name)?;
        let Some((id, q)) = self.mq_by_name(&name) else { return Err(Errno::ENOENT) };
        // As in a directory with the sticky bit: the owner of the queue or of the directory, which is who made the
        // namespace.
        let (s, owner, user) = (q.stat(id), q.uid, self.mq_ns_user());
        let dir = self.m.users.get(user).filter(|_| user != 0).map_or(0, |n| n.owner);
        let c = self.files_as();
        if c.uid != owner && c.uid != dir && !c.has_over(cap::FOWNER, &s) {
            return Err(Errno::EPERM);
        }
        let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::ENOENT)?;
        q.unlinked = true;
        if q.refs == 0 {
            self.m.mq_remove(id);
        }
        Ok(0)
    }

    pub fn sys_mq_timedsend(&mut self, fd: u64, msg: u64, len: u64, prio: u64, abs_timeout: u64) -> Res {
        self.timeout(|k| k.abs_timeout(abs_timeout, true))?;
        let prio = prio as u32;
        if prio >= PRIO_MAX {
            return Err(Errno::EINVAL);
        }
        let (id, q, flags) = self.mq_of(fd)?;
        if !matches!(flags & O_ACCMODE, O_WRONLY | O_RDWR) {
            return Err(Errno::EBADF);
        }
        if len > q.max_msgsize as u64 {
            return Err(Errno::EMSGSIZE);
        }
        let len = len as usize;
        let full = q.msgs.len() as i64 >= q.max_msgs;
        let held = q.bytes + q.msgs.len() * MSG_COST;
        if full {
            // Linux takes the message in before it looks for room.
            self.get_n::<1>(msg).map(drop).or_else(|e| if len == 0 { Ok(()) } else { Err(e) })?;
            if flags & O_NONBLOCK != 0 {
                return Err(Errno::EAGAIN);
            }
            if self.timed_out() {
                return Err(Errno::ETIMEDOUT);
            }
            return Err(self.block_on(Chan::MqW(id)));
        }
        self.m.weigh();
        if !self.m.message_fits(len, held) {
            return Err(Errno::ENOMEM);
        }
        let mut b = vec![0u8; len];
        self.get(msg, &mut b)?;
        let now = self.wall() / 1_000_000_000;
        // A receiver that waits takes the message, and nobody else is told. Nor is anybody told about the message of a
        // sender that had to wait: on Linux a receiver moves it in.
        let told = !self.resumed && !self.m.waiters.iter().any(|w| w.0 == Chan::MqRecv(id));
        let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::EBADF)?;
        q.bytes += b.len();
        let at = q.msgs.partition_point(|(p, _)| *p >= prio);
        q.msgs.insert(at, (prio, b));
        q.gens.0 = q.gens.0.wrapping_add(1);
        q.times.2 = now;
        let notify = if told && q.msgs.len() == 1 { q.notify.take().map(|n| (n, std::mem::take(&mut q.notify_pid))) } else { None };
        self.m.wake(Chan::MqR(id));
        self.m.wake(Chan::MqRecv(id));
        if let Some((n, pid)) = notify {
            match n {
                MqNotify::Signal(sig, val) => {
                    // Without a look at whether the sender may signal that process, as Linux: the process asked for it itself.
                    if sig != 0 {
                        let (sender, uid) = (self.pid(), self.creds().ruid());
                        self.m.send_sig(pid, None, SigInfo { sig, code: SI_MESGQ, pid: sender, uid, val });
                    }
                }
                MqNotify::Thread(sock, serial, cookie) => {
                    self.m.mq_notify_socket(sock, serial, &cookie, 1);
                }
                MqNotify::NoNotify => {}
            }
        }
        Ok(0)
    }

    pub fn sys_mq_timedreceive(&mut self, fd: u64, msg: u64, len: u64, prio: u64, abs_timeout: u64) -> Res {
        self.timeout(|k| k.abs_timeout(abs_timeout, true))?;
        let (id, q, flags) = self.mq_of(fd)?;
        if !matches!(flags & O_ACCMODE, 0 | O_RDWR) {
            return Err(Errno::EBADF);
        }
        if len < q.max_msgsize as u64 {
            return Err(Errno::EMSGSIZE);
        }
        if q.msgs.is_empty() {
            if flags & O_NONBLOCK != 0 {
                return Err(Errno::EAGAIN);
            }
            if self.timed_out() {
                return Err(Errno::ETIMEDOUT);
            }
            return Err(self.block_on(Chan::MqRecv(id)));
        }
        let now = self.wall() / 1_000_000_000;
        let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::EBADF)?;
        let (p, data) = q.msgs.pop_front().ok_or(Errno::EAGAIN)?;
        q.bytes = q.bytes.saturating_sub(data.len());
        q.gens.1 = q.gens.1.wrapping_add(1);
        q.times.2 = now;
        // The message is taken whatever becomes of the caller's buffers, so there is room now.
        self.m.wake(Chan::MqW(id));
        if prio != 0 {
            self.put_u32(prio, p)?;
        }
        self.put(msg, &data)?;
        Ok(data.len() as u64)
    }

    pub fn sys_mq_notify(&mut self, fd: u64, notification: u64) -> Res {
        let mut wanted = None;
        if notification != 0 {
            let b = self.get_n::<64>(notification)?;
            let val = u64::from_le_bytes(b[..8].try_into().unwrap());
            let sig = i32::from_le_bytes(b[8..12].try_into().unwrap());
            let how = u32::from_le_bytes(b[12..16].try_into().unwrap());
            wanted = Some(match how {
                SIGEV_SIGNAL if (0..=64).contains(&sig) => MqNotify::Signal(sig, val),
                SIGEV_NONE => MqNotify::NoNotify,
                SIGEV_THREAD => {
                    // glibc puts the number of a netlink socket in sigev_signo and a 32-byte cookie in sigev_value.sival_ptr.
                    // Linux reads the cookie first: a bad one is EFAULT whatever the descriptor is.
                    let mut cookie = [0u8; 32];
                    self.get(val, &mut cookie)?;
                    if sig < 0 {
                        return Err(Errno::EBADF);
                    }
                    // An O_PATH descriptor is none to Linux's fdget: EBADF, not ENOTSOCK.
                    self.not_path(sig as u64)?;
                    let file = self.file(sig as u64)?.1;
                    let FileKind::Sock(sock) = file.kind else { return Err(Errno::ENOTSOCK) };
                    let serial = {
                        let s = self.m.socks.get(sock).ok_or(Errno::EBADF)?;
                        if s.family != crate::netlink::NETLINK {
                            return Err(Errno::EINVAL);
                        }
                        s.serial
                    };
                    MqNotify::Thread(sock, serial, cookie)
                }
                _ => return Err(Errno::EINVAL),
            });
        }
        let (id, q, _) = self.mq_of(fd)?;
        let (taken, mine) = (q.notify.is_some(), q.notify_pid == self.pid());
        match wanted {
            None if !(taken && mine) => return Ok(0),
            Some(_) if taken => return Err(Errno::EBUSY),
            _ => {}
        }
        // Removing a SIGEV_THREAD registration tells the socket, as Linux does with NOTIFY_REMOVED.
        if wanted.is_none() {
            let thread = match q.notify {
                Some(MqNotify::Thread(sock, serial, cookie)) => Some((sock, serial, cookie)),
                _ => None,
            };
            if let Some((sock, serial, cookie)) = thread {
                self.m.mq_notify_socket(sock, serial, &cookie, 2);
            }
        }
        let pid = if wanted.is_some() { self.pid() } else { 0 };
        let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::EBADF)?;
        (q.notify, q.notify_pid) = (wanted, pid);
        Ok(0)
    }

    pub fn sys_mq_getsetattr(&mut self, fd: u64, newattr: u64, oldattr: u64) -> Res {
        let new = if newattr != 0 { Some(self.get_mq_attr(newattr)?.0) } else { None };
        if new.is_some_and(|f| f & !(O_NONBLOCK as i64) != 0) {
            return Err(Errno::EINVAL);
        }
        let (_, q, flags) = self.mq_of(fd)?;
        let old = [(flags & O_NONBLOCK) as i64, q.max_msgs, q.max_msgsize, q.msgs.len() as i64];
        if let Some(new) = new {
            let id = self.fd(fd)?;
            if let Some(f) = self.m.files.get_mut(id) {
                f.flags = f.flags & !O_NONBLOCK | new as u32 & O_NONBLOCK;
            }
        }
        if oldattr != 0 {
            let mut b = [0u8; ATTR_LEN];
            old.iter().enumerate().for_each(|(i, v)| b[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes()));
            self.put(oldattr, &b)?;
        }
        Ok(0)
    }

    /// What `read` of a queue's descriptor gives, as Linux's: what it holds and who is told about the next message.
    pub(crate) fn mq_status(&self, id: u32) -> Result<Vec<u8>, Errno> {
        let q = self.m.posix_msgqs.get(id).ok_or(Errno::EBADF)?;
        let (how, sig) = match q.notify {
            Some(MqNotify::Signal(sig, _)) => (SIGEV_SIGNAL, sig),
            Some(MqNotify::NoNotify) => (SIGEV_NONE, 0),
            Some(MqNotify::Thread(..)) => (SIGEV_THREAD, 0),
            None => (0, 0),
        };
        let pid = if q.notify.is_some() { self.vp(q.notify_pid) } else { 0 };
        let line = format!("QSIZE:{:<10} NOTIFY:{how:<5} SIGNO:{sig:<5} NOTIFY_PID:{pid:<6}\n", q.bytes);
        Ok(line.into_bytes())
    }
}
