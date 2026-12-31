//! POSIX message queues: named, with priorities, living in an IPC namespace. What guests put in them is memory of the
//! machine, counted like the bytes of pipes and System V queues. A queue outlives the descriptors that opened it until
//! `mq_unlink`; then it goes when the last one closes.
use crate::guest::Reach;
use snowglob_fs::{cap, Errno};

use crate::kern::{Res, K};
use crate::state::*;
use crate::vfs::{O_CLOEXEC, O_CREAT, O_EXCL, O_NONBLOCK};

/// Limits, as Linux's /proc/sys/fs/mqueue/ says by default.
const MAX_MSGS: i64 = 10;
const MAX_MSGSIZE: i64 = 8192;
const MAX_QUEUES: usize = 256;
const DFLT_MSGS: i64 = 10;
const DFLT_MSGSIZE: i64 = 8192;
/// struct mq_attr: four longs.
const ATTR_LEN: usize = 32;
/// sigev_notify as the kernel reads it: 0 is a signal, 1 is none, 4 is a thread's.
const SIGEV_SIGNAL: u32 = 0;
const SIGEV_NONE: u32 = 1;
const SIGEV_THREAD_ID: u32 = 4;
/// si_code of a notification from a message queue.
const SI_MESGQ: i32 = -3;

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
    /// Read a queue name. glibc strips the leading slash before the call; a direct call may keep it. No other slash is allowed.
    fn mq_name(&mut self, at: u64) -> Result<Vec<u8>, Errno> {
        let n = self.get_str(at, 255, Errno::ENAMETOOLONG)?;
        let n = if n.first() == Some(&b'/') { &n[1..] } else { &n[..] };
        if n.is_empty() || n.contains(&b'/') {
            return Err(Errno::EINVAL);
        }
        Ok(n.to_vec())
    }
    /// The queue a descriptor points at, and whether the caller may use it as `want` says: 4 to read, 2 to write.
    fn mq_find(&self, fd: u64, want: u32) -> Result<(u32, &PosixMsgQ), Errno> {
        let f = self.file(fd)?.1;
        let FileKind::PosixMsgQ(q) = f.kind else { return Err(Errno::EBADF) };
        let queue = self.m.posix_msgqs.get(q).ok_or(Errno::EBADF)?;
        let c = self.creds().cred();
        let shift = if c.uid == queue.uid {
            6
        } else if c.in_group(queue.gid) {
            3
        } else {
            0
        };
        if self.capable_in(self.mq_ns_user(), cap::IPC_OWNER) || queue.mode >> shift & want == want {
            Ok((q, queue))
        } else {
            Err(Errno::EACCES)
        }
    }
    /// Look a queue up by name in the caller's IPC namespace.
    fn mq_by_name(&self, name: &[u8]) -> Option<(u32, &PosixMsgQ)> {
        let ns = self.mq_ns();
        self.m.posix_msgqs.iter().find(|(_, q)| q.ns == ns && !q.unlinked && q.name == name)
    }
    /// struct mq_attr from the caller.
    fn get_mq_attr(&mut self, at: u64) -> Result<(i64, i64, i64, i64), Errno> {
        let mut b = [0u8; ATTR_LEN];
        self.get(at, &mut b)?;
        let l = |o: usize| i64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        Ok((l(0), l(8), l(16), l(24)))
    }
    /// struct mq_attr to the caller.
    fn put_mq_attr(&mut self, at: u64, flags: i64, maxmsg: i64, msgsize: i64, curmsgs: i64) -> Result<(), Errno> {
        let mut b = [0u8; ATTR_LEN];
        for (o, v) in [(0, flags), (8, maxmsg), (16, msgsize), (24, curmsgs)] {
            b[o..o + 8].copy_from_slice(&v.to_le_bytes());
        }
        self.put(at, &b)
    }
    /// Whether the descriptor is non-blocking.
    fn mq_nonblock(&self, fd: u64) -> bool {
        self.file(fd).is_ok_and(|(_, f)| f.flags & O_NONBLOCK != 0)
    }

    // ---- the calls ----

    pub fn sys_mq_open(&mut self, name: u64, oflag: u64, mode: u64, attr: u64) -> Res {
        let name = self.mq_name(name)?;
        let oflag = oflag as u32;
        let accmode = oflag & 3;
        if oflag & !(3 | O_CREAT | O_EXCL | O_NONBLOCK | O_CLOEXEC) != 0 {
            return Err(Errno::EINVAL);
        }
        let ns = self.mq_ns();
        if let Some((q, queue)) = self.mq_by_name(&name) {
            if oflag & (O_CREAT | O_EXCL) == O_CREAT | O_EXCL {
                return Err(Errno::EEXIST);
            }
            let c = self.creds().cred();
            let want = match accmode {
                0 => 4, // O_RDONLY
                1 => 2, // O_WRONLY
                _ => 6, // O_RDWR
            };
            let shift = if c.uid == queue.uid {
                6
            } else if c.in_group(queue.gid) {
                3
            } else {
                0
            };
            if !self.capable_in(self.mq_ns_user(), cap::IPC_OWNER) && queue.mode >> shift & want != want {
                return Err(Errno::EACCES);
            }
            if let Some(queue) = self.m.posix_msgqs.get_mut(q) {
                queue.refs += 1;
            }
            let flags = accmode | oflag & (O_NONBLOCK | O_CLOEXEC);
            return self.new_obj(FileKind::PosixMsgQ(q), flags, oflag & O_CLOEXEC != 0);
        }
        if oflag & O_CREAT == 0 {
            return Err(Errno::ENOENT);
        }
        if self.m.posix_msgqs.iter().filter(|(_, q)| q.ns == ns && !q.unlinked).count() >= MAX_QUEUES {
            return Err(Errno::ENOSPC);
        }
        let (mut max_msgs, mut max_msgsize) = (DFLT_MSGS, DFLT_MSGSIZE);
        if attr != 0 {
            let (_, a_maxmsg, a_msgsize, _) = self.get_mq_attr(attr)?;
            if a_maxmsg <= 0 || a_msgsize <= 0 {
                return Err(Errno::EINVAL);
            }
            let user = self.mq_ns_user();
            if a_maxmsg > MAX_MSGS && !self.capable_in(user, cap::SYS_RESOURCE) {
                return Err(Errno::EINVAL);
            }
            if a_msgsize > MAX_MSGSIZE && !self.capable_in(user, cap::SYS_RESOURCE) {
                return Err(Errno::EINVAL);
            }
            (max_msgs, max_msgsize) = (a_maxmsg.min(i32::MAX as i64), a_msgsize.min(i32::MAX as i64));
        }
        let c = self.creds().cred().clone();
        let now = self.wall() / 1_000_000_000;
        let q = PosixMsgQ {
            name,
            ns,
            uid: c.uid,
            gid: c.gid,
            mode: mode as u32 & 0o777,
            msgs: Default::default(),
            bytes: 0,
            max_msgs,
            max_msgsize,
            notify: None,
            notify_pid: 0,
            times: (0, 0, now),
            unlinked: false,
            refs: 1,
        };
        let id = self.m.posix_msgqs.insert(q);
        let flags = accmode | oflag & (O_NONBLOCK | O_CLOEXEC);
        match self.new_obj(FileKind::PosixMsgQ(id), flags, oflag & O_CLOEXEC != 0) {
            Ok(fd) => Ok(fd),
            Err(e) => {
                self.m.posix_msgqs.remove(id);
                Err(e)
            }
        }
    }

    pub fn sys_mq_unlink(&mut self, name: u64) -> Res {
        let name = self.mq_name(name)?;
        let Some((id, _)) = self.mq_by_name(&name) else { return Err(Errno::ENOENT) };
        let c = self.creds().cred().clone();
        let user = self.mq_ns_user();
        {
            let q = self.m.posix_msgqs.get(id).ok_or(Errno::ENOENT)?;
            if !self.capable_in(user, cap::SYS_ADMIN) && c.uid != q.uid && !self.capable_in(user, cap::IPC_OWNER) {
                return Err(Errno::EACCES);
            }
        }
        let now = self.wall() / 1_000_000_000;
        let gone = {
            let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::ENOENT)?;
            q.unlinked = true;
            q.times.2 = now;
            q.refs == 0
        };
        if gone {
            self.m.posix_msgqs.remove(id);
            self.m.wake(Chan::MqR(id));
            self.m.wake(Chan::MqW(id));
        }
        Ok(0)
    }

    pub fn sys_mq_timedsend(&mut self, fd: u64, msg: u64, len: u64, prio: u64, abs_timeout: u64) -> Res {
        if prio > 32768 {
            return Err(Errno::EINVAL);
        }
        self.timeout(|k| k.abs_timeout(abs_timeout, true))?;
        let nonblock = self.mq_nonblock(fd);
        let (id, max_msgs, max_msgsize, cur_bytes, cur_msgs) = {
            let (id, q) = self.mq_find(fd, 2)?;
            (id, q.max_msgs, q.max_msgsize, q.bytes, q.msgs.len())
        };
        if len as i64 > max_msgsize {
            return Err(Errno::EMSGSIZE);
        }
        if cur_msgs as i64 >= max_msgs {
            if nonblock || self.timed_out() {
                return Err(Errno::EAGAIN);
            }
            return Err(self.block_on(Chan::MqW(id)));
        }
        self.m.weigh();
        if !self.m.message_fits(len as usize, cur_bytes) {
            return Err(Errno::ENOMEM);
        }
        let mut b = vec![0u8; len as usize];
        self.get(msg, &mut b)?;
        let now = self.wall() / 1_000_000_000;
        let notify = {
            let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::EBADF)?;
            q.bytes += b.len();
            let at = q.msgs.iter().position(|(p, _)| *p < prio as u32).unwrap_or(q.msgs.len());
            q.msgs.insert(at, (prio as u32, b));
            q.times.0 = now;
            if q.msgs.len() == 1 {
                q.notify.take()
            } else {
                None
            }
        };
        self.m.wake(Chan::MqR(id));
        if let Some((sig, val, tid)) = notify {
            let pid = self.m.posix_msgqs.get(id).map_or(0, |q| q.notify_pid);
            if pid != 0 && sig > 0 {
                let (sender, uid) = (self.pid(), self.creds().cred().uid);
                self.m.send_sig(pid, if tid == 0 { None } else { Some(tid) }, SigInfo { sig, code: SI_MESGQ, pid: sender, uid, val });
            }
        }
        Ok(0)
    }

    pub fn sys_mq_timedreceive(&mut self, fd: u64, msg: u64, len: u64, prio: u64, abs_timeout: u64) -> Res {
        self.timeout(|k| k.abs_timeout(abs_timeout, true))?;
        let nonblock = self.mq_nonblock(fd);
        let (id, max_msgsize, empty) = {
            let (id, q) = self.mq_find(fd, 4)?;
            (id, q.max_msgsize, q.msgs.is_empty())
        };
        if (len as i64) < max_msgsize {
            return Err(Errno::EMSGSIZE);
        }
        if empty {
            if nonblock || self.timed_out() {
                return Err(Errno::EAGAIN);
            }
            return Err(self.block_on(Chan::MqR(id)));
        }
        let now = self.wall() / 1_000_000_000;
        let (p, data) = {
            let q = self.m.posix_msgqs.get_mut(id).ok_or(Errno::EBADF)?;
            let (p, data) = q.msgs.pop_front().expect("not empty");
            q.bytes = q.bytes.saturating_sub(data.len());
            q.times.1 = now;
            (p, data)
        };
        if prio != 0 {
            self.put_u32(prio, p)?;
        }
        self.put(msg, &data)?;
        self.m.wake(Chan::MqW(id));
        Ok(data.len() as u64)
    }

    pub fn sys_mq_notify(&mut self, fd: u64, notification: u64) -> Res {
        let (id, _) = self.mq_find(fd, 4)?;
        if notification == 0 {
            if let Some(q) = self.m.posix_msgqs.get_mut(id) {
                q.notify = None;
                q.notify_pid = 0;
            }
            return Ok(0);
        }
        self.get_n::<64>(notification)?;
        let val = self.get_u64(notification)?;
        let sig = self.get_u32(notification.wrapping_add(8))? as i32;
        let notify = self.get_u32(notification.wrapping_add(12))?;
        let tid = match notify {
            SIGEV_SIGNAL => {
                if !(0..=64).contains(&sig) {
                    return Err(Errno::EINVAL);
                }
                0
            }
            SIGEV_NONE => {
                if let Some(q) = self.m.posix_msgqs.get_mut(id) {
                    q.notify = None;
                    q.notify_pid = 0;
                }
                return Ok(0);
            }
            SIGEV_THREAD_ID => {
                if !(0..=64).contains(&sig) {
                    return Err(Errno::EINVAL);
                }
                let t = self.get_u32(notification.wrapping_add(16))?;
                let t = self.rp(t).map_err(|_| Errno::EINVAL)?;
                if !self.proc().threads.contains(&t) {
                    return Err(Errno::EINVAL);
                }
                t
            }
            _ => return Err(Errno::EINVAL),
        };
        let pid = self.pid();
        if self.m.posix_msgqs.get(id).is_some_and(|q| q.notify.is_some() && q.notify_pid != pid) {
            return Err(Errno::EBUSY);
        }
        if let Some(q) = self.m.posix_msgqs.get_mut(id) {
            q.notify = if sig == 0 { None } else { Some((sig, val, tid)) };
            q.notify_pid = pid;
        }
        Ok(0)
    }

    pub fn sys_mq_getsetattr(&mut self, fd: u64, newattr: u64, oldattr: u64) -> Res {
        let (_, q) = self.mq_find(fd, 0)?;
        let (max_msgs, max_msgsize, curmsgs) = (q.max_msgs, q.max_msgsize, q.msgs.len() as i64);
        let nonblock = self.mq_nonblock(fd);
        if oldattr != 0 {
            let flags = if nonblock { O_NONBLOCK as i64 } else { 0 };
            self.put_mq_attr(oldattr, flags, max_msgs, max_msgsize, curmsgs)?;
        }
        if newattr != 0 {
            let (new_flags, _, _, _) = self.get_mq_attr(newattr)?;
            if new_flags & !(O_NONBLOCK as i64) != 0 {
                return Err(Errno::EINVAL);
            }
            let id = self.fd(fd)?;
            if let Some(f) = self.m.files.get_mut(id) {
                f.flags = f.flags & !O_NONBLOCK | new_flags as u32 & O_NONBLOCK;
            }
        }
        Ok(0)
    }
}
