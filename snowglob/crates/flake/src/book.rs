//! PK_BOOK=1: a second record of what each confined process has mapped, kept from the commands that its helper carries out and not
//! from what our kernel believes or counts. While a program can run there,
//!
//!   (a) no frame that it can reach is free, or was free since it was mapped (since the process was taken, for one prepared in
//!       advance, or since our kernel last kept the page: it compares frames by number then, and one that came back to the same
//!       place needs no command);
//!   (b) a frame that somebody may write is mapped by nobody else, but for shared mappings within one machine; a child of a fork
//!       holds its parent's frames from the fork on, before it maps them at its first faults (`forked`);
//!   (c) no right to write is older than the last copy of its machine: the copy has the same frame, mapped or not;
//!   (d) no frame that it can reach waits for its contents from the disk: it would read zeros, and nobody would know;
//!   (e) an address space that takes a process prepared in advance has the pages that are mapped there. Our kernel compares its own list for this.
//!
//! The first who breaks one ends the test with a panic that names both. Only in builds for tests (verify/book/README.md). It doesn't
//! see our kernel's own writes, nor what a program reads there. The idea and the two statements are those of a second review
//! (results/gate/book-simple, on a branch since removed).
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// A frame, how often it had been given back before, whether it may be written, and since when it is there.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Entry {
    frame: u32,
    use_: u32,
    write: bool,
    since: u64,
}
#[derive(Default)]
struct Process {
    pages: BTreeMap<u64, Entry>,
    /// Commands under way: what they lead to, and all that they map on the way.
    next: BTreeMap<u64, Option<Entry>>,
    extra: Vec<Entry>,
    /// Lanes in guest code, and for which machine.
    inside: u32,
    machine: usize,
    /// When the last one left.
    left: u64,
    /// When its mappings were last compared with `Book::copies`.
    checked: u64,
    /// Frames about which something happened while nobody ran here.
    look: HashSet<u32>,
    /// Pages mapped before their contents had come.
    cold: Vec<u64>,
    /// Frames that a child holds since a fork of this process, and when that was.
    forked: HashMap<u32, u64>,
}
/// Who has a frame, each entry once for each time, and how many of them may write.
#[derive(Default)]
struct Holders {
    writers: usize,
    of: HashMap<i32, Vec<Entry>>,
}
#[derive(Default)]
struct Book {
    all: HashMap<i32, Process>,
    by: HashMap<u32, Holders>,
    /// How often a frame was given back.
    uses: HashMap<u32, u32>,
    /// Frames that a program was given for a shared mapping.
    shared: HashSet<u32>,
    seen: [u64; 3],
    fitted: [u64; 2],
    /// When a machine was last copied.
    copies: HashMap<usize, u64>,
    /// Counts what happens, as a clock.
    now: u64,
}
fn book() -> MutexGuard<'static, Book> {
    static BOOK: OnceLock<Mutex<Book>> = OnceLock::new();
    BOOK.get_or_init(|| Mutex::new(Book::default())).lock().unwrap_or_else(|e| e.into_inner())
}
#[inline]
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch("PK_BOOK").is_ok())
}

