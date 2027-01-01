//! Everything a machine remembers besides memory and files. All of it is plain data.
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;

use snowglob_fs::Ino;

use crate::codec;
use crate::util::FAR;

/// Something a blocked task can wait for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Chan {
    /// Data or EOF on a pipe / socket / eventfd / timerfd / tty / epoll.
    PipeR(u32),
    PipeW(u32),
    SockR(u32),
    SockW(u32),
    /// Room in the queue of an AF_UNIX message socket, for those who send to it.
    SockQ(u32),
    Event(u32),
    Timer(u32),
    TtyR(u32),
    TtyW(u32),
    /// A child of this process changed state.
    Child(u32),
    /// A vfork child released its parent.
    Vfork(u32),
    /// Signals arriving at this process (signalfd).
    Signal(u32),
    /// A process exited (pidfd).
    Exit(u32),
    /// File locks.
    Lock,
    /// A FIFO gained a reader or writer.
    Fifo(u32),
    /// System V semaphore sets and message queues.
    Sem(u32),
    MsgR(u32),
    MsgW(u32),
    /// POSIX message queues: who polls for a message, who waits for room, and who waits in a receive.
    MqR(u32),
    MqW(u32),
    MqRecv(u32),
}
codec!(enum Chan { 0 => PipeR(i), 1 => PipeW(i), 2 => SockR(i), 3 => SockW(i), 4 => Event(i), 5 => Timer(i),
    6 => TtyR(i), 7 => TtyW(i), 8 => Child(i), 9 => Vfork(i), 10 => Signal(i), 11 => Exit(i), 12 => Lock, 13 => Fifo(i),
    14 => Sem(i), 15 => MsgR(i), 16 => MsgW(i), 17 => MqR(i), 18 => MqW(i), 19 => MqRecv(i), 20 => SockQ(i) });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FutexKey {
    /// Inode for shared memory, address space for private memory.
    pub shared: bool,
    pub space: u64,
    pub off: u64,
}
codec!(struct FutexKey { shared, space, off });

/// Parts of the word of a robust or priority inheritance lock.
pub const PI_WAITERS: u32 = 1 << 31;
pub const PI_DIED: u32 = 1 << 30;
pub const PI_TID: u32 = PI_DIED - 1;
#[derive(Clone, Copy, Debug)]
pub struct FutexWait {
    pub key: FutexKey,
    pub tid: u32,
    pub mask: u32,
    /// Address of a priority inheritance lock that is waited for, else 0.
    pub pi: u64,
}
codec!(struct FutexWait { key, tid, mask, pi });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Run {
    Ready,
    Blocked,
}
codec!(enum Run { 0 => Ready, 1 => Blocked });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SigInfo {
    pub sig: i32,
    pub code: i32,
    /// Sender pid, or timer id.
    pub pid: u32,
    pub uid: u32,
    /// `si_value`, fault address or child status.
    pub val: u64,
}
codec!(struct SigInfo { sig, code, pid, uid, val });

#[derive(Clone, Default)]
pub struct Pending {
    pub set: u64,
    /// Oldest first. Standard signals appear at most once.
    pub q: Vec<SigInfo>,
    /// Signals that came, for a signalfd with EPOLLET: the set alone can come back to what it was.
    pub count: u64,
}
codec!(struct Pending { set, q, count });
impl Pending {
    /// Real-time signals, each of which is kept.
    pub fn queued(&self) -> usize {
        self.q.iter().filter(|s| s.sig >= 32).count()
    }
}

/// A table of descriptors, as Linux's `files_struct`: what its users open and close, they all see. Its record locks are its own.
#[derive(Clone)]
pub struct FdTable {
    /// The threads that have it.
    pub users: u32,
    pub fds: Vec<Option<Fd>>,
    /// Every descriptor below this is in use.
    pub fd_hint: usize,
}
codec!(struct FdTable { users, fds, fd_hint });
impl FdTable {
    /// Up to where descriptors are open.
    pub(crate) fn used(&self) -> usize {
        self.fds.iter().rposition(Option::is_some).map_or(0, |i| i + 1)
    }
}

