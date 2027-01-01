//! Signal-driven I/O: O_ASYNC (F_SETFL) and FIOASYNC on a pipe or a socket, and SIGIO to the owner of F_SETOWN when it
//! becomes readable or writable.
//!
//! As on Linux, the flag and the signal are two things. A file is told only when its kind has signal-driven I/O and the flag was
//! turned on by F_SETFL or FIOASYNC, which puts it into `Machine::fasync`; open(2) with O_ASYNC keeps the flag and tells nobody
//! (open(2), BUGS), and F_SETFL never changes the flag of a kind without it. Who is told, and with what: `tell_owner`.
use crate::kern::Machine;
use crate::kern::K;
use crate::signal::{SIGIO, SI_KERNEL};
use crate::state::{Chan, FileKind, SigInfo};
use crate::vfs::O_ASYNC;
use crate::Errno;

/// The reasons of a SIGIO that F_SETSIG asked for, in `si_code`, and what `si_band` says with them, as poll's bits.
pub const POLL_IN: i32 = 1;
pub const POLL_OUT: i32 = 2;
pub const POLL_HUP: i32 = 6;
fn band(reason: i32) -> u32 {
    match reason {
        POLL_IN => 0x41,   // EPOLLIN | EPOLLRDNORM
        POLL_OUT => 0x304, // EPOLLOUT | EPOLLWRNORM | EPOLLWRBAND
        _ => 0x18,         // EPOLLHUP | EPOLLERR
    }
}

/// What a kind of file does with signal-driven I/O.
#[derive(PartialEq)]
pub enum Kind {
    /// Linux has none for it: F_SETFL leaves the flag as it is, FIOASYNC says ENOTTY.
    None,
    /// Told here as on Linux. /dev/random and /dev/urandom have it too, and Linux tells them nothing once its generator is
    /// ready, which it is from the start here.
    Told,
    /// Linux has it, and it isn't done here: terminals, their masters, inotify and what the host takes in. Turning it on is
    /// refused with EINVAL rather than kept without the signal.
    Refused,
}
impl Machine {
    pub fn fasync_kind(&self, k: &FileKind) -> Kind {
        match k {
            FileKind::Pipe(..) | FileKind::Sock(_) | FileKind::Random => Kind::Told,
            FileKind::Tty(_) | FileKind::Ptm(_) | FileKind::HostOut(..) => Kind::Refused,
            FileKind::Event(e) if self.eventfds.get(*e).is_some_and(|e| e.notes.is_some()) => Kind::Refused,
            _ => Kind::None,
        }
    }
    /// Something happened that `wake` hears of: who has signal-driven I/O on the files it concerns is told. Linux's reasons:
    /// a pipe tells its readers of each write and its writers of each read (pipe_write, pipe_read, pipe_release); a socket tells
    /// of data or a connection (sock_def_readable), of its end in both directions (POLL_HUP), and of room only after a send
    /// found none (SOCKWQ_ASYNC_NOSPACE).
    pub(crate) fn sigio(&mut self, c: Chan) {
        let hits: Vec<(u32, u32, i32)> = self
            .fasync
            .iter()
            .filter_map(|&(id, fd)| {
                let reason = match (c, &self.files.get(id)?.kind) {
                    (Chan::PipeR(p), FileKind::Pipe(q, true, _)) if p == *q => POLL_IN,
                    (Chan::PipeW(p), FileKind::Pipe(q, _, true)) if p == *q => POLL_OUT,
                    (Chan::SockR(s), FileKind::Sock(q)) if s == *q => {
                        let q = self.socks.get(s)?;
                        if q.eof && q.wr_shut {
                            POLL_HUP
                        } else {
                            POLL_IN
                        }
                    }
                    (Chan::SockW(s), FileKind::Sock(q)) if s == *q && self.socks.get(s)?.flag(crate::sockopt::PRIVATE, NOSPACE) => POLL_OUT,
                    _ => return None,
                };
                Some((id, fd, reason))
            })
            .collect();
        for (id, fd, reason) in hits {
            if let (POLL_OUT, Some(FileKind::Sock(s))) = (reason, self.files.get(id).map(|f| &f.kind)) {
                let s = *s;
                if let Some(q) = self.socks.get_mut(s) {
                    q.opts.retain(|o| (o.0, o.1) != (crate::sockopt::PRIVATE, NOSPACE));
                }
            }
            self.tell_owner(id, fd, reason);
        }
    }
    /// SIGIO where Linux sends one and nothing changed for those who wait: a read of a pipe that finds it empty tells its
    /// writers, a write that finds it full its readers.
    pub(crate) fn sigio_only(&mut self, c: Chan) {
        if !self.fasync.is_empty() {
            self.sigio(c);
        }
    }
    /// A send found no room in the socket's buffer: its owner hears when there is room again (Linux's SOCKWQ_ASYNC_NOSPACE).
    pub(crate) fn no_room(&mut self, s: u32) {
        if let Some(q) = self.socks.get_mut(s) {
            q.put_opt(crate::sockopt::PRIVATE, NOSPACE, 1);
        }
    }
    /// send_sigio: the owner of the file, or each process of its group, gets SIGIO, if who set the owner may signal it.
    fn tell_owner(&mut self, id: u32, fd: u32, reason: i32) {
        let Some(f) = self.files.get(id) else { return };
        let (owner, kind, sig, ids) = (f.owner, f.owner_kind, f.sig, f.owner_ids);
        if owner == 0 {
            return;
        }
        let who: Vec<(u32, Option<u32>)> = match kind {
            // A thread.
            0 => self.tasks.get(owner as u32).map(|t| (t.pid, Some(owner as u32))).into_iter().collect(),
            // A process; as on Linux, the number of a thread that leads none reaches nobody.
            1 => self.procs.get(owner as u32).map(|_| (owner as u32, None)).into_iter().collect(),
            _ => self.procs.iter().filter(|(_, p)| p.pgid == owner.unsigned_abs()).map(|(p, _)| (p, None)).collect(),
        };
        let info = if sig == 0 {
            SigInfo { sig: SIGIO, code: SI_KERNEL, ..Default::default() }
        } else {
            // si_band where a sender's pid is, si_fd where the value is (`SigInfo::to_bytes`).
            SigInfo { sig, code: reason, pid: band(reason), uid: 0, val: u64::from(fd) }
        };
        for (pid, tid) in who {
            let creds = match tid {
                Some(t) => self.tasks.get(t).map(|t| &*t.creds),
                None => self.procs.get(pid).map(|p| self.creds_of(p)),
            };
            if creds.is_some_and(|c| may_tell(ids, c)) {
                self.send_sig(pid, tid, info);
            }
        }
    }
}

