//! A3 of docs/lab/storage-contract.md: whoever tells anybody outside of a change has waited for it first. A process that hands changes
//! to `Staged` and says "told N" only after `commit` returned true is killed at a random moment, again and again. Each start must find
//! every machine at a state that it was told of or later.
//!
//! Both engines, through `contract::Order`: the threads of `--store tree` and the log of `--store files`.
//!
//! The control is the same process telling before it waits (SNOWGLOB_STAGED_EARLY=1): then the test must find a change that was told and is
//! missing.
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;
use std::time::{Duration, Instant};

use snowglob_flake::Frame;
use snowglob_storage::contract::Order;
use snowglob_storage::staged::{Machine, Payer, Slot, Staged, Todo};
use snowglob_storage::tree::{Account, Tree};
use snowglob_storage::wal::{scan, Wal};

const MACHINES: u64 = 3;
const NAME: &str = "staged";

struct Free;
/// Refuses one of three states.
struct Tight(AtomicU64);
impl Payer for Tight {
    fn fits(&self, _: u64, _: u64, _: u64) -> bool {
        !self.0.fetch_add(1, SeqCst).is_multiple_of(3)
    }
    fn set(&self, _: u64) {}
    fn account(&self) -> Option<&Arc<Account>> {
        None
    }
    fn refused(&self, _: &std::io::Error) {}
}
impl Payer for Free {
    fn fits(&self, _: u64, _: u64, _: u64) -> bool {
        true
    }
    fn set(&self, _: u64) {}
    fn account(&self) -> Option<&Arc<Account>> {
        None
    }
    fn refused(&self, _: &std::io::Error) {}
}

/// The number a machine is at, from its description.
fn at_of(meta: &[u8]) -> u64 {
    u64::from_le_bytes(meta[..8].try_into().unwrap())
}

/// Where each machine is in the log: its records are the machine and its number.
fn in_log(dir: &Path) -> std::io::Result<HashMap<u64, u64>> {
    let mut at = HashMap::new();
    scan(dir, |_, b| {
        let n = u64::from_le_bytes(b[1..9].try_into().unwrap());
        let m: &mut u64 = at.entry(b[0] as u64).or_default();
        *m = (*m).max(n);
    })?;
    Ok(at)
}
/// The same for the log: a record for each change.
fn child_log(dir: &Path, early: bool) {
    let wal = Wal::open(dir, scan(dir, |_, _| ()).unwrap(), 1 << 20).unwrap();
    let mut n = in_log(dir).unwrap();
    let mut r = std::process::id() as u64;
    loop {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let m = (r >> 33) % MACHINES;
        let k = n.entry(m).or_default();
        *k += 1;
        let lsn = wal.append(&[&[m as u8][..], &k.to_le_bytes()].concat());
        if !(r >> 20).is_multiple_of(3) {
            continue;
        }
        if early {
            tell(m, *k);
        }
        if Order::commit(&*wal, lsn) && !early {
            tell(m, *k);
        }
    }
}
/// The child: changes each machine on, from where the store is. One page per change, the page of the change before stays.
fn child(dir: &Path, early: bool) {
    let tree = Tree::open(dir, NAME).unwrap();
    let heads = tree.heads();
    let staged = Staged::new(tree, 100);
    staged.start().unwrap();
    let mut ms = vec![];
    for m in 0..MACHINES {
        let head = heads.get(&(m << 1)).cloned();
        let n = head.as_ref().map_or(0, |h| at_of(h.meta()));
        let slot = head.map_or_else(Slot::default, |h| Slot::stored(h, None));
        // A share that is full now and then: those states are refused for lack of room (E1).
        let payer: Arc<dyn Payer> =
            if std::env::var_os("SNOWGLOB_STAGED_TIGHT").is_some() { Arc::new(Tight(AtomicU64::new(m))) } else { Arc::new(Free) };
        ms.push((Machine::with(m << 1, payer, slot), n, AtomicU64::new(0)));
    }
    let mut r = std::process::id() as u64;
    loop {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let (m, n, last) = &mut ms[(r >> 33) as usize % MACHINES as usize];
        *n += 1;
        let page = Frame::from_slice(&n.to_le_bytes());
        let todo = Todo::state(n.to_le_bytes().to_vec(), HashMap::from([(*n % 4 + 1, page)]), vec![], 4096);
        let lsn = staged.hand_over(last, m, &mut m.m.lock().unwrap(), todo);
        // Asked for some of them only: the others become durable when the store sees fit.
        if !(r >> 20).is_multiple_of(3) {
            continue;
        }
        if early {
            tell(m.key >> 1, *n);
        }
        if Order::commit(&*staged, lsn) && !early {
            tell(m.key >> 1, *n);
        }
    }
}

