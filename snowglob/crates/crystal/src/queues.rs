//! What guests put in queues lies in our own memory: bytes in pipes and streams, datagrams, errors, messages. It counts against the machine's
//! limit like pages do, and has its own share of that. Linux does the same with tcp_mem, udp_mem and the memory group.
use crate::kern::Machine;
use crate::net::MSG_COST;
use crate::pipe::{Pipe, PAGE};
use crate::state::{Msg, PosixMsgQ, Sock};
use crate::sysv::MsgQ;
use crate::util::{Listed, Weight};
use std::mem::size_of;

/// A queue takes this much even when the share is used up, so that programs that have nothing to do with it get on.
const LEAST: usize = 4096;
/// The pages that a pipe always has room for. With one, a pipe that holds a byte could refuse the next, though it was just read
/// from: programs that use a pipe to count (make's job server) would wait for ever. Linux gives two for the same reason.
pub const LEAST_PAGES: usize = 2;
/// What the allocator adds to an object.
const ROUND: usize = 32;
const _: () = assert!(size_of::<Msg>() + ROUND <= MSG_COST && size_of::<crate::cmsg::Trouble>() + ROUND <= MSG_COST);

impl Weight for Sock {
    fn weight(&self) -> usize {
        size_of::<Sock>()
            + ROUND
            + self.rx.capacity()
            + self.anc.capacity() * size_of::<crate::state::Rights>()
            + self.anc.iter().map(|a| a.1.capacity() * 4 + if a.1.is_empty() { 0 } else { ROUND }).sum::<usize>()
            + self.rq_bytes
            + self.rq.capacity().saturating_sub(self.rq.len()) * size_of::<Msg>()
            + self.errs.iter().map(|e| e.cost()).sum::<usize>()
            + self.cork.as_ref().map_or(0, |c| c.data.capacity() + size_of::<crate::cmsg::Cork>())
            + self.accept.capacity() * 4
            + self.opts.capacity() * 12
    }
    fn slack(&self) -> bool {
        self.rx.is_empty() && self.rx.capacity() > 0 || self.rq.is_empty() && self.rq.capacity() > 0
    }
    fn trim(&mut self) {
        if self.rx.is_empty() {
            self.rx = Default::default();
        }
        if self.rq.is_empty() {
            self.rq = Default::default();
        }
    }
}
impl Weight for Pipe {
    fn weight(&self) -> usize {
        size_of::<Pipe>() + ROUND + self.held()
    }
    fn slack(&self) -> bool {
        self.is_empty() && self.held() > 0
    }
    fn trim(&mut self) {
        self.trim();
    }
}
/// The interest list of an epoll set. Its first items are free; after that it is charged in whole steps.
impl Listed for crate::state::EpItem {
    fn list(n: usize) -> usize {
        crate::kern::epoll_bytes(n)
    }
}
/// A process's undo entries, beyond the size that every process may have for nothing.
impl Weight for crate::state::Proc {
    fn weight(&self) -> usize {
        crate::kern::undo_bytes(self.sem_undo.len())
    }
    fn slack(&self) -> bool {
        false
    }
    fn trim(&mut self) {}
}
/// A descriptor table, beyond the size that every process may have for nothing; charged once, however many threads have it.
impl Weight for crate::state::FdTable {
    fn weight(&self) -> usize {
        crate::kern::table_bytes(self.fds.len())
    }
    fn slack(&self) -> bool {
        false
    }
    fn trim(&mut self) {}
}
impl Weight for crate::state::Tty {
    fn weight(&self) -> usize {
        let held = self.input.capacity() + self.edit.capacity() + self.output.capacity() + self.lines.capacity() * size_of::<usize>();
        held.saturating_sub(crate::tty::FREE_TTY * 2)
    }
    fn slack(&self) -> bool {
        false
    }
    fn trim(&mut self) {}
}
impl Weight for MsgQ {
    fn weight(&self) -> usize {
        size_of::<MsgQ>() + ROUND + self.bytes + self.msgs.capacity() * (size_of::<(i64, Vec<u8>)>() + ROUND)
    }
    fn slack(&self) -> bool {
        self.msgs.is_empty() && self.msgs.capacity() > 0
    }
    fn trim(&mut self) {
        if self.msgs.is_empty() {
            self.msgs = Default::default();
        }
    }
}
impl Weight for PosixMsgQ {
    fn weight(&self) -> usize {
        // Each message costs what a datagram does, so their number ends, also of those without bytes. Saturating: a saved
        // machine is weighed before it is looked at.
        let spare = self.msgs.capacity().saturating_sub(self.msgs.len()) * size_of::<(u32, Vec<u8>)>();
        (size_of::<PosixMsgQ>() + ROUND + self.name.capacity() + spare + self.msgs.len() * MSG_COST).saturating_add(self.bytes)
    }
    fn slack(&self) -> bool {
        self.msgs.is_empty() && self.msgs.capacity() > 0
    }
    fn trim(&mut self) {
        if self.msgs.is_empty() {
            self.msgs = Default::default();
        }
    }
}

