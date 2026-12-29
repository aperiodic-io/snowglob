//! ptrace: what a leak checker and strace need. Attach to a thread, wait until it stops, look at it, let it go on until the next signal or call.
//!
//! Tracer and traced are both guests; the host's ptrace has no part in it. A thread stops here only when its registers are in the
//! machine and no CPU runs it: before it takes a signal, before and after a call, and where something happened that its tracer asked for.
//! `schedule` passes it over until its tracer says go on. Nothing here writes registers or memory of the traced: that is refused.
use crate::arch;
use crate::kern::*;
use crate::nspace::{capable_in, uid_seen};
use crate::signal::*;
use crate::state::*;
use crate::{codec, Pid};
use snowglob_flurry::RET;
use snowglob_fs::{cap, Errno};

/// Only amd64 programs may trace. The state is there for both engines, so that a machine's bytes have one form.
const NATIVE: bool = cfg!(feature = "native");

const PTRACE_TRACEME: u64 = 0;
const PTRACE_PEEKTEXT: u64 = 1;
const PTRACE_PEEKDATA: u64 = 2;
const PTRACE_CONT: u64 = 7;
const PTRACE_KILL: u64 = 8;
const PTRACE_GETREGS: u64 = 12;
const PTRACE_GETFPREGS: u64 = 14;
const PTRACE_ATTACH: u64 = 16;
const PTRACE_DETACH: u64 = 17;
const PTRACE_SYSCALL: u64 = 24;
const PTRACE_SETOPTIONS: u64 = 0x4200;
const PTRACE_GETEVENTMSG: u64 = 0x4201;
const PTRACE_GETSIGINFO: u64 = 0x4202;
const PTRACE_GETREGSET: u64 = 0x4204;
const PTRACE_SEIZE: u64 = 0x4206;
const PTRACE_INTERRUPT: u64 = 0x4207;
const PTRACE_LISTEN: u64 = 0x4208;
const PTRACE_GET_SYSCALL_INFO: u64 = 0x420e;
const NT_PRSTATUS: u64 = 1;
const NT_PRFPREG: u64 = 2;
const NT_X86_XSTATE: u64 = 0x202;
pub const CLD_TRAPPED: i32 = 4;

/// Events; option `1 << event` asks for one. `STOP` is that of a seized thread that was interrupted or stopped with its process.
pub const FORK: u32 = 1;
pub const VFORK: u32 = 2;
pub const CLONE: u32 = 3;
pub const EXEC: u32 = 4;
pub const VFORK_DONE: u32 = 5;
pub const EXIT: u32 = 6;
const STOP: u32 = 128;
const SYSGOOD: u32 = 1;
const EXITKILL: u32 = 1 << 20;
/// Not among them: filters that ask the tracer (`SECCOMP`), which must not look as if they worked.
const OPTIONS: u32 = SYSGOOD | EXITKILL | 0x7e;

/// Why a thread stands still.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Why {
    #[default]
    Signal,
    /// Before a call.
    Enter,
    /// After a call.
    Leave,
    /// Something it was asked to tell; with its number.
    Event(u32),
    /// With its whole process, or because its tracer said so.
    Group,
}
codec!(enum Why { 0 => Signal, 1 => Enter, 2 => Leave, 3 => Event(e), 4 => Group });

/// The part of a thread that its tracer rules.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Trace {
    /// Thread that traces this one; 0: none.
    pub by: u32,
    /// The tracer could trace anybody when it attached: only then may a set-id program get its rights.
    pub strong: bool,
    /// The signal it stands still for; `sig` is 0 while it may run.
    pub halt: SigInfo,
    /// `wait` has told the tracer.
    pub told: bool,
    /// To be taken when it goes on, without asking again.
    pub give: SigInfo,
    /// Result of its futex wait, which ended while it stood still.
    pub woken: Option<u64>,
    pub seized: bool,
    pub opts: u32,
    pub why: Why,
    /// What GETEVENTMSG says.
    pub msg: u64,
    /// Stop at the next call too.
    pub calls: bool,
    /// Number of the call it is in or was in last, as the program gave it.
    pub nr: u64,
    /// The tracer knows that it is in a call.
    pub entered: bool,
    /// The call was told but not begun: no signal may end it yet.
    pub fresh: bool,
    /// The tracer said INTERRUPT.
    pub intr: bool,
    /// Stopped with its process, and the tracer does not hold it: LISTEN.
    pub listen: bool,
    /// Event to tell at the end of this call, or once it blocks; 0: none.
    pub due: (u32, u64),
    /// The end of the call is still to be told, after an event.
    pub owe: bool,
    /// It was told that it ends.
    pub dying: bool,
    /// The thread that made this one: the tracer if it says TRACEME.
    pub maker: u32,
    /// Its tracer let it go on while its process is stopped: it runs all the same.
    pub ran: bool,
}
codec!(struct Trace { by, strong, halt, told, give, woken, seized, opts, why, msg, calls, nr, entered, fresh, intr, listen, due, owe, dying, maker, ran });