/// Of a child: change `n` of machine `m` is stored. With the time of the model of the disk, if there is one: how much has been noted by now.
fn tell(m: u64, n: u64) {
    static NOTES: std::sync::OnceLock<Option<std::fs::File>> = std::sync::OnceLock::new();
    let mut b = [0; 8];
    if let Some(f) = NOTES.get_or_init(|| std::env::var_os("SNOWGLOB_NOTES").map(|p| std::fs::File::open(p).unwrap())) {
        std::os::unix::fs::FileExt::read_exact_at(f, &mut b, 0).unwrap();
    }
    println!("told {m} {n} {}", u64::from_le_bytes(b));
}

fn main_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("snowglob-staged-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.join("store")
}

/// Kills and starts again; the first wrong state that it finds.
fn rounds(name: &str, log: bool, early: bool, n: u32) -> Option<String> {
    let dir = main_dir(name);
    if log {
        std::fs::create_dir_all(&dir).unwrap();
    } else {
        Tree::create(&dir, NAME, 64 << 20).unwrap();
    }
    let mut told = [0u64; MACHINES as usize];
    let mut r = 7u64;
    for round in 0..n {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "a_change_that_was_told_survives_a_kill", "--nocapture"]).env("SNOWGLOB_STAGED_CHILD", &dir);
        if early {
            c.env("SNOWGLOB_STAGED_EARLY", "1");
        }
        if log {
            c.env("SNOWGLOB_STAGED_LOG", "1");
        }
        let mut p = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // Killed right after the k-th change it told of, not after so many ms: on a busy host 20 to 220 ms were sometimes too
        // early for any, or too late for the moment between telling and storing that the control has to meet (twice in six runs
        // on GitHub's ubuntu-latest, 29 December 2026). 60 s without a line is a child that hangs.
        let k = 1 + (r >> 33) % 100;
        let out = BufReader::new(p.stdout.take().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || out.lines().map_while(Result::ok).for_each(|l| _ = tx.send(l)));
        let mut lines = vec![];
        while let Ok(l) = rx.recv_timeout(Duration::from_secs(60)) {
            let told = l.starts_with("told ");
            lines.push(l);
            if told && lines.iter().filter(|l| l.starts_with("told ")).count() as u64 >= k {
                break;
            }
        }
        p.kill().unwrap();
        p.wait().unwrap();
        reader.join().unwrap();
        lines.extend(rx.try_iter());
        for l in lines {
            // The harness speaks too; a line cut short by the kill has no end.
            let w: Vec<u64> = l.strip_prefix("told ").map_or(vec![], |w| w.split(' ').filter_map(|x| x.parse().ok()).collect());
            if let [m, n, _] = w[..] {
                told[m as usize] = told[m as usize].max(n);
            }
        }
        let is: HashMap<u64, u64> = if log {
            in_log(&dir).unwrap()
        } else {
            Tree::open(&dir, NAME).unwrap().heads().into_iter().map(|(k, h)| (k >> 1, at_of(h.meta()))).collect()
        };
        for m in 0..MACHINES {
            let is = is.get(&m).copied().unwrap_or(0);
            if is < told[m as usize] {
                let _ = std::fs::remove_dir_all(dir.parent().unwrap());
                return Some(format!("round {round}: machine {m} is at {is}, told {}", told[m as usize]));
            }
        }
    }
    assert!(told.iter().sum::<u64>() > 0, "nothing was told: no control");
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    None
}

#[test]
fn a_change_that_was_told_survives_a_kill() {
    if let Some(dir) = std::env::var_os("SNOWGLOB_STAGED_CHILD") {
        let early = std::env::var_os("SNOWGLOB_STAGED_EARLY").is_some();
        return if std::env::var_os("SNOWGLOB_STAGED_LOG").is_some() {
            child_log(Path::new(&dir), early)
        } else {
            child(Path::new(&dir), early)
        };
    }
    assert_eq!(rounds("right", false, false, 40), None);
    assert_eq!(rounds("right-log", true, false, 40), None);
}