/// PK_UNCOUNTED=1, the control of the tests: queues cost nothing.
fn uncounted() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| snowglob_flurry::mem::switch("PK_UNCOUNTED").is_ok())
}
/// PK_NOLEAST=1, the other control: a queue gets nothing when the share is used up.
fn least() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| if snowglob_flurry::mem::switch("PK_NOLEAST").is_ok() { 0 } else { LEAST })
}
impl Machine {
    /// Counts what changed since the last time. After each call, and before a queue grows.
    #[inline]
    pub fn weigh(&mut self) {
        let old = self.queue_bytes();
        if self.socks.weigh() | self.pipes.weigh() | self.msgqs.weigh() | self.posix_msgqs.weigh() {
            self.weighed(old / 4096);
        }
        let old = (self.epolls.weighed(), self.procs.weighed(), self.fdts.weighed(), self.ttys.weighed());
        self.epolls.weigh();
        self.procs.weigh();
        self.fdts.weigh();
        self.ttys.weigh();
        if (self.epolls.weighed(), self.procs.weighed(), self.fdts.weighed(), self.ttys.weighed()) != old {
            self.share_memory();
        }
    }
    fn weighed(&mut self, old: usize) {
        let new = self.mem_queues();
        if new == old {
            return;
        }
        // Looking at all of them is for when it gets tight, and not at every call.
        if new > old && new > self.mem_limit / 8 && self.syscalls >= self.swept + 1024 {
            self.swept = self.syscalls;
            self.socks.sweep();
            self.pipes.sweep();
            self.msgqs.sweep();
            self.posix_msgqs.sweep();
            let _ = self.socks.weigh() | self.pipes.weigh() | self.msgqs.weigh() | self.posix_msgqs.weigh();
        }
        self.share_memory();
    }
    fn queue_bytes(&self) -> usize {
        if uncounted() {
            0
        } else {
            self.socks.weighed() + self.pipes.weighed() + self.msgqs.weighed() + self.posix_msgqs.weighed()
        }
    }
    /// Pages that queues take.
    pub(crate) fn mem_queues(&self) -> usize {
        self.queue_bytes() / 4096
    }
    /// Bytes that queues may still grow by: they get a quarter of the machine, and only what is free.
    fn queue_left(&self) -> usize {
        (self.mem_limit / 4 * 4096).saturating_sub(self.queue_bytes()).min(self.free_frames().saturating_mul(4096))
    }
    /// No more pipes, sockets and message queues: with the least that each may hold they would take more than half of the machine.
    pub fn no_more_queues(&self) -> bool {
        (self.socks.len() + self.pipes.len() * LEAST_PAGES + self.posix_msgqs.len()) * LEAST >= self.mem_limit * 2048 && !uncounted()
    }
    /// Of `room` that a queue with `held` bytes has: what it may use now. An empty one always gets something, so nobody waits for ever.
    #[inline]
    pub fn queue_room(&self, room: usize, held: usize) -> usize {
        let left = self.queue_left();
        if left >= room {
            room
        } else {
            room.min(left.max(least().saturating_sub(held)))
        }
    }
    /// Pages that pipe `q` takes now.
    #[inline]
    pub fn pipe_room(&self, q: &Pipe) -> usize {
        let free = q.pages().saturating_sub(q.used());
        let left = self.queue_left() / PAGE;
        if left >= free {
            free
        } else {
            free.min(left.max(if least() == 0 { 0 } else { LEAST_PAGES.saturating_sub(q.used()) }))
        }
    }
    /// Does one more message of `len` bytes fit? A short one does in an empty queue.
    pub fn message_fits(&self, len: usize, held: usize) -> bool {
        self.queue_left() >= len + MSG_COST || held == 0 && len <= LEAST
    }
}