impl Book {
    fn wrong(&self, why: String) -> ! {
        eprintln!("WRONG book {why}");
        panic!("the book of mappings: {why}")
    }
    /// Is something wrong between `p`, where a program runs or will at once, and those who have frame `e.frame` as well?
    fn pairs(&mut self, p: i32, e: Entry) {
        let (mut later, mut bad) = (vec![], None);
        let me = &self.all[&p];
        let others = self.by.get(&e.frame).filter(|h| h.writers > 0);
        for (q, o) in others.into_iter().flat_map(|h| h.of.iter()).filter(|x| *x.0 != p).flat_map(|(q, l)| l.iter().map(|o| (*q, *o))) {
            let other = &self.all[&q];
            let meant = self.shared.contains(&e.frame) && me.machine != 0 && me.machine == other.machine;
            if !(e.write || o.write) || meant {
                continue;
            }
            // Both run. Or one runs now, and the other did while this one had the page as it still has it: nothing took it away since.
            // Not one whose frame was given back since it took it, and who doesn't run: it doesn't have that frame any more, and if it
            // runs with it, that is (a). Our kernel may have kept the page of `p` when the frame came to it again (`kept`).
            let gave = self.uses.get(&e.frame).copied().unwrap_or(0) != o.use_;
            let before = |x: &Process, theirs: Entry, mine: Entry| x.inside == 0 && !gave && theirs.since < x.left && mine.since < x.left;
            if me.inside > 0 && other.inside > 0 || me.inside > 0 && before(other, o, e) {
                bad = Some(format!(
                    "(b): frame {} is mapped by process {p} (machine {:x}, may write: {}) and by process {q} (machine {:x}, may write: {}), and both run or ran",
                    e.frame, me.machine, e.write, other.machine, o.write
                ));
            } else {
                later.push(q);
            }
        }
        if let Some(b) = bad {
            self.wrong(b);
        }
        for q in later {
            self.all.get_mut(&q).unwrap().look.insert(e.frame);
            self.all.get_mut(&p).unwrap().look.insert(e.frame);
        }
    }
    fn old(&self, p: i32, e: Entry, free: bool) {
        if free || e.use_ != self.uses.get(&e.frame).copied().unwrap_or(0) {
            self.wrong(format!("(a): process {p} runs and has frame {} mapped, which was given back (may write: {})", e.frame, e.write));
        }
    }
    fn have(&mut self, p: i32, e: Entry) {
        let h = self.by.entry(e.frame).or_default();
        h.writers += e.write as usize;
        h.of.entry(p).or_default().push(e);
    }
    fn lose(&mut self, p: i32, e: Entry) {
        let h = self.by.get_mut(&e.frame).expect("in both lists");
        let l = h.of.get_mut(&p).expect("in both lists");
        l.swap_remove(l.iter().position(|x| *x == e).expect("in both lists"));
        h.writers -= e.write as usize;
        if l.is_empty() {
            h.of.remove(&p);
        }
        if h.of.is_empty() {
            self.by.remove(&e.frame);
        }
    }
}