#[derive(Clone)]
pub struct Task {
    /// A thread's own, as in Linux.
    pub nice: i32,
    /// Who it is: ids and capabilities are a thread's. Replaced by what a transition of `creds` returns, never changed.
    pub creds: Arc<crate::creds::Creds>,
    pub tid: u32,
    pub pid: u32,
    /// Table of descriptors, in `Machine::fdts`; shared with CLONE_FILES, a thread's own after unshare(CLONE_FILES).
    pub fdt: u32,
    /// Working folder, root and umask, in `Machine::fscs`; shared with CLONE_FS, a thread's own after unshare(CLONE_FS).
    pub fsc: u32,
    /// While it waits for a record lock: the table that has the one in the way, plus 1, else 0. To find deadlocks.
    pub lock_on: u32,
    /// Stale for the current task while the machine runs.
    pub regs: snowglob_flurry::RegsPlace,
    pub run: Run,
    pub mask: u64,
    /// Mask to restore after `sigsuspend`, `ppoll` and friends.
    pub saved_mask: Option<u64>,
    pub pending: Pending,
    /// sp, size, flags.
    pub altstack: (u64, u64, u32),
    pub clear_tid: u64,
    /// Head of the robust futex list, or 0.
    pub robust: u64,
    pub name: [u8; 16],
    /// The current system call must run again when the task does.
    pub in_sys: bool,
    /// The call has had its last look before a signal interrupts it.
    pub tried: bool,
    /// Absolute guest time at which the current system call times out.
    pub until: Option<u64>,
    /// Progress of the current system call (bytes already moved).
    pub done: u64,
    /// Descriptors and open files the current call resolved, held across a wait so a reused number is not taken for the old file.
    pub held: Vec<(u64, u32)>,
    /// The control message of a sendmsg that waits, on an AF_UNIX socket.
    pub sending: Option<crate::cmsg::Sending>,
    /// Messages of the current sendmmsg that went before the one that waits.
    pub mmsg: u32,
    /// Child whose exec or exit a vfork parent waits for.
    pub vfork: u32,
    /// Set when some signal may be deliverable.
    pub check: bool,
    /// Filters on system calls, and seccomp's strict mode; see `filter`.
    pub filters: crate::filter::Chain,
    pub strict: bool,
    /// Of the last fault: error code, trap number and address, for signal frames.
    pub fault: [u64; 3],
    /// CPUs it may run on; 0 for all.
    pub affinity: u64,
    /// SCHED_OTHER, SCHED_BATCH or SCHED_IDLE: remembered only.
    pub policy: u32,
    /// ioprio_set.
    pub ioprio: u16,
    /// PR_SET_TIMERSLACK, ns, and what 0 sets it back to: how late timers may be. Ours never use it.
    pub slack: (u64, u64),
    /// CPU time without the running slice, ns.
    pub cpu: u64,
    pub trace: crate::ptrace::Trace,
    pub count: Count,
}
/// What `getrusage` tells beside the time.
#[derive(Clone, Copy, Default, Debug)]
pub struct Count {
    /// Turns given up to wait, and taken away.
    pub waits: u64,
    pub turns: u64,
    /// Accesses that needed us. Pages that were made ready ahead of time cost none.
    pub faults: u64,
    /// The most pages, once the address space is gone.
    pub peak: u64,
    /// Bytes read and written through files, pipes and the like, and the calls for it.
    pub io: [u64; 4],
}
codec!(struct Count { waits, turns, faults, peak, io });
impl Count {
    pub fn add(&mut self, o: &Count) {
        self.waits = self.waits.saturating_add(o.waits);
        self.turns = self.turns.saturating_add(o.turns);
        self.faults = self.faults.saturating_add(o.faults);
        self.peak = self.peak.max(o.peak);
        (0..4).for_each(|i| self.io[i] = self.io[i].saturating_add(o.io[i]));
    }
    /// One more access that needed us: it stays at its end as the others do.
    pub fn fault(&mut self) {
        self.faults = self.faults.saturating_add(1);
    }
}
codec!(struct Task { creds, nice, tid, pid, fdt, fsc, lock_on, regs, run, mask, saved_mask, pending, altstack, clear_tid, robust, name, in_sys, tried, until, done, held, sending, mmsg, vfork, check, fault, affinity, policy, ioprio, slack, cpu, count, filters, strict, trace });

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct SigAction {
    pub handler: u64,
    pub flags: u64,
    pub mask: u64,
    #[cfg(feature = "native")]
    pub restorer: u64,
}
#[cfg(not(feature = "native"))]
codec!(struct SigAction { handler, flags, mask });
#[cfg(feature = "native")]
codec!(struct SigAction { handler, flags, mask, restorer });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fd {
    pub file: u32,
    pub cloexec: bool,
}
codec!(struct Fd { file, cloexec });