impl Trace {
    /// What stays when nobody traces the thread any more.
    fn freed(&self) -> Trace {
        let Trace { give, woken, fresh, dying, maker, .. } = *self;
        Trace { give, woken, fresh, dying, maker, ..Default::default() }
    }
    /// The status that `wait` gives.
    fn status(&self) -> i32 {
        let code = match self.why {
            Why::Enter | Why::Leave if self.opts & SYSGOOD != 0 => SIGTRAP | 0x80,
            Why::Event(e) => SIGTRAP | (e << 8) as i32,
            Why::Group if self.seized => self.halt.sig | (STOP << 8) as i32,
            _ => self.halt.sig,
        };
        code << 8 | 0x7f
    }
}

/// A traced thread that has ended, until its tracer has asked for it. A process that is its tracer's child is not here.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Gone {
    pub by: u32,
    pub tid: u32,
    pub pid: Pid,
    pub uid: u32,
    pub status: i32,
    /// The first thread of a process is told only when the last has ended.
    pub ready: bool,
}
codec!(struct Gone { by, tid, pid, uid, status, ready });

/// For `wait`: who, status, user, CPU time, whether it has ended.
pub type Told = (u32, i32, u32, u64, bool);

impl Machine {
    /// Threads that stand still for their tracers.
    pub fn standing(&self) -> usize {
        self.tasks.iter().filter(|(_, t)| t.trace.halt.sig != 0).count()
    }
    /// Tell the process of a tracer that something happened to thread `tid`.
    fn tell_tracer(&mut self, by: u32, tid: u32, uid: u32, code: i32, val: i32) {
        let Some(boss) = self.tasks.get(by).map(|t| t.pid) else { return };
        let act = self.procs.get(boss).and_then(|p| p.actions.get(SIGCHLD as usize)).copied().unwrap_or_default();
        if code != CLD_TRAPPED || act.flags & SA_NOCLDSTOP == 0 {
            self.send_sig(boss, None, SigInfo { sig: SIGCHLD, code, pid: tid, uid, val: val as u64 });
        }
        self.wake(Chan::Child(boss));
    }
    /// Stop a thread that is on no CPU, and tell its tracer.
    pub fn halt(&mut self, tid: u32, why: Why, s: SigInfo) {
        let Some(t) = self.tasks.get_mut(tid) else { return };
        let tr = &mut t.trace;
        // Any stop is the one that INTERRUPT asked for.
        (tr.halt, tr.why, tr.told, tr.listen, tr.intr, tr.ran) = (s, why, false, false, false, false);
        match why {
            Why::Enter => tr.msg = 1,
            Why::Leave => tr.msg = 2,
            Why::Group | Why::Signal => tr.msg = 0,
            Why::Event(_) => {}
        }
        let by = tr.by;
        let uid = self.tasks.get(tid).map_or(0, |t| t.creds.ruid());
        self.tell_tracer(by, tid, uid, CLD_TRAPPED, s.sig);
    }
    fn trap(&mut self, tid: u32, why: Why) {
        self.halt(tid, why, SigInfo { sig: SIGTRAP, ..Default::default() });
    }
    /// The event that is due, if any, now that the thread is on no CPU.
    pub fn tell_event(&mut self, tid: u32) -> bool {
        let Some(t) = self.tasks.get_mut(tid) else { return false };
        let (e, msg) = std::mem::take(&mut t.trace.due);
        if e == 0 || t.trace.by == 0 {
            return false;
        }
        t.trace.msg = msg;
        self.trap(tid, Why::Event(e));
        true
    }
    /// The whole process is stopped: its traced threads stand still for their tracers too, once they are off their CPUs.
    pub fn halt_stopped(&mut self, pid: Pid) {
        let Some(p) = self.procs.get(pid).filter(|p| p.stopped) else { return };
        // The report comes only when all threads are off their CPUs.
        let coming = self.halting.iter().find(|h| h.0 == pid).map(|h| h.1);
        let sig = coming.unwrap_or(if p.report > 0 { p.report } else { SIGSTOP });
        for t in p.threads.clone() {
            let still = t != self.cur && !self.on.iter().any(|x| x.0 == t);
            if still && self.tasks.get(t).is_some_and(|t| t.trace.by != 0 && t.trace.halt.sig == 0 && !t.trace.ran) {
                self.halt(t, Why::Group, SigInfo { sig, ..Default::default() });
            }
        }
    }
    /// SIGCONT came: who only listens hears it.
    pub fn heard(&mut self, pid: Pid) {
        for t in self.procs.get(pid).map_or(vec![], |p| p.threads.clone()) {
            if self.tasks.get(t).is_some_and(|t| t.trace.listen) {
                self.trap(t, Why::Group);
            }
        }
    }
    /// A thread that stands still goes on, first with signal `give` if there is one.
    fn go_on(&mut self, tid: u32, give: Option<SigInfo>) {
        let Some(t) = self.tasks.get_mut(tid) else { return };
        t.trace.halt = SigInfo::default();
        t.trace.ran = t.trace.by != 0 && self.procs.get(t.pid).is_some_and(|p| p.stopped);
        if let Some(s) = give {
            t.trace.give = s;
        }
        if std::mem::take(&mut t.trace.owe) && t.trace.calls && t.trace.by != 0 {
            return self.trap(tid, Why::Leave);
        }
        t.check = true;
        if let Some(ret) = t.trace.woken.take() {
            self.futex_done(tid, ret);
        }
        let Some(t) = self.tasks.get_mut(tid) else { return };
        if t.run == Run::Ready {
            // It may still be queued from before it stopped.
            if !self.runq.contains(&tid) {
                // It waited for its tracer, as others wait for a pipe.
                self.line_up(tid, crate::queue::Why::Woken);
            }
        } else if t.trace.give.sig != 0 || t.trace.intr {
            self.make_ready(tid);
        }
    }
    /// A thread has ended: whom it traced is free, and who traced it is told.
    /// The signal it stood still for is forgotten, as on Linux 6.18.
    pub fn trace_ended(&mut self, gone: &Task, status: i32) {
        if let Some(boss) = self.tasks.get(gone.trace.by).map(|t| t.pid) {
            let (uid, ppid) = (gone.creds.ruid(), self.procs.get(gone.pid).map_or(0, |p| p.ppid));
            let first = gone.tid == gone.pid;
            // Its own children the tracer hears of as a parent.
            if !(first && ppid == boss) {
                self.gone.push(Gone { by: gone.trace.by, tid: gone.tid, pid: gone.pid, uid, status, ready: false });
                if !first {
                    self.gone_ready(gone.tid, status);
                }
            }
            self.wake(Chan::Child(boss));
        }
        if !self.tracing {
            return;
        }
        self.gone.retain(|g| g.by != gone.tid);
        let mine: Vec<u32> = self.tasks.iter().filter(|(_, t)| t.trace.by == gone.tid).map(|t| t.0).collect();
        for t in mine {
            let Some(x) = self.tasks.get_mut(t) else { continue };
            let (old, pid) = (x.trace, x.pid);
            x.trace = old.freed();
            if old.opts & EXITKILL != 0 {
                self.send_sig(pid, None, SigInfo { sig: SIGKILL, code: SI_KERNEL, ..Default::default() });
            }
            if old.halt.sig != 0 {
                self.go_on(t, None);
            }
        }
        self.still_tracing();
    }
    fn still_tracing(&mut self) {
        self.tracing = !self.gone.is_empty() || self.tasks.iter().any(|(_, t)| t.trace.by != 0);
    }
    /// The end of `tid` can be told. Who ignores SIGCHLD does not want to know.
    pub fn gone_ready(&mut self, tid: u32, status: i32) {
        let Some(i) = self.gone.iter().position(|g| g.tid == tid) else { return };
        let g = &mut self.gone[i];
        (g.status, g.ready) = (status, true);
        let g = *g;
        let boss = self.tasks.get(g.by).map_or(0, |t| t.pid);
        let act = self.procs.get(boss).and_then(|p| p.actions.get(SIGCHLD as usize)).copied().unwrap_or_default();
        if act.handler == SIG_IGN || act.flags & SA_NOCLDWAIT != 0 {
            self.gone.remove(i);
        }
        let (code, val) = ended(status);
        self.tell_tracer(g.by, tid, g.uid, code, val);
    }
    /// A thread took over the number of its process (exec): whom it traces, and what it was not told yet, knows it by the new one.
    pub fn trace_renumber(&mut self, old: u32, new: u32) {
        self.gone.retain(|g| g.tid != new);
        self.gone.iter_mut().filter(|g| g.by == old).for_each(|g| g.by = new);
        let mine: Vec<u32> = self.tasks.iter().filter(|(_, t)| t.trace.by == old).map(|t| t.0).collect();
        mine.into_iter().for_each(|t| {
            if let Some(t) = self.tasks.get_mut(t) {
                t.trace.by = new
            }
        });
    }
}