/// The control: told before it is durable, which A3 forbids. A kill must then cost something that was told.
#[test]
fn control_told_before_it_waits_is_lost_by_a_kill() {
    if std::env::var_os("SNOWGLOB_STAGED_CHILD").is_some() {
        return;
    }
    // Up to 400 rounds, and ended by the first loss: the kill has to come between telling and storing, which in the log a busy host met
    // in none of 40 rounds once (one of six runs on GitHub's ubuntu-latest, 29 December 2026). The test itself keeps its 40.
    assert!(rounds("early", false, true, 400).is_some(), "telling first lost nothing: the test can't see a loss");
    assert!(rounds("early-log", true, true, 400).is_some(), "telling first lost nothing in the log: the test can't see a loss");
}

/// A1 for both engines: the same child, recorded call by call by the crate's model of a disk, and the power cut at a random moment of what
/// it did, with all that no flush covered lost. Every change told before that moment is there. A kill can't show a flush that was left
/// out, since the page cache keeps what was written; this can (a review's fault P3, planted by hand: see the commit).
/// A "told" line has the time after the child's `commit` returned: so no false alarm. The power goes, and the child is killed, after so
/// much was done, not after so many ms: a busy host changes nothing about what is looked at.
#[cfg(feature = "model")]
fn cuts(name: &str, log: bool, n: u32, no_space: bool, early: bool) -> Option<String> {
    use snowglob_storage::model::{copy, random, Disk, Fault, Lost};
    let dir = main_dir(name);
    let top = dir.parent().unwrap().to_path_buf();
    let lib = Disk::library(&top.join("lib"));
    let (mut r, mut checked, mut refused) = (11u64, 0, 0);
    for round in 0..n {
        let (base, cut) = (top.join(format!("base{round}")), top.join(format!("cut{round}")));
        let _ = std::fs::remove_dir_all(&dir);
        if log {
            std::fs::create_dir_all(&dir).unwrap();
        } else {
            Tree::create(&dir, NAME, 64 << 20).unwrap();
        }
        copy(&dir, &base);
        let disk = Disk::new(&lib, &dir, &base);
        if no_space {
            // Writes fail for a while, from some moment on, as on a full disk. tree repeats them until they work (`insist`) and refuses
            // a state only for lack of room in a share or in the store, which SNOWGLOB_STAGED_TIGHT makes.
            // The log waits after each write that failed, so for it a few must do to get to what comes after them.
            disk.fault(Some(Fault::NoSpace), 1 + random(&mut r) % 200, 1 + random(&mut r) % if log { 8 } else { 40 });
        }
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "a_change_that_was_told_survives_a_kill", "--nocapture"]).env("SNOWGLOB_STAGED_CHILD", &dir);
        if log {
            c.env("SNOWGLOB_STAGED_LOG", "1");
        }
        if early {
            c.env("SNOWGLOB_STAGED_EARLY", "1");
        }
        disk.command(&mut c);
        if no_space && !log {
            c.env("SNOWGLOB_STAGED_TIGHT", "1");
        }
        let mut p = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let out = BufReader::new(p.stdout.take().unwrap());
        // Calls that could fail, as the window in which they do is counted in these too; or bytes noted.
        let (much, began) = (if no_space { 1 + random(&mut r) % 300 } else { 100_000 + random(&mut r) % 7_000_000 }, disk.now());
        // Told: machine, number, and the time of the notes.
        let told: Vec<(u64, u64, u64)> = std::thread::scope(|t| {
            let read = t.spawn(|| {
                let mut l = vec![];
                for line in out.lines().map_while(Result::ok) {
                    let w: Vec<u64> = line.strip_prefix("told ").map_or(vec![], |w| w.split(' ').filter_map(|x| x.parse().ok()).collect());
                    if let [m, n, t] = w[..] {
                        l.push((m, n, t));
                    }
                }
                l
            });
            let t0 = Instant::now();
            while (if no_space { disk.counted().0 } else { disk.now() - began }) < much && p.try_wait().unwrap().is_none() {
                assert!(
                    t0.elapsed() < Duration::from_secs(60),
                    "round {round}: after a minute only {:?} calls, {} noted",
                    disk.counted(),
                    disk.now()
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = p.kill();
            p.wait().unwrap();
            read.join().unwrap()
        });
        refused += disk.counted().1;
        if !disk.killed() {
            continue;
        }
        // At the beginning of a call, or after the last one.
        let mut times = disk.times();
        times.push(disk.now());
        let at = times[random(&mut r) as usize % times.len()];
        let Some(model) = disk.model_until(at) else { continue };
        model.after(Lost::All, &cut);
        // A cut before anything was written leaves an empty directory, not none (`after` makes only what has files).
        std::fs::create_dir_all(&cut).unwrap();
        let mut want = [0u64; MACHINES as usize];
        told.iter().filter(|t| t.2 <= at).for_each(|t| want[t.0 as usize] = want[t.0 as usize].max(t.1));
        checked += want.iter().filter(|w| **w > 0).count();
        let is: HashMap<u64, u64> = if log {
            match in_log(&cut).and_then(|is| gaps(&cut).map(|g| (is, g))) {
                Ok((_, Some(g))) => return Some(format!("round {round}, cut at {at}: {g}")),
                Ok((is, None)) => is,
                // Refused, and loudly; but what was told is not there.
                Err(e) => return Some(format!("round {round}, cut at {at}: the log is refused: {e}")),
            }
        } else {
            let tree = Tree::open(&cut, NAME).unwrap();
            let heads = tree.heads();
            if let Some(w) = heads.values().find_map(|h| whole(&tree, h)) {
                return Some(format!("round {round}, cut at {at}: {w}"));
            }
            heads.into_iter().map(|(k, h)| (k >> 1, at_of(h.meta()))).collect()
        };
        for m in 0..MACHINES {
            let is = is.get(&m).copied().unwrap_or(0);
            if is < want[m as usize] {
                return Some(format!("round {round}, cut at {at}: machine {m} is at {is}, told {}", want[m as usize]));
            }
        }
        let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&cut));
    }
    let _ = std::fs::remove_dir_all(&top);
    println!("{name}: {checked} machines with a told change at the cut, {refused} calls refused, in {n} rounds");
    // A search that compared nothing would prove nothing.
    assert!(checked >= n as usize, "only {checked} machines with a told change at the cut, in {n} rounds");
    assert!(!no_space || refused >= n as u64, "the disk refused only {refused} calls in {n} rounds");
    None
}