/// `mmap`, `mprotect` and `munmap` as the helper gets them: number, address, bytes, rights, flags, descriptor, offset.
type Op = [u64; 8];
/// The helper of `p` begins with these commands. What they map may be there from now on, what they take away until `end`.
pub fn begin(p: i32, ops: &[Op]) {
    if !on() {
        return;
    }
    let mut b = book();
    b.now += 1;
    b.all.entry(p).or_default();
    for o in ops {
        let r = o[1] >> 12..(o[1] + o[2]) >> 12;
        let q = &b.all[&p];
        // What is there after the commands before this one.
        let mut now: BTreeMap<u64, Entry> = q.pages.range(r.clone()).map(|x| (*x.0, *x.1)).collect();
        for (i, e) in q.next.range(r.clone()) {
            match e {
                Some(e) => _ = now.insert(*i, *e),
                None => _ = now.remove(i),
            }
        }
        let write = o[3] & 2 != 0;
        let new: Vec<(u64, Option<Entry>)> = match o[0] {
            9 => r.enumerate().map(|(n, i)| (i, Some(b.entry((o[6] >> 12) as u32 + n as u32, write)))).collect(),
            10 => now.into_iter().map(|(i, e)| (i, Some(Entry { write, since: b.now, ..e }))).collect(),
            11 => now.into_keys().map(|i| (i, None)).collect(),
            n => panic!("the book doesn't know the call {n}"),
        };
        for (i, e) in new {
            b.all.get_mut(&p).unwrap().next.insert(i, e);
            let Some(e) = e else { continue };
            b.seen[0] += 1;
            if super::arena::is_cold(e.frame) {
                b.all.get_mut(&p).unwrap().cold.push(i);
            }
            b.have(p, e);
            b.all.get_mut(&p).unwrap().extra.push(e);
            if super::arena::is_free(e.frame) || e.use_ != b.entry(e.frame, false).use_ {
                // Harmless as long as nobody runs there: a plan may be old when a process is prepared from it.
                if b.all[&p].inside > 0 {
                    b.old(p, e, true);
                }
                b.all.get_mut(&p).unwrap().look.insert(e.frame);
            }
            b.pairs(p, e);
        }
    }
}
/// Our kernel made a child's address space from that of `p`, which runs here: from now on the child holds these frames, though it maps
/// them only at its first faults, when `p` may long have written there and stopped. So it is judged at `p`: a right to write that `p`
/// kept across the fork, on one of them, breaks (b) when `p` runs next, whoever ran meanwhile. Rights given after the fork are not
/// judged by this: a page that our kernel copied, or that the child no longer has. Until 30 December 2026 the book saw the two only
/// when the child had mapped the page and one of them ran again, and with guests built by glibc 2.43 the child often ended first.
pub fn forked(p: i32, frames: impl IntoIterator<Item = u32>) {
    if !on() {
        return;
    }
    let mut b = book();
    b.now += 1;
    let now = b.now;
    let q = b.all.entry(p).or_default();
    q.forked.extend(frames.into_iter().map(|f| (f, now)));
}
/// It has carried them out.
pub fn end(p: i32) {
    if !on() {
        return;
    }
    let mut b = book();
    let Some(q) = b.all.get_mut(&p) else { return };
    let (next, extra) = (std::mem::take(&mut q.next), std::mem::take(&mut q.extra));
    for (i, e) in next {
        let q = b.all.get_mut(&p).unwrap();
        let old = match e {
            Some(e) => q.pages.insert(i, e),
            None => q.pages.remove(&i),
        };
        e.into_iter().for_each(|e| b.have(p, e));
        old.into_iter().for_each(|e| b.lose(p, e));
    }
    extra.into_iter().for_each(|e| b.lose(p, e));
}
/// An address space takes this process, which was prepared in advance. Our kernel compares its frames by number now, so they count as mapped
/// from now on: a preparation holds no frame, and until here others gave them back, or were alone with them and wrote.
pub fn taken(p: i32) {
    if !on() {
        return;
    }
    let mut b = book();
    b.now += 1;
    let all: Vec<(u64, Entry)> = b.all.get(&p).into_iter().flat_map(|q| q.pages.iter().map(|x| (*x.0, *x.1))).collect();
    for (i, e) in all {
        let new = b.entry(e.frame, e.write);
        b.lose(p, e);
        b.have(p, new);
        b.all.get_mut(&p).unwrap().pages.insert(i, new);
    }
}
/// Our kernel compared page `page` of `p` by number and kept it, while nobody ran there. `frame` is where our kernel believes the page is, from
/// its own page map or the file's, never the frame that the process has mapped: if the process does have that frame mapped there, it counts as
/// mapped from now on. Given the mapped frame, a page kept wrongly, whose frame is another file's or machine's now, would hide (a). It may have been given back meanwhile and come to the same place again, which is right: a program finds its page
/// there. Until 29 December 2026 the book took that for (a), in about 1 of 75 runs of `pk returns`, at the page that `guest/back.c` shares.
pub fn kept(p: i32, page: u64, frame: u32) {
    if !on() {
        return;
    }
    let mut b = book();
    let Some(e) = b.all.get(&p).and_then(|q| q.pages.get(&page)).copied().filter(|e| e.frame == frame) else { return };
    if super::arena::is_free(e.frame) || b.all[&p].inside > 0 {
        return;
    }
    let new = Entry { use_: b.entry(e.frame, e.write).use_, ..e };
    b.lose(p, e);
    b.have(p, new);
    b.all.get_mut(&p).unwrap().pages.insert(page, new);
}
/// So many pages of a process that was just taken were compared with those of the address space. One that differs: the page, the frame that is
/// mapped, whether it may be written, and the frame that it should be.
pub fn fits(p: i32, pages: u64, bad: Option<(u64, u32, bool, Option<u32>)>) {
    let mut b = book();
    b.fitted[0] += 1;
    b.fitted[1] += pages;
    if let Some((i, f, w, is)) = bad {
        b.wrong(format!("(e): process {p} was prepared with page {i} at frame {f} (may write: {w}), where the address space has {is:?}"));
    }
}
/// Prepared processes that were taken, and pages that were compared then.
pub fn fitted() -> [u64; 2] {
    book().fitted
}
/// A program is about to run there, for `machine`. Whatever happened while nobody did is looked at now.
pub fn enter(p: i32, machine: usize) {
    if !on() {
        return;
    }
    let mut b = book();
    let q = b.all.entry(p).or_default();
    q.inside += 1;
    q.machine = machine;
    let cold = std::mem::take(&mut q.cold);
    let found = cold.iter().find_map(|i| q.pages.get(i).filter(|e| super::arena::is_cold(e.frame)).map(|e| (*i, e.frame)));
    if let Some((i, f)) = found {
        b.wrong(format!("(d): process {p} runs and can read page {i}, frame {f}, whose contents have not come"));
    }
    let forked = std::mem::take(&mut b.all.get_mut(&p).unwrap().forked);
    let kept = |e: &Entry| e.write && forked.get(&e.frame).is_some_and(|&at| e.since <= at) && !b.shared.contains(&e.frame);
    if let Some((i, e)) = b.all[&p].pages.iter().find(|(_, e)| kept(e)) {
        let why = format!(
            "(b): process {p} runs and may write page {i}, frame {}, which a child holds since a fork; the right is from before it",
            e.frame
        );
        b.wrong(why);
    }
    let q = b.all.get_mut(&p).unwrap();
    let look = std::mem::take(&mut q.look);
    if let Some(&at) = b.copies.get(&machine).filter(|&&at| at >= b.all[&p].checked) {
        b.now += 1;
        let now = b.now;
        let q = b.all.get_mut(&p).unwrap();
        q.checked = now;
        if let Some((i, e)) = q.pages.iter().find(|(_, e)| e.write && e.since <= at) {
            let why =
                format!("(c): process {p} runs and may write page {i}, frame {}, since before its machine {machine:x} was copied", e.frame);
            b.wrong(why);
        }
    }
    for f in look {
        let mine: Vec<Entry> = b.by.get(&f).and_then(|h| h.of.get(&p)).cloned().unwrap_or_default();
        for e in mine {
            b.old(p, e, super::arena::is_free(f));
            b.pairs(p, e);
        }
    }
    b.seen[1] += 1;
}
pub fn leave(p: i32) {
    if on() {
        let mut b = book();
        b.now += 1;
        let now = b.now;
        let q = b.all.get_mut(&p).expect("it entered");
        (q.inside, q.left) = (q.inside - 1, now);
    }
}
/// Whoever copies a machine says so here. Its programs stand still, and have lost their rights to write when they go on.
pub fn copied(machine: usize) {
    if on() && machine != 0 {
        let mut b = book();
        b.now += 1;
        let now = b.now;
        b.copies.insert(machine, now);
        if let Some(p) = b.all.iter().find(|x| x.1.machine == machine && x.1.inside > 0).map(|x| *x.0) {
            b.wrong(format!("(c): machine {machine:x} is copied while its process {p} runs"));
        }
    }
}
/// The process is ended.
pub fn gone(p: i32) {
    if !on() {
        return;
    }
    let mut b = book();
    let Some(q) = b.all.remove(&p) else { return };
    q.pages.into_values().chain(q.extra).for_each(|e| b.lose(p, e));
}
/// The frame is about to be free for anybody.
pub(crate) fn free(f: u32) {
    if !on() {
        return;
    }
    let mut b = book();
    b.seen[2] += 1;
    let who: Vec<(i32, Entry)> = b.by.get(&f).map_or(vec![], |h| h.of.iter().flat_map(|(p, l)| l.iter().map(|e| (*p, *e))).collect());
    for (p, e) in who {
        if b.all[&p].inside > 0 {
            b.old(p, e, true);
        }
        b.all.get_mut(&p).unwrap().look.insert(f);
    }
    *b.uses.entry(f).or_default() += 1;
    b.shared.remove(&f);
}
/// The frame at `at` is given to a program for a shared mapping.
pub fn shared(at: *const u8) {
    if on() {
        book().shared.insert(super::frame_of(at));
    }
}
/// Nothing is noted about anybody.
pub fn is_empty() -> bool {
    let b = book();
    b.by.is_empty() && b.all.is_empty()
}
/// Pages mapped, entries of programs, frames given back that it has seen. A test in which nothing happened shows nothing.
pub fn seen() -> [u64; 3] {
    book().seen
}
impl Book {
    fn entry(&self, frame: u32, write: bool) -> Entry {
        Entry { frame, use_: self.uses.get(&frame).copied().unwrap_or(0), write, since: self.now }
    }
}