/// The real filesystem or generated /proc entries.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum At {
    Fs(Ino),
    Proc(P),
}
codec!(enum At { 0 => Fs(i), 1 => Proc(p) });

/// Where a path leads: a place, seen through a mount.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Loc {
    pub m: u32,
    pub at: At,
}
codec!(struct Loc { m, at });
impl Loc {
    pub const fn fs(m: u32, i: Ino) -> Loc {
        Loc { m, at: At::Fs(i) }
    }
    pub const fn proc(m: u32, p: P) -> Loc {
        Loc { m, at: At::Proc(p) }
    }
}

/// Generated /proc entries. `u8` indexes the name tables in `procfs`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum P {
    Root,
    File(u8),
    SelfLink,
    ThreadSelf,
    Sys(u8),
    Pid(u32),
    PidFile(u32, u8),
    /// (process, thread): the thread that was named, or 0 for the process.
    FdDir(u32, u32),
    /// (process, thread as above, descriptor).
    Fd(u32, u32, u32),
    TaskDir(u32),
    FdInfoDir(u32, u32),
    FdInfo(u32, u32, u32),
    /// The network of a process.
    Net(u32),
    NetFile(u32, u8),
    /// One thread: (process, thread).
    Task(u32, u32),
    NsDir(u32),
    /// A namespace of a process; the number indexes `nspace::NS_NAMES`.
    Ns(u32, u8),
    /// A file of one thread that says something of the thread itself.
    TaskFile(u32, u32, u8),
}
codec!(enum P { 0 => Root, 1 => File(a), 2 => SelfLink, 3 => ThreadSelf, 4 => Sys(a), 5 => Pid(a), 6 => PidFile(a, b),
    7 => FdDir(a, b), 8 => Fd(a, b, c), 9 => TaskDir(a), 10 => FdInfoDir(a, b), 11 => FdInfo(a, b, c), 12 => Net(a), 13 => NetFile(a, b), 14 => Task(a, b),
    15 => NsDir(a), 16 => Ns(a, b), 17 => TaskFile(a, b, c) } if P::known);

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Itimer {
    /// Guest time of the next expiry, 0 when disarmed.
    pub at: u64,
    pub every: u64,
}
codec!(struct Itimer { at, every });

#[derive(Clone)]
pub struct PosixTimer {
    pub id: u32,
    pub sig: i32,
    /// Thread for SIGEV_THREAD_ID, else 0.
    pub tid: u32,
    pub val: u64,
    pub realtime: bool,
    /// Counts the CPU time of the process (0) or of a thread instead.
    pub cpu: Option<u32>,
    pub t: Itimer,
    /// Expiries beyond the one the last signal reported.
    pub over: u64,
}
codec!(struct PosixTimer { id, sig, tid, val, realtime, cpu, t, over });