#[test]
#[cfg_attr(not(feature = "model"), ignore = "needs --features model (and gcc)")]
fn a_change_that_was_told_survives_a_loss_of_power() {
    #[cfg(feature = "model")]
    {
        assert_eq!(cuts("cut", false, 30, false, false), None);
        assert_eq!(cuts("cut-log", true, 30, false, false), None);
    }
}

/// The control: told before it is durable. A cut must then cost something that was told, with a disk that fails and one that doesn't.
#[test]
#[cfg_attr(not(feature = "model"), ignore = "needs --features model (and gcc)")]
fn control_told_before_it_waits_is_lost_by_a_loss_of_power() {
    #[cfg(feature = "model")]
    for (name, log, no_space) in [("e", false, false), ("e-log", true, false), ("e-full", false, true), ("e-full-log", true, true)] {
        let lost = cuts(name, log, 30, no_space, true);
        println!("{name}: {lost:?}");
        assert!(lost.is_some_and(|l| l.contains("told")), "{name}: telling first lost nothing: the test can't see a loss");
    }
}

/// A4 for both engines: while the disk is full for a while, changes are refused, and what is stored afterwards is a state that was
/// placed, with all the changes before it. For `tree` a state that couldn't be stored goes into the next one; the log has one order for
/// all, so a record that couldn't be written isn't refused alone, and none behind it is durable before it. And what was told is there.
/// For `tree` both happen at once: its child's payer refuses one state in three while the window of failing writes is open.
#[test]
#[cfg_attr(not(feature = "model"), ignore = "needs --features model (and gcc)")]
fn a_refused_change_leaves_no_later_one_without_it() {
    #[cfg(feature = "model")]
    {
        assert_eq!(cuts("full", false, 30, true, false), None);
        assert_eq!(cuts("full-log", true, 30, true, false), None);
    }
}

