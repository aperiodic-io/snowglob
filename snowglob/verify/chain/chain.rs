//! A model of the proposal in docs/lab/store-chain.md: the log is the only witness. It tries every order of steps for small sizes: writes that
//! arrive or not, a kill or a loss of power at any moment, also while the store starts, and one damaged block. No code of the store is in here.
//!
//!     rustc -O --edition 2021 chain.rs && ./chain            nothing may be found, then each planted fault must be
//!     ./chain CHANGES STOPS DAMAGE BLOCKS REWRITES NOTES FILE         one search with these sizes; FILE 1: the damage is a whole
//!                                                                     log file that is put back as it was
use std::collections::{HashSet, VecDeque};
use std::hash::{Hash, Hasher};

const MACHINES: u8 = 2;
const BLOCKS: usize = 4;

/// Machine, block of its new contents, and what stands there: a number never used before, as a checksum. Block 0: the machine is dropped.
type Page = (u8, u8, u8);
/// A batch in a log, one block. `Torn`: anything that no checksum fits.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum B {
    Torn,
    Is { nonce: u8, at: u8, recs: Vec<R>, mark: u8 },
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum R {
    /// The first of a log: which generation.
    Gen(u8),
    /// A change: its number, and all machines it touches, which must come together.
    Op(u8, Vec<Page>),
    /// Changes from the first on and below the second don't count.
    Void(u8, u8),
    /// The end: it goes on in the log with this nonce, which has two batches by now.
    Link(u8),
}
/// A block: what a reader sees, what may be there instead after a loss of power, and all it ever was.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct Cell<T> {
    is: T,
    or: Vec<T>,
    was: Vec<T>,
}
impl<T: Clone + PartialEq + Ord2> Cell<T> {
    fn new(t: T) -> Self {
        Cell { is: t, or: vec![], was: vec![] }
    }
    fn put(&mut self, t: T) {
        if !self.or.contains(&self.is) {
            self.or.push(self.is.clone());
        }
        if self.is.real() && !self.was.contains(&self.is) {
            self.was.push(self.is.clone());
        }
        self.is = t;
    }
    fn flush(&mut self) {
        self.or.clear();
    }
}
trait Ord2 {
    fn real(&self) -> bool;
}
impl Ord2 for B {
    fn real(&self) -> bool {
        *self != B::Torn
    }
}
impl Ord2 for Option<Note> {
    fn real(&self) -> bool {
        self.is_some()
    }
}
/// Contents; 0: anything else.
impl Ord2 for u8 {
    fn real(&self) -> bool {
        *self != 0
    }
}
type Log = Vec<Cell<B>>;