#[derive(Clone)]
pub struct Proc {
    /// Who its leader thread was, once that thread is gone: what the process is asked about from then on (`creds_of`).
    pub left: Option<Arc<crate::creds::Creds>>,
    pub pid: u32,
    pub ppid: u32,
    pub pgid: u32,
    pub sid: u32,
    pub mm: u32,
    pub threads: Vec<u32>,
    pub ns: crate::nspace::Spaces,
    /// Remembered only.
    pub persona: u32,
    pub actions: Arc<Vec<SigAction>>,
    pub pending: Pending,
    pub rlimits: Arc<Vec<(u64, u64)>>,
    pub exe: Ino,
    /// The mount it was started from.
    pub exe_m: u32,
    pub exe_path: Arc<[u8]>,
    pub cmdline: Arc<[u8]>,
    pub environ: Arc<[u8]>,
    /// The vector the program was started with, for /proc/PID/auxv. A few hundred bytes, never long enough to be charged.
    pub auxv: Arc<[u8]>,
    pub itimer: Itimer,
    /// ITIMER_VIRTUAL and ITIMER_PROF, on the clock of `K::cpu_time`; both count all CPU time.
    pub cpu_timers: [Itimer; 2],
    /// What its leader thread had, once that thread is gone, as `left`.
    pub nice: i32,
    /// SEM_UNDO: (set, semaphore, adjustment at exit).
    pub sem_undo: Vec<(u32, u32, i32)>,
    pub timers: Vec<PosixTimer>,
    pub stopped: bool,
    /// Stop/continue state change not yet reported to the parent: signal, or -1 for continued.
    pub report: i32,
    /// Raw wait status once the process is a zombie.
    pub exit: Option<i32>,
    /// Sent to the parent on exit; 0 for none.
    pub exit_sig: i32,
    pub pdeathsig: i32,
    /// Started by the host, which gets an `Exit` event.
    pub spawned: bool,
    pub tty: Option<u32>,
    pub did_exec: bool,
    pub oom_adj: i32,
    /// The floor below which a process without `CAP_SYS_RESOURCE` can't lower `oom_adj`; set by a process with the right.
    pub oom_adj_min: i32,
    /// /proc/PID/coredump_filter.
    pub core_filter: u32,
    /// Who logged in, for /proc/PID/loginuid; -1 for nobody. Children inherit it.
    pub loginuid: u32,
    /// PR_SET_DUMPABLE: others with the same ids may look inside.
    pub dumpable: bool,
    pub subreaper: bool,
    pub started: u64,
    /// Instructions retired by the process, and by its reaped children.
    pub cpu: u64,
    pub child_cpu: u64,
    pub count: Count,
    pub child_count: Count,
}
use crate::caps::Caps;
codec!(struct Caps { permitted, inheritable, bounding, ambient, keep, no_raise });
impl Proc {
    /// What is kept of the program for /proc, shared with whoever forked from this one.
    pub(crate) fn texts(&self) -> [&Arc<[u8]>; 3] {
        [&self.exe_path, &self.cmdline, &self.environ]
    }
}
codec!(struct Proc { pid, ppid, pgid, sid, mm, threads, ns, persona, left,
    actions, pending, rlimits, exe, exe_m, exe_path, cmdline, environ, auxv, itimer, cpu_timers, nice, sem_undo, timers, stopped, report, exit, exit_sig, pdeathsig,
    spawned, tty, did_exec, oom_adj, oom_adj_min, core_filter, loginuid, dumpable, subreaper, started, cpu, child_cpu, count, child_count });

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum FileKind {
    Reg,
    Dir,
    /// O_PATH.
    Path(Loc),
    ProcDir(P),
    /// An entry of /proc open for writing.
    ProcFile(P),
    /// Snapshot of generated text.
    Text(Arc<[u8]>),
    /// `maps` or `smaps` open for reading, made as it is read: the address to go on at, and what was left of a record.
    Maps(P, u64, Arc<[u8]>),
    /// Read end, write end.
    Pipe(u32, bool, bool),
    Sock(u32),
    Epoll(u32),
    Event(u32),
    Timer(u32),
    Signal(u64),
    Pidfd(u32),
    Null,
    Zero,
    Full,
    Random,
    Tty(u32),
    Ptm(u32),
    /// Output captured by the host for the spawned process `pid`.
    HostOut(u32, u32),
    /// uid_map (0), gid_map (1) or setgroups (2) of a user namespace, with the text at opening and who opened it.
    IdMap(u8, u32, Arc<(Arc<[u8]>, Opener)>),
    /// A POSIX message queue.
    PosixMsgQ(u32),
}
/// In the number of `FileKind::Pidfd`, and of the folder `P::Pid` of a descriptor: that process has been reaped. No process has
/// such a number, so who asks for it finds none, also after the number without it has gone to another process.
pub const REAPED: u32 = 1 << 31;

codec!(enum FileKind { 0 => Reg, 1 => Dir, 2 => Path(l), 3 => ProcDir(p), 4 => Text(t), 5 => Pipe(i, r, wr), 6 => Sock(i),
    7 => Epoll(i), 8 => Event(i), 9 => Timer(i), 10 => Signal(m), 11 => Pidfd(p), 12 => Null, 13 => Zero, 14 => Full,
    15 => Random, 16 => Tty(i), 17 => Ptm(i), 18 => HostOut(p, f),
    19 => IdMap(k, n, o), 20 => ProcFile(p), 21 => Maps(p, at, rest), 22 => PosixMsgQ(i) });

