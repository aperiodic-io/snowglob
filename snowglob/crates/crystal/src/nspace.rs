//! Namespaces: which users, processes, network, host name and IPC objects a process sees, and what its capabilities reach.
//! Ids are kept as the first namespace has them, everywhere; they are translated where they enter or leave the kernel.
//! Number 0 is the first namespace of each kind. Mount namespaces are in `mount`. Unlike in Linux they belong to a
//! process, not to a thread: a process with several threads cannot leave its own. Working folder, root, umask and the
//! table of descriptors do belong to a thread, as in Linux: one of several can unshare them (CLONE_FS, CLONE_FILES).
use crate::codec;
use crate::creds::Creds;
use crate::kern::*;
use crate::state::*;
use snowglob_fs::{cap, Cred, Errno, IdMap};
use std::sync::Arc;

pub const CLONE_NEWNS: u64 = 0x20000;
pub const CLONE_NEWCGROUP: u64 = 0x0200_0000;
pub const CLONE_NEWUTS: u64 = 0x0400_0000;
pub const CLONE_NEWIPC: u64 = 0x0800_0000;
pub const CLONE_NEWUSER: u64 = 0x1000_0000;
pub const CLONE_NEWPID: u64 = 0x2000_0000;
pub const CLONE_NEWNET: u64 = 0x4000_0000;
pub const NAMESPACES: u64 = CLONE_NEWNS | CLONE_NEWCGROUP | CLONE_NEWUTS | CLONE_NEWIPC | CLONE_NEWUSER | CLONE_NEWPID | CLONE_NEWNET;
/// Of each kind. A machine has at most 16384 processes.
pub const NS_MAX: usize = 1024;
/// Namespaces inside each other, as in Linux.
const DEPTH: u32 = 32;
/// What stands for an id that has none here.
pub const NOBODY: u32 = 65534;

/// The namespaces of a process.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Spaces {
    pub mnt: u32,
    pub pid: u32,
    /// For children; `pid` itself never changes.
    pub pid_kids: u32,
    pub net: u32,
    pub uts: u32,
    pub ipc: u32,
    pub cgroup: u32,
}
codec!(struct Spaces { mnt, pid, pid_kids, net, uts, ipc, cgroup });

#[derive(Clone)]
pub struct UserNs {
    pub parent: u32,
    pub level: u32,
    /// Who made it: has all capabilities in it while in `parent`.
    pub owner: u32,
    pub uid: Vec<(u32, u32, u32)>,
    pub gid: Vec<(u32, u32, u32)>,
    pub setgroups: bool,
    /// The maker had CAP_SETFCAP, which mapping root needs.
    pub setfcap: bool,
    pub serial: u32,
}
codec!(struct UserNs { parent, level, owner, uid, gid, setgroups, setfcap, serial });

#[derive(Clone)]
pub struct PidNs {
    pub parent: u32,
    pub level: u32,
    pub user: u32,
    pub serial: u32,
    /// Its process 1, by its real number; 0 until there is one.
    pub init: u32,
    pub dead: bool,
    pub next: u32,
    /// (number inside, real number), ordered. Ends of processes leave entries behind; `new_pid` clears those of a number
    /// that it gives out again.
    pub map: Vec<(u32, u32)>,
}
codec!(struct PidNs { parent, level, user, serial, init, dead, next, map });

#[derive(Clone)]
pub struct NetNs {
    pub user: u32,
    pub serial: u32,
    /// The loopback device is up. There is no other device.
    pub up: bool,
    /// The IPv4 addresses of lo in a network of the machine's own, as (label, address), in Linux's order: 127.0.0.1 from when it
    /// first came up, and what `SIOCSIFADDR` gave it under `lo` or a label (`lo:0`). Empty in the first network, whose addresses
    /// are fixed. See `ifaddr.rs`.
    pub addrs: Vec<(Arc<[u8]>, [u8; 4])>,
    /// lo of a network of the machine's own has had an address: from then on only what one says is loopback's.
    pub given: bool,
}
codec!(struct NetNs { user, serial, up, addrs, given });

/// IPC and cgroup namespaces, and the host name.
#[derive(Clone)]
pub struct PlainNs {
    pub user: u32,
    pub serial: u32,
    pub name: Arc<[u8]>,
}
codec!(struct PlainNs { user, serial, name });

