//! What makes sessions survive the server: the interface, and the way it is done by default.
//!
//! `Files` has one log for all sessions, a checkpoint file for each and a file for each fork point.
//! The log has the pages that changed.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use crate::hub::{invalid, same_state, state, Damaged, Durability, Hub, Recovered, ENGINE};
use crate::image::{absorb, ImageFile, Pager, Pages, Records};
use crate::outbound::Access;
use crate::room::{count_on, Whose};
use crate::session::{rec, Cell, CkState, Core, Limits, Msg, Prev};
use crate::share::PAGE;
use crate::tmpl::{template_file, Template};
use crate::util::lock;
use crate::wal::{self, Dec, Enc, Log, Wal};
use snowglob_glint::say;
use snowglob_storage::contract::Room;
use snowglob_storage::files;
use snowglob_storage::staged::Lost;

/// Positions grow; what a machine did before a position may be revealed once `durable` has reached it.
/// Nothing here but `commit`, `fork_point`, `drop_template`, `erase` and `finish` waits for a disk, and only
/// those and `start` use the file system on the caller's thread: threads that run guests may not.
pub trait Keep: Send + Sync {
    /// Ask for everything up to `lsn` to become durable, without waiting.
    fn request(&self, lsn: u64);
    /// No more than about so many bytes wait in memory for the disk, and a batch that is written beside them (`Log::hold_at_most`). The
    /// tree store's own does not listen yet.
    fn hold_at_most(&self, _bytes: usize) {}
    /// Wait for `lsn`. False: what happened there may not be acknowledged, see `lost`; or the disk has been failing for some
    /// seconds, and it may become durable later.
    #[must_use]
    fn commit(&self, lsn: u64) -> bool;
    fn durable(&self) -> u64;
    /// `durable` has passed this position, but what belongs to it was not stored, for lack of room. What the session does later
    /// may still store it.
    fn lost(&self, _lsn: u64) -> bool {
        false
    }
    /// `f` runs after every advance of `durable()`.
    fn set_hook(&self, f: Box<dyn Fn() + Send>);

    /// There is hardly any room: no session shall be added.
    fn full(&self) -> bool {
        false
    }

    /// What is stored, by session and by copy point.
    fn holdings(&self) -> Holdings {
        Holdings::default()
    }

    /// Why nothing new should be begun at the moment: the disk fails or is full. It ends by itself.
    fn trouble(&self) -> Option<String> {
        None
    }

    /// Wait until what waits for the disk is not too much: room for one record.
    fn room(&self) -> Room;
    /// Does not wait, since its caller holds the list of all sessions: `room` comes before. A new session. `body` is its record: number, name, template, time, seed, environment, limits.
    fn create(&self, room: Room, cell: &Cell, body: &[u8]) -> u64;
    /// Everything the machine did so far. Called for each answer; `used` is the time of last use.
    fn mark(&self, cell: &Cell, core: &Core, used: u64) -> u64;
    fn delete(&self, cell: &Cell, body: &[u8]) -> u64;
    /// The same for one that can't be read. `None`: this store can't.
    fn delete_damaged(&self, _sid: u64) -> Option<u64> {
        None
    }
    /// Give up what is stored of a deleted session, once its deletion is durable.
    fn erase(&self, cell: &Cell);
    /// Deleted sessions of which something is still stored, because the disk refuses to delete it.
    fn undeleted(&self) -> usize {
        0
    }
    /// Forks will be made of `t`, a copy of the state of `parent` at `lsn`. It is durable on return, or this is false.
    fn fork_point(&self, t: &Template, parent: &Cell, lsn: u64) -> bool;
    /// Nobody needs the fork point any more.
    fn drop_template(&self, t: &Template);

    /// `f` gets the pages of a machine that are held here as well, one reference each, and nobody here looks at them until it returns. False, and
    /// `f` isn't called: some of them are on their way to the disk.
    fn holding(&self, cell: &Cell, f: &mut dyn FnMut(&[u32])) -> bool;

    /// A good moment to shorten recovery.
    fn checkpoint(&self, cell: &Arc<Cell>, core: &mut Core);
    /// Begin background work. Recovery is over.
    fn start(self: Arc<Self>, hub: Arc<Hub>) -> io::Result<()>;
    /// The server ends, and no machine runs any more.
    fn finish(&self, cells: &[Arc<Cell>]);
}

/// Bytes on the disk of each session and copy point by its number, and those of them that nobody else has: deleting it frees them.
#[derive(Default)]
pub struct Holdings {
    pub sessions: HashMap<u64, (u64, u64)>,
    pub points: HashMap<u64, (u64, u64)>,
    /// Used and in all, where the room is taken in advance.
    pub room: Option<(u64, u64)>,
}