/// The part of a `Cred` that counts for the maps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Opener {
    pub uid: u32,
    pub gid: u32,
    pub caps: u64,
    pub ns: u32,
}
codec!(struct Opener { uid, gid, caps, ns });
pub const NO_MOUNT: u32 = u32::MAX;
/// In `File::flags`, never shown: the file that `memfd_create` made, and its copies. As on Linux, it doesn't count as a writer when
/// the memfd is run (the program a runtime wrote into it); one opened again through /proc does.
pub const MEMFD_OWN: u32 = 1 << 30;

/// Open file description.
#[derive(Clone)]
pub struct File {
    pub refs: u32,
    pub flags: u32,
    pub pos: u64,
    /// Inode this keeps alive, or 0.
    pub ino: Ino,
    /// The mount it was opened through, or `NO_MOUNT`.
    pub m: u32,
    pub kind: FileKind,
    /// F_SETOWN / F_SETOWN_EX: who gets SIGIO.
    pub owner: i32,
    /// Whose `owner` is, as F_GETOWN_EX names it: a thread (also of a file nobody set), a process or a group.
    pub owner_kind: u8,
    /// F_SETSIG: 0 for a plain SIGIO, or SIGIO with the descriptor and the reason; no other signal is accepted.
    pub sig: i32,
    /// The real and effective user of who set `owner` last, as Linux keeps them: whom SIGIO may reach (`fasync::may_tell`).
    pub owner_ids: (u32, u32),
    /// Owner, group and mode of a pipe or socket: its maker's until somebody sets them. Each end has its own.
    pub own: Option<(u32, u32, u32)>,
}
impl snowglob_flurry::util::Codec for File {
    fn enc(&self, w: &mut snowglob_flurry::util::W) {
        let File { refs, flags, pos, ino, m, kind, owner, owner_kind, sig, owner_ids, own } = self;
        refs.enc(w);
        flags.enc(w);
        pos.enc(w);
        ino.enc(w);
        m.enc(w);
        kind.enc(w);
        owner.enc(w);
        owner_kind.enc(w);
        sig.enc(w);
        owner_ids.enc(w);
        own.enc(w);
    }
    fn dec(r: &mut snowglob_flurry::util::R) -> Option<Self> {
        use snowglob_flurry::util::Codec;
        let (refs, flags, pos, ino, m, kind, owner, owner_kind, sig, owner_ids, own) = (
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
            Codec::dec(r)?,
        );
        let f = File { refs, flags, pos, ino, m, kind, owner, owner_kind, sig, owner_ids, own };
        held(&f).then_some(f)
    }
}
fn held(f: &File) -> bool {
    // The mark only as `memfd_create` makes it: on a regular file open for reading and writing.
    let mark = f.flags & MEMFD_OWN == 0 || matches!(f.kind, FileKind::Reg) && f.flags & 3 == 2;
    f.refs > 0 && f.refs < 1 << 31 && f.pos <= i64::MAX as u64 && mark && f.owner_kind <= 2 && (f.sig == 0 || f.sig == crate::signal::SIGIO)
}