#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
struct Rewrite {
    nonce: u8,
    /// 0: the snapshot is on its way, 1: it is there, 2: the rest is on its way, 3: the link is.
    stage: u8,
    /// Contents below this number have to be there before the rest is written.
    here: u8,
    /// The rest says that all below this is whole.
    says: u8,
    tee: Vec<R>,
}
/// In SUPER: this log had so many batches, and one of them speaks for all before. It is compared and never chooses anything.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Note {
    gen: u8,
    nonce: u8,
    len: u8,
}
/// A change that was asked for: its number, machines and contents, 0 for a drop. In their order.
type Done = (u8, Vec<(u8, u8)>);
/// The server's memory.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
struct Mem {
    log: u8,
    gen: u8,
    nonce: u8,
    pos: u8,
    next: u8,
    /// The live contents, and the number of the change they came with.
    heads: Vec<(Page, u8)>,
    buf: Vec<R>,
    /// The batch on its way: changes below this number are in it or before it, and the mark it carries.
    flying: Option<(u8, u8)>,
    /// Changes below this number are in the log.
    logged: u8,
    /// Contents on their way: number of the change, block.
    pending: Vec<(u8, u8)>,
    /// Block, and the change that freed it.
    freed: Vec<(u8, u8)>,
    free: Vec<u8>,
    /// The last batch says that all below this is whole.
    proven: u8,
    rewrite: Option<Rewrite>,
    /// The last note, the place where the next one goes, and whether it is on its way: how many changes it covers.
    note: Option<Note>,
    place: u8,
    noting: Option<u8>,
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Run {
    /// Not running. `true`: its last start hadn't got through.
    Down,
    /// A start has flushed what it read, and written its batch if it has one (`true`), not flushed: the memory it will have, and the changes
    /// it goes on with.
    Starting(Mem, Vec<u8>, bool),
    Up(Mem),
    Refused,
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
struct S {
    logs: [Log; 2],
    data: Vec<Cell<u8>>,
    notes: [Cell<Option<Note>>; 2],
    /// A log file that somebody copied, to put it back when the server is down.
    copy: Option<(u8, Vec<B>)>,
    files: bool,
    /// Changes that a note on the disk covers, and whether a whole file was put back: then only these are promised.
    noted: u8,
    back: bool,
    /// What had been asked and was lost before it was acknowledged. A log that is put back may have it.
    lost: Vec<Vec<Done>>,
    may_note: u8,
    run: Run,
    // What is true.
    done: Vec<Done>,
    /// So many of them were acknowledged, or shown after a start; and so many are proven by a batch that followed.
    told: u8,
    sure: u8,
    ops: u8,
    stops: u8,
    damage: u8,
    damaged: bool,
    nonces: u8,
    last: u8,
    made: u8,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fault {
    No,
    FreeAtOnce,
    StartDoesNotFlush,
    LaterNotSeen,
    AnyNewLogCounts,
    MarkTooHigh,
    NothingVoid,
    ToldTooEarly,
    LinkTooEarly,
    LinkNotNeeded,
    LinkWithoutLength,
    RewriteTooEarly,
    AllLookedAt,
    LookedAtTogether,
    HalfIsWhole,
    NoRoomKept,
    EachStartWrites,
    StartTrustsLink,
    NoteNotCompared,
    OldNoteCompared,
    LinkNotNoted,
    NoteTooEarly,
    NoteBeforeFollower,
    NoteStale,
    OnePlace,
}
use Fault::*;

fn batch(nonce: u8, at: u8, recs: Vec<R>, mark: u8) -> B {
    B::Is { nonce, at, recs, mark }
}
fn head(l: &Log) -> Option<(u8, u8)> {
    match &l[0].is {
        B::Is { nonce, at: 0, recs, .. } => recs.iter().find_map(|r| if let R::Gen(g) = r { Some((*g, *nonce)) } else { None }),
        _ => None,
    }
}
/// The batches of this log in a row, and whether one stands behind the end.
fn read(l: &Log, n: u8) -> (Vec<(&Vec<R>, u8)>, bool) {
    let fits = |i: usize| match &l[i].is {
        B::Is { nonce, at, recs, mark } if *nonce == n && *at as usize == i => Some((recs, *mark)),
        _ => None,
    };
    let v: Vec<_> = (0..l.len()).map_while(fits).collect();
    let later = (v.len()..l.len()).any(|i| fits(i).is_some());
    (v, later)
}
fn link(l: &Log, n: u8) -> Option<u8> {
    read(l, n).0.last().and_then(|b| b.0.iter().find_map(|r| if let R::Link(n) = r { Some(*n) } else { None }))
}
/// Whether the log that was chosen is as long as the notes say. If it counts only by a link, the log with that link must be, too: the link may
/// have been lost once, the server went on there, and now somebody put back the file that has it.
fn as_noted(s: &S, i: usize, f: Fault) -> bool {
    let (gen, nonce) = head(&s.logs[i]).unwrap();
    let r = read(&s.logs[i], nonce);
    let len = r.0.len();
    let by = head(&s.logs[1 - i]).filter(|_| len <= 2 && !r.1).map(|(g, n)| (g, n, read(&s.logs[1 - i], n).0.len()));
    f == NoteNotCompared
        || s.notes.iter().filter_map(|n| n.is).all(|n| match n.gen.cmp(&gen) {
            // From before the last rewrite. It says nothing about this one.
            std::cmp::Ordering::Less if f == OldNoteCompared => len >= n.len as usize,
            std::cmp::Ordering::Less => f == LinkNotNoted || by.is_none_or(|(g, o, l)| g != n.gen || o == n.nonce && l >= n.len as usize),
            std::cmp::Ordering::Equal => nonce == n.nonce && len >= n.len as usize,
            std::cmp::Ordering::Greater => false,
        })
}
/// Which log counts. `None`: something is damaged.
fn choose(logs: &[Log; 2], f: Fault) -> Option<usize> {
    let h = [head(&logs[0]), head(&logs[1])];
    // A log is begun by two batches. One more is written only after the link was there.
    let begun = |i: usize| {
        h[i].is_some_and(|x| {
            let r = read(&logs[i], x.1);
            r.0.len() > 2 || r.1
        })
    };
    let ends = |i: usize| link(&logs[i], h[i].unwrap().1);
    let (new, old) = match h {
        [None, None] => return None,
        // The one that can't be read may be a new one that isn't finished. Unless this one says that it goes on there.
        [Some(_), None] | [None, Some(_)] => {
            let i = h[1].is_some() as usize;
            let first = h[i].unwrap().0 == 0;
            return (ends(i).is_none() && (begun(i) || first)).then_some(i);
        }
        [Some(a), Some(b)] => {
            if a.0 > b.0 {
                (0, 1)
            } else {
                (1, 0)
            }
        }
    };
    let to = ends(new);
    if f == AnyNewLogCounts || begun(new) {
        // It can't go on in an older one.
        return to.is_none().then_some(new);
    }
    match ends(old) {
        Some(n) if n == h[new].unwrap().1 && (f == LinkWithoutLength || read(&logs[new], n).0.len() >= 2) => Some(new),
        Some(_) => None,
        None => Some(old),
    }
}
/// The place with less in it: the other one stays while this is written.
fn older(n: &[Cell<Option<Note>>; 2]) -> u8 {
    let k = |i: usize| n[i].is.map(|n| (n.gen, n.len));
    (k(1) < k(0)) as u8
}
enum Start {
    /// No room for its batch and a link behind it. The rules must not let it come to that.
    Full,
    Refused,
    /// The memory, the changes it goes on with, the batch to write.
    Goes(Mem, Vec<u8>, Option<B>),
}
fn start(s: &S, f: Fault) -> Start {
    let Some(i) = choose(&s.logs, f) else { return Start::Refused };
    let (gen, nonce) = head(&s.logs[i]).unwrap();
    let (b, later) = read(&s.logs[i], nonce);
    if later && f != LaterNotSeen || !as_noted(s, i, f) {
        return Start::Refused;
    }
    let mark = b.iter().map(|b| b.1).max().unwrap();
    let mut ops: Vec<(u8, &Vec<Page>)> = vec![];
    let mut next = mark;
    for r in b.iter().flat_map(|b| b.0) {
        match r {
            R::Op(id, p) => {
                ops.push((*id, p));
                next = next.max(id + 1);
            }
            R::Void(a, z) => {
                ops.retain(|o| o.0 < *a || o.0 >= *z);
                next = next.max(*z);
            }
            _ => {}
        }
    }
    let there = |p: &Page| p.1 == 0 || s.data[p.1 as usize - 1].is == p.2;
    // As many changes as give a state with all its contents. Of changes for which a batch speaks they aren't looked at: they were there. What
    // later ones replaced may be gone, for its block may have been used again: so it is asked of each machine, not of each change.
    let whole = |n: usize| {
        let needed = |i: usize, p: &Page| f == AllLookedAt || !ops[i + 1..n].iter().any(|o| o.1.iter().any(|q| q.0 == p.0));
        (0..n).all(|i| {
            let (id, pages) = ops[i];
            let any = f == LookedAtTogether && pages.iter().any(|p| needed(i, p));
            id < mark || pages.iter().all(|p| !(any || needed(i, p)) || there(p))
        })
    };
    let n = (0..=ops.len()).rev().find(|n| whole(*n)).unwrap();
    let bad = ops.get(n).map(|o| o.0);
    let named: Vec<u8> =
        b.iter().flat_map(|b| b.0).flat_map(|r| if let R::Op(_, p) = r { p.clone() } else { vec![] }).map(|p| p.1).collect();
    let mut recs = vec![];
    if let Some(a) = bad {
        if f != NothingVoid {
            recs.push(R::Void(a, next));
        }
        ops.retain(|o| o.0 < a);
    }
    let mut heads: Vec<(Page, u8)> = vec![];
    for (id, p) in &ops {
        heads.retain(|h| !p.iter().any(|p| p.0 == h.0 .0));
        heads.extend(p.iter().filter(|p| p.1 > 0).map(|p| (*p, *id)));
    }
    heads.sort();
    // If the last batch only speaks, and for everything, there is nothing to add: a server that is killed again and again doesn't fill its log.
    // But a log with its two first batches counts only by the link in the other one, and what is shown may not hang on that.
    let last = b.last().unwrap();
    let writes = !last.0.is_empty() || last.1 < next || b.len() <= 2 && f != StartTrustsLink || f == EachStartWrites;
    if writes && b.len() + 1 >= s.logs[i].len() {
        return Start::Full;
    }
    // What the void ones and those before had is free only when a batch behind this one is there: this one may be lost to damage.
    let (mut free, mut freed) = (vec![], vec![]);
    for b in 1..=BLOCKS as u8 {
        if heads.iter().any(|h| h.0 .1 == b) {
        } else if named.contains(&b) && writes && f != FreeAtOnce {
            freed.push((b, next));
        } else {
            free.push(b);
        }
    }
    let pos = b.len() as u8;
    // Its batch has a number of its own, so that the next one speaks for it.
    let m = Mem {
        log: i as u8,
        gen,
        nonce,
        pos,
        next: next + writes as u8,
        heads,
        logged: next + writes as u8,
        free,
        freed,
        proven: next,
        place: older(&s.notes),
        ..Mem::default()
    };
    Start::Goes(m, ops.iter().map(|o| o.0).collect(), writes.then(|| batch(nonce, pos, recs, next)))
}
/// The machines after these changes, and their contents.
fn after(done: &[Done]) -> Vec<(u8, u8)> {
    let mut v: Vec<(u8, u8)> = vec![];
    for (m, c) in done.iter().flat_map(|d| &d.1) {
        v.retain(|x| x.0 != *m);
        if *c > 0 {
            v.push((*m, *c));
        }
    }
    v.sort();
    v
}
fn shown(m: &Mem) -> Vec<(u8, u8)> {
    m.heads.iter().map(|h| (h.0 .0, h.0 .2)).collect()
}

impl S {
    fn new(ops: u8, stops: u8, damage: u8, slots: usize, rewrites: u8, notes: u8, files: bool) -> S {
        let mut logs = [vec![Cell::new(B::Torn); slots], vec![Cell::new(B::Torn); slots]];
        logs[0][0].is = batch(1, 0, vec![R::Gen(0)], 1);
        logs[0][1].is = batch(1, 1, vec![], 1);
        S {
            logs,
            notes: [Cell::new(None), Cell::new(None)],
            copy: None,
            files,
            noted: 0,
            back: false,
            lost: vec![],
            may_note: notes,
            data: vec![Cell::new(0); BLOCKS],
            run: Run::Down,
            done: vec![],
            told: 0,
            sure: 0,
            ops,
            stops,
            damage,
            damaged: false,
            nonces: 1,
            last: 1 + rewrites,
            made: 0,
        }
    }
    fn whole(m: &Mem) -> u8 {
        m.pending.iter().map(|p| p.0).min().unwrap_or(m.next)
    }
    fn least(&self) -> u8 {
        if self.back {
            self.noted
        } else if self.damaged {
            self.sure
        } else {
            self.told
        }
    }
    /// What must hold when a start has got through.
    fn judge(&self, m: &Mem, kept: &[u8]) -> Result<(), String> {
        // How many of the changes are in it: up to the last one that it has.
        let last = kept.last().copied().unwrap_or(0);
        let n = self.done.iter().take_while(|d| d.0 <= last).count();
        let least = self.least() as usize;
        // Changes at the end that drop a machine leave no trace in a snapshot; so the machines are compared.
        let has = shown(m);
        let one = |d: &Vec<Done>| (least.min(d.len())..=d.len()).any(|n| after(&d[..n]) == has);
        if !one(&self.done) && !(self.back && self.lost.iter().any(one)) {
            return Err(format!(
                "it has {has:?}, {n} changes; {} were acknowledged, {} for sure, {} noted, of {:?}",
                self.told, self.sure, self.noted, self.done
            ));
        }
        if !self.damaged {
            if let Some(h) = m.heads.iter().find(|h| self.data[h.0 .1 as usize - 1].is != h.0 .2) {
                return Err(format!("contents of {h:?} are missing"));
            }
        }
        Ok(())
    }
    fn steps(&self, f: Fault, out: &mut Vec<(String, Result<S, String>)>) {
        let mut go = |n: String, s: S| out.push((n, Ok(s)));
        match &self.run {
            Run::Refused => return,
            Run::Down => {
                // One block, once: nothing that fits, or as it was earlier.
                if let Some((l, was)) = &self.copy {
                    let mut s = self.clone();
                    (s.copy, s.damaged, s.back) = (None, true, true);
                    for (c, v) in s.logs[*l as usize].iter_mut().zip(was) {
                        *c = Cell { is: v.clone(), or: vec![], was: vec![] };
                    }
                    if s.logs != self.logs {
                        go(format!("damage: log {l} is put back as it was"), s);
                    }
                }
                if self.damage > 0 && !self.files {
                    for k in 0..2 {
                        let c = &self.notes[k];
                        for v in c.was.iter().chain([&None]).filter(|v| **v != c.is) {
                            let mut s = self.clone();
                            (s.damage, s.damaged) = (s.damage - 1, true);
                            s.notes[k] = Cell { is: *v, or: vec![], was: c.was.clone() };
                            go(format!("damage: note {k} is {v:?}"), s);
                        }
                    }
                    for l in 0..2 {
                        for k in 0..self.logs[l].len() {
                            let c = &self.logs[l][k];
                            for v in c.was.iter().chain([&B::Torn]).filter(|v| **v != c.is) {
                                let mut s = self.clone();
                                (s.damage, s.damaged) = (s.damage - 1, true);
                                s.logs[l][k] = Cell { is: v.clone(), or: vec![], was: c.was.clone() };
                                go(format!("damage: log {l} block {k} is {v:?}"), s);
                            }
                        }
                    }
                    for k in 0..BLOCKS {
                        let c = &self.data[k];
                        for v in c.was.iter().chain([&0]).filter(|v| **v != c.is) {
                            let mut s = self.clone();
                            (s.damage, s.damaged) = (s.damage - 1, true);
                            s.data[k] = Cell { is: *v, or: vec![], was: c.was.clone() };
                            go(format!("damage: contents of block {} are {v}", k + 1), s);
                        }
                    }
                }
                let mut s = self.clone();
                match start(self, f) {
                    Start::Full => out.push(("start: no room".into(), Err("the log has no room for its batch".into()))),
                    Start::Refused => {
                        s.run = Run::Refused;
                        let r = if self.damaged { Ok(s) } else { Err("refused without damage".into()) };
                        out.push(("start: refused".into(), r));
                    }
                    Start::Goes(m, kept, b) => {
                        // What it read has to be on the disk before a batch says so.
                        if f != StartDoesNotFlush {
                            s.logs.iter_mut().flatten().for_each(Cell::flush);
                            s.data.iter_mut().for_each(Cell::flush);
                            s.notes.iter_mut().for_each(Cell::flush);
                        }
                        let writes = b.is_some();
                        if let Some(b) = b {
                            s.logs[m.log as usize][m.pos as usize].put(b);
                        }
                        s.run = Run::Starting(m, kept, writes);
                        go(if writes { "start: its batch" } else { "start: nothing to add" }.into(), s);
                    }
                }
                return;
            }
            Run::Starting(m, kept, writes) => {
                let mut s = self.clone();
                let mut m = m.clone();
                if *writes {
                    s.logs[m.log as usize][m.pos as usize].flush();
                    m.pos += 1;
                }
                let r = self.judge(&m, kept).map(|()| {
                    let last = kept.last().copied().unwrap_or(0);
                    // What it shows counts as acknowledged. Drops behind the last one: gone if they don't count, or there as well.
                    let from = s.done.iter().take_while(|d| d.0 <= last).count().max(self.least() as usize).min(s.done.len());
                    let n = (from..=s.done.len()).find(|n| after(&s.done[..*n]) == shown(&m)).unwrap_or(from);
                    if s.copy.is_some() && n < s.done.len() {
                        s.lost.push(s.done.clone());
                    }
                    s.done.truncate(n);
                    s.told = n as u8;
                    s.sure = n as u8;
                    s.noted = s.noted.min(n as u8);
                    s.run = Run::Up(m);
                    s
                });
                out.push(("start: got through".into(), r));
            }
            Run::Up(m) => {
                if self.damage > 0 && self.files {
                    for l in 0..2 {
                        let mut s = self.clone();
                        s.damage -= 1;
                        s.copy = Some((l, self.logs[l as usize].iter().map(|c| c.is.clone()).collect()));
                        go(format!("somebody copies log {l}"), s);
                    }
                }
                self.serve(m, f, out)
            }
        }
        if self.stops == 0 {
            return;
        }
        // Killed: what was on its way is there or not, and a loss of power may still take it. Then the power fails or doesn't.
        let mut s = self.clone();
        (s.run, s.stops) = (Run::Down, s.stops - 1);
        out.push(("killed".into(), Ok(s.clone())));
        // Each block that isn't flushed: as it is, as it was, or neither.
        let mut all = vec![s];
        let n = self.logs[0].len();
        for k in 0..2 * n + BLOCKS + 2 {
            let mut next = vec![];
            for s in all {
                let mut each = |set: &dyn Fn(&mut S)| {
                    let mut t = s.clone();
                    set(&mut t);
                    next.push(t);
                };
                if k < 2 * n {
                    let c = &s.logs[k / n][k % n];
                    if c.or.is_empty() {
                        each(&|_| ());
                        continue;
                    }
                    for v in c.or.iter().chain([&c.is, &B::Torn]) {
                        each(&|t: &mut S| (t.logs[k / n][k % n].is, t.logs[k / n][k % n].or) = (v.clone(), vec![]));
                    }
                } else if k >= 2 * n + BLOCKS {
                    let i = k - 2 * n - BLOCKS;
                    let c = &s.notes[i];
                    if c.or.is_empty() {
                        each(&|_| ());
                        continue;
                    }
                    for v in c.or.iter().chain([&c.is, &None]) {
                        each(&|t: &mut S| (t.notes[i].is, t.notes[i].or) = (*v, vec![]));
                    }
                } else {
                    let c = &s.data[k - 2 * n];
                    if c.or.is_empty() {
                        each(&|_| ());
                        continue;
                    }
                    for v in c.or.iter().chain([&c.is, &0]) {
                        each(&|t: &mut S| (t.data[k - 2 * n].is, t.data[k - 2 * n].or) = (*v, vec![]));
                    }
                }
            }
            next.dedup();
            all = next;
        }
        out.extend(all.into_iter().map(|s| ("the power fails".to_string(), Ok(s))));
    }
    fn serve(&self, m: &Mem, f: Fault, out: &mut Vec<(String, Result<S, String>)>) {
        let mut go = |n: String, s: &S, mut m: Mem| {
            let mut s = s.clone();
            // Acknowledged: in the log, contents and all, and the same for all before.
            let to = if f == ToldTooEarly { m.logged } else { m.logged.min(Self::whole(&m)) };
            s.told = s.told.max(s.done.iter().filter(|d| d.0 < to).count() as u8);
            let k = if f == FreeAtOnce { m.logged.min(Self::whole(&m)) } else { m.proven };
            m.free.extend(m.freed.iter().filter(|b| b.1 < k).map(|b| b.0));
            m.freed.retain(|b| b.1 >= k);
            m.free.sort();
            s.run = Run::Up(m);
            out.push((n, Ok(s)));
        };
        let l = m.log as usize;
        // The last block is for the link, the two before it for starts: one that says what doesn't count, one that speaks for that.
        let last = self.logs[l].len() as u8 - if f == NoRoomKept { 1 } else { 3 };
        // A change: new contents for a machine, or it is dropped, or new contents for both, which must come together.
        if self.ops > 0 && !m.rewrite.as_ref().is_some_and(|r| r.stage > 1) {
            let new = |who: u8, n: usize| m.free.get(n).map(|b| (who, *b, self.made + 1 + n as u8));
            let mut all: Vec<Option<Vec<Page>>> = vec![];
            for who in 1..=MACHINES {
                all.push(new(who, 0).map(|p| vec![p]));
                all.push(m.heads.iter().any(|h| h.0 .0 == who).then(|| vec![(who, 0, 0)]));
            }
            all.push((1..=MACHINES).map(|w| new(w, w as usize - 1)).collect());
            for pages in all.into_iter().flatten() {
                let (mut s, mut m) = (self.clone(), m.clone());
                let id = m.next;
                m.next += 1;
                s.ops -= 1;
                for p in &pages {
                    m.freed.extend(m.heads.iter().filter(|h| h.0 .0 == p.0).map(|h| (h.0 .1, id)));
                    m.heads.retain(|h| h.0 .0 != p.0);
                    if p.1 > 0 {
                        m.free.retain(|b| *b != p.1);
                        m.heads.push((*p, id));
                        m.pending.push((id, p.1));
                        s.data[p.1 as usize - 1].put(p.2);
                        s.made = s.made.max(p.2);
                    }
                }
                m.heads.sort();
                s.done.push((id, pages.iter().map(|p| (p.0, p.2)).collect()));
                if let Some(r) = &mut m.rewrite {
                    r.tee.push(R::Op(id, pages.clone()));
                }
                let name = format!("change {id}: {pages:?}");
                m.buf.push(R::Op(id, pages));
                go(name, &s, m);
            }
        }
        for p in &m.pending {
            let (mut s, mut m) = (self.clone(), m.clone());
            m.pending.retain(|q| q != p && (f != HalfIsWhole || q.0 != p.0));
            s.data[p.1 as usize - 1].flush();
            go(format!("contents of {} are there, block {}", p.0, p.1), &s, m);
        }
        let mark = if f == MarkTooHigh { m.next } else { Self::whole(m) };
        let linking = m.rewrite.as_ref().is_some_and(|r| r.stage > 1);
        // The next batch. Without records, if the last one has nobody who speaks for it. The last block is for the link.
        if m.flying.is_none() && !linking && m.pos < last && (!m.buf.is_empty() || m.logged.min(mark) > m.proven) {
            let (mut s, mut m) = (self.clone(), m.clone());
            s.logs[l][m.pos as usize].put(batch(m.nonce, m.pos, std::mem::take(&mut m.buf), mark));
            // It speaks for what was in the log before it.
            m.flying = Some((m.next, mark.min(m.logged)));
            go("a batch".into(), &s, m);
        }
        if let Some((to, sure)) = m.flying {
            let (mut s, mut m) = (self.clone(), m.clone());
            s.logs[l][m.pos as usize].flush();
            m.pos += 1;
            (m.flying, m.logged, m.proven) = (None, to, m.proven.max(sure));
            s.sure = s.sure.max(s.done.iter().filter(|d| d.0 < m.proven).count() as u8);
            go("the batch is there".into(), &s, m);
        }
        // A note, when it is quiet: everything is in the log, and a batch speaks for it.
        let quiet = m.flying.is_none()
            && m.rewrite.is_none()
            && m.logged == m.next
            && (m.proven >= m.logged || f == NoteBeforeFollower)
            && m.pending.is_empty();
        let early = f == NoteTooEarly && m.flying.is_some() && m.rewrite.is_none();
        let new = Note { gen: m.gen, nonce: m.nonce, len: m.pos + early as u8 };
        if (quiet || early) && m.noting.is_none() && self.may_note > 0 && m.note != Some(new) {
            let (mut s, mut m) = (self.clone(), m.clone());
            s.may_note -= 1;
            let place = if f == OnePlace { 0 } else { m.place };
            if f != NoteStale || m.note.is_none() {
                s.notes[place as usize].put(Some(new));
                m.note = Some(new);
            }
            m.noting = Some(if quiet { s.done.len() as u8 } else { s.noted });
            go(format!("a note: {new:?}"), &s, m);
        }
        if let Some(n) = m.noting {
            let (mut s, mut m) = (self.clone(), m.clone());
            let place = if f == OnePlace { 0 } else { m.place };
            s.notes[place as usize].flush();
            m.place = 1 - m.place;
            m.noting = None;
            s.noted = s.noted.max(n);
            go("the note is there".into(), &s, m);
        }
        // The log is written anew, at any time, but not before a batch behind the beginning of this one shows that it counts.
        let o = 1 - l;
        let Some(r) = &m.rewrite else {
            if m.flying.is_none() && (m.pos > 2 || f == RewriteTooEarly) && self.nonces < self.last {
                let (mut s, mut m) = (self.clone(), m.clone());
                s.nonces += 1;
                let mut recs = vec![R::Gen(m.gen + 1)];
                let mut ids: Vec<u8> = m.heads.iter().map(|h| h.1).collect();
                ids.sort();
                ids.dedup();
                recs.extend(ids.iter().map(|id| R::Op(*id, m.heads.iter().filter(|h| h.1 == *id).map(|h| h.0).collect())));
                s.logs[o][0].put(batch(s.nonces, 0, recs, Self::whole(&m)));
                m.rewrite = Some(Rewrite { nonce: s.nonces, stage: 0, here: m.next, says: 0, tee: vec![] });
                go("rewrite: what lives".into(), &s, m);
            }
            return;
        };
        let (mut s, mut n) = (self.clone(), m.clone());
        let q = n.rewrite.as_mut().unwrap();
        match r.stage {
            0 => {
                s.logs[o][0].flush();
                q.stage = 1;
                go("rewrite: it is there".into(), &s, n);
            }
            1 if m.flying.is_none() && m.pending.iter().all(|p| p.0 >= r.here) => {
                s.logs[o][1].put(batch(r.nonce, 1, std::mem::take(&mut q.tee), Self::whole(m)));
                q.stage = 2;
                q.says = Self::whole(m).min(m.logged);
                if f == LinkTooEarly {
                    s.logs[l][m.pos as usize].put(batch(m.nonce, m.pos, vec![R::Link(r.nonce)], Self::whole(m)));
                }
                go("rewrite: the rest".into(), &s, n);
            }
            2 => {
                s.logs[o][1].flush();
                q.stage = 3;
                if f != LinkTooEarly && f != LinkNotNeeded {
                    s.logs[l][m.pos as usize].put(batch(m.nonce, m.pos, vec![R::Link(r.nonce)], Self::whole(m)));
                }
                go("rewrite: the link".into(), &s, n);
            }
            3 => {
                s.logs[l][m.pos as usize].flush();
                (n.log, n.gen, n.nonce, n.pos) = (o as u8, n.gen + 1, r.nonce, 2);
                // Only now what is in the rest counts.
                n.buf.clear();
                n.logged = n.next;
                n.rewrite = None;
                s.sure = s.sure.max(s.done.iter().filter(|d| d.0 < r.says).count() as u8);
                go("rewrite: the new one counts".into(), &s, n);
            }
            _ => {}
        }
    }
}
fn number(s: &S) -> u128 {
    let one = |k: u64| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        k.hash(&mut h);
        s.hash(&mut h);
        h.finish()
    };
    (one(1) as u128) << 64 | one(2) as u128
}
type Found = (usize, usize, Option<Vec<String>>, bool);
/// All states, the nearest first. How many, how deep, the way to the first that is wrong, and whether these were all: not more than `most`.
fn search(first: S, f: Fault, most: usize) -> Found {
    let mut seen: HashSet<u128> = HashSet::from([number(&first)]);
    // From which state, by which of its steps.
    let mut from: Vec<(u32, u16)> = vec![(0, 0)];
    let mut q = VecDeque::from([(first.clone(), 0u32, 0usize)]);
    let (mut out, mut deep) = (vec![], 0);
    while let Some((s, i, d)) = q.pop_front() {
        deep = deep.max(d);
        s.steps(f, &mut out);
        for (n, (name, r)) in out.drain(..).enumerate() {
            let t = match r {
                Ok(t) => t,
                Err(e) => {
                    let (mut v, mut k) = (vec![], i as usize);
                    while k > 0 {
                        v.push(from[k].1);
                        k = from[k].0 as usize;
                    }
                    let (mut s, mut way) = (first, vec![]);
                    for n in v.into_iter().rev() {
                        let mut l = vec![];
                        s.steps(f, &mut l);
                        let (name, t) = l.swap_remove(n as usize);
                        way.push(name);
                        s = t.unwrap();
                    }
                    way.extend([name, e]);
                    return (seen.len(), deep, Some(way), true);
                }
            };
            if seen.insert(number(&t)) {
                from.push((i, n as u16));
                q.push_back((t, from.len() as u32 - 1, d + 1));
            }
        }
        if seen.len() > most {
            return (seen.len(), deep, None, false);
        }
    }
    (seen.len(), deep, None, true)
}
/// Changes, stops, damage, blocks in a log, rewrites, notes, and 1: the damage is a whole log file that is put back.
type Size = [usize; 7];
static CUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn main() {
    let a: Vec<usize> = std::env::args().skip(1).map(|a| a.parse().unwrap()).collect();
    let show = |name: &str, a: Size, f: Fault, most: usize| {
        let (n, deep, way, end) = search(S::new(a[0] as u8, a[1] as u8, a[2] as u8, a[3], a[4] as u8, a[5] as u8, a[6] > 0), f, most);
        let what = if a[6] > 0 { "a file put back" } else { "a block damaged" };
        let size =
            format!("changes {}, stops {}, {what} {}, blocks in a log {}, rewrites {}, notes {}", a[0], a[1], a[2], a[3], a[4], a[5]);
        if !end {
            CUT.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let end = if end { "" } else { ", not to the end" };
        println!("{name}: {size}: {n} states, {deep} deep{end}: {}", if way.is_some() { "WRONG" } else { "nothing" });
        way
    };
    if let Ok(a) = Size::try_from(a) {
        for l in show("no fault", a, No, 80_000_000).unwrap_or_default() {
            println!("    {l}");
        }
        return;
    }
    let mut bad = 0;
    for a in SIZES {
        for l in show("no fault", a, No, 80_000_000).unwrap_or_default() {
            bad = 1;
            println!("    {l}");
        }
    }
    let faults =
        [FreeAtOnce, StartDoesNotFlush, LaterNotSeen, AnyNewLogCounts, MarkTooHigh, NothingVoid, ToldTooEarly, LinkTooEarly, LinkNotNeeded];
    let faults = faults.into_iter().chain([
        LinkWithoutLength,
        RewriteTooEarly,
        AllLookedAt,
        LookedAtTogether,
        HalfIsWhole,
        NoRoomKept,
        EachStartWrites,
        StartTrustsLink,
    ]);
    for f in faults.chain([NoteNotCompared, OldNoteCompared, LinkNotNoted, NoteTooEarly, NoteBeforeFollower, NoteStale, OnePlace]) {
        let found = SMALL.into_iter().find_map(|a| show(&format!("{f:?}"), a, f, 30_000_000));
        bad |= found.is_none() as i32;
        println!("  {}", found.map_or("NOT FOUND".into(), |w| w.last().unwrap().clone()));
    }
    // A search that wasn't finished has shown nothing.
    std::process::exit(bad | CUT.load(std::sync::atomic::Ordering::Relaxed) as i32);
}
const SIZES: [Size; 15] = [
    [1, 2, 1, 8, 2, 1, 0],
    [2, 1, 1, 8, 1, 1, 0],
    [2, 1, 1, 8, 2, 0, 0],
    [2, 2, 1, 9, 0, 2, 0],
    [2, 2, 1, 9, 1, 0, 0],
    [2, 4, 0, 9, 1, 0, 0],
    [3, 1, 1, 7, 1, 0, 0],
    [3, 2, 1, 10, 0, 0, 0],
    [4, 1, 1, 9, 0, 0, 0],
    [2, 1, 1, 9, 1, 2, 1],
    [1, 2, 1, 8, 1, 3, 1],
    [1, 1, 1, 8, 2, 3, 1],
    [2, 2, 1, 9, 0, 3, 1],
    [2, 2, 1, 7, 1, 2, 1],
    [3, 1, 1, 10, 0, 2, 1],
];
const SMALL: [Size; 14] = [
    [1, 1, 1, 8, 0, 1, 0],
    [1, 1, 1, 8, 0, 1, 1],
    [1, 1, 1, 8, 1, 0, 0],
    [1, 2, 1, 8, 0, 0, 0],
    [2, 4, 0, 7, 0, 0, 0],
    [2, 1, 1, 8, 0, 0, 0],
    [1, 2, 1, 8, 0, 2, 1],
    [1, 1, 1, 8, 1, 3, 1],
    [1, 2, 1, 8, 1, 2, 1],
    [3, 1, 1, 10, 0, 0, 0],
    [1, 2, 1, 8, 2, 0, 0],
    [2, 1, 1, 8, 1, 0, 0],
    [2, 2, 1, 7, 1, 0, 0],
    [2, 2, 1, 9, 0, 2, 1],
];