/// Like Linux's, which programs compare with these numbers.
const FIRST: [u32; 7] = [0xeffffffd, 0xeffffffc, 0xf0000000 - 0x100, 0xf0000001, 0xeffffffe, 0xefffffff, 0xeffffffb];
pub const NS_NAMES: [&str; 7] = ["user", "pid", "net", "mnt", "uts", "ipc", "cgroup"];

impl Machine {
    pub fn next_serial(&mut self) -> u32 {
        self.ns_serial = self.ns_serial.wrapping_add(1).max(1);
        0xf000_0100u32.wrapping_add(self.ns_serial)
    }
    pub fn first_spaces(&mut self) {
        self.users.insert(UserNs {
            parent: 0,
            level: 0,
            owner: 0,
            uid: vec![],
            gid: vec![],
            setgroups: true,
            setfcap: true,
            serial: FIRST[0],
        });
        self.pidns.insert(PidNs { parent: 0, level: 0, user: 0, serial: FIRST[1], init: 1, dead: false, next: 0, map: vec![] });
        self.nets.insert(NetNs { user: 0, serial: FIRST[2], up: true, addrs: vec![], given: false });
        self.utses.insert(PlainNs { user: 0, serial: FIRST[4], name: self.hostname.clone() });
        self.ipcs.insert(PlainNs { user: 0, serial: FIRST[5], name: Default::default() });
        self.cgroups.insert(PlainNs { user: 0, serial: FIRST[6], name: Default::default() });
    }
    /// The number that shows which namespace this is.
    pub fn ns_serial(&self, p: &Proc, kind: usize) -> u32 {
        let s = &p.ns;
        match kind {
            0 => self.users.get(self.creds_of(p).cred().ns).map(|n| n.serial),
            1 => self.pidns.get(s.pid).map(|n| n.serial),
            2 => self.nets.get(s.net).map(|n| n.serial),
            3 => self.mntns.get(s.mnt).map(|n| n.serial),
            4 => self.utses.get(s.uts).map(|n| n.serial),
            5 => self.ipcs.get(s.ipc).map(|n| n.serial),
            _ => self.cgroups.get(s.cgroup).map(|n| n.serial),
        }
        .unwrap_or(0)
    }

    /// User 0 and group 0 of a namespace; where there is none, root's of the machine.
    pub fn root_of(&self, ns: u32) -> (u32, u32) {
        let n = self.users.get(ns).filter(|_| ns != 0);
        n.map_or((0, 0), |n| (IdMap::outside(&n.uid, 0).unwrap_or(0), IdMap::outside(&n.gid, 0).unwrap_or(0)))
    }
    /// User 0 of a namespace, `u32::MAX` if there is none.
    pub fn root_uid(&self, ns: u32) -> u32 {
        if ns == 0 {
            0
        } else {
            self.users.get(ns).and_then(|n| IdMap::outside(&n.uid, 0)).unwrap_or(u32::MAX)
        }
    }