#[derive(Clone, Default)]
pub struct Pipe {
    pub buf: VecDeque<u8>,
    pub cap: usize,
    pub readers: u32,
    pub writers: u32,
    /// Bumped when the pipe becomes more readable / writable (edge-triggered epoll).
    pub rgen: u64,
    pub wgen: u64,
    /// Inode of a named FIFO, or 0.
    pub fifo: Ino,
    /// Opens so far by readers and writers, for FIFO rendezvous.
    pub ropens: u64,
    pub wopens: u64,
    /// Sizes of the queued O_DIRECT packets, oldest first; empty for a plain byte stream.
    pub packets: VecDeque<u32>,
}
codec!(struct Pipe { buf, cap, readers, writers, rgen, wgen, fifo, ropens, wopens, packets } if pipe_ok);
fn pipe_ok(p: &Pipe) -> bool {
    p.cap <= 1 << 31 && p.readers.max(p.writers) < 1 << 31 && p.rgen.max(p.wgen).max(p.ropens).max(p.wopens) < FAR
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Addr {
    None,
    /// Path, or a name starting with NUL in the abstract namespace.
    Unix(Arc<[u8]>),
    Inet(SocketAddr),
}
codec!(enum Addr { 0 => None, 1 => Unix(p), 2 => Inet(a) });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Peer {
    None,
    Sock(u32),
    Host(u64),
    /// Was connected; the other end is gone.
    Gone,
    /// The host was asked to connect this and has not answered yet.
    Dialing(u64),
}
codec!(enum Peer { 0 => None, 1 => Sock(i), 2 => Host(c), 3 => Gone, 4 => Dialing(c) });

#[derive(Clone)]
pub struct Msg {
    pub data: Vec<u8>,
    pub from: Addr,
    pub files: Vec<u32>,
    pub cred: (u32, u32, u32),
    pub way: crate::cmsg::Way,
    /// The socket whose send buffer it takes room in, with its `serial`: numbers are used again. 0, 0: nobody's.
    pub owner: (u32, u64),
}
codec!(struct Msg { data, from, files, cred, way, owner });

/// Where in the stream, descriptors, how many bytes, and the sender's pid, uid and gid.
pub type Rights = (u64, Vec<u32>, u64, Option<(u32, u32, u32)>);
#[derive(Clone)]
pub struct Sock {
    /// AF_UNIX 1, AF_INET 2, AF_INET6 10.
    pub family: u16,
    /// Network namespace.
    pub net: u32,
    /// Number of an AF_NETLINK socket; 0: none yet.
    pub nl_port: u32,
    /// SOCK_STREAM 1, SOCK_DGRAM 2, SOCK_SEQPACKET 5.
    pub ty: u8,
    pub local: Addr,
    pub bound_ino: Ino,
    pub remote: Addr,
    pub peer: Peer,
    /// Streams.
    pub rx: VecDeque<u8>,
    /// What came with bytes of `rx`: where those begin, descriptors, how many bytes, and who sent them if that was asked for.
    pub anc: VecDeque<Rights>,
    /// Datagrams and seqpackets.
    pub rq: VecDeque<Msg>,
    pub rq_bytes: usize,
    pub listening: bool,
    pub backlog: usize,
    pub accept: VecDeque<u32>,
    /// No more data will arrive.
    pub eof: bool,
    /// We may not send any more.
    pub wr_shut: bool,
    pub rd_shut: bool,
    pub err: i32,
    pub rgen: u64,
    pub wgen: u64,
    pub cred: (u32, u32, u32),
    pub peer_cred: (u32, u32, u32),
    /// Values set through setsockopt that only need to read back: (level, name, value).
    pub opts: Vec<(i32, i32, i32)>,
    pub rcvtimeo: u64,
    pub sndtimeo: u64,
    /// Someone (a descriptor or an accept queue) holds this socket.
    pub open: bool,
    /// Who made it: SO_REUSEPORT is shared among one user's sockets only.
    pub uid: u32,
    /// `ports::FIXED_*`
    pub fixed: u8,
    /// When it was bound or began to listen, in calls.
    pub bound: u64,
    /// Never used twice in a machine; SO_COOKIE.
    pub serial: u64,
    /// Room that messages of this socket take which nobody has read yet.
    pub wmem: usize,
    /// Changes when a message leaves the queue: whoever sends here has room again.
    pub qgen: u64,
    /// The error queue: what became of datagrams, for those who asked (IP_RECVERR).
    pub errs: VecDeque<crate::cmsg::Trouble>,
    /// A datagram that is still being put together (UDP_CORK, MSG_MORE).
    pub cork: Option<Box<crate::cmsg::Cork>>,
    /// Datagrams dropped because the queue was full.
    pub drops: u32,
}
codec!(struct Sock { family, net, nl_port, ty, local, bound_ino, remote, peer, rx, anc, rq, rq_bytes, listening, backlog, accept, eof,
    wr_shut, rd_shut, err, rgen, wgen, cred, peer_cred, opts, rcvtimeo, sndtimeo, open, uid, fixed, bound, serial, wmem, qgen, errs, cork, drops } if sock_ok);
fn sock_ok(s: &Sock) -> bool {
    s.rgen.max(s.wgen).max(s.qgen) < FAR && s.rq_bytes.max(s.wmem) < 1 << 40
}

#[derive(Clone)]
pub struct EpItem {
    pub fd: i32,
    pub file: u32,
    pub events: u32,
    pub data: u64,
    /// Generations already reported, for EPOLLET.
    pub seen: (u64, u64),
    /// Its own number among all items ever added or changed in the machine, and what the file had had (`ep_count`) then:
    /// what it adds to its set's news (`ep_news`) is new for each item, and none until the file has news.
    pub salt: u64,
    pub base: u64,
}
codec!(struct EpItem { fd, file, events, data, seen, salt, base });

#[derive(Clone, Default)]
pub struct EventFd {
    pub count: u64,
    pub sema: bool,
    pub gen: u64,
    /// This is an inotify instance; `count` is the number of its events.
    pub notes: Option<Box<crate::inotify::Inotify>>,
}
codec!(struct EventFd { count, sema, gen, notes } if event_ok);
fn event_ok(e: &EventFd) -> bool {
    e.gen < FAR && e.count < u64::MAX
}

#[derive(Clone, Default)]
pub struct TimerFd {
    pub realtime: bool,
    pub t: Itimer,
    pub fired: u64,
    pub gen: u64,
}
codec!(struct TimerFd { realtime, t, fired, gen } if timer_ok);
fn timer_ok(t: &TimerFd) -> bool {
    t.fired.max(t.gen) < FAR
}

#[derive(Clone)]
pub struct Tty {
    pub iflag: u32,
    pub oflag: u32,
    pub cflag: u32,
    pub lflag: u32,
    pub cc: [u8; 19],
    pub rows: u16,
    pub cols: u16,
    /// Input ready for the program.
    pub input: VecDeque<u8>,
    /// Lengths of completed canonical lines in `input`; 0 is an EOF.
    pub lines: VecDeque<usize>,
    /// Line being edited.
    pub edit: Vec<u8>,
    /// Output waiting for the master side of a pty.
    pub output: VecDeque<u8>,
    /// The host terminal of this spawned process, or 0 for a pty.
    pub host: u32,
    pub fg: u32,
    pub sid: u32,
    pub masters: u32,
    pub slaves: u32,
    /// Slave opened at least once, so its closing hangs up the master.
    pub used: bool,
    pub locked: bool,
    pub gen: u64,
    /// The devpts that shows it: the folder and its mode, and the mount for a peer. 0: that of the machine.
    pub dir: Ino,
    pub mode: u32,
}
codec!(struct Tty { iflag, oflag, cflag, lflag, cc, rows, cols, input, lines, edit, output, host, fg, sid, masters, slaves,
    used, locked, gen, dir, mode } if tty_ok);
fn tty_ok(t: &Tty) -> bool {
    t.gen < FAR && t.masters.max(t.slaves) < 1 << 30
}

#[derive(Clone)]
pub struct Shm {
    pub key: i32,
    /// IPC namespace.
    pub ns: u32,
    pub ino: Ino,
    pub size: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub cuid: u32,
    pub cgid: u32,
    pub cpid: u32,
    pub lpid: u32,
    pub atime: i64,
    pub dtime: i64,
    pub ctime: i64,
    /// IPC_RMID seen: destroy on last detach.
    pub dead: bool,
    pub seq: u32,
}
codec!(struct Shm { key, ns, ino, size, mode, uid, gid, cuid, cgid, cpid, lpid, atime, dtime, ctime, dead, seq });

/// How a message queue tells of a message: a signal, nothing, or a cookie sent to a netlink socket (SIGEV_THREAD,
/// which glibc builds on one). `Thread` holds the socket's number and serial, and the 32-byte cookie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MqNotify {
    Signal(i32, u64),
    NoNotify,
    Thread(u32, u64, [u8; 32]),
}
codec!(enum MqNotify { 0 => Signal(a, b), 1 => NoNotify, 2 => Thread(a, b, c) });