/// Who is traced has a tracer, in another process: when a tracer ends, `trace_ended` lets everybody go. A thread that stood still for
/// nobody would do so for ever.
pub fn tracers_ok(m: &Machine) -> bool {
    let traced = |t: &Task| m.tracing && m.tasks.get(t.trace.by).is_some_and(|b| b.pid != t.pid);
    // As PTRACE_CONT refuses it: 0 is none, and `bit` knows no others.
    let signals = |t: &Task| [t.trace.halt.sig, t.trace.give.sig].iter().all(|s| (0..=64).contains(s));
    m.tasks.iter().all(|(_, t)| signals(t) && if t.trace.by == 0 { t.trace.halt.sig == 0 } else { traced(t) })
        && m.gone.iter().all(|g| m.tracing && m.tasks.get(g.by).is_some())
}
/// `si_code` and `si_status` for the status of something that has ended.
pub fn ended(st: i32) -> (i32, i32) {
    match st {
        s if s & 0x7f == 0 => (1, s >> 8 & 0xff),
        s => (if s & 0x80 != 0 { 3 } else { 2 }, s & 0x7f),
    }
}

impl K<'_> {
    /// The number that the tracer of the current thread has for `real`; 0 if it has none.
    pub fn for_tracer(&self, real: u32) -> u64 {
        let boss = self.m.tasks.get(self.task().trace.by).and_then(|t| self.m.procs.get(t.pid));
        boss.map_or(0, |p| self.m.vpid(p.ns.pid, real)) as u64
    }
    /// The right to trace: the one place that decides it (Linux: `ptrace_attach`, PTRACE_MODE_ATTACH_REALCREDS).
    /// Nobody traces a thread of its own process, one that has a tracer, or a process it may not look into with its real ids;
    /// capabilities count as far as they reach into the user namespace of that process.
    fn may_trace(&self, tid: u32) -> Result<(), Errno> {
        let t = self.m.tasks.get(tid).ok_or(Errno::ESRCH)?;
        let p = self.m.procs.get(t.pid).filter(|p| p.exit.is_none()).ok_or(Errno::ESRCH)?;
        if t.pid == self.pid() || t.trace.by != 0 || !self.may_access(p, &t.creds, true) {
            return Err(Errno::EPERM);
        }
        Ok(())
    }
    /// The current process may not gain rights by exec: somebody without the right to trace anybody holds it.
    pub fn held_down(&self) -> bool {
        let t = self.task().trace;
        t.by != 0 && !t.strong
    }
    /// The current thread asks to be traced by who made it. That must be allowed everything this one is.
    fn trace_me(&mut self) -> Res {
        let (t, p) = (self.task(), self.proc());
        let boss = [t.trace.maker, p.ppid].into_iter().find(|&b| self.m.tasks.get(b).is_some_and(|b| b.pid == p.ppid));
        let q = self.m.procs.get(p.ppid).filter(|q| q.exit.is_none());
        let (Some(boss), Some(q)) = (boss, q) else { return Err(Errno::EPERM) };
        // Who asks, and the thread that made it, which is to trace.
        let (mine, theirs) = (&t.creds, self.m.tasks.get(boss).map_or_else(|| self.m.creds_of(q), |b| &*b.creds));
        let less = mine.cred().ns == theirs.cred().ns && mine.caps().permitted & !theirs.caps().permitted == 0;
        if t.trace.by != 0 || !less && !capable_in(self.m, theirs.cred(), mine.cred().ns, cap::SYS_PTRACE) {
            return Err(Errno::EPERM);
        }
        let strong = self.capable(cap::SYS_PTRACE);
        self.m.tracing = true;
        let t = self.task_mut();
        t.trace = Trace { by: boss, strong, ..t.trace.freed() };
        Ok(0)
    }
    /// A new thread or process: traced from its first moment, if the tracer of the current one asked for that. Event to tell, if any.
    pub fn trace_child(&mut self, t: &mut Task, flags: u64) {
        const CLONE_PTRACE: u64 = 0x2000;
        const CLONE_UNTRACED: u64 = 0x80_0000;
        t.trace.maker = self.m.cur;
        let me = self.task().trace;
        if me.by == 0 {
            return;
        }
        let e = if flags & 0x4000 != 0 {
            VFORK
        } else if flags & 0x1_00ff == SIGCHLD as u64 {
            FORK
        } else {
            CLONE
        };
        let tell = me.opts & 1 << e != 0 && flags & CLONE_UNTRACED == 0;
        if tell {
            self.task_mut().trace.due = (e, self.for_tracer(t.tid));
        }
        if tell || flags & CLONE_PTRACE != 0 {
            t.trace = Trace {
                by: me.by,
                strong: me.strong,
                opts: me.opts,
                seized: me.seized,
                intr: me.seized,
                maker: self.m.cur,
                ..Default::default()
            };
            t.check = true;
            if !me.seized {
                t.pending.add(SigInfo { sig: SIGSTOP, ..Default::default() }, false);
            }
        }
    }
    /// At the beginning of a call, or when a blocked one is looked at again. None: the thread stands still now.
    pub fn call_begins(&mut self, resumed: bool) -> Option<bool> {
        let nr = regs!(self).x[RET];
        let timed = self.task().until.is_some();
        let t = self.task_mut();
        if std::mem::take(&mut t.trace.fresh) {
            t.in_sys = false;
            return Some(false);
        }
        if t.trace.by == 0 || t.trace.entered || t.trace.dying {
            return Some(resumed);
        }
        t.trace.nr = if resumed && restart(nr, timed) == -516 { 219 } else { nr };
        if !t.trace.calls {
            return Some(resumed);
        }
        (t.trace.entered, t.trace.fresh, t.in_sys) = (true, !resumed, true);
        let tid = self.m.cur;
        self.park();
        self.m.trap(tid, Why::Enter);
        None
    }
    /// At the end of a call: tell what happened in it, and that it ended.
    #[inline]
    pub fn call_ends(&mut self) {
        if self.m.tracing {
            self.tell_end();
        }
    }
    fn tell_end(&mut self) {
        let tid = self.m.cur;
        let Some(t) = self.m.tasks.get_mut(tid).filter(|t| t.trace.by != 0) else { return };
        t.trace.entered = false;
        if t.trace.due.0 != 0 {
            t.trace.owe = true;
            self.park();
            self.m.tell_event(tid);
        } else if t.trace.calls {
            self.park();
            self.m.trap(tid, Why::Leave);
        }
    }
    /// The current thread is about to end with `status`; true if its tracer wants to see that first.
    pub fn last_look(&mut self, status: i32) -> bool {
        let tid = self.m.cur;
        let t = self.task_mut();
        if t.trace.by == 0 || t.trace.opts & 1 << EXIT == 0 || t.trace.dying {
            return false;
        }
        (t.trace.dying, t.trace.due) = (true, (EXIT, status as u64));
        self.park();
        self.m.tell_event(tid)
    }
    /// Read another process's memory. Asks for the right each time; writes only into the caller's own.
    pub fn sys_process_vm_readv(&mut self, a: [u64; 6]) -> Res {
        if !NATIVE {
            return Err(Errno::ENOSYS);
        }
        let [pid, lv, ln, rv, rn, flags] = a;
        if flags != 0 {
            return Err(Errno::EINVAL);
        }
        let (to, from) = (self.iov(lv, ln)?, self.iov_elsewhere(rv, rn)?);
        let len = to.len().min(from.len());
        let t = self.m.tasks.get(self.rp(pid as u32)?).ok_or(Errno::ESRCH)?;
        let p = self.m.procs.get(t.pid).filter(|p| p.exit.is_none()).ok_or(Errno::ESRCH)?;
        if !self.may_access(p, &t.creds, true) {
            return Err(Errno::EPERM);
        }
        let (mm, done) = (p.mm, self.did() as usize);
        let end = len.min(done + crate::io::STEP as usize);
        let (mut at, mut c, mut b) = (done, from.seek(done as u64), [0u8; 4096]);
        while at < end {
            let Some((va, n)) = from.chunk(&mut c) else { break };
            let mut o = 0;
            while o < n && at < end {
                let v = va.wrapping_add(o as u64);
                let k = (n - o).min(end - at).min(4096 - (v & 4095) as usize);
                let r = self.m.mm_read(mm, v, &mut b[..k]).and_then(|_| self.scatter(&to, at, &b[..k]));
                match r {
                    Ok(w) => at += w,
                    Err(e) if at == 0 => return Err(e),
                    Err(_) => return Ok(at as u64),
                }
                if r != Ok(k) {
                    return Ok(at as u64);
                }
                o += k;
            }
        }
        self.copied((at - done) as u64, len as u64)
    }
    pub fn sys_ptrace(&mut self, op: u64, tid: u64, addr: u64, data: u64) -> Res {
        if !NATIVE {
            return Err(Errno::EPERM);
        }
        let me = self.m.cur;
        if op == PTRACE_TRACEME {
            return self.trace_me();
        }
        let tid = self.rp(tid as u32)?;
        if op == PTRACE_ATTACH || op == PTRACE_SEIZE {
            let seized = op == PTRACE_SEIZE;
            if seized && (addr != 0 || data & !(OPTIONS as u64) != 0) {
                return Err(Errno::EIO);
            }
            self.may_trace(tid)?;
            let theirs = self.m.tasks.get(tid).map_or(0, |t| t.creds.cred().ns);
            let strong = self.capable_in(theirs, cap::SYS_PTRACE);
            self.m.tracing = true;
            let Some(t) = self.m.tasks.get_mut(tid) else { return Err(Errno::ESRCH) };
            t.trace = Trace { by: me, strong, seized, opts: if seized { data as u32 } else { 0 }, ..t.trace.freed() };
            let pid = t.pid;
            if self.m.procs.get(pid).is_some_and(|p| p.stopped) {
                self.m.halt_stopped(pid);
            }
            // Its own stop comes even to one that stands already: it is heard when the tracer lets it go.
            if !seized {
                self.m.send_sig(pid, Some(tid), SigInfo { sig: SIGSTOP, ..Default::default() });
            }
            return Ok(0);
        }
        // What is not here yet writes registers or memory, or steps.
        const KNOWN: [u64; 15] = [
            PTRACE_PEEKTEXT,
            PTRACE_PEEKDATA,
            PTRACE_CONT,
            PTRACE_KILL,
            PTRACE_GETREGS,
            PTRACE_GETFPREGS,
            PTRACE_DETACH,
            PTRACE_SYSCALL,
            PTRACE_SETOPTIONS,
            PTRACE_GETEVENTMSG,
            PTRACE_GETSIGINFO,
            PTRACE_GETREGSET,
            PTRACE_INTERRUPT,
            PTRACE_LISTEN,
            PTRACE_GET_SYSCALL_INFO,
        ];
        if !KNOWN.contains(&op) {
            return Err(Errno::EPERM);
        }
        let t = self.m.tasks.get(tid).filter(|t| t.trace.by == me).ok_or(Errno::ESRCH)?;
        let (pid, tr) = (t.pid, t.trace);
        let halt = tr.halt;
        let stopped = self.m.procs.get(pid).is_some_and(|p| p.stopped);
        match op {
            PTRACE_KILL => {
                self.m.send_sig(pid, None, SigInfo { sig: SIGKILL, code: SI_KERNEL, ..Default::default() });
                return Ok(0);
            }
            PTRACE_INTERRUPT => {
                if !tr.seized {
                    return Err(Errno::EIO);
                }
                if tr.listen {
                    self.m.halt(tid, Why::Group, halt);
                } else if halt.sig == 0 && stopped && !tr.ran {
                    self.m.halt_stopped(pid);
                } else if let Some(t) = self.m.tasks.get_mut(tid) {
                    (t.trace.intr, t.check) = (true, true);
                    self.m.attn = true;
                    if halt.sig == 0 {
                        self.m.make_ready(tid);
                    }
                }
                return Ok(0);
            }
            _ if halt.sig == 0 || tr.listen => return Err(Errno::ESRCH),
            _ => {}
        }
        let t = self.m.tasks.get(tid).ok_or(Errno::ESRCH)?;
        match op {
            PTRACE_CONT | PTRACE_SYSCALL | PTRACE_DETACH => {
                if data > 64 {
                    return Err(Errno::EIO);
                }
                // The signal it stopped for, or another one, which then comes from the tracer as the traced process sees it.
                let s = match data as i32 {
                    0 => SigInfo::default(),
                    s if s == halt.sig && tr.why == Why::Signal => halt,
                    sig => {
                        let q = self.m.procs.get(pid).ok_or(Errno::ESRCH)?;
                        SigInfo {
                            sig,
                            code: SI_USER,
                            pid: self.m.vpid(q.ns.pid, self.pid()),
                            uid: uid_seen(self.m.creds_of(q).cred(), self.creds().ruid()),
                            ..Default::default()
                        }
                    }
                };
                if let Some(t) = self.m.tasks.get_mut(tid) {
                    if op == PTRACE_DETACH {
                        t.trace = t.trace.freed();
                    }
                    t.trace.calls = op == PTRACE_SYSCALL;
                }
                self.m.go_on(tid, (tr.why == Why::Signal).then_some(s));
                // Around a call it is sent, by nobody; events and stops of the whole process take none.
                if s.sig != 0 && matches!(tr.why, Why::Enter | Why::Leave) {
                    self.m.send_sig(pid, Some(tid), SigInfo { sig: s.sig, code: SI_KERNEL, ..Default::default() });
                }
                if op == PTRACE_DETACH {
                    self.m.still_tracing();
                }
            }
            PTRACE_LISTEN => {
                if tr.why != Why::Group || !tr.seized {
                    return Err(Errno::EIO);
                }
                if halt.sig != SIGTRAP && !stopped {
                    // It was continued before anybody listened.
                    self.m.trap(tid, Why::Group);
                } else if let Some(t) = self.m.tasks.get_mut(tid) {
                    t.trace.listen = true;
                }
            }
            PTRACE_SETOPTIONS => {
                if data & !(OPTIONS as u64) != 0 {
                    return Err(Errno::EINVAL);
                }
                if let Some(t) = self.m.tasks.get_mut(tid) {
                    t.trace.opts = data as u32;
                }
            }
            PTRACE_GETEVENTMSG => self.put_u64(data, tr.msg)?,
            PTRACE_GETSIGINFO => {
                let b = t
                    .stop_info(
                        self.m.procs.get(pid).map_or((0, 0), |p| {
                            (self.m.vpid(p.ns.pid, tid), uid_seen(self.m.creds_of(p).cred(), self.m.creds_of(p).ruid()))
                        }),
                    )
                    .ok_or(Errno::EINVAL)?;
                self.put(data, &b)?;
            }
            PTRACE_GET_SYSCALL_INFO => {
                let b = t.call_info();
                let n = b.len().min(addr as usize);
                self.put(data, &b[..n])?;
                return Ok(b.len() as u64);
            }
            PTRACE_PEEKTEXT | PTRACE_PEEKDATA => {
                let (mm, mut b) = (self.m.procs.get(pid).ok_or(Errno::ESRCH)?.mm, [0u8; 8]);
                self.m.mm_read(mm, addr, &mut b).map_err(|_| Errno::EIO)?;
                self.put(data, &b)?;
            }
            PTRACE_GETREGS => self.put(data, &t.user_regs())?,
            PTRACE_GETFPREGS => self.put(data, &t.fp_regs()[..512])?,
            _ => {
                let (b, unit) = match addr {
                    NT_PRSTATUS => (t.user_regs(), 8),
                    NT_PRFPREG => (t.fp_regs()[..512].to_vec(), 4),
                    NT_X86_XSTATE => (t.fp_regs(), 8),
                    _ => return Err(Errno::EINVAL),
                };
                let (at, len) = (self.get_u64(data)?, self.get_u64(data.wrapping_add(8))?);
                if len % unit != 0 {
                    return Err(Errno::EINVAL);
                }
                let n = b.len().min(len as usize);
                self.put(at, &b[..n])?;
                self.put(data.wrapping_add(8), &(n as u64).to_le_bytes())?;
            }
        }
        Ok(0)
    }
    /// A traced thread of this process that has something to say: `any` such thread at all, and the first that stopped or, if asked for, has ended.
    pub fn traced_child(&mut self, only_me: bool, ends: bool, hit: impl Fn(u32, Option<&Proc>) -> bool) -> (bool, Option<Told>) {
        if !self.m.tracing {
            return (false, None);
        }
        let (me, pid) = (self.m.cur, self.pid());
        let mine = |by: u32| if only_me { by == me } else { self.m.tasks.get(by).is_some_and(|b| b.pid == pid) };
        let mut any = false;
        for g in self.m.gone.iter().filter(|g| mine(g.by) && hit(g.tid, self.m.procs.get(g.pid))) {
            any = true;
            if g.ready && ends {
                return (true, Some((g.tid, g.status, g.uid, 0, true)));
            }
        }
        for (tid, t) in self.m.tasks.iter().filter(|(_, t)| t.trace.by != 0 && mine(t.trace.by)) {
            let Some(p) = self.m.procs.get(t.pid).filter(|p| hit(tid, Some(p))) else { continue };
            any = true;
            if t.trace.halt.sig != 0 && !t.trace.told {
                return (true, Some((tid, t.trace.status(), t.creds.ruid(), p.cpu, false)));
            }
        }
        (any, None)
    }
}