    // ---- process numbers ----
    /// The number that namespace `ns` has for a process, thread or group; 0 if none.
    #[inline]
    pub fn vpid(&self, ns: u32, real: u32) -> u32 {
        if ns == 0 || real == 0 {
            return real;
        }
        self.pidns.get(ns).and_then(|n| n.map.iter().find(|e| e.1 == real)).map_or(0, |e| e.0)
    }
    /// The real number behind one that `ns` uses.
    #[inline]
    pub fn rpid(&self, ns: u32, v: u32) -> Option<u32> {
        if ns == 0 {
            return Some(v);
        }
        let n = self.pidns.get(ns)?;
        n.map.binary_search_by_key(&v, |e| e.0).ok().map(|i| n.map[i].1)
    }
    pub fn pid_in_use(&self, p: u32) -> bool {
        self.tasks.get(p).is_some()
            || self.procs.get(p).is_some()
            || self.gone.iter().any(|g| g.tid == p)
            || self.procs.iter().any(|(_, q)| q.pgid == p || q.sid == p)
    }
    /// The first process of this namespace did not come to be. As on Linux there will be no other.
    pub fn close_unborn(&mut self, ns: u32) {
        if let Some(n) = self.pidns.get_mut(ns).filter(|n| ns != 0 && n.init == 0) {
            n.dead = true;
        }
    }
    /// Give `real` a number in `ns` and in all around it.
    pub fn number(&mut self, mut ns: u32, real: u32) -> Result<(), Errno> {
        // All or nothing: a number left behind by a failure could be that of a process 1.
        let mut up = ns;
        while up != 0 {
            let n = self.pidns.get(up).filter(|n| !n.dead).ok_or(Errno::ENOMEM)?;
            // Of more numbers than there are processes, groups and sessions one is free.
            if n.map.len() >= 32000 && n.map.iter().filter(|e| self.pid_in_use(e.1)).count() >= 32000 {
                return Err(Errno::EAGAIN);
            }
            up = n.parent;
        }
        while ns != 0 {
            let n = self.pidns.get(ns).ok_or(Errno::ENOMEM)?;
            if n.dead {
                return Err(Errno::ENOMEM);
            }
            let parent = n.parent;
            if n.map.len() > 64 + 4 * self.tasks.len() {
                let gone: Vec<u32> = n.map.iter().map(|e| e.1).filter(|&r| !self.pid_in_use(r)).collect();
                self.pidns.get_mut(ns).ok_or(Errno::ENOMEM)?.map.retain(|e| !gone.contains(&e.1));
            }
            loop {
                let n = self.pidns.get(ns).ok_or(Errno::ENOMEM)?;
                let v = n.next;
                let at = n.map.binary_search_by_key(&v, |e| e.0);
                let free = at.is_err() || at.is_ok_and(|i| !self.pid_in_use(n.map[i].1));
                let n = self.pidns.get_mut(ns).ok_or(Errno::ENOMEM)?;
                n.next = if v >= 32767 { 300 } else { v + 1 };
                match at {
                    Err(i) => n.map.insert(i, (v, real)),
                    Ok(i) if free => n.map[i].1 = real,
                    _ => continue,
                }
                if v == 1 {
                    n.init = real;
                }
                break;
            }
            ns = parent;
        }
        Ok(())
    }
    /// Is process namespace `ns` the same as `top` or inside it?
    pub fn pid_inside(&self, mut ns: u32, top: u32) -> bool {
        while ns != top && ns != 0 {
            ns = self.pidns.get(ns).map_or(0, |n| n.parent);
        }
        ns == top
    }
    /// Process 1 of a namespace other than the first: kept from signals of its own that it does not handle.
    pub fn is_ns_init(&self, p: &Proc) -> bool {
        p.ns.pid != 0 && self.pidns.get(p.ns.pid).is_some_and(|n| n.init == p.pid)
    }
    /// The end of process 1 is the end of all others in its namespace.
    pub fn end_pid_ns(&mut self, init: u32) {
        let Some(p) = self.procs.get(init) else { return };
        if !self.is_ns_init(p) {
            return;
        }
        let ns = p.ns.pid;
        if let Some(n) = self.pidns.get_mut(ns) {
            n.dead = true;
        }
        let all: Vec<u32> = self.procs.iter().filter(|(i, p)| *i != init && self.pid_inside(p.ns.pid, ns)).map(|p| p.0).collect();
        for &v in &all {
            self.exit_group(v, crate::signal::SIGKILL);
        }
        // Parents outside wait for theirs themselves.
        for &v in &all {
            if self.procs.get(v).is_some_and(|p| p.ppid == init || all.contains(&p.ppid)) {
                self.reap_proc(v);
            }
        }
    }