/// A POSIX message queue: named, with priorities, and descriptors that send and receive through their own calls.
#[derive(Clone)]
pub struct PosixMsgQ {
    /// The name without the leading slash.
    pub name: Vec<u8>,
    /// IPC namespace.
    pub ns: u32,
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
    /// (priority, data), highest priority first; among equals, oldest first.
    pub msgs: VecDeque<(u32, Vec<u8>)>,
    /// Bytes in all messages together.
    pub bytes: usize,
    /// mq_maxmsg: how many messages fit.
    pub max_msgs: i64,
    /// mq_msgsize: how large one may be.
    pub max_msgsize: i64,
    /// Notification registered with mq_notify.
    pub notify: Option<MqNotify>,
    /// pid of the process registered for notification.
    pub notify_pid: u32,
    /// Times of the last send, receive and change, in seconds.
    pub times: (u64, u64, u64),
    /// Set by mq_unlink, or when its namespace ended: gone when the last descriptor closes.
    pub unlinked: bool,
    /// Open file descriptions that point here.
    pub refs: u32,
    /// Real user who made it, whose RLIMIT_MSGQUEUE it counts against.
    pub payer: u32,
    /// Messages sent and received, for EPOLLET.
    pub gens: (u64, u64),
}
codec!(struct PosixMsgQ { name, ns, uid, gid, mode, msgs, bytes, max_msgs, max_msgsize, notify, notify_pid, times, unlinked, refs, payer, gens });

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LockOwner {
    /// fcntl(F_SETLK).
    Table(u32),
    /// flock and F_OFD_SETLK.
    File(u32),
    /// flock: independent of byte-range locks.
    Flock(u32),
}
codec!(enum LockOwner { 0 => Table(t), 1 => File(f), 2 => Flock(f) });

