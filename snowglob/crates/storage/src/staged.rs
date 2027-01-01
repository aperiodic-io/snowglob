//! The order of changes before `tree` writes them. Moved from the server's `stored.rs`, which stores sessions with it.
//!
//! A change is handed over with the pages that are new since the last time, and gets its place at once. A few threads write what
//! has come together, in one go and with one wait for the disk. If a machine is ahead of them, only its newest state is written.
//! Nobody waits for the disk but whoever calls `commit`: A3 of docs/STORAGE_CONTRACT.md.
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use snowglob_flake::Frame;

use crate::shared::lock;
use crate::tree::{no_room, Account, Op, Page, Put, State, Tree};
use crate::wal::PATIENCE;

pub const THREADS: usize = 4;
/// As much as one write takes, unless a single machine has more.
const BATCH_PAGES: usize = 2048;
const BATCH_SESSIONS: usize = 256;
const PAGE: u64 = 4096;

/// Who pays for the pages of a machine.
pub trait Payer: Send + Sync {
    /// Whether a state of `size` bytes fits, with `fresh` new and `gone` freed. False: it was said why.
    fn fits(&self, size: u64, fresh: u64, gone: u64) -> bool;
    /// The state of `size` bytes is stored.
    fn set(&self, size: u64);
    fn account(&self) -> Option<&Arc<Account>>;
    /// The store refused a change of this machine alone for lack of room: say why.
    fn refused(&self, e: &io::Error);
}