    // ---- what is still used ----
    /// After a process has ended or changed: drop namespaces and mounts that nothing refers to any more.
    pub fn sweep(&mut self) {
        if self.ns_serial == 0 {
            return;
        }
        let mut u: std::collections::BTreeSet<u32> = [0].into();
        let (mut p, mut n, mut t, mut i, mut c, mut m) = (u.clone(), u.clone(), u.clone(), u.clone(), u.clone(), u.clone());
        for (_, q) in self.procs.iter() {
            u.insert(self.creds_of(q).cred().ns);
            u.extend(q.threads.iter().filter_map(|&t| self.tasks.get(t)).map(|t| t.creds.cred().ns));
            p.extend([q.ns.pid, q.ns.pid_kids]);
            n.insert(q.ns.net);
            if q.exit.is_none() {
                t.insert(q.ns.uts);
                i.insert(q.ns.ipc);
                c.insert(q.ns.cgroup);
                m.insert(q.ns.mnt);
            }
        }
        n.extend(self.socks.iter().map(|s| s.1.net));
        self.end_mntns(&m);
        let mounts = self.live_mounts(&m);
        for &i in &mounts {
            if let Some(x) = self.mounts.get(i) {
                u.insert(x.user);
                if x.kind == crate::mount::PROC {
                    p.insert(x.pidns);
                }
            }
        }
        for (_, f) in self.files.iter() {
            if let FileKind::IdMap(_, ns, _) = &f.kind {
                u.insert(*ns);
            }
        }
        let up = |s: &std::collections::BTreeSet<u32>, f: &dyn Fn(u32) -> u32| -> std::collections::BTreeSet<u32> {
            let mut out = s.clone();
            for &x in s {
                let mut at = x;
                while at != 0 {
                    at = f(at);
                    out.insert(at);
                }
            }
            out
        };
        let p = up(&p, &|x| self.pidns.get(x).map_or(0, |n| n.parent));
        u.extend(p.iter().filter_map(|&x| self.pidns.get(x)).map(|n| n.user));
        u.extend(n.iter().filter_map(|&x| self.nets.get(x)).map(|n| n.user));
        u.extend(t.iter().filter_map(|&x| self.utses.get(x)).map(|n| n.user));
        u.extend(i.iter().filter_map(|&x| self.ipcs.get(x)).map(|n| n.user));
        u.extend(c.iter().filter_map(|&x| self.cgroups.get(x)).map(|n| n.user));
        u.extend(m.iter().filter_map(|&x| self.mntns.get(x)).map(|n| n.user));
        let u = up(&u, &|x| self.users.get(x).map_or(0, |n| n.parent));
        self.drop_mounts(&mounts, &m);
        macro_rules! drop_rest {
            ($t:ident, $keep:ident) => {
                for x in self.$t.iter().map(|x| x.0).filter(|x| !$keep.contains(x)).collect::<Vec<_>>() {
                    self.$t.remove(x);
                }
            };
        }
        for x in self.ipcs.iter().map(|x| x.0).filter(|x| !i.contains(x)).collect::<Vec<_>>() {
            self.drop_ipc(x);
        }
        drop_rest!(users, u);
        drop_rest!(pidns, p);
        drop_rest!(nets, n);
        drop_rest!(utses, t);
        drop_rest!(ipcs, i);
        drop_rest!(cgroups, c);
    }
}

/// Linux's `cap_capable`: does this one have capability `c` in user namespace `ns`? The maker of a namespace has all in it.
pub fn capable_in(m: &Machine, cred: &Cred, ns: u32, c: u32) -> bool {
    if ns == cred.ns {
        cred.has(c)
    } else {
        can(m, &opener(cred), ns, c)
    }
}
pub fn opener(c: &Cred) -> Opener {
    Opener { uid: c.uid, gid: c.gid, caps: c.caps, ns: c.ns }
}
fn can(m: &Machine, cred: &Opener, mut ns: u32, c: u32) -> bool {
    loop {
        if ns == cred.ns {
            return cred.caps >> c & 1 != 0;
        }
        let Some(n) = m.users.get(ns).filter(|_| ns != 0) else { return false };
        if n.parent == cred.ns && n.owner == cred.uid {
            return true;
        }
        ns = n.parent;
    }
}

