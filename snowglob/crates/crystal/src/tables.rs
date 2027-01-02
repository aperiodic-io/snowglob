//! What the tables of a machine promise each other: which are ordered, what stands in them once only, and what a number in one of them
//! leads to in another. The code that runs relies on it (a search in an ordered list, the first hit in one without doubles) and keeps
//! it, so a stored machine that breaks it was damaged. It is refused where it is read (`codec::sane`), as a list out of order loses
//! entries without a sound: a seal that isn't found is a file that can be written.
//!
//! In debug builds the same is asked after every system call, of every machine: so a rule that a running one breaks is noticed in the
//! tests, before it refuses somebody's stored machine.
use std::collections::{BTreeMap, BTreeSet};

use snowglob_fs::Ino;

use crate::kern::Machine;
use crate::state::*;

/// Each less than the next: ordered, and nothing twice.
fn rising<T: PartialOrd>(v: impl Iterator<Item = T>) -> bool {
    v.is_sorted_by(|a, b| a < b)
}
fn once<T: Ord>(mut v: impl Iterator<Item = T>) -> bool {
    let mut seen = BTreeSet::new();
    v.all(|x| seen.insert(x))
}

/// The first rule that is broken, by name.
pub(crate) fn fault(m: &Machine) -> Option<&'static str> {
    let rules: [(&str, fn(&Machine) -> bool); 18] = [
        // The mark lets a file open for writing run, so only a memfd may have it (`memfd_create`).
        ("seals are in order, and only a memfd has the mark of its own descriptor", |m| {
            rising(m.seals.iter().map(|s| s.0)) && m.files.iter().all(|(_, f)| f.flags & MEMFD_OWN == 0 || m.seals_of(f.ino).is_some())
        }),
        ("inotify watches and events fit together", |m| {
            m.eventfds.iter().all(|(_, e)| e.notes.as_ref().is_none_or(|n| n.sound() && e.count == n.queued() as u64))
        }),
        ("epoll sets hold open files, each once under a number, and nest at most four deep", epolls),
        ("threads wait for their turn once, and nobody is forgotten", turns),
        ("threads of a process are listed once", |m| m.procs.iter().all(|(_, p)| once(p.threads.iter()))),
        ("tables of descriptors are there while threads have them, and count them", |m| {
            let mut users = BTreeMap::<u32, u32>::new();
            m.tasks.iter().for_each(|(_, t)| *users.entry(t.fdt).or_default() += 1);
            users.into_iter().eq(m.fdts.iter().map(|(id, t)| (id, t.users)))
        }),
        ("descriptors below the hint are in use", |m| {
            m.fdts.iter().all(|(_, t)| t.fds.get(..t.fd_hint).is_some_and(|v| v.iter().all(Option::is_some)))
        }),
        ("timers of a process are in order", |m| m.procs.iter().all(|(_, p)| rising(p.timers.iter().map(|t| t.id)))),
        ("a semaphore is undone once", |m| m.procs.iter().all(|(_, p)| once(p.sem_undo.iter().map(|u| (u.0, u.1))))),
        // A thread that a signal woke keeps its place at the futex until it has looked at the signal. A place of a thread in another call
        // outlived that call: the thread that waited was never woken, and the machine could not be read again (issue 252).
        ("who waits is a thread in the call that waits for it, and at a futex in futex", |m| {
            // futex, as `dispatch` numbers it.
            let inside = |t: u32| m.tasks.get(t).is_some_and(|t| t.in_sys && crate::arch::translate(t.regs.x[17], [0; 6]).0 == 98);
            crate::waits::fit(m) && m.futexes.iter().all(|w| inside(w.tid)) && once(m.futexes.iter().map(|w| w.tid))
        }),
        ("a thread that waits for a semaphore is once on the list of its set", crate::waits::sems),
        ("only clone waits for a vfork child", crate::waits::vforks),
        ("shared segments and their mappings fit together", segments),
        ("a key of System V names one object", |m| m.keys_ok()),
        ("mounts and their namespaces fit together", |m| {
            m.mounts.iter().all(|(_, x)| m.pidns.get(x.pidns).is_some() || x.pidns == 0)
                && m.mntns.iter().all(|(i, n)| m.mounts.get(n.root).is_some_and(|x| x.ns == i))
        }),
        ("locks have an owner and exclude each other", locks),
        ("connections and queries lead to their sockets", |m| {
            once(m.conns.iter().map(|c| c.0))
                && m.conns.iter().all(|&(c, s)| m.socks.get(s).is_some_and(|s| s.peer == Peer::Host(c) || s.peer == Peer::Dialing(c)))
                && once(m.queries.iter().map(|q| q.0))
                && m.queries.iter().all(|q| m.socks.get(q.1).is_some())
        }),
        ("terminals and what feeds them fit together", |m| {
            once(m.stdin.iter().map(|s| s.0))
                && once(m.host_ttys.iter().map(|t| t.0))
                && m.host_ttys.iter().all(|&(p, t)| m.ttys.get(t).is_some_and(|t| t.host == p))
                && m.ttys.iter().all(|(_, t)| t.lines.iter().try_fold(0usize, |a, &n| a.checked_add(n)).is_some_and(|n| n <= t.input.len()))
                // Lines are only those of the canonical mode: a change of mode makes them readable bytes (TCSETS). One kept beside the
                // other mode would outlive its bytes, for a read there takes bytes and no line, and the next save would be refused.
                && m.ttys.iter().all(|(_, t)| t.canon() || t.lines.is_empty())
                && m.procs.iter().all(|(_, p)| p.tty.is_none_or(|t| m.ttys.get(t).is_some()))
        }),
    ];
    rules.iter().find(|r| !r.1(m)).map(|r| r.0).or_else(|| (!inodes(m)).then_some("files are held as often as they are used"))
}