#[derive(Clone, Copy, Debug)]
pub struct Lock {
    pub ino: Ino,
    pub start: u64,
    /// Exclusive.
    pub end: u64,
    pub excl: bool,
    pub owner: LockOwner,
    /// Who took a record lock, as F_GETLK says; 0 for the others.
    pub pid: u32,
}
codec!(struct Lock { ino, start, end, excl, owner, pid });
#[cfg(test)]
mod memfd_own {
    use super::*;
    use snowglob_flurry::util::{Codec, R, W};
    struct No;
    impl snowglob_fs::PageSink for No {
        fn page(&mut self, _: &snowglob_flake::Frame) -> u64 {
            unreachable!()
        }
    }
    impl snowglob_fs::PageSource for No {
        fn page(&mut self, _: u64) -> Option<snowglob_flake::Frame> {
            None
        }
    }
    fn enc(v: &impl Codec) -> Vec<u8> {
        let mut out = vec![];
        v.enc(&mut W { out: &mut out, sink: &mut No });
        out
    }
    fn dec(b: &[u8]) -> Option<File> {
        File::dec(&mut R { inp: b, src: &mut No })
    }
    /// The mark is stored and read back, so that a memfd made before a store runs after it, as on Linux.
    #[test]
    fn the_mark_of_a_memfd_is_stored() {
        let f = File {
            refs: 1,
            flags: 2 | MEMFD_OWN,
            pos: 0,
            ino: 5,
            m: NO_MOUNT,
            kind: FileKind::Reg,
            owner: 0,
            owner_kind: 0,
            sig: 0,
            owner_ids: (0, 0),
            own: None,
        };
        let back = dec(&enc(&f)).expect("accepted");
        assert_eq!(back.flags, 2 | MEMFD_OWN, "the mark survives a store");
        let plain = File { flags: 2, ..f };
        assert_eq!(dec(&enc(&plain)).expect("accepted").flags, 2, "without the mark, too");
    }
    /// Only `memfd_create` makes the mark, on a regular file open for reading and writing; a stored mark anywhere else is damage, and
    /// would let a writer's file be run.
    #[test]
    fn a_mark_no_memfd_has_is_refused() {
        let f = File {
            refs: 1,
            flags: 2 | MEMFD_OWN,
            pos: 0,
            ino: 5,
            m: NO_MOUNT,
            kind: FileKind::Reg,
            owner: 0,
            owner_kind: 0,
            sig: 0,
            owner_ids: (0, 0),
            own: None,
        };
        assert!(dec(&enc(&File { flags: 1 | MEMFD_OWN, ..f.clone() })).is_none(), "on a file open for writing only");
        assert!(dec(&enc(&File { flags: MEMFD_OWN, ..f.clone() })).is_none(), "on a file open for reading only");
        assert!(dec(&enc(&File { kind: FileKind::Dir, ..f.clone() })).is_none(), "on a directory");
        assert!(dec(&enc(&File { flags: 1, ..f.clone() })).is_some(), "the control: the same without the mark");
        assert!(dec(&enc(&File { flags: 2 | MEMFD_OWN | 0o2000, ..f })).is_some(), "the control: a memfd set to append");
    }
}