/// What a blocked call returns inside Linux when a signal comes: the tracer sees it, the program does not. By the program's number of the call.
fn restart(nr: u64, timed: bool) -> i64 {
    match nr {
        7 | 35 | 230 => -516,
        202 if timed => -516,
        23 | 34 | 130 | 270 | 271 => -514,
        65 | 128 | 220 | 232 | 281 | 441 => -4,
        _ => -512,
    }
}

impl Task {
    /// The result of the call as the tracer sees it, and the call's number.
    fn call_regs(&self) -> (u64, u64) {
        let rax = self.regs.x[RET];
        match self.trace.why {
            Why::Enter => (-38i64 as u64, self.trace.nr),
            Why::Event(EXEC) => (0, self.trace.nr),
            Why::Event(_) => (-38i64 as u64, self.trace.nr),
            _ if self.in_sys => (restart(rax, self.until.is_some()) as u64, rax),
            Why::Leave => (rax, self.trace.nr),
            _ => (rax, u64::MAX),
        }
    }
    /// `ptrace_syscall_info`.
    fn call_info(&self) -> Vec<u8> {
        let (op, x) = (
            match self.trace.why {
                Why::Enter => 1u32,
                Why::Leave => 2,
                _ => 0,
            },
            &self.regs.x,
        );
        let mut b = vec![];
        [op, arch::AUDIT].iter().for_each(|v| b.extend(v.to_le_bytes()));
        [self.regs.pc, x[2]].iter().for_each(|v| b.extend(v.to_le_bytes()));
        let (rax, nr) = self.call_regs();
        match op {
            1 => [nr].iter().chain(&x[10..16]).for_each(|v| b.extend(v.to_le_bytes())),
            2 => {
                b.extend(rax.to_le_bytes());
                b.push((rax as i64 >= -4095 && (rax as i64) < 0) as u8);
            }
            _ => {}
        }
        b
    }
    /// `siginfo` of what it stands still for, with its own number and user as it sees them itself. None: stopped with its process, and not seized.
    fn stop_info(&self, (tid, uid): (u32, u32)) -> Option<[u8; 128]> {
        let code = match self.trace.why {
            Why::Signal => return Some(self.trace.halt.to_bytes()),
            Why::Group if !self.trace.seized => return None,
            _ => self.trace.status() >> 8,
        };
        let mut b = [0; 128];
        for (o, v) in [(0, self.trace.halt.sig as u32), (8, code as u32), (16, tid), (20, uid)] {
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        Some(b)
    }
    /// Linux's registers. In a blocked call the program counter is behind it and the result says "to be restarted".
    fn user_regs(&self) -> Vec<u8> {
        let (rax, orig) = self.call_regs();
        arch::user_regs(&self.regs, rax, orig)
    }
    fn fp_regs(&self) -> Vec<u8> {
        arch::fp_regs(&self.regs)
    }
}