/// Something that was handed over and is not written yet.
#[derive(Default)]
pub struct Todo {
    /// None: the session is deleted.
    pub meta: Option<Vec<u8>>,
    pub fresh: HashMap<u64, Frame>,
    pub gone: Vec<u64>,
    lsns: Vec<u64>,
    /// Bytes of all pages it refers to.
    pub size: u64,
}
impl Todo {
    /// A new state: what describes it, its new pages, the numbers of those that went, and the bytes of all that it refers to.
    pub fn state(meta: Vec<u8>, fresh: HashMap<u64, Frame>, gone: Vec<u64>, size: u64) -> Todo {
        Todo { meta: Some(meta), fresh, gone, lsns: vec![], size }
    }
    /// Both at once: what `next` replaces need not be written.
    fn then(mut self, next: Todo) -> Todo {
        self.lsns.extend(next.lsns);
        if next.meta.is_none() {
            return Todo { lsns: self.lsns, ..Todo::default() };
        }
        for k in next.gone {
            if self.fresh.remove(&k).is_none() {
                self.gone.push(k);
            }
        }
        self.fresh.extend(next.fresh);
        (self.meta, self.size) = (next.meta, next.size);
        self
    }
}
/// A machine, for `Place::take`: the position of its newest change, it, and its slot, locked by the caller.
pub struct On<'a> {
    pub last: &'a AtomicU64,
    pub machine: &'a Arc<Machine>,
    pub slot: &'a mut Slot,
}
/// What the store knows of one machine.
#[derive(Default)]
pub struct Slot {
    pub head: Option<Arc<State>>,
    todo: Option<Todo>,
    /// It waits for a thread or one works on it.
    busy: bool,
    pub deleted: bool,
    /// Where the machine was then. None once its newest state couldn't be stored.
    pub icount: Option<u64>,
}
impl Slot {
    pub fn stored(head: Arc<State>, icount: Option<u64>) -> Slot {
        Slot { head: Some(head), icount, ..Slot::default() }
    }
    /// It waits for a thread or one works on it.
    pub fn busy(&self) -> bool {
        self.busy
    }
}
pub struct Machine {
    pub key: u64,
    payer: Arc<dyn Payer>,
    pub m: Mutex<Slot>,
}
impl Machine {
    pub fn new(key: u64, payer: Arc<dyn Payer>) -> Arc<Machine> {
        Machine::with(key, payer, Slot::default())
    }
    pub fn with(key: u64, payer: Arc<dyn Payer>, slot: Slot) -> Arc<Machine> {
        Arc::new(Machine { key, payer, m: Mutex::new(slot) })
    }
}
type Job = (Arc<Machine>, Option<Arc<State>>, Todo);
/// Positions that are over without being durable: there was no room. Stretches, from the first to the last of each.
#[derive(Default)]
pub struct Lost(BTreeMap<u64, u64>);
impl Lost {
    /// Nothing is ever forgotten. Beyond `max` stretches the two oldest become one, with all between them: whoever asks for that hears
    /// that it is not stored, though it may be. The other way round somebody would be shown what a crash takes away.
    ///
    /// Positions are those of all sessions of this server, so that can be a neighbour's, but only one of the same tenant, for each tenant has
    /// a server of its own. A request that waits for such a position in that moment gets a 507. Nobody else notices: a session whose last
    /// position counts as lost is stored again when next something of it is shown (`show` in session.rs).
    pub fn add(&mut self, l: u64, max: usize) {
        // The stretches never overlap: what is in one is not added again, and would cut it short.
        if self.has(l) {
            return;
        }
        let last = self.0.remove(&(l + 1)).unwrap_or(l);
        match self.0.range_mut(..l).next_back() {
            Some((_, end)) if *end + 1 >= l => *end = last.max(*end),
            _ => _ = self.0.insert(l, last),
        }
        while self.0.len() > max.max(1) {
            // The control of a test (PK_LOSTFORGETS=1): the oldest is forgotten, as D1 of the first outside review found it.
            if snowglob_flake::switch("PK_LOSTFORGETS").is_ok() {
                self.0.pop_first();
                continue;
            }
            let (Some((from, _)), Some((_, end))) = (self.0.pop_first(), self.0.pop_first()) else { return };
            self.0.insert(from, end);
        }
    }
    pub fn has(&self, l: u64) -> bool {
        self.0.range(..=l).next_back().is_some_and(|(_, end)| *end >= l)
    }
}
#[derive(Default)]
struct Queue {
    last: u64,
    /// Positions that are not durable yet.
    open: BTreeSet<u64>,
    ready: VecDeque<Arc<Machine>>,
    lost: Lost,
    stop: bool,
}
pub struct Staged {
    tree: Arc<Tree>,
    q: Mutex<Queue>,
    work: Condvar,
    done: Condvar,
    durable: AtomicU64,
    lost_max: usize,
    hook: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Staged {
    pub fn new(tree: Arc<Tree>, lost_max: usize) -> Arc<Staged> {
        Arc::new(Staged {
            tree,
            q: Mutex::default(),
            work: Condvar::new(),
            done: Condvar::new(),
            durable: AtomicU64::new(0),
            lost_max,
            hook: Mutex::default(),
        })
    }
    /// No more than about so many bytes are copied to be written at once, by all threads that write together (`Tree::hold_at_most`).
    pub fn hold_at_most(&self, bytes: usize) {
        self.tree.hold_at_most(bytes / THREADS)
    }
    pub fn tree(&self) -> &Arc<Tree> {
        &self.tree
    }
    pub fn start(self: &Arc<Self>) -> io::Result<()> {
        for i in 0..THREADS {
            let k = self.clone();
            std::thread::Builder::new().name(format!("store{i}")).spawn(move || {
                if catch_unwind(AssertUnwindSafe(|| k.write())).is_err() {
                    // Nobody would get an answer any more. What was acknowledged is there after a restart.
                    eprintln!("snowglob: the store failed");
                    std::process::abort();
                }
            })?;
        }
        Ok(())
    }
    /// Wait until `lsn` is durable. False: the disk fails for long, or it was not stored for lack of room.
    pub fn commit(&self, lsn: u64) -> bool {
        let mut g = lock(&self.q);
        while self.durable() < lsn {
            g = self.done.wait_timeout(g, Duration::from_millis(500)).map_or_else(|e| e.into_inner().0, |x| x.0);
            if self.durable() < lsn && self.trouble().is_some() {
                return false;
            }
        }
        !g.lost.has(lsn)
    }
    pub fn trouble(&self) -> Option<String> {
        self.tree.trouble().filter(|t| t.0 > PATIENCE).map(|t| format!("writing to the disk fails: {}", t.1))
    }
    pub fn lost(&self, lsn: u64) -> bool {
        lock(&self.q).lost.has(lsn)
    }
    pub fn durable(&self) -> u64 {
        self.durable.load(Acquire)
    }
    pub fn set_hook(&self, f: Box<dyn Fn() + Send>) {
        *lock(&self.hook) = Some(f);
    }
    /// Until `lsn` was written or given up. Not `commit`: this may be what makes room for others.
    pub fn over(&self, lsn: u64) {
        let mut g = lock(&self.q);
        while g.open.contains(&lsn) {
            g = self.done.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
    /// The orderly end: what was handed over is written, or the disk didn't let us. `said` is told which positions are lost; then the
    /// threads end.
    pub fn finish(&self, said: impl FnOnce(&dyn Fn(u64) -> bool)) {
        let mut g = lock(&self.q);
        let mut left = 100;
        while !g.open.is_empty() {
            // With a disk that fails this could take forever. None of it was acknowledged.
            if self.tree.trouble().is_some() {
                left -= 1;
                if left == 0 {
                    eprintln!("snowglob: the last state of some sessions could not be saved");
                    break;
                }
            }
            g = self.done.wait_timeout(g, Duration::from_millis(50)).map_or_else(|e| e.into_inner().0, |x| x.0);
        }
        said(&|l| g.lost.has(l));
        g.stop = true;
        self.work.notify_all();
        self.tree.rest();
    }
    /// Give the next position to what a session did, and it to the threads that write.
    /// `i` is the locked `s.m`.
    pub fn hand_over(&self, last: &AtomicU64, s: &Arc<Machine>, i: &mut Slot, mut todo: Todo) -> u64 {
        let mut g = lock(&self.q);
        g.last += 1;
        let lsn = g.last;
        g.open.insert(lsn);
        todo.lsns.push(lsn);
        i.todo = Some(match i.todo.take() {
            Some(t) => t.then(todo),
            None => todo,
        });
        last.store(lsn, Relaxed);
        if !i.busy {
            i.busy = true;
            g.ready.push_back(s.clone());
            self.work.notify_one();
        }
        lsn
    }
    /// What the threads do: take all that waits, write it, tell.
    fn write(&self) {
        let mut g = lock(&self.q);
        loop {
            if g.ready.is_empty() {
                if g.stop {
                    return;
                }
                g = self.work.wait(g).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            let n = g.ready.len().min(BATCH_SESSIONS);
            let mut some: VecDeque<Arc<Machine>> = g.ready.drain(..n).collect();
            drop(g);
            let (mut jobs, mut pages): (Vec<Job>, _) = (vec![], 0);
            while let Some(s) = some.front() {
                let mut i = lock(&s.m);
                let n = i.todo.as_ref().map_or(0, |t| t.fresh.len());
                if pages > 0 && pages + n > BATCH_PAGES {
                    break;
                }
                pages += n;
                let job = (s.clone(), i.head.clone(), i.todo.take().unwrap_or_default());
                drop(i);
                jobs.push(job);
                some.pop_front();
            }
            if !some.is_empty() {
                let mut g = lock(&self.q);
                some.into_iter().rev().for_each(|s| g.ready.push_front(s));
                self.work.notify_one();
            }
            // Those beyond their share wait for nobody and nobody for them.
            let mut without_room: Vec<bool> = jobs
                .iter()
                .map(|(s, _, t)| {
                    let (fresh, gone) = (t.fresh.len() as u64 * PAGE, t.gone.len() as u64 * PAGE);
                    t.meta.is_some() && !s.payer.fits(t.size, fresh, gone)
                })
                .collect();
            let fit: Vec<usize> = (0..jobs.len()).filter(|n| !without_room[*n]).collect();
            if self.store(fit.iter().map(|n| &jobs[*n])).is_err() {
                // One of them may be too big, and the others fit.
                fit.iter().for_each(|n| without_room[*n] = fit.len() == 1 || self.store(std::iter::once(&jobs[*n])).is_err());
            }
            let mut ended = vec![];
            g = lock(&self.q);
            for (n, (s, _, mut job)) in jobs.into_iter().enumerate() {
                // The locks of sessions come before that of the queue.
                drop(g);
                let mut i = lock(&s.m);
                g = lock(&self.q);
                if without_room[n] {
                    // Whoever waits for it is told. It goes along with what the session does next, which may need less.
                    let newer = i.todo.take();
                    i.busy = newer.is_some() || job.meta.is_none();
                    i.icount = None;
                    if job.meta.is_some() {
                        for l in std::mem::take(&mut job.lsns) {
                            g.open.remove(&l);
                            g.lost.add(l, self.lost_max);
                        }
                    }
                    i.todo = Some(match newer {
                        Some(t) => job.then(t),
                        None => job,
                    });
                    if i.busy {
                        drop(i);
                        g.ready.push_back(s);
                    }
                    continue;
                }
                job.lsns.iter().for_each(|l| {
                    g.open.remove(l);
                });
                i.busy = i.todo.is_some();
                if i.busy {
                    drop(i);
                    g.ready.push_back(s);
                }
                ended.push(job.fresh);
            }
            let durable = g.open.first().map_or(g.last, |l| l - 1);
            let news = self.durable.fetch_max(durable, AcqRel) < durable;
            self.done.notify_all();
            drop(g);
            if news {
                if let Some(f) = &*lock(&self.hook) {
                    f();
                }
            }
            drop(ended);
            g = lock(&self.q);
        }
    }
    /// All of them or none.
    fn store<'a>(&self, jobs: impl Iterator<Item = &'a Job>) -> io::Result<()> {
        let jobs: Vec<&Job> = jobs.collect();
        let changes: Vec<Vec<(u64, Option<&Page>)>> = jobs
            .iter()
            .map(|(_, _, t)| Ok(contents(&t.fresh)?.into_iter().chain(t.gone.iter().map(|k| (*k, None))).collect()))
            .collect::<Result<_, snowglob_flake::Unread>>()
            .map_err(io::Error::other)?;
        let ops: Vec<Op> = jobs
            .iter()
            .zip(&changes)
            .filter_map(|((s, head, t), c)| match &t.meta {
                Some(m) => Some(Op::Put(Put { machine: s.key, parent: head.as_ref(), changes: c, meta: m, account: s.payer.account() })),
                None => head.as_ref().map(|_| Op::Drop(s.key)),
            })
            .collect();
        if ops.is_empty() {
            return Ok(());
        }
        let mut made = self.tree.apply(&ops).inspect_err(|e| {
            if !no_room(e) {
                eprintln!("snowglob: the store: {e}");
            } else if jobs.len() == 1 {
                jobs[0].0.payer.refused(e);
            }
        })?;
        for (s, _, t) in jobs.iter().rev() {
            s.payer.set(t.size);
            lock(&s.m).head = if t.meta.is_some() { made.pop() } else { None };
        }
        Ok(())
    }
}

/// What is to be stored of new pages: all of them, or nothing if one can't be read. Borrowed, not copied: a large state has many.
pub fn contents(fresh: &HashMap<u64, Frame>) -> Result<Vec<(u64, Option<&Page>)>, snowglob_flake::Unread> {
    // SAFETY: nobody writes these frames while `fresh` is borrowed. Each came from the encode of a state at rest (`Keep::mark`,
    // `Keep::fork_point`: their callers keep it so), and `fresh` holds a reference of its own, so the machine that goes on counts the
    // page as shared and copies it before a write (`Frame::own_ptr`); the rest are pages of the meta, made for this job and nobody else's.
    fresh.iter().map(|(k, f)| Ok((*k, Some(unsafe { f.read()? })))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Who pays for nothing and never runs out.
    #[cfg(feature = "native")]
    struct Free;
    #[cfg(feature = "native")]
    impl Payer for Free {
        fn fits(&self, _: u64, _: u64, _: u64) -> bool {
            true
        }
        fn set(&self, _: u64) {}
        fn account(&self) -> Option<&Arc<Account>> {
            None
        }
        fn refused(&self, _: &io::Error) {}
    }

    /// One page that can't be read, wherever it is: nothing is stored, and whoever comes next on this thread is not blamed for it.
    #[test]
    #[cfg(feature = "native")]
    fn a_page_that_cannot_be_read_is_not_stored() {
        struct Bad;
        impl snowglob_flake::cold::Source for Bad {
            fn read(&self, key: u64, to: &mut Page) -> bool {
                to.fill(key as u8);
                key != 13
            }
        }
        let from: Arc<dyn snowglob_flake::cold::Source> = Arc::new(Bad);
        let pages =
            |r: std::ops::Range<u64>| -> HashMap<u64, Frame> { r.clone().zip(Frame::cold(&from, &r.collect::<Vec<_>>())).collect() };
        let bad = pages(0..40);
        assert_eq!(contents(&bad).unwrap_err(), snowglob_flake::Unread);
        assert_eq!(contents(&bad).unwrap_err(), snowglob_flake::Unread, "the second time as well");
        let good = pages(20..60);
        let v = contents(&good).unwrap();
        assert!(v.len() == 40 && v.iter().all(|(k, b)| b.unwrap() == &[*k as u8; 4096]));
    }

    /// The control of the test below: with the oldest stretch forgotten beyond the limit (PK_LOSTFORGETS=1), as before the repair, a
    /// lost position counts as stored, and the test says so.
    #[test]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn with_the_oldest_forgotten_a_lost_position_is_noticed() {
        let run = |fault: bool| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if fault {
                c.env("PK_LOSTFORGETS", "1");
            }
            let out = c.args(["--exact", "staged::tests::a_lost_position_is_never_forgotten"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            (out.status.success() && text.contains("1 passed"), text.contains("forgotten, "))
        };
        assert_eq!(run(false), (true, false), "without the fault");
        assert_eq!(run(true), (false, true), "with it");
    }
    /// Against a plain list, in the order in which threads finish, which is not that of the positions.
    #[test]
    fn a_lost_position_is_never_forgotten() {
        let mut n = 7u64;
        let mut random = |m: u64| {
            n = n.wrapping_mul(0xd134_2543_de82_ef95).wrapping_add(1);
            (n >> 33) % m
        };
        for max in [1, 2, 3, 8, 100_000] {
            for rare in [1, 2, 5, 40] {
                // Nearly in order, as the threads of the store do it; then in any order, and many twice, which nobody does today.
                for (near, twice) in [(9, 0), (2_000, 0), (9, 3), (2_000, 3)] {
                    let (mut lost, mut list) = (Lost::default(), BTreeSet::new());
                    let mut order: Vec<u64> = (1..=2_000).collect();
                    (0..order.len()).for_each(|i| order.swap(i, i + random(near.min(2_000 - i as u64)) as usize));
                    for l in order.into_iter().filter(|_| random(rare) == 0).collect::<Vec<_>>() {
                        lost.add(l, max);
                        list.insert(l);
                        for _ in 0..twice {
                            // One that is there, often the first of a stretch.
                            let again = list.range(random(2_001)..).next().copied().unwrap_or(l);
                            lost.add(again, max);
                        }
                        assert!(lost.0.len() <= max, "{} stretches", lost.0.len());
                        assert!(list.iter().all(|l| lost.has(*l)), "forgotten, {max} {rare} {near} {twice}");
                    }
                    // Never what is newer than all that was lost, and nothing too much as long as there is room.
                    assert!(!lost.has(list.last().unwrap() + 1) && !lost.has(0));
                    assert!(max < 100_000 || (1..=2_000).all(|l| lost.has(l) == list.contains(&l)));
                }
            }
        }
    }

    /// A page of an image can't be read, so the state of a machine can't be stored. That is tried once for each thing that the machine does,
    /// not again and again: nothing changes by itself, and other sessions need the threads.
    #[cfg(feature = "native")]
    #[test]
    fn what_can_not_be_stored_is_tried_once_for_each_change() {
        struct Bad(AtomicU64);
        impl snowglob_flake::cold::Source for Bad {
            fn read(&self, _: u64, _: &mut [u8; snowglob_flake::PAGE_SIZE]) -> bool {
                self.0.fetch_add(1, Relaxed);
                false
            }
        }
        let dir = std::env::temp_dir().join(format!("snowglob-tries-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Tree::create(&dir.join("store"), "x", 64 << 20).unwrap();
        let k = Staged::new(Tree::open(&dir.join("store"), "x").unwrap(), 100);
        let threads = [0; THREADS].map(|_| {
            std::thread::spawn({
                let k = k.clone();
                move || k.write()
            })
        });
        let bad = Arc::new(Bad(AtomicU64::new(0)));
        let from: Arc<dyn snowglob_flake::cold::Source> = bad.clone();
        let state = |fresh: HashMap<u64, Frame>| Todo { meta: Some(vec![1]), fresh, ..Todo::default() };
        let ses = |key| Machine::new(key, Arc::new(Free));
        let (ill, well, last) = (ses(2), ses(4), AtomicU64::new(0));
        let hand = |s: &Arc<Machine>, t: Todo| k.hand_over(&last, s, &mut lock(&s.m), t);
        let over = |l: u64| {
            let t0 = std::time::Instant::now();
            while lock(&k.q).open.contains(&l) {
                assert!(t0.elapsed() < Duration::from_secs(10), "no answer for {l}");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let page = Frame::cold(&from, &[7]).remove(0);
        // Together with a neighbour, which is stored all the same, and with something newer while it is being tried.
        for n in 0..200 {
            let l = hand(&ill, state(HashMap::from([(1, page.clone())])));
            let other = hand(&well, state(HashMap::from([(1, Frame::from_slice(&[n as u8 + 1; 9]))])));
            over(l);
            over(other);
            assert!(k.lost(l) && !k.lost(other), "{n}");
            // And whoever waits for it hears no (a review: no test asked commit before).
            assert!(!k.commit(l) && k.commit(other), "commit, {n}");
        }
        std::thread::sleep(Duration::from_millis(300));
        let tries = bad.0.load(Relaxed);
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(bad.0.load(Relaxed), tries, "it is tried though nothing happened");
        // Alone, and in the same batch as others: twice at most.
        assert!((200..=400).contains(&tries), "{tries} tries for 200 changes");
        // Its deletion needs nothing of that page.
        over(hand(&ill, Todo::default()));
        assert!(k.commit(last.load(Relaxed)) && bad.0.load(Relaxed) == tries);
        lock(&k.q).stop = true;
        k.work.notify_all();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