impl K<'_> {
    pub fn capable_in(&self, ns: u32, c: u32) -> bool {
        capable_in(self.m, self.creds().cred(), ns, c)
    }
    pub fn need_in(&self, ns: u32, c: u32) -> Result<(), Errno> {
        if self.capable_in(ns, c) {
            Ok(())
        } else {
            Err(Errno::EPERM)
        }
    }

    // ---- numbers of processes and users, as this process sees them ----
    #[inline]
    pub fn vp(&self, real: u32) -> u32 {
        self.m.vpid(self.proc().ns.pid, real)
    }
    /// `ESRCH` for a number that means nothing here.
    #[inline]
    pub fn rp(&self, v: u32) -> Result<u32, Errno> {
        self.m.rpid(self.proc().ns.pid, v).ok_or(Errno::ESRCH)
    }
    /// The thread that a number stands for, or the caller for 0.
    pub fn thread(&self, v: u64) -> Result<u32, Errno> {
        let t = if v as u32 == 0 { self.m.cur } else { self.rp(v as u32)? };
        self.m.tasks.get(t).map(|_| t).ok_or(Errno::ESRCH)
    }
    /// The same for what kill and wait take: groups are negative, 0 and -1 mean something else.
    pub fn rp_signed(&self, v: i32) -> Result<i32, Errno> {
        Ok(match v {
            i32::MIN | -1 | 0 => v,
            v if v > 0 => self.rp(v as u32)? as i32,
            v => -(self.rp(v.unsigned_abs())? as i32),
        })
    }
    #[inline]
    pub fn vuid(&self, u: u32) -> u32 {
        uid_seen(self.creds().cred(), u)
    }
    #[inline]
    pub fn vgid(&self, g: u32) -> u32 {
        gid_seen(self.creds().cred(), g)
    }
    /// -1 stays; `EINVAL` for an id without a counterpart.
    pub fn ruid(&self, u: u32) -> Result<u32, Errno> {
        match &self.creds().cred().map {
            Some(m) if u != u32::MAX => IdMap::outside(&m.uid, u).ok_or(Errno::EINVAL),
            _ => Ok(u),
        }
    }
    pub fn rgid(&self, g: u32) -> Result<u32, Errno> {
        match &self.creds().cred().map {
            Some(m) if g != u32::MAX => IdMap::outside(&m.gid, g).ok_or(Errno::EINVAL),
            _ => Ok(g),
        }
    }

    // ---- making them ----
    /// The namespaces and credentials after `clone` or `unshare` with these flags.
    pub fn new_spaces(&mut self, flags: u64) -> Result<(Arc<Creds>, Spaces), Errno> {
        let p = self.proc();
        let (mut creds, mut ns) = (self.task().creds.clone(), p.ns);
        if flags & NAMESPACES == 0 {
            return Ok((creds, ns));
        }
        if flags & CLONE_NEWUSER != 0 {
            let cred = creds.cred();
            let up = self.m.users.get(cred.ns).ok_or(Errno::ENOMEM)?;
            let level = up.level + 1;
            if level > DEPTH || self.m.users.len() >= NS_MAX {
                return Err(Errno::ENOSPC);
            }
            // What changes the root could change what a set-id program trusts.
            if self.chrooted() {
                return Err(Errno::EPERM);
            }
            if let Some(m) = &cred.map {
                if IdMap::inside(&m.uid, cred.uid).is_none() || IdMap::inside(&m.gid, cred.gid).is_none() {
                    return Err(Errno::EPERM);
                }
            }
            let serial = self.m.next_serial();
            let setfcap = cred.has(cap::SETFCAP);
            let n = UserNs { parent: cred.ns, level, owner: cred.uid, uid: vec![], gid: vec![], setgroups: true, setfcap, serial };
            // Denied once is denied in all that follow.
            let setgroups = up_setgroups(self.m, cred.ns);
            let new = self.m.users.insert(UserNs { setgroups, ..n });
            creds = Arc::new(creds.in_user_ns(new, Default::default()));
        }
        let r = self.other_spaces(flags, creds.cred(), &mut ns);
        if r.is_err() {
            self.m.sweep();
        }
        r.map(|_| (creds, ns))
    }
    fn other_spaces(&mut self, flags: u64, cred: &Cred, ns: &mut Spaces) -> Result<(), Errno> {
        if flags & NAMESPACES & !CLONE_NEWUSER != 0 && !cred.has(cap::SYS_ADMIN) {
            return Err(Errno::EPERM);
        }
        let (user, full) = (cred.ns, Err(Errno::ENOSPC));
        if flags & CLONE_NEWUTS != 0 {
            if self.m.utses.len() >= NS_MAX {
                return full;
            }
            let (serial, name) = (self.m.next_serial(), self.hostname());
            ns.uts = self.m.utses.insert(PlainNs { user, serial, name });
        }
        if flags & CLONE_NEWIPC != 0 {
            if self.m.ipcs.len() >= NS_MAX {
                return full;
            }
            let serial = self.m.next_serial();
            ns.ipc = self.m.ipcs.insert(PlainNs { user, serial, name: Default::default() });
        }
        if flags & CLONE_NEWCGROUP != 0 {
            if self.m.cgroups.len() >= NS_MAX {
                return full;
            }
            let serial = self.m.next_serial();
            ns.cgroup = self.m.cgroups.insert(PlainNs { user, serial, name: Default::default() });
        }
        if flags & CLONE_NEWNET != 0 {
            if self.m.nets.len() >= NS_MAX {
                return full;
            }
            let serial = self.m.next_serial();
            ns.net = self.m.nets.insert(NetNs { user, serial, up: false, addrs: vec![], given: false });
        }
        if flags & CLONE_NEWPID != 0 {
            // Not a second one before the first has a process.
            if ns.pid != ns.pid_kids {
                return Err(Errno::EINVAL);
            }
            let level = self.m.pidns.get(ns.pid_kids).map_or(0, |n| n.level) + 1;
            if level > DEPTH || self.m.pidns.len() >= NS_MAX {
                return full;
            }
            let serial = self.m.next_serial();
            ns.pid_kids =
                self.m.pidns.insert(PidNs { parent: ns.pid_kids, level, user, serial, init: 0, dead: false, next: 1, map: vec![] });
        }
        if flags & CLONE_NEWNS != 0 {
            ns.mnt = self.copy_mounts(ns.mnt, user)?;
        }
        Ok(())
    }
    pub fn hostname(&self) -> Arc<[u8]> {
        self.m.utses.get(self.proc().ns.uts).map_or(Default::default(), |n| n.name.clone())
    }
    pub fn sys_sethostname(&mut self, at: u64, len: u64) -> Res {
        let uts = self.proc().ns.uts;
        self.need_in(self.m.utses.get(uts).map_or(0, |n| n.user), cap::SYS_ADMIN)?;
        if len > 64 {
            return Err(Errno::EINVAL);
        }
        let mut b = vec![0u8; len as usize];
        self.get(at, &mut b)?;
        if let Some(n) = self.m.utses.get_mut(uts) {
            n.name = b.into();
        }
        Ok(0)
    }
    pub fn sys_unshare(&mut self, flags: u64) -> Res {
        const THREADS: u64 = 0x10000 | 0x800 | 0x100;
        const FS: u64 = 0x200;
        const FILES: u64 = 0x400;
        const SYSVSEM: u64 = 0x40000;
        if flags & !(NAMESPACES | THREADS | FS | FILES | SYSVSEM) != 0 {
            return Err(Errno::EINVAL);
        }
        // What a thread cannot have alone, Linux refuses too: CLONE_VM, CLONE_SIGHAND, CLONE_THREAD.
        // Namespaces belong to processes here, so a thread of several cannot leave its own.
        if flags & (THREADS | NAMESPACES | SYSVSEM) != 0 && self.proc().threads.len() > 1 {
            return Err(Errno::EINVAL);
        }
        if flags & FILES != 0 {
            self.room_to_own_fds()?;
        }
        let (creds, ns) = self.new_spaces(flags)?;
        if flags & FILES != 0 {
            self.own_fds();
        }
        if flags & (FS | CLONE_NEWNS | CLONE_NEWUSER) != 0 {
            self.own_fsc();
        }
        let old = self.proc().ns.mnt;
        self.task_mut().creds = creds;
        let p = self.proc_mut();
        p.ns = ns;
        if ns.mnt != old {
            let f = self.task().fsc;
            self.m.move_fsc(f, old, ns.mnt);
        }
        self.m.sweep();
        Ok(0)
    }

    // ---- /proc/PID/uid_map, gid_map, setgroups ----
    /// Write a map, once. `who` is what opened the file and must be allowed to; for more than its own id the writer must be, too.
    pub fn write_idmap(&mut self, what: u8, ns: u32, who: &Opener, text: &[u8]) -> Result<(), Errno> {
        let me = &opener(self.creds().cred());
        let n = self.m.users.get(ns).ok_or(Errno::EPERM)?.clone();
        if !can(self.m, who, ns, cap::SYS_ADMIN) || (who.ns != ns && who.ns != n.parent) {
            return Err(Errno::EPERM);
        }
        let text = std::str::from_utf8(text).map_err(|_| Errno::EINVAL)?;
        if what == 2 {
            let allow = match text.trim_end() {
                "allow" => true,
                "deny" => false,
                _ => return Err(Errno::EINVAL),
            };
            if (allow && !n.setgroups) || (!allow && !n.gid.is_empty()) || ns == 0 {
                return Err(Errno::EPERM);
            }
            self.m.users.get_mut(ns).ok_or(Errno::EPERM)?.setgroups = allow;
            return Ok(());
        }
        let is_gid = what == 1;
        if ns == 0 || !(if is_gid { &n.gid } else { &n.uid }).is_empty() {
            return Err(Errno::EPERM);
        }
        let mut v: Vec<(u32, u32, u32)> = vec![];
        for line in text.split_terminator('\n') {
            let mut w = line.split_ascii_whitespace().map(|x| x.parse::<u32>());
            let (Some(Ok(a)), Some(Ok(b)), Some(Ok(len)), None) = (w.next(), w.next(), w.next(), w.next()) else {
                return Err(Errno::EINVAL);
            };
            let end = |x: u32| x.checked_add(len).filter(|&e| len > 0 && e != u32::MAX);
            let (ea, eb) = (end(a).ok_or(Errno::EINVAL)?, end(b).ok_or(Errno::EINVAL)?);
            if v.iter().any(|e| a < e.0 + e.2 && e.0 < ea || b < e.1 + e.2 && e.1 < eb) || v.len() >= 340 {
                return Err(Errno::EINVAL);
            }
            v.push((a, b, len));
        }
        if v.is_empty() {
            return Err(Errno::EINVAL);
        }
        let set = if is_gid { cap::SETGID } else { cap::SETUID };
        // Mapping root of the parent needs what that root could do to files.
        let root = !is_gid && v.iter().any(|e| e.1 == 0);
        if root && !(if who.ns == ns { n.setfcap } else { can(self.m, who, n.parent, cap::SETFCAP) }) {
            return Err(Errno::EPERM);
        }
        let up = self.m.users.get(n.parent).ok_or(Errno::EPERM)?;
        let up_map = if n.parent == 0 {
            vec![(0, 0, u32::MAX)]
        } else if is_gid {
            up.gid.clone()
        } else {
            up.uid.clone()
        };
        // One's own id may be mapped by anyone.
        let real = IdMap::outside(&up_map, v[0].1);
        let own = v.len() == 1
            && v[0].2 == 1
            && who.uid == n.owner
            && if is_gid { real == Some(who.gid) && !n.setgroups } else { real == Some(who.uid) };
        if !own && ![me, who].iter().all(|c| can(self.m, c, n.parent, set)) {
            return Err(Errno::EPERM);
        }
        for e in &mut v {
            // The whole run must lie in one run of the parent.
            let m = up_map.iter().find(|m| e.1 >= m.0 && e.1 - m.0 < m.2 && e.2 <= m.2 - (e.1 - m.0)).ok_or(Errno::EPERM)?;
            e.1 = m.1 + (e.1 - m.0);
        }
        let n = self.m.users.get_mut(ns).ok_or(Errno::EPERM)?;
        *(if is_gid { &mut n.gid } else { &mut n.uid }) = v;
        let map = Some(Arc::new(IdMap { uid: n.uid.clone(), gid: n.gid.clone() }));
        for i in self.m.tasks.keys() {
            if let Some(t) = self.m.tasks.get_mut(i).filter(|t| t.creds.cred().ns == ns) {
                t.creds = Arc::new(t.creds.with_map(map.clone()));
            }
        }
        for i in self.m.procs.keys() {
            if let Some(p) = self.m.procs.get_mut(i) {
                if let Some(c) = p.left.as_ref().filter(|c| c.cred().ns == ns) {
                    p.left = Some(Arc::new(c.with_map(map.clone())));
                }
            }
        }
        Ok(())
    }
    /// The text of a map, with the outer ids as the reader's namespace has them.
    pub fn idmap_text(&self, ns: u32, gid: bool, s: &mut String) {
        use std::fmt::Write;
        let me = &self.creds().cred();
        let Some(n) = self.m.users.get(ns) else { return };
        if ns == 0 {
            let _ = writeln!(s, "{:10} {:10} {:10}", 0, 0, u32::MAX);
            return;
        }
        // Read from inside, the outer ids are those of the parent.
        let view = if me.ns == ns { n.parent } else { me.ns };
        let to = self.m.users.get(view).filter(|_| view != 0).map(|u| if gid { &u.gid } else { &u.uid });
        for e in if gid { &n.gid } else { &n.uid } {
            let out = to.map_or(Some(e.1), |m| IdMap::inside(m, e.1)).unwrap_or(u32::MAX);
            let _ = writeln!(s, "{:10} {:10} {:10}", e.0, out, e.2);
        }
    }
}
fn up_setgroups(m: &Machine, ns: u32) -> bool {
    m.users.get(ns).is_some_and(|n| n.setgroups)
}
pub fn uid_seen(c: &Cred, u: u32) -> u32 {
    c.map.as_ref().map_or(u, |m| IdMap::inside(&m.uid, u).unwrap_or(NOBODY))
}
pub fn gid_seen(c: &Cred, g: u32) -> u32 {
    c.map.as_ref().map_or(g, |m| IdMap::inside(&m.gid, g).unwrap_or(NOBODY))
}