/// A copy of its machine is there, for the time that this is: whose pages nobody can take from memory.
struct Copied(Arc<Cell>);
impl Copied {
    fn new(c: &Arc<Cell>) -> Copied {
        c.copied.fetch_add(1, AcqRel);
        Copied(c.clone())
    }
}
impl Drop for Copied {
    fn drop(&mut self) {
        self.0.copied.fetch_sub(1, AcqRel);
    }
}
/// A copy of the machine at a position of the log. The copy goes first.
type Frozen = (Core, Copied, u64);
/// A deletion that isn't finished: as long as a file of the session may be there, only the record in the log says that it was deleted.
struct Gone {
    sid: u64,
    /// Where that record ends.
    lsn: u64,
    /// Nobody writes files of this session any more.
    ended: bool,
    failed: bool,
    /// What the session was made from. Without it the session would come back as a damaged one if the power fails before the record is there.
    _from: Option<Arc<Template>>,
}
pub struct Files {
    dir: PathBuf,
    wal: Arc<dyn Log>,
    segment_bytes: u64,
    ckpt: Mutex<mpsc::Sender<Frozen>>,
    frozen: Mutex<Option<mpsc::Receiver<Frozen>>>,
    gone: Mutex<Vec<Gone>>,
    /// Positions of states that were not stored, because the session or its key has used its share.
    lost: Mutex<Lost>,
    lost_max: usize,
    /// Held for writing while the roll is made: what is in the log by then is known to the session it belongs to. Those who hold `cells`
    /// or `damaged` of the hub may take it, not the other way round.
    order: RwLock<()>,
}
impl Keep for Files {
    fn holding(&self, cell: &Cell, f: &mut dyn FnMut(&[u32])) -> bool {
        // Whoever stores these pages has this lock from the first look to the last.
        let ck = lock(&cell.ck);
        f(&ck.pager.frames());
        true
    }
    fn request(&self, lsn: u64) {
        self.wal.request(lsn)
    }
    fn commit(&self, lsn: u64) -> bool {
        self.wal.commit(lsn) && !self.lost(lsn)
    }
    fn lost(&self, lsn: u64) -> bool {
        lock(&self.lost).has(lsn)
    }
    fn hold_at_most(&self, bytes: usize) {
        self.wal.hold_at_most(bytes)
    }
    fn durable(&self) -> u64 {
        self.wal.durable()
    }
    fn set_hook(&self, f: Box<dyn Fn() + Send>) {
        self.wal.on_durable(f)
    }
    fn trouble(&self) -> Option<String> {
        self.wal.trouble()
    }
    fn room(&self) -> Room {
        self.wal.wait_for_room()
    }
    fn create(&self, room: Room, cell: &Cell, body: &[u8]) -> u64 {
        let lsn = self.wal.take(room, (), body);
        cell.last_lsn.store(lsn, Relaxed);
        lsn
    }
    fn mark(&self, cell: &Cell, core: &Core, _: u64) -> u64 {
        self.log_image(cell, core)
    }
    fn delete(&self, cell: &Cell, body: &[u8]) -> u64 {
        let lsn = self.append(cell, body);
        // Before the session leaves the list of those that hold the log: `retire` looks there first.
        lock(&self.gone).push(Gone { sid: cell.sid, lsn, ended: false, failed: false, _from: Some(cell.template.clone()) });
        lsn
    }
    fn undeleted(&self) -> usize {
        lock(&self.gone).iter().filter(|g| g.failed).count()
    }
    fn delete_damaged(&self, sid: u64) -> Option<u64> {
        let mut e = Enc(vec![rec::DELETE]);
        e.u(sid);
        let _g = self.order.read().unwrap_or_else(|e| e.into_inner());
        let lsn = self.wal.place((), &e.0);
        lock(&self.gone).push(Gone { sid, lsn, ended: true, failed: false, _from: None });
        Some(lsn)
    }
    fn erase(&self, cell: &Cell) {
        if !lock(&cell.core).deleted {
            // A copy that could not be stored in time, for example. Its record may still get to the disk.
            let mut e = Enc(vec![rec::DELETE]);
            e.u(cell.sid);
            self.delete(cell, &e.0);
        }
        let lsn = cell.last_lsn.load(Relaxed);
        let mut ck = lock(&cell.ck);
        let file = ck.file.take();
        ck.pager = Pager::default();
        ck.gen = u64::MAX;
        drop(ck);
        // Whether they are gone is for `finish_deletions` to see, on the thread for checkpoints, also if this takes too long.
        lock(&self.gone).iter_mut().filter(|g| g.sid == cell.sid).for_each(|g| g.ended = true);
        if let Some(f) = file.filter(|_| self.wal.commit(lsn)) {
            let _ = std::fs::remove_file(&f.path);
        }
    }
    fn fork_point(&self, t: &Template, _: &Cell, lsn: u64) -> bool {
        if !self.commit(lsn) {
            return false;
        }
        let p = template_file(&self.dir, t.id);
        let r = t.store(&p).and_then(|n| t.share.take(n).map_err(io::Error::other));
        r.inspect_err(|e| {
            say!("", "fork", "snowglob: cannot store a fork: {e}");
            let _ = std::fs::remove_file(p);
        })
        .is_ok()
    }
    fn drop_template(&self, t: &Template) {
        let _ = std::fs::remove_file(template_file(&self.dir, t.id));
    }
    /// Hand a frozen copy to the checkpoint thread.
    fn checkpoint(&self, cell: &Arc<Cell>, core: &mut Core) {
        let c = Copied::new(cell);
        let (frozen, at) = self.freeze(cell, core);
        let _ = lock(&self.ckpt).send((frozen, c, at));
    }
    fn start(self: Arc<Self>, hub: Arc<Hub>) -> io::Result<()> {
        let Some(q) = lock(&self.frozen).take() else { return Ok(()) };
        std::thread::Builder::new().name("ckpt".into()).spawn(move || self.checkpointer(hub, q)).map(|_| ())
    }
    fn finish(&self, cells: &[Arc<Cell>]) {
        self.wal.ending();
        // First what only memory has, of all machines: whoever stops us may not wait for the end. Checkpoints only shorten the next start.
        for c in cells.iter().filter(|c| c.durable) {
            // A machine still in a slice finishes it first; the lock waits for that.
            let core = lock(&c.core);
            if !core.deleted && core.unmarked() {
                // It ran after its last record, for a client on the network or a timer: nothing in the log says so.
                let saved = alone(&c.name, || self.log_image(c, &core));
                if saved.is_some_and(|lsn| self.lost(lsn)) {
                    say!(
                        &c.name,
                        "unsaved",
                        "snowglob: the last state of {} could not be saved: {}",
                        c.name,
                        c.share.why().unwrap_or_default()
                    );
                }
            }
        }
        if !self.wal.commit(self.wal.end()) {
            eprintln!("snowglob: the last state of some sessions could not be saved");
        }
        for c in cells.iter().filter(|c| c.durable) {
            let core = lock(&c.core);
            // The last checkpoint may be of a machine that had heard a client and not answered yet. The answer left no record.
            if !core.deleted && (c.last_lsn.load(Relaxed) > c.ck_lsn.load(Relaxed) || core.unmarked()) {
                if let Some(Err(e)) = alone(&c.name, || self.write_checkpoint(c, &core, self.wal.end(), true)) {
                    say!(&c.name, "checkpoint", "snowglob: final checkpoint of {} failed: {e}", c.name);
                }
            }
        }
        self.wal.stop();
    }
}
/// One machine's save at a stop. A failure there (`log_image` panics when the disk fails, and the encoder may) costs this machine its
/// last state and nobody else theirs: the others are still to come. `None`: it failed, and was told.
///
/// The test: SNOWGLOB_SAVE_FAILS names the machine whose save panics; with a `!` after the name, the control, without this guard.
pub(crate) fn alone<T>(name: &str, save: impl FnOnce() -> T) -> Option<T> {
    let plant = snowglob_flake::switch("SNOWGLOB_SAVE_FAILS").ok().filter(|p| p.trim_end_matches('!') == name);
    let save = || {
        if plant.is_some() {
            panic!("planted: SNOWGLOB_SAVE_FAILS");
        }
        save()
    };
    if plant.as_deref().is_some_and(|p| p.ends_with('!')) {
        return Some(save());
    }
    match catch_unwind(AssertUnwindSafe(save)) {
        Ok(r) => Some(r),
        Err(e) => {
            let why = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied()).unwrap_or("");
            say!(name, "unsaved", "snowglob: the last state of {name} could not be saved: {why}");
            None
        }
    }
}
/// A session found on disk, the log records newer than its checkpoint, and its stored pages.
type Found = (Arc<Cell>, Vec<(u64, Vec<u8>)>, Pages);
fn session_file(dir: &Path, sid: u64, gen: u64) -> PathBuf {
    dir.join(files::name(sid, gen))
}

/// Number, name and position of all stored sessions.
fn roll_of(l: &[(u64, &str, u64)]) -> Vec<u8> {
    let mut e = Enc(vec![rec::ROLL]);
    // 0 is where the others have their number. No session has this one, so older versions pass it over.
    e.u(0).u(l.len() as u64);
    l.iter().for_each(|(sid, name, at)| {
        e.u(*sid).s(name).u(*at);
    });
    e.0
}

/// The control of `a_change_without_its_base_is_refused` (PK_DELTANOCHECK=1): changes are applied whatever state they were made to,
/// and one that doesn't decode ends the chain at the state before, as a careless reader would.
fn checks_off() -> bool {
    snowglob_flake::switch("PK_DELTANOCHECK").is_ok()
}
/// The control of `numbers_of_gone_pages_stay_bounded` (PK_DELTANOBOUND=1): changes go on however many pages keep a number.
fn no_bound() -> bool {
    snowglob_flake::switch("PK_DELTANOBOUND").is_ok()
}
/// Images of what changed in a row, at most, before the next is whole: a start decodes each of them.
const MAX_CHAIN: u32 = 256;
/// Whether images hold only what changed (`rec::DELTA`). PK_WHOLEIMAGES=1: each is whole, as before.
fn delta_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| snowglob_flake::switch("PK_WHOLEIMAGES").is_err())
}
/// Whose share of the log's buffer a session's records count on: its key's, however many sessions the key has. Those of no key (made on
/// the command line, number 0) share one.
fn share_of(cell: &Cell) -> u64 {
    // The control of a test (PK_SHAREOFSESSION=1): a share for each session, as before review 3's finding. The top bit keeps them apart
    // from the keys' numbers.
    if snowglob_flake::switch("PK_SHAREOFSESSION").is_ok() {
        return cell.sid | 1 << 63;
    }
    u64::from(cell.number)
}