/// Whether to ask now, after a call: always while the tables are short, and less often the longer they are.
#[cfg(debug_assertions)]
pub(crate) fn due(m: &Machine) -> bool {
    let notes: usize = m.eventfds.iter().filter_map(|e| e.1.notes.as_ref()).map(|n| n.queued()).sum();
    let held: usize = m.fdts.iter().map(|(_, t)| t.fds.len()).sum::<usize>()
        + m.procs.iter().map(|(_, p)| p.sem_undo.len() + p.timers.len()).sum::<usize>();
    let maps: usize = m.mms.iter().map(|x| x.1.vmas().len()).sum();
    let long = notes + held + maps + m.epolls.weighed() / 32 + m.locks.len() + m.waiters.len() + m.seals.len();
    m.syscalls.is_multiple_of(1 + (long + m.files.len() + m.socks.len() + m.shms.len()) as u64 / 256)
}

fn epolls(m: &Machine) -> bool {
    let inner = |f: u32| m.files.get(f).and_then(|f| if let FileKind::Epoll(e) = f.kind { Some(e) } else { None });
    // Edges in the longest chain of sets in sets from `start`, or more than allowed. Each set is looked at once: there can be
    // more ways to it than anybody could walk.
    const TOO_DEEP: u32 = crate::io::EP_NESTS + 1;
    fn down(m: &Machine, inner: &impl Fn(u32) -> Option<u32>, start: u32, depth: u32, seen: &mut BTreeMap<u32, u32>) -> u32 {
        if depth > crate::io::EP_NESTS {
            return TOO_DEEP;
        }
        if let Some(&d) = seen.get(&start) {
            return d;
        }
        // A circle ends here.
        seen.insert(start, TOO_DEEP);
        let Some(v) = m.epolls.get(start) else { return TOO_DEEP };
        let most = v.iter().filter_map(|i| inner(i.file)).map(|next| down(m, inner, next, depth + 1, seen).saturating_add(1)).max();
        let most = most.unwrap_or(0).min(TOO_DEEP);
        seen.insert(start, most);
        most
    }
    let mut seen = BTreeMap::new();
    m.epolls.iter().all(|(id, v)| {
        once(v.iter().map(|i| (i.fd, i.file)))
            && v.iter().all(|i| m.files.get(i.file).is_some())
            && down(m, &inner, id, 0, &mut seen) < TOO_DEEP
    })
}