/// sigio_perm: who set the owner, with its real and effective user, may tell a process that is root's or its own.
fn may_tell((uid, euid): (u32, u32), c: &crate::creds::Creds) -> bool {
    // The control of a test (PK_SIGIOANYONE=1): anybody's process is told.
    if snowglob_flurry::mem::switch("PK_SIGIOANYONE").is_ok() {
        return true;
    }
    euid == 0 || [euid, uid].iter().any(|&u| u == c.suid() || u == c.ruid())
}

/// In the options of a socket: a send found no room since its owner was last told of room.
pub const NOSPACE: i32 = 7;

/// A signal that `tell_owner` sends, and that a guest can queue for itself: its fields are not a sender's.
pub fn is_poll(s: &SigInfo) -> bool {
    s.sig == SIGIO && (POLL_IN..=POLL_HUP).contains(&s.code)
}

/// A stored machine: each file in `fasync` is there, once, in order, has O_ASYNC, and is of a kind that is told.
pub fn sane(m: &Machine) -> bool {
    m.fasync.windows(2).all(|w| w[0].0 < w[1].0)
        && m.fasync.iter().all(|&(id, _)| m.files.get(id).is_some_and(|f| f.flags & O_ASYNC != 0 && m.fasync_kind(&f.kind) == Kind::Told))
}

impl K<'_> {
    /// Turn signal-driven I/O on or off for the file `id` through descriptor `fd`, as F_SETFL and FIOASYNC do when they would
    /// change O_ASYNC: Linux's `fasync` of the file, by fasync_helper. Turned on, it sets the flag; turned off, it clears the flag
    /// only where it was on, so a flag that open(2) set stays and tells nobody. Err(ENOTTY) for a kind without it.
    pub(crate) fn fasync(&mut self, fd: u64, id: u32, on: bool) -> Result<(), Errno> {
        let f = self.m.files.get(id).ok_or(Errno::EBADF)?;
        match self.m.fasync_kind(&f.kind) {
            Kind::None => Err(Errno::ENOTTY),
            Kind::Refused if on => Err(Errno::EINVAL),
            Kind::Refused => Ok(()),
            Kind::Told => {
                let flag = match (self.m.fasync.binary_search_by_key(&id, |a| a.0), on) {
                    (Err(at), true) => {
                        self.m.fasync.insert(at, (id, fd as u32));
                        O_ASYNC
                    }
                    (Ok(at), false) => {
                        self.m.fasync.remove(at);
                        0
                    }
                    _ => return Ok(()),
                };
                if let Some(f) = self.m.files.get_mut(id) {
                    f.flags = f.flags & !O_ASYNC | flag;
                }
                Ok(())
            }
        }
    }
}