impl Files {
    /// A copy for a checkpoint, and its position. What is logged after that starts with a whole image: a change after it would be made
    /// to the state that was logged last, which need not be this one (`newest` refuses a change with no whole image before it).
    fn freeze(&self, cell: &Cell, core: &mut Core) -> (Core, u64) {
        if let Some(p) = &mut lock(&cell.ck).prev {
            p.since_whole = u32::MAX;
        }
        (core.freeze(), self.wal.end())
    }
    fn append(&self, cell: &Cell, body: &[u8]) -> u64 {
        // Before the lock that a checkpoint waits for: who waits for its share holds up nobody else. The turn ends after the place.
        let _turn = self.wal.my_turn(share_of(cell));
        let _g = self.order.read().unwrap_or_else(|e| e.into_inner());
        let lsn = self.wal.place((), body);
        self.wal.placed(share_of(cell), lsn, body.len() as u64);
        cell.last_lsn.store(lsn, Relaxed);
        lsn
    }
    /// Page-delta logging: the whole machine as metadata plus the pages that changed.
    fn log_image(&self, cell: &Cell, core: &Core) -> u64 {
        let mut ck = lock(&cell.ck);
        let base = cell.template.vm();
        // Before the lock that a checkpoint waits for: who waits for its share holds up nobody else. The turn ends after the place.
        let _turn = self.wal.my_turn(share_of(cell));
        let _g = self.order.read().unwrap_or_else(|e| e.into_inner());
        // The state before is needed for a checkpoint if this one does not fit. Without one there is no way but to take it.
        let must = ck.last.is_empty();
        // A program that runs on would use up what is left for deletions.
        let full = self.wal.full().filter(|_| !must);
        let fits = |pages: usize| {
            if let Some(why) = &full {
                return Err(why.clone());
            }
            let n = pages as u64 * PAGE;
            cell.share.take(n).or_else(|why| {
                cell.share.set(if must { n } else { return Err(why) });
                Ok(())
            })
        };
        // Against the state of the last image, if it is in the log and can be: then only what changed since then. After a checkpoint
        // was taken, and when too many pages keep a number that the machine may not have any more, the next one is whole.
        let against = ck.prev.as_ref().filter(|p| delta_on() && !ck.last.is_empty() && p.since_whole < MAX_CHAIN);
        let against = against.filter(|p| ck.pager.known() <= 2 * p.whole_pages + 1024 || no_bound()).map(|p| (p.lsn, p.since_whole));
        // A refusal is no failure: the numbers of the pages of the state before must stay, for `again`.
        let prev = ck.prev.take();
        let logged = ck.pager.storing(|p| {
            let mut changes = None;
            if let (Some((base_lsn, _)), Some(prev)) = (against, &prev) {
                let mut ok = false;
                let recs = p.encode_if_keeping(fits, |o, s| ok = core.encode_since(base, &prev.core, o, s));
                // One that doesn't fit is tried whole: pages that are gone still have a number here, and only a whole image counts
                // exactly what the machine holds (a session that fills its share and cleans up).
                if let (Ok(recs), true) = (recs, ok) {
                    changes = Some((recs, base_lsn));
                }
            }
            let (recs, delta) = match changes {
                Some((recs, base_lsn)) => (recs, Some(base_lsn)),
                None => match p.encode_if(fits, |o, s| core.encode(base, o, s)) {
                    Ok(recs) => (recs, None),
                    Err(why) => return Ok(Err(why)),
                },
            };
            let (mut lsn, mut last) = (0, vec![]);
            let mut recs = recs.peekable();
            while let Some(r) = recs.next() {
                // Pages are IMAGE records whatever comes after them; a commit of what changed is a DELTA, which names its base.
                let mut e = match delta.filter(|_| recs.peek().is_none()) {
                    Some(base_lsn) => {
                        let mut e = Enc(vec![rec::DELTA]);
                        e.u(cell.sid).u(base_lsn);
                        e
                    }
                    None => {
                        let mut e = Enc(vec![rec::IMAGE]);
                        e.u(cell.sid).u(0);
                        e
                    }
                };
                e.0.extend_from_slice(&r);
                lsn = self.wal.place((), &e.0);
                self.wal.placed(share_of(cell), lsn, e.0.len() as u64);
                last = r;
            }
            Ok(Ok((lsn, last, delta.is_some())))
        });
        let lsn = match logged {
            Ok(Ok((lsn, last, delta))) => {
                (ck.last, ck.over) = (last, false);
                let (since_whole, whole_pages) = match (delta, &prev) {
                    (true, Some(p)) => (p.since_whole + 1, p.whole_pages),
                    _ => (0, ck.pager.known()),
                };
                ck.prev = Some(Prev { lsn, core: core.stored_copy(), since_whole, whole_pages });
                lsn
            }
            Ok(Err(why)) => {
                // What was stored last is still the base of the next.
                ck.prev = prev;
                cell.share.refused(why);
                ck.over = true;
                // A position for those who wait, which says that nothing is there.
                let mut e = Enc(vec![rec::OVER]);
                e.u(cell.sid);
                let lsn = self.wal.place((), &e.0);
                lock(&self.lost).add(lsn, self.lost_max);
                lsn
            }
            // Nobody may get a position for what isn't in the log. The pages have no numbers any more, so the state before is none either.
            Err(e) => {
                ck.last.clear();
                panic!("{e}")
            }
        };
        cell.last_lsn.store(lsn, Relaxed);
        lsn
    }

    // ---- checkpoints ----