/// Of a state of `tree`'s child: change `n` wrote page `n % 4 + 1` with `n`, so the state at `n` has the last four of them.
#[cfg(feature = "model")]
fn whole(tree: &Tree, h: &snowglob_storage::tree::State) -> Option<String> {
    let n = at_of(h.meta());
    let mut want: Vec<(u64, u64)> = (n.saturating_sub(3).max(1)..=n).map(|k| (k % 4 + 1, k)).collect();
    want.sort();
    let mut is = vec![];
    if let Err(e) = tree.load(h, |_| true, |k, p| is.push((k, u64::from_le_bytes(p[..8].try_into().unwrap())))) {
        return Some(format!("a state at {n} can't be read: {e}"));
    }
    is.sort();
    (is != want).then(|| format!("the state at {n} has {is:?}, not {want:?}: it stands on a change that isn't stored"))
}

/// Of the log's child: each machine's records count 1, 2, 3 in the order of the log. A hole is a record that is gone while one behind
/// it stayed.
#[cfg(feature = "model")]
fn gaps(dir: &Path) -> std::io::Result<Option<String>> {
    let (mut at, mut hole) = (HashMap::new(), None);
    scan(dir, |_, b| {
        let n = u64::from_le_bytes(b[1..9].try_into().unwrap());
        let m: &mut u64 = at.entry(b[0]).or_default();
        if n != *m + 1 && hole.is_none() {
            hole = Some(format!("machine {} has record {n} after {}", b[0], *m));
        }
        *m = n;
    })?;
    Ok(hole)
}

/// Holds the writing thread inside `fits` once, until let go, and then says no: a machine beyond its share, while others place changes.
#[derive(Default)]
struct Gate {
    hold: AtomicBool,
    held: AtomicBool,
    go: AtomicBool,
}
impl Payer for Gate {
    fn fits(&self, _: u64, _: u64, _: u64) -> bool {
        if !self.hold.swap(false, SeqCst) {
            return true;
        }
        self.held.store(true, SeqCst);
        while !self.go.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }
    fn set(&self, _: u64) {}
    fn account(&self) -> Option<&Arc<Account>> {
        None
    }
    fn refused(&self, _: &std::io::Error) {}
}

/// A4: a state refused for lack of room (E1) leaves no later change naming it. What was placed on it while it was written goes into
/// the next change with its pages and the pages it freed. Without that a later state would stand on a state that isn't stored.
#[test]
fn a_refused_state_goes_into_the_next_change() {
    let dir = main_dir("refused");
    Tree::create(&dir, NAME, 64 << 20).unwrap();
    let staged = Staged::new(Tree::open(&dir, NAME).unwrap(), 100);
    staged.start().unwrap();
    let gate = Arc::new(Gate::default());
    let m = Machine::new(2, gate.clone());
    let last = AtomicU64::new(0);
    let page = |b: u8| Frame::from_slice(&[b; 64]);
    let put = |meta: &[u8], fresh: Vec<(u64, u8)>, gone: Vec<u64>| {
        let t = Todo::state(meta.to_vec(), fresh.into_iter().map(|(k, b)| (k, page(b))).collect(), gone, 4 << 12);
        staged.hand_over(&last, &m, &mut m.m.lock().unwrap(), t)
    };
    let a = put(b"a", vec![(1, 1), (2, 2)], vec![]);
    assert!(Order::commit(&*staged, a));
    gate.hold.store(true, SeqCst);
    let b = put(b"b", vec![(3, 3)], vec![1]);
    while !gate.held.load(SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
    // Placed on b while b is being written.
    let c = put(b"c", vec![(4, 4)], vec![]);
    gate.go.store(true, SeqCst);
    assert!(!Order::commit(&*staged, b), "a state without room is not durable");
    assert!(Order::commit(&*staged, c));
    let head = staged.tree().head(2).expect("the machine is stored");
    assert_eq!(head.meta(), b"c");
    let pages: Vec<u64> = head.pages().map(|p| p.0).collect();
    assert_eq!(pages, [2, 3, 4], "page 3 of the refused state is there, and page 1 that it freed is not");
    let mut seen = vec![];
    staged.tree().load(&head, |_| true, |k, p| seen.push((k, p[0]))).unwrap();
    seen.sort();
    assert_eq!(seen, [(2, 2), (3, 3), (4, 4)]);
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}