fn turns(m: &Machine) -> bool {
    let queued: BTreeSet<u32> = m.runq.iter().copied().collect();
    // A stopped process is queued when it goes on, a thread that its tracer holds when it lets go.
    let held = |t: &Task| t.trace.halt.sig != 0 || !t.trace.ran && m.procs.get(t.pid).is_some_and(|p| p.stopped);
    queued.len() == m.runq.len()
        && queued.iter().all(|&t| m.tasks.get(t).is_some())
        && m.tasks.iter().all(|(i, t)| t.run != Run::Ready || i == m.cur || queued.contains(&i) || held(t) || m.on.iter().any(|o| o.0 == i))
}

fn segments(m: &Machine) -> bool {
    let there = |v: &crate::mm::Vma| {
        (v.shm == 0 || m.shms.get(v.shm - 1).is_some_and(|s| s.ino == v.ino))
            && v.mnt.checked_sub(1).is_none_or(|i| m.mounts.get(i).is_some())
    };
    m.shms.iter().all(|(_, s)| m.fs.stat(s.ino).is_ok() && s.size != 0 && s.size <= 1 << 36 && (s.dead || m.ipcs.get(s.ns).is_some()))
        && m.mms.iter().all(|(_, mm)| mm.vmas().iter().all(there))
}

fn locks(m: &Machine) -> bool {
    let owner = |o: LockOwner| match o {
        LockOwner::Table(t) => (0, t),
        LockOwner::File(f) => (1, f),
        LockOwner::Flock(f) => (2, f),
    };
    let there = |o: LockOwner| match o {
        LockOwner::Table(t) => m.fdts.get(t).is_some(),
        LockOwner::File(f) | LockOwner::Flock(f) => m.files.get(f).is_some(),
    };
    // Those of flock and the others don't know each other.
    let mut v: Vec<_> = m.locks.iter().map(|l| (l.ino, owner(l.owner).0 == 2, l.start, l.end, l.excl, owner(l.owner))).collect();
    v.sort_unstable();
    // Up to where a file is locked so far: at all, for one owner alone, and by each owner.
    let (mut file, mut any, mut alone, mut own) = (None, 0, 0, BTreeMap::new());
    m.locks.iter().all(|l| there(l.owner))
        && v.into_iter().all(|(ino, kind, start, end, excl, who)| {
            if file != Some((ino, kind)) {
                (file, any, alone, own) = (Some((ino, kind)), 0, 0, BTreeMap::new());
            }
            let free = start >= alone && (!excl || start >= any) && start >= own.insert(who, end).unwrap_or(0);
            any = any.max(end);
            if excl {
                alone = alone.max(end);
            }
            free
        })
}

/// A file without a name lasts as long as somebody is counted who uses it. Counted too rarely it would be gone under them.
fn inodes(m: &Machine) -> bool {
    let mut held = BTreeMap::<Ino, u32>::new();
    let mut hold = |i: Ino| {
        if i != 0 {
            *held.entry(i).or_default() += 1;
        }
    };
    m.files.iter().for_each(|f| hold(f.1.ino));
    // An address space holds each file once.
    m.mms.iter().flat_map(|m| m.1.inodes()).for_each(&mut hold);
    m.shms.iter().for_each(|s| hold(s.1.ino));
    m.pipes.iter().for_each(|p| hold(p.1.fifo));
    m.socks.iter().for_each(|s| hold(s.1.bound_ino));
    m.ttys.iter().for_each(|t| hold(t.1.dir));
    m.procs.iter().filter(|p| p.1.exit.is_none()).for_each(|p| hold(p.1.exe));
    let places = m.fscs.iter().flat_map(|c| [c.1.cwd.at, c.1.root.at]).chain(m.mounts.iter().flat_map(|x| [x.1.root, x.1.point]));
    places.for_each(|a| {
        if let At::Fs(i) = a {
            hold(i)
        }
    });
    held.into_iter().all(|(i, n)| m.fs.holds(i) >= n)
}