    fn write_checkpoint(&self, cell: &Cell, core: &Core, lsn: u64, last: bool) -> io::Result<()> {
        let dir = &self.dir;
        // The log must reach at least as far as the checkpoint, or positions would be reused.
        if !self.wal.commit(lsn) {
            return Err(io::Error::other("the log is unavailable"));
        }
        let mut ck = lock(&cell.ck);
        // Asked under the lock: a copy that waited here while a newer one was stored must not replace it. At the same position only `finish`
        // has a newer one, and nothing runs any more.
        let at = cell.ck_lsn.load(Relaxed);
        if !files::may_replace(ck.gen, at, lsn, last) {
            return Ok(());
        }
        if ck.over && ck.last.is_empty() {
            return Err(io::Error::other("its last stored state is only in the log"));
        }
        // After a store that failed the pages have no numbers. A file of an older state would number them anew, while a newer state in the
        // log names the old ones, which are only in records before `lsn`: once the file counted, that state could not be read. It waits
        // for one that is at least as new; the log keeps all until then.
        if ck.last.is_empty() && lsn < cell.last_lsn.load(Relaxed) {
            return Err(io::Error::other("a newer state in the log names pages that have no number any more"));
        }
        let base = cell.template.vm();
        let mut e = Enc::default();
        e.s(state()).u(lsn).s(&cell.name).u(cell.template.id).u(cell.created_ns);
        cell.limits.encode(&mut e);
        e.s(cell.share.key_id());
        Access::encode(cell.access.as_deref(), &mut e);
        let head = e.0;
        let enc = |o: &mut Vec<u8>, s: &mut dyn crate::vm::PageSink| {
            o.extend_from_slice(&head);
            core.encode(base, o, s);
        };
        let over = ck.over;
        let prev = ck.prev.take();
        let again = if over { [&head, ck.last.get(1..).unwrap_or(&[])].concat() } else { vec![] };
        let gen = ck.gen + 1;
        // Under its final name a file is always complete.
        let tmp = dir.join(files::unfinished(cell.sid));
        let r = ck.pager.storing(|p| {
            files::store_in_order(
                || {
                    let mut f = ImageFile::create(&tmp)?;
                    // The machine has more than it may keep: its last stored state takes the place of its records, so that the log can be cut.
                    // The last stored state may be the end of a DELTA, which needs the state before it: then that state whole.
                    let whole = |o: &mut Vec<u8>, s: &mut dyn crate::vm::PageSink| {
                        o.extend_from_slice(&head);
                        if let Some(p) = &prev {
                            p.core.encode(base, o, s);
                        }
                    };
                    f.append(match (over, prev.is_some()) {
                        (true, true) => p.restart(whole),
                        (true, false) => p.again(&again),
                        _ => p.restart(enc),
                    })?;
                    Ok(f)
                },
                // Pages that were replaced since `lsn` have new numbers in it, and a state in the log may still name the old ones. So the
                // log has to be there up to the newest state, which names none of them. No later one comes in between: it needs `ck`.
                || self.wal.commit(cell.last_lsn.load(Relaxed)),
                |f| f.rename(session_file(dir, cell.sid, gen)),
                || wal::sync_dir(dir),
            )
        });
        ck.prev = prev;
        if r.is_err() {
            // A full disk needs the room.
            let _ = std::fs::remove_file(tmp);
        }
        match r {
            Ok(f) => {
                (ck.gen, ck.spoilt) = (gen, false);
                if let Some(old) = ck.file.replace(f) {
                    let _ = std::fs::remove_file(old.path);
                }
                cell.ck_lsn.store(lsn, Relaxed);
                Ok(())
            }
            // The file keeps its last good commit; the next checkpoint starts a new one. Never this one again: what a flush could not
            // write counts as written for the kernel, and all that came behind that hole would be lost.
            Err(e) => {
                ck.last.clear();
                ck.spoilt = true;
                Err(e)
            }
        }
    }
    fn checkpointer(&self, hub: Arc<Hub>, q: mpsc::Receiver<Frozen>) {
        let mut last = Instant::now();
        // What these were loaded from may not be on the disk, so the log is needed until they have been stored. The start asked for that.
        let cells = hub.cells.read().unwrap_or_else(|e| e.into_inner()).values().cloned().collect::<Vec<_>>();
        // After a start that found sessions, the first cut comes as soon as it may, not a second later: a server that is killed sooner,
        // again and again, would never cut its log, and each start would read all of it. A start without sessions has no old log to
        // cut. PK_CUTLATE=1 waits as before, the control of `a_server_killed_again_and_again_cuts_its_log`.
        let early = !cells.is_empty() && snowglob_flake::switch("PK_CUTLATE").is_err();
        let mut unsure: Vec<_> = cells.into_iter().map(|c| (c.ck_lsn.load(Relaxed), c)).filter(|c| c.0 > 0).collect();
        let (start, mut first) = (last, early);
        loop {
            match q.recv_timeout(Duration::from_secs(1)) {
                Ok((core, copied, lsn)) => {
                    // So does a checkpoint in the first seconds: one that a kill would otherwise not let count.
                    first |= early && start.elapsed() < Duration::from_secs(2);
                    let cell = &copied.0;
                    let r = catch_unwind(AssertUnwindSafe(|| self.write_checkpoint(cell, &core, lsn, false)));
                    let r = r.unwrap_or_else(|_| Err(io::Error::other("encoder failed")));
                    // While the disk fails or is full the log has said so once, and every session would say it again and again.
                    if let Some(e) = r.err().filter(|_| self.wal.trouble().is_none()) {
                        say!(&cell.name, "checkpoint", "snowglob: checkpoint of {} failed: {e}", cell.name);
                    }
                    drop(core);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => return,
            }
            if first {
                unsure.retain(|(at, c)| c.ck_lsn.load(Relaxed) == *at && lock(&c.ck).gen != u64::MAX);
            }
            // Not throttled: in a loop of kills each server lived 0.1 to 0.3 s, and with at most one cut in 20 ms the log grew again
            // (1.2 to 5.6 MiB in 200 kills, against 0.6 flat). A cut costs less than the checkpoint before it, and only the first
            // seconds after a start cut this way.
            if last.elapsed() > Duration::from_secs(1) || first && unsure.is_empty() {
                (last, first) = (Instant::now(), false);
                self.finish_deletions();
                unsure.retain(|(at, c)| c.ck_lsn.load(Relaxed) == *at && lock(&c.ck).gen != u64::MAX);
                if unsure.is_empty() {
                    self.retire(&hub);
                } else {
                    unsure.iter().filter(|c| lock(&c.1.ck).spoilt).for_each(|(_, c)| c.send_away(&hub, Msg::Checkpoint));
                }
            }
        }
    }
    /// See that nothing is left of deleted sessions, also what an earlier start or checkpoint could not delete. Only then the log may forget them.
    fn finish_deletions(&self) {
        // They may only disappear once the deletion itself is durable.
        let durable = self.wal.durable();
        let mut todo: BTreeMap<u64, bool> =
            lock(&self.gone).iter().filter(|g| g.ended && g.lsn <= durable).map(|g| (g.sid, false)).collect();
        if todo.is_empty() {
            return;
        }
        let r = std::fs::read_dir(&self.dir).and_then(|l| {
            for e in l {
                let e = e?;
                let name = e.file_name();
                // Only names we write: a foreign file is left alone, never deleted.
                let sid = name.to_str().and_then(files::session_of).map(|k| k.0);
                let Some(left) = sid.and_then(|s| todo.get_mut(&s)) else { continue };
                if let Err(e) = std::fs::remove_file(e.path()) {
                    *left |= e.kind() != io::ErrorKind::NotFound;
                }
            }
            wal::sync_dir(&self.dir)
        });
        let mut g = lock(&self.gone);
        for g in g.iter_mut() {
            let Some(left) = todo.get(&g.sid) else { continue };
            let failed = *left || r.is_err();
            if failed && !g.failed {
                say!("", "undeleted", "snowglob: a file of a deleted session in {} can't be deleted; trying again", self.dir.display());
            }
            g.failed = failed;
        }
        g.retain(|g| g.failed || !todo.contains_key(&g.sid));
        // One that lasts is written down again, or the log would grow for ever.
        let end = self.wal.durable();
        let old: Vec<u64> = g.iter().filter(|g| g.failed && end.saturating_sub(g.lsn) > 4 * self.segment_bytes).map(|g| g.sid).collect();
        drop(g);
        for sid in old {
            let mut e = Enc(vec![rec::DELETE]);
            e.u(sid);
            let lsn = self.wal.place((), &e.0);
            if self.wal.commit(lsn) {
                lock(&self.gone).iter_mut().filter(|g| g.sid == sid).for_each(|g| g.lsn = lsn);
            }
        }
    }
    /// Drop log segments nobody needs; ask sessions that hold back too much to checkpoint.
    fn retire(&self, hub: &Arc<Hub>) {
        hub.drop_forks();
        let end = self.wal.durable();
        // The roll must not wait for room in memory: others would wait for it. Later is early enough.
        if self.wal.end() - end > 16 << 20 {
            return;
        }
        let (mut late, mut held) = (Vec::new(), Vec::new());
        let cells = hub.cells.read().unwrap_or_else(|e| e.into_inner());
        let damaged = lock(&hub.damaged);
        let Ok(order) = self.order.try_write() else { return };
        let mut roll = vec![];
        for c in cells.values().filter(|c| c.durable) {
            let ck = c.ck_lsn.load(Relaxed);
            let last = c.last_lsn.load(Relaxed);
            held.push(files::Held { ck, last, first: c.first_lsn });
            // Far behind: stored sooner, so that the log can be cut.
            if last > ck && end - end.min(ck.max(c.first_lsn)) > 4 * self.segment_bytes {
                late.push(c.clone());
            }
            if ck > 0 {
                roll.push((c.sid, &*c.name, ck));
            }
        }
        // Read after the sessions: whoever left them before is here.
        let keep = files::cut_at(end, held, lock(&self.gone).iter().map(|g| g.lsn).min());
        // Once the log is cut, nothing else tells that these exist, nor how new their files have to be. A disk can lose a file it has confirmed.
        let mut lsn = 0;
        if self.wal.drops(keep) {
            roll.extend(damaged.iter().map(|(n, d)| (d.sid, &**n, d.at)));
            // Everybody needs what is locked here, so this may not wait for the disk.
            lsn = self.place_roll(&roll_of(&roll));
        }
        drop((order, damaged, cells));
        self.cut(keep, lsn);
        late.iter().for_each(|c| c.send_away(hub, Msg::Checkpoint));
    }
    /// The roll, without waiting for room: 0 if there is none now, and then nothing is cut. The next `retire` sees as much.
    fn place_roll(&self, roll: &[u8]) -> u64 {
        self.wal.try_room().map_or(0, |room| self.wal.take(room, (), roll))
    }
    /// Drop what is before `keep`, if the roll that ends at `roll` is stored. 0: there is none, since nothing would be dropped.
    fn cut(&self, keep: u64, roll: u64) {
        if roll > 0 && self.wal.commit(roll) {
            self.wal.retire(keep);
        }
    }

    // ---- recovery ----

    /// Whether there are any in `dir`, by the names of its files or in the log.
    /// The list of those stored counts too: their files may be lost.
    pub fn has_sessions(dir: &Path) -> io::Result<bool> {
        let mut found = false;
        for e in std::fs::read_dir(dir)? {
            found |= e?.file_name().to_string_lossy().starts_with("s-");
        }
        Ok(found | wal::read(dir)?.recs.iter().any(|r| r.1[0] == rec::CREATE || r.1[0] == rec::ROLL && r.1.get(2) != Some(&0)))
    }
    /// The sessions of `dir`, ready to go on, and the log to go on with, if sessions are to be durable.
    pub fn recover(
        hub: &Arc<Hub>,
        dir: &Path,
        by_id: &mut HashMap<u64, Arc<Template>>,
        info: &mut Recovered,
    ) -> io::Result<(Vec<Arc<Cell>>, Option<Arc<dyn Keep>>)> {
        if snowglob_storage::tree::Tree::exists(&dir.join("store")) {
            eprintln!("snowglob: {} also has sessions kept with --store tree; they are not visible now", dir.display());
        }
        let log = wal::read(dir)?;
        if !hub.cfg.accept_loss {
            log.whole(dir)?;
        }
        if log.cut > 0 {
            eprintln!(
                "snowglob: the last {} bytes of the log in {} can't be read. That is normal if the server or the host went down while they were \
                 written: then nobody was told. It is known that nothing is missing up to {:#x} of {:#x}",
                log.cut,
                dir.display(),
                log.proven,
                log.end
            );
        }
        foreign(&log.recs)?;
        if log.any {
            wal::settle(dir, &log)?;
        }
        // Files are removed or changed only when it is certain that the directory is fine.
        let mut names = vec![];
        for e in std::fs::read_dir(dir)? {
            names.extend(e?.file_name().to_str().map(String::from));
        }
        let found = files::found(names.iter().map(String::as_str));
        let mut junk: Vec<PathBuf> = found.unfinished.iter().map(|n| dir.join(n)).collect();
        let files = found.sessions.into_iter().map(|(k, n)| (k, dir.join(n)));
        let mut cells: HashMap<u64, Found> = HashMap::new();
        let mut bad = vec![];
        // A disk that didn't delete a file may not let us read it either. Nobody wants what is in it.
        let ended = log.recs.iter().filter(|r| r.1[0] == rec::DELETE).filter_map(|r| Dec(&r.1[1..]).u()).collect::<HashSet<u64>>();
        for ((sid, gen), p) in files.into_iter().filter(|f| !ended.contains(&(f.0).0)) {
            let r = catch_unwind(AssertUnwindSafe(|| load_session(hub, &p, sid, gen, by_id)));
            match r.unwrap_or_else(|_| Err(invalid("the decoder failed"))) {
                Ok((c, pages)) => {
                    // A newer generation is complete, so an older file is a leftover.
                    if let Some((old, ..)) = cells.insert(sid, (c, vec![], pages)) {
                        junk.extend(lock(&old.ck).file.take().map(|f| f.path));
                    }
                }
                Err(e) => {
                    if wal::from_host(&e) && !hub.cfg.accept_loss {
                        return Err(wal::cannot_read(&p, &e));
                    }
                    same_state(&p)?;
                    bad.push((p, e));
                }
            }
        }
        // A checkpoint is written after the log has reached its position.
        let top = cells.values().map(|c| c.0.ck_lsn.load(Relaxed)).max().unwrap_or(0);
        if log.any && top > log.end && !hub.cfg.accept_loss {
            return Err(wal::damaged(dir, log.end, top));
        }
        if log.known.max(top) > log.end {
            eprintln!("snowglob: the log in {} is not complete: sessions may lack what they did last", dir.display());
        }
        // Whether a session was kept by what went into its machine, to be run again. What a checkpoint covers isn't needed any more, and a
        // crash that earlier versions noted here is in the next image.
        let mut engine = String::new();
        for (lsn, b) in &log.recs {
            let mut d = Dec(&b[1..]);
            match b[0] {
                rec::VERSION => engine = d.s().unwrap_or_default(),
                rec::CREATE | rec::DELETE | rec::IMAGE | rec::DELTA | rec::OVER | rec::POP | rec::ROLL => {}
                _ => {
                    let sid = d.u().unwrap_or(0);
                    if !ended.contains(&sid) && cells.get(&sid).is_none_or(|c| *lsn > c.0.ck_lsn.load(Relaxed)) {
                        return Err(invalid(format!(
                            "the sessions in {} were kept with --durability replay by {engine}: what went into their machines, to be run again. No \
                             version since December 2026 can do that, and their programs were for RISC-V. Nothing was changed. Go on with the version \
                             that wrote them, or start this one with another data directory",
                            dir.display()
                        )));
                    }
                }
            }
        }
        for p in junk {
            std::fs::remove_file(&p)?;
        }
        for (p, e) in bad {
            eprintln!("snowglob: ignoring checkpoint {}: {e}", p.display());
            let _ = std::fs::rename(&p, p.with_extension("bad"));
        }
        // Sessions without their template. Normally they were deleted, as the rest of the log tells.
        let mut lost = BTreeMap::new();
        let mut roll = BTreeMap::new();
        // Those whose whole story is in the log, and those that were deleted.
        let (mut made, mut dead) = (HashSet::new(), HashSet::new());
        let mut gone = BTreeMap::new();
        let mut take = |lsn: u64, b: Vec<u8>| {
            let mut d = Dec(&b[1..]);
            if b[0] == rec::VERSION {
                return;
            }
            let Some(sid) = d.u() else { return };
            if b[0] == rec::ROLL {
                let one = |d: &mut Dec| Some((d.u()?, (d.s()?, d.u()?)));
                roll = (0..d.u().unwrap_or(0)).map_while(|_| one(&mut d)).collect();
                return;
            }
            if b[0] == rec::CREATE {
                made.insert(sid);
                if let std::collections::hash_map::Entry::Vacant(e) = cells.entry(sid) {
                    match catch_unwind(AssertUnwindSafe(|| hub.recreate(sid, lsn, &mut d, by_id))).unwrap_or(None) {
                        Some(c) => {
                            e.insert((c, vec![], Pages::default()));
                        }
                        None => {
                            let mut d = Dec(&b[1..]);
                            d.u();
                            lost.insert(sid, (d.s().unwrap_or_default(), lsn));
                        }
                    }
                }
                return;
            }
            if b[0] == rec::DELETE {
                dead.insert(sid);
                gone.insert(sid, Gone { sid, lsn, ended: true, failed: false, _from: None });
                lost.remove(&sid);
                if let Some((c, ..)) = cells.remove(&sid) {
                    let _ = lock(&c.ck).file.take().map(|f| std::fs::remove_file(f.path));
                }
                return;
            }
            if b[0] == rec::OVER {
                return;
            }
            let Some((c, recs, _)) = cells.get_mut(&sid) else { return };
            if lsn > c.ck_lsn.load(Relaxed) {
                c.last_lsn.store(lsn, Relaxed);
                if matches!(b[0], rec::IMAGE | rec::DELTA) {
                    recs.push((lsn, b));
                }
            }
        };
        let mut recs = log.recs;
        // The control of tests/disk/each.rs: a loss that nothing below can see, the newest image of every session is forgotten.
        if snowglob_flake::switch("SNOWGLOB_PLANT_FORGET_LAST").is_ok() {
            let mut seen = HashSet::new();
            for i in (0..recs.len()).rev() {
                if matches!(recs[i].1[0], rec::IMAGE | rec::DELTA) && seen.insert(Dec(&recs[i].1[1..]).u()) {
                    recs.remove(i);
                }
            }
        }
        // The control of `a_change_without_its_base_is_refused` (PK_DELTALOSEMID=1): of each session, the first change that has another
        // after it is lost, a loss in the middle of a chain.
        if snowglob_flake::switch("PK_DELTALOSEMID").is_ok() {
            let of = |r: &(u64, Vec<u8>)| (r.1[0] == rec::DELTA).then(|| Dec(&r.1[1..]).u()).flatten();
            let mut lose = HashSet::new();
            let mut seen: HashMap<u64, usize> = HashMap::new();
            for (i, r) in recs.iter().enumerate() {
                if let Some(sid) = of(r) {
                    if let Some(first) = seen.insert(sid, i).filter(|_| !lose.iter().any(|&(s, _)| s == sid)) {
                        lose.insert((sid, first));
                    }
                }
            }
            let mut i = 0;
            recs.retain(|_| {
                i += 1;
                !lose.iter().any(|&(_, at)| at == i - 1)
            });
        }
        recs.into_iter().for_each(|(lsn, b)| take(lsn, b));
        let mut damaged = BTreeMap::new();
        for (sid, (name, at)) in lost {
            info.failed.push(format!("session {sid:x}: its template is missing"));
            damaged.insert(name, Damaged { sid, at, why: "its template is missing".into() });
        }
        for (sid, (name, at)) in roll.into_iter().filter(|(sid, _)| !dead.contains(sid) && !made.contains(sid)) {
            let has = cells.get(&sid).map(|c| c.0.ck_lsn.load(Relaxed));
            if has.is_some_and(|l| l >= at) {
                continue;
            }
            let why = if has.is_some() { "its file is older than what was acknowledged" } else { "its file is missing or can't be read" };
            info.failed.push(format!("session {name} is damaged: {why}"));
            if !hub.cfg.accept_loss {
                cells.remove(&sid);
            }
            damaged.insert(name, Damaged { sid, at, why: why.into() });
        }
        info.sessions = cells.len();
        info.records = cells.values().map(|c| c.1.len()).sum();
        let work = Mutex::new(cells.values_mut().collect::<Vec<_>>());
        let failed = Mutex::new(Vec::new());
        crate::util::crew("start", hub.sched.slots(), |_| loop {
            crate::sandbox::guest_thread();
            let Some((cell, recs, pages)) = lock(&work).pop() else { return };
            let r = catch_unwind(AssertUnwindSafe(|| newest(cell, recs, pages)));
            if let Err(e) = r.unwrap_or_else(|_| Err("the machine crashed".into())) {
                lock(&failed).push((cell.sid, e));
            }
        })?;
        drop(work);
        for (sid, why) in failed.into_inner().unwrap() {
            let c = &cells[&sid].0;
            info.failed.push(format!("session {}: {why}", c.name));
            damaged.insert(c.name.clone(), Damaged { sid, at: c.last_lsn.load(Relaxed), why });
            if !hub.cfg.accept_loss {
                cells.remove(&sid);
            }
        }
        let mut given_up = vec![];
        if hub.cfg.accept_loss {
            given_up.extend(damaged.into_values().map(|d| d.sid));
        } else {
            *lock(&hub.damaged) = damaged;
        }
        let cells: Vec<_> = cells.into_values().map(|c| c.0).collect();
        if hub.cfg.durability == Durability::Off {
            return Ok((cells, None));
        }
        // No position is used twice.
        let (from, pos) = if log.any { (log.end, log.known.max(top)) } else { (top, top) };
        let w = Wal::open_after(dir, from, pos, hub.cfg.segment_bytes)?;
        let mut e = Enc(vec![rec::VERSION]);
        e.s(ENGINE).s(state());
        // Nobody waits for it: what comes later is never durable before it, and on a full disk the server has to answer as well.
        w.append(&e.0);
        if !given_up.is_empty() {
            // From now on this is all there is. The log may still tell how one began of which nothing is left.
            for sid in given_up.into_iter().filter(|sid| cells.iter().all(|c| c.sid != *sid)) {
                let mut e = Enc(vec![rec::DELETE]);
                e.u(sid);
                w.append(&e.0);
            }
            let l: Vec<_> = cells.iter().map(|c| (c.sid, &*c.name, c.ck_lsn.load(Relaxed))).filter(|c| c.2 > 0).collect();
            w.append(&roll_of(&l));
        }
        let (ckpt, frozen) = mpsc::channel();
        let files = Files {
            dir: dir.into(),
            wal: w,
            segment_bytes: hub.cfg.segment_bytes,
            ckpt: Mutex::new(ckpt),
            frozen: Mutex::new(Some(frozen)),
            gone: Mutex::new(gone.into_values().collect()),
            lost: Mutex::default(),
            lost_max: hub.cfg.lost_max,
            order: RwLock::default(),
        };
        Ok((cells, Some(Arc::new(files))))
    }
}
/// Refuse a log that is not ours, by what it says itself, before anything is changed.
fn foreign(recs: &[(u64, Vec<u8>)]) -> io::Result<()> {
    // How the machines behind it are laid out. Versions until December 2026 didn't say, and a log that has gone on for long lost the
    // segment that did. The wall that always stands is the template of each session, which names its layout too.
    let mut layout = None;
    for (_, b) in recs {
        if b[0] == rec::VERSION {
            let mut d = Dec(&b[1..]);
            layout = d.s().and_then(|_| d.s()).filter(|l| l != state());
        } else if let Some(l) = &layout {
            return Err(invalid(format!(
                "the log was written as {l}, but this version reads {} here. Nothing was changed. Go on with the version that wrote it, \
                 or start this one with another data directory",
                state()
            )));
        }
    }
    Ok(())
}
type ById = HashMap<u64, Arc<Template>>;
fn load_session(hub: &Hub, p: &Path, sid: u64, gen: u64, by_id: &ById) -> io::Result<(Arc<Cell>, Pages)> {
    let (file, meta, mut pages) = ImageFile::load(p)?;
    let mut d = Dec(&meta);
    let mut head = || {
        Some((
            d.s()?,
            d.u()?,
            d.s()?,
            d.u()?,
            d.u()?,
            Limits::decode(&mut d)?,
            d.s()?,
            Access::decode(&mut d, hub.cfg.outbound.as_deref())?,
        ))
    };
    let (engine, lsn, name, tid, created, limits, owner, access) = head().ok_or_else(|| invalid("damaged header"))?;
    if engine != state() {
        return Err(invalid(format!("written as {engine}, this version reads {} here", state())));
    }
    let t = by_id.get(&tid).ok_or_else(|| invalid("its template is missing"))?;
    let number = hub.number(&owner);
    let _counted = count_on(number);
    let core = Core::decode(t.vm(), d.0, &mut Whose { from: &mut pages, number }).ok_or_else(|| invalid("damaged machine state"))?;
    let mut cell = Cell::new(sid, name, t.clone(), true, core, limits);
    let c = Arc::get_mut(&mut cell).unwrap();
    (c.created_ns, c.access, c.number) = (created, access, number);
    c.share = Arc::new(hub.share_of(&owner, Some(t), limits.stored_mib));
    c.share.set(file.len());
    c.ck = Mutex::new(CkState {
        pager: Pager::from_pages(&pages),
        file: Some(file),
        gen,
        spoilt: false,
        last: vec![],
        over: false,
        prev: None,
    });
    if hub.cfg.durability == Durability::Delta {
        count(c, &lock(&c.core), &mut lock(&c.ck));
    }
    c.ck_lsn = AtomicU64::new(lsn);
    c.last_lsn = AtomicU64::new(lsn);
    c.first_lsn = lsn;
    Ok((cell, pages))
}
/// What a machine that was just read holds. Among the pages read are some that it has no more.
fn count(cell: &Cell, core: &Core, ck: &mut CkState) {
    let r = ck.pager.encode_if(
        |pages| {
            cell.share.set(pages as u64 * PAGE);
            Ok(())
        },
        |o, s| core.encode(cell.template.vm(), o, s),
    );
    ck.last = r.map(Records::commit).unwrap_or_default();
}
/// The last image in the log is the machine.
/// The last whole image, then each DELTA after it in order, each made to the state just read: a change whose base is not that one
/// (its record was lost, or it has no whole image before it) leaves the session damaged, never at an older state.
fn newest(cell: &Cell, recs: &[(u64, Vec<u8>)], pages: &mut Pages) -> Result<(), String> {
    // The last whole image and the changes after it: (position, base, commit).
    let mut chain: Vec<(u64, Option<u64>, Vec<u8>)> = vec![];
    for (lsn, r) in recs {
        let mut d = Dec(&r[1..]);
        d.u();
        let base = d.u();
        if let Some(m) = absorb(d.0, pages) {
            match r[0] {
                rec::DELTA => chain.push((*lsn, Some(base.ok_or("damaged page log")?), m.to_vec())),
                _ => chain = vec![(*lsn, None, m.to_vec())],
            }
        }
    }
    if let Some((_, Some(base), _)) = chain.first() {
        return Err(format!("its newest state is a change to the state at {base}, which is not in the log"));
    }
    if let Some(w) = chain.windows(2).find(|w| w[1].1 != Some(w[0].0) && !checks_off()) {
        return Err(format!("a change to the state at {}, after the one at {}: one is missing", w[1].1.unwrap_or(0), w[0].0));
    }
    let image = chain.first().map(|c| c.2.clone());
    if let Some(m) = image {
        let mut core = lock(&cell.core);
        let mut now = Core::decode(cell.template.vm(), &m, pages).ok_or("damaged page log")?;
        for (_, _, d) in &chain[1..] {
            now = match Core::decode_since(cell.template.vm(), &now, d, pages) {
                Some(c) => c,
                // The control's careless reader: it goes on with what it has.
                None if checks_off() => break,
                None => return Err("damaged page log".into()),
            };
        }
        *core = now;
        let mut ck = lock(&cell.ck);
        ck.pager = Pager::from_pages(pages);
        count(cell, &core, &mut ck);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snowglob_storage::contract::Order;
    use snowglob_storage::fake;
    /// The start of the log goes only after the list of what is stored elsewhere: without both nobody would notice a session that is lost.
    #[test]
    fn the_log_is_not_cut_before_the_list_is_stored() {
        for works in [false, true] {
            let wal = Arc::new(fake::Log::new(works, true, true));
            let files = Files {
                dir: PathBuf::new(),
                wal: wal.clone(),
                segment_bytes: 1,
                ckpt: Mutex::new(mpsc::channel().0),
                frozen: Mutex::default(),
                gone: Mutex::default(),
                order: RwLock::default(),
                lost: Mutex::default(),
                lost_max: 1,
            };
            files.cut(5, 9);
            assert_eq!(wal.cut(), if works { 5 } else { 0 }, "the list was stored: {works}");
        }
    }
    /// The roll may not wait for room (everybody needs the locks it holds). Without room it isn't placed, and nothing is cut: the cut
    /// needs its position. With room it is placed, and the cut comes only once it is stored. A review's question (27 December 2026).
    #[test]
    fn without_room_the_roll_waits_and_nothing_is_cut() {
        for full in [true, false] {
            let wal = Arc::new(fake::Log::new(true, !full, true));
            let files = Files {
                dir: PathBuf::new(),
                wal: wal.clone(),
                segment_bytes: 1,
                ckpt: Mutex::new(mpsc::channel().0),
                frozen: Mutex::default(),
                gone: Mutex::default(),
                order: RwLock::default(),
                lost: Mutex::default(),
                lost_max: 1,
            };
            let lsn = files.place_roll(b"roll");
            assert_eq!((lsn, wal.records().len()), if full { (0, 0) } else { (1, 1) });
            files.cut(5, lsn);
            assert_eq!(wal.cut(), if full { 0 } else { 5 }, "room: {}", !full);
        }
    }
    /// How long another key waits at most for an acknowledgement while `sessions` sessions of one key write faster than the disk,
    /// and how many MiB they wrote. On a disk of 100 MB/s besides the real one, which is the host's and shared with other tests.
    fn another_key_waits(sessions: usize) -> (std::time::Duration, u64) {
        use crate::vm::{fake::Fake, Slot};
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("snowglob-key-share-{}-{sessions}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let none = crate::auth::Limits { rps: 1e9, burst: 1e9, in_flight: 9, max_keys: 0 };
        let auth = crate::auth::Auth::open(None, "local", none).unwrap();
        let hub = Hub::open(Default::default(), auth, Box::new(Slot::plain), Box::new(Fake::that_keeps_pages())).unwrap();
        hub.add_template(Template::from_vm("default", Box::new(Fake::that_keeps_pages()), vec![], "/")).unwrap();
        let t = hub.template("default").map_err(|e| e.1).unwrap();
        let cell = |name: &str, key: &str| hub.create(Some(name), &t, &[], Limits::default(), None, false, key).map_err(|e| e.1).unwrap().0;
        let wal = snowglob_storage::wal::Wal::open(&dir, 0, 64 << 20).unwrap();
        // The disk: 10 ms for each MiB that became durable, about 100 MB/s.
        let (w2, seen) = (wal.clone(), Arc::new(AtomicU64::new(0)));
        wal.set_hook(move || {
            let now = w2.durable();
            let before = seen.swap(now, SeqCst);
            std::thread::sleep(Duration::from_micros(now.saturating_sub(before) * 10_000 / (1 << 20)));
        });
        let files = Arc::new(Files {
            dir: dir.clone(),
            wal: wal.clone(),
            segment_bytes: 64 << 20,
            ckpt: Mutex::new(mpsc::channel().0),
            frozen: Mutex::default(),
            gone: Mutex::default(),
            order: RwLock::default(),
            lost: Mutex::default(),
            lost_max: 1,
        });
        let over = Arc::new(AtomicBool::new(false));
        let floods: Vec<_> = (0..sessions)
            .map(|i| {
                let (c, files, over) = (cell(&format!("flood{i}"), "k"), files.clone(), over.clone());
                std::thread::spawn(move || {
                    let mut n = 0u64;
                    while !over.load(SeqCst) {
                        files.append(&c, &vec![3u8; 1 << 20]);
                        n += 1;
                    }
                    n
                })
            })
            .collect();
        std::thread::sleep(Duration::from_millis(300));
        let other = cell("other", "j");
        let mut slowest = Duration::ZERO;
        for _ in 0..30 {
            let t = Instant::now();
            let lsn = files.append(&other, b"small");
            assert!(files.commit(lsn));
            slowest = slowest.max(t.elapsed());
            std::thread::sleep(Duration::from_millis(20));
        }
        over.store(true, SeqCst);
        let flooded: u64 = floods.into_iter().map(|f| f.join().unwrap()).sum();
        wal.stop();
        std::fs::remove_dir_all(&dir).unwrap();
        (slowest, flooded)
    }
    /// One key's share of the log's buffer is one, however many sessions it has: ten sessions of one key that write faster than the
    /// disk hold up another key's acknowledgements no more than one would. Review 3's finding on the share per session (29 December 2026).
    /// One session is measured before and after the ten, on the same disk: the bound is the disk's, not a number of milliseconds, which
    /// a runner's disk shared with other tests didn't keep (1.24 s, 29 December 2026). Each is the lower of two runs, as noise on a shared
    /// disk only adds: with the higher one of one session the bound grew on a runner until the control's ten shares were within it
    /// (30 December 2026).
    #[test]
    fn many_sessions_of_one_key_hold_up_another_key_no_more_than_one() {
        use std::time::Duration;
        let (before, _) = another_key_waits(1);
        let (ten_a, flooded) = another_key_waits(10);
        let (ten_b, _) = another_key_waits(10);
        let (after, _) = another_key_waits(1);
        let (one, ten) = (before.min(after), ten_a.min(ten_b));
        println!("the other key's slowest acknowledgement: {ten:?} while ten sessions of one key flooded {flooded} MiB, {one:?} with one");
        assert!(flooded > 100, "the control: it flooded, {flooded} MiB");
        // Twice what one session costs, and 100 ms for the scheduler. A share for each session would cost ten.
        assert!(ten < one * 2 + Duration::from_millis(100), "another key waited {ten:?} for an acknowledgement, {one:?} with one session");
    }
    /// The control of the test above: with a share for each session (PK_SHAREOFSESSION=1), the sessions of one key together hold up
    /// another key, and it notices.
    #[test]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn a_share_for_each_session_is_noticed() {
        let run = |fault: bool| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if fault {
                c.env("PK_SHAREOFSESSION", "1");
            }
            let test = "keep::tests::many_sessions_of_one_key_hold_up_another_key_no_more_than_one";
            let out = c.args(["--exact", "--nocapture", test]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            let said = text.lines().find(|l| l.contains("slowest acknowledgement")).unwrap_or("no measurement").to_string();
            ((out.status.success() && text.contains("1 passed"), text.contains("another key waited")), said)
        };
        let (without, with) = (run(false), run(true));
        assert_eq!(without.0, (true, false), "without the fault: {}", without.1);
        assert_eq!(with.0, (false, true), "with it: {}", with.1);
    }
    /// A checkpoint is frozen and written later. A page that was replaced meanwhile has a new number in its file, while a state in the log
    /// may still name the old one. So the file counts only once the log is there up to the newest state: otherwise a crash leaves the
    /// state in between as the last one, one of its pages is nowhere, and the session is lost with all that was ever acknowledged.
    #[test]
    fn a_checkpoint_counts_only_with_the_log_that_goes_with_it() {
        use crate::vm::{fake::Fake, Slot};
        let dir = std::env::temp_dir().join(format!("snowglob-late-checkpoint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let none = crate::auth::Limits { rps: 1e9, burst: 1e9, in_flight: 9, max_keys: 0 };
        let auth = crate::auth::Auth::open(None, "local", none).unwrap();
        let hub = Hub::open(Default::default(), auth, Box::new(Slot::plain), Box::new(Fake::that_keeps_pages())).unwrap();
        hub.add_template(Template::from_vm("default", Box::new(Fake::that_keeps_pages()), vec![], "/")).unwrap();
        let t = hub.template("default").map_err(|e| e.1).unwrap();
        let cell = hub.create(Some("a"), &t, &[], Limits::default(), None, false, "").map_err(|e| e.1).unwrap().0;
        let wal = Arc::new(fake::Log::default());
        let files = Files {
            dir: dir.clone(),
            wal: wal.clone(),
            segment_bytes: 1 << 20,
            ckpt: Mutex::new(mpsc::channel().0),
            frozen: Mutex::default(),
            gone: Mutex::default(),
            order: RwLock::default(),
            lost: Mutex::default(),
            lost_max: 1,
        };
        let state = |first: u8, second: u8| {
            let mut core = lock(&cell.core);
            core.s.vm.place("/f", &[[first; 4096], [second; 4096]].concat()).unwrap();
            files.mark(&cell, &core, 0)
        };
        state(1, 1);
        let (frozen, at) = files.freeze(&cell, &mut lock(&cell.core));
        // This one is acknowledged, the next one isn't.
        let told = state(1, 2);
        assert!(files.commit(told));
        state(3, 2);
        files.write_checkpoint(&cell, &frozen, at, false).unwrap();
        // The host goes down, and the server starts again.
        let (_, _, mut pages) = ImageFile::load(&session_file(&dir, cell.sid, 1)).unwrap();
        let recs: Vec<_> = wal.records().iter().filter(|r| r.0 > at && r.0 <= wal.durable()).cloned().collect();
        newest(&cell, &recs, &mut pages).expect("the session is lost");
        let is = lock(&cell.core).s.vm.read_file("/f", 1 << 20).unwrap();
        assert!([1, 3].contains(&is[0]) && is[4096] == 2, "{} {}", is[0], is[4096]);
        std::fs::remove_dir_all(dir).unwrap();
    }
    /// Pages that are gone keep their numbers while only changes are logged, and the frames with them: memory that the machine doesn't
    /// have any more, counted on its share (rule 5). A whole image follows once twice as many pages keep a number as the last whole one
    /// had, and 1024 more, so no more are held. Here every commit gives every page a new frame, the worst case.
    #[test]
    fn numbers_of_gone_pages_stay_bounded() {
        use crate::vm::{fake::Fake, Slot};
        let none = crate::auth::Limits { rps: 1e9, burst: 1e9, in_flight: 9, max_keys: 0 };
        let auth = crate::auth::Auth::open(None, "local", none).unwrap();
        let hub = Hub::open(Default::default(), auth, Box::new(Slot::plain), Box::new(Fake::default())).unwrap();
        hub.add_template(Template::from_vm("default", Box::new(Fake::default()), vec![], "/")).unwrap();
        let t = hub.template("default").map_err(|e| e.1).unwrap();
        let cell = hub.create(Some("a"), &t, &[], Limits::default(), None, false, "").map_err(|e| e.1).unwrap().0;
        let wal = Arc::new(fake::Log::default());
        let files = Files {
            dir: PathBuf::new(),
            wal: wal.clone(),
            segment_bytes: 1 << 20,
            ckpt: Mutex::new(mpsc::channel().0),
            frozen: Mutex::default(),
            gone: Mutex::default(),
            order: RwLock::default(),
            lost: Mutex::default(),
            lost_max: 1,
        };
        let pages = 300;
        let mut most = 0;
        for i in 0..60u8 {
            let mut core = lock(&cell.core);
            core.s.vm.place("/f", &vec![i; pages * 4096]).unwrap();
            assert!(files.commit(files.mark(&cell, &core, 0)));
            most = most.max(lock(&cell.ck).pager.known());
        }
        let changes = wal.records().iter().filter(|r| r.1[0] == rec::DELTA).count();
        assert!(changes > 10, "the control: changes were logged, {changes}");
        let bound = 2 * pages + 1024 + pages;
        assert!(most <= bound, "{most} pages kept a number, with {pages} in the machine; at most {bound}");
    }
    /// The control of the test above: without the bound (PK_DELTANOBOUND=1) it notices.
    #[test]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn without_the_bound_numbers_of_gone_pages_are_noticed() {
        let run = |fault: bool| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if fault {
                c.env("PK_DELTANOBOUND", "1");
            }
            let out = c.args(["--exact", "keep::tests::numbers_of_gone_pages_stay_bounded"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            (out.status.success() && text.contains("1 passed"), text.contains("pages kept a number"))
        };
        assert_eq!(run(false), (true, false), "without the fault");
        assert_eq!(run(true), (false, true), "with it");
    }
    /// A checkpoint that fails (a full disk) makes the pager forget its numbers. If the next one stores an older frozen state, its file
    /// has new numbers, while the newest state in the log, which was acknowledged, names the old ones: those pages are in no file and in
    /// no record behind it, and the session can't be opened. Found by tests/disk/each.rs (NoSpace 549 3 and 149 3, kept pages, 28 December 2026).
    /// An image that could not be logged (its encoder panicked) leaves the pager the same way, and is asked here too.
    #[test]
    fn a_failed_checkpoint_does_not_lose_the_newest_state() {
        use crate::vm::{fake::Fake, Slot};
        for fails in ["nothing", "the checkpoint", "an image"] {
            let dir = std::env::temp_dir().join(format!("snowglob-failed-checkpoint-{}-{}", std::process::id(), fails.len()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let none = crate::auth::Limits { rps: 1e9, burst: 1e9, in_flight: 9, max_keys: 0 };
            let auth = crate::auth::Auth::open(None, "local", none).unwrap();
            let hub = Hub::open(Default::default(), auth, Box::new(Slot::plain), Box::new(Fake::that_keeps_pages())).unwrap();
            hub.add_template(Template::from_vm("default", Box::new(Fake::that_keeps_pages()), vec![], "/")).unwrap();
            let t = hub.template("default").map_err(|e| e.1).unwrap();
            let cell = hub.create(Some("a"), &t, &[], Limits::default(), None, false, "").map_err(|e| e.1).unwrap().0;
            let wal = Arc::new(fake::Log::default());
            let files = Files {
                dir: dir.clone(),
                wal: wal.clone(),
                segment_bytes: 1 << 20,
                ckpt: Mutex::new(mpsc::channel().0),
                frozen: Mutex::default(),
                gone: Mutex::default(),
                order: RwLock::default(),
                lost: Mutex::default(),
                lost_max: 1,
            };
            let state = |first: u8, second: u8| {
                let mut core = lock(&cell.core);
                core.s.vm.place("/f", &[[first; 4096], [second; 4096]].concat()).unwrap();
                files.mark(&cell, &core, 0)
            };
            state(1, 1);
            let (frozen, at) = files.freeze(&cell, &mut lock(&cell.core));
            // Acknowledged: its first page is the one of the frozen state, the second one is new.
            let told = state(1, 2);
            assert!(files.commit(told));
            if fails == "the checkpoint" {
                // The planted fault: the disk refuses the file of the checkpoint once.
                let tmp = dir.join(files::unfinished(cell.sid));
                std::fs::create_dir(&tmp).unwrap();
                assert!(files.write_checkpoint(&cell, &frozen, at, false).is_err(), "the control: the checkpoint failed");
                std::fs::remove_dir(&tmp).unwrap();
            }
            if fails == "an image" {
                // The planted fault: the encoder of the machine panics, the state after `told` is never logged nor acknowledged.
                let bad = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut core = lock(&cell.core);
                    core.s.vm.place("/work/poison-encode", b"x").unwrap();
                    files.mark(&cell, &core, 0)
                }));
                assert!(bad.is_err(), "the control: the image was not logged");
                assert_eq!(cell.last_lsn.load(Relaxed), told, "nobody got a position for it");
            }
            // Whether the frozen state is stored or refused, what was acknowledged must be there after a crash.
            let stored = files.write_checkpoint(&cell, &frozen, at, false).is_ok() && session_file(&dir, cell.sid, 1).exists();
            let (from, mut pages) = if stored {
                let (_, _, pages) = ImageFile::load(&session_file(&dir, cell.sid, 1)).unwrap();
                (at, pages)
            } else {
                (0, Pages::default())
            };
            let recs: Vec<_> = wal.records().iter().filter(|r| r.0 > from && r.0 <= wal.durable()).cloned().collect();
            newest(&cell, &recs, &mut pages).unwrap_or_else(|e| panic!("{fails} failed before; stored: {stored}: {e}"));
            let is = lock(&cell.core).s.vm.read_file("/f", 1 << 20).unwrap();
            assert_eq!((is[0], is[4096]), (1, 2), "{fails} failed before");
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
