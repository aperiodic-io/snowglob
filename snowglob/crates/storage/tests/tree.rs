//! `Tree` without loss of power, for which see `power.rs`.
use std::collections::BTreeMap;
use std::path::PathBuf;

use snowglob_storage::tree::*;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("snowglob-tree-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d.join("store")
}
fn page(c: u8) -> Page {
    [c; 4096]
}
fn put<'a>(machine: u64, parent: Option<&'a std::sync::Arc<State>>, changes: &'a [(u64, Option<&'a Page>)], meta: &'a [u8]) -> Op<'a> {
    Op::Put(Put { machine, parent, changes, meta, account: None })
}
fn all(t: &Tree, m: u64) -> BTreeMap<u64, u8> {
    let mut v = BTreeMap::new();
    t.load(
        &t.head(m).unwrap(),
        |_| true,
        |k, p| {
            v.insert(k, p[0]);
        },
    )
    .unwrap();
    v
}

#[test]
fn copies_share_pages_and_outlive_each_other() {
    let d = dir("copies");
    Tree::create(&d, "a", 64 << 20).unwrap();
    let t = Tree::open(&d, "a").unwrap();
    let (a, b, c) = (page(1), page(2), page(0));
    let s = t.apply(&[put(1, None, &[(5, Some(&a)), (6, Some(&b)), (7, Some(&c))], b"one")]).unwrap().remove(0);
    let used = t.usage().0;
    assert_eq!(used, 2 * 4096, "zeroes need no room");
    let more = [(6, None), (8, Some(&a))];
    let ops: Vec<Op> =
        (10..60).map(|m| if m == 10 { put(m, Some(&s), &more, b"changed") } else { put(m, Some(&s), &[], b"copy") }).collect();
    t.apply(&ops).unwrap();
    assert_eq!(t.usage().0, used + 4096);
    drop(s);
    t.apply(&[Op::Drop(1)]).unwrap();
    for round in 0..3 {
        let t = if round < 2 {
            Tree::open(&d, "a").unwrap()
        } else {
            t.compact().unwrap();
            Tree::open(&d, "a").unwrap()
        };
        assert!(t.head(1).is_none());
        assert_eq!(all(&t, 10), [(5, 1), (7, 0), (8, 1)].into());
        assert_eq!(all(&t, 59), [(5, 1), (6, 2), (7, 0)].into());
        assert_eq!((t.head(10).unwrap().meta(), t.head(11).unwrap().meta()), (&b"changed"[..], &b"copy"[..]));
        assert_eq!(t.usage().0, 3 * 4096);
    }
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
#[test]
fn a_full_store_changes_nothing_and_recovers() {
    let d = dir("full");
    Tree::create(&d, "a", 1 << 20).unwrap();
    let t = Tree::open(&d, "a").unwrap();
    let p = page(3);
    let many: Vec<_> = (0..200).map(|k| (k, Some(&p))).collect();
    t.apply(&[put(1, None, &many, b"")]).unwrap();
    for _ in 0..5 {
        let e = t.apply(&[Op::Drop(1), put(2, None, &many, b"")]).map(|_| ()).unwrap_err();
        assert!(no_room(&e));
        assert!(t.head(2).is_none() && all(&t, 1).len() == 200);
    }
    t.apply(&[Op::Drop(1)]).unwrap();
    // Many times the size of everything, with the log rewritten on the way.
    let meta = vec![7; 100_000];
    for i in 0..1000 {
        t.apply(&[put(2 + i % 3, None, &many[..60], &meta)]).unwrap();
    }
    drop(t);
    let t = Tree::open(&d, "a").unwrap();
    assert_eq!(t.heads().len(), 3);
    assert_eq!((all(&t, 4).len(), t.usage().0), (60, 180 * 4096));
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// Another format, or another caller's, is refused by name and stays as it is.
#[test]
fn another_format_is_refused_and_not_touched() {
    let d = dir("format");
    Tree::create(&d, "machines/1", 1 << 20).unwrap();
    let t = Tree::open(&d, "machines/1").unwrap();
    t.apply(&[put(1, None, &[], b"x")]).unwrap();
    drop(t);
    let files = || ["SUPER", "END", "data", "log-0", "log-1"].map(|f| std::fs::read(d.join(f)).unwrap());
    let before = files();
    let e = Tree::open(&d, "machines/2").err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
    assert!(e.to_string().contains("machines/1") && e.to_string().contains("machines/2"), "{e}");
    assert_eq!(Tree::create(&d, "machines/2", 1 << 20).unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
    assert!(before == files());
    assert_eq!(Tree::open(&d, "machines/1").unwrap().head(1).unwrap().meta(), b"x");
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}

/// Whoever wrote a page pays for it until nobody refers to it, and `holdings` tells what only one machine has.
#[test]
fn who_pays_for_a_page() {
    use std::sync::Arc;
    let d = dir("pays");
    Tree::create(&d, "a", 64 << 20).unwrap();
    let t = Tree::open(&d, "a").unwrap();
    let a = Arc::new(Account::new("a", 10 * 4096));
    fn put_for(
        t: &Tree,
        a: &Arc<Account>,
        machine: u64,
        parent: Option<&Arc<State>>,
        changes: &[(u64, Option<&Page>)],
    ) -> std::io::Result<Vec<Arc<State>>> {
        t.apply(&[Op::Put(Put { machine, parent, changes, meta: b"", account: Some(a) })])
    }
    let p = page(7);
    let list = |r: std::ops::Range<u64>| r.map(|k| (k, Some(&p))).collect::<Vec<_>>();
    let one = put_for(&t, &a, 1, None, &list(0..6)).unwrap().pop().unwrap();
    assert_eq!(a.used(), 6 * 4096);
    // A page of zeroes takes no room.
    let two = put_for(&t, &a, 2, Some(&one), &[(20, Some(&page(0)))]).unwrap().pop().unwrap();
    assert_eq!(a.used(), 6 * 4096);
    assert_eq!(t.holdings(), [(1, (6 * 4096, 0)), (2, (6 * 4096, 0))].into());
    // Too much is refused, changes nothing and takes nothing.
    let e = put_for(&t, &a, 2, Some(&two), &list(30..35)).err().unwrap();
    assert!(no_room(&e) && e.to_string().contains("a has used"), "{e}");
    assert_eq!((a.used(), t.usage().0), (6 * 4096, 6 * 4096));
    // Others go on.
    t.apply(&[put(3, None, &list(0..20), b"")]).unwrap();
    // The first is gone, its pages are not: they are still paid for.
    drop(one);
    t.apply(&[Op::Drop(1)]).unwrap();
    assert_eq!(a.used(), 6 * 4096);
    let gone: Vec<(u64, Option<&Page>)> = (0..5).map(|k| (k, None)).collect();
    let two = put_for(&t, &a, 2, Some(&two), &gone).map(|_| drop(two));
    assert!(two.is_ok());
    t.apply(&[put(3, None, &[], b"")]).unwrap();
    assert_eq!((a.used(), t.usage().0), (4096, 4096));
    drop(t);
    // After a start they are charged again, each once.
    let t = Tree::open(&d, "a").unwrap();
    let b = Arc::new(Account::new("a", 0));
    let s = t.head(2).unwrap();
    t.charge(&s, &b);
    t.charge(&s, &b);
    assert_eq!(b.used(), 4096);
    drop(s);
    t.apply(&[Op::Drop(2)]).unwrap();
    t.apply(&[put(3, None, &[], b"")]).unwrap();
    assert_eq!(b.used(), 0);
    let _ = std::fs::remove_dir_all(d.parent().unwrap());
}
/// The disk confirms the write that says which log counts, and loses it. What came later stands in the new log, and only there: a start
/// that believed the old one would forget it without a word. The log itself says which one it is, so a place that can't be read does no harm.
#[test]
fn a_lost_switch_to_the_other_log_is_noticed() {
    let d = dir("switch");
    Tree::create_with(&d, "x", 1 << 20, 1 << 20).unwrap();
    let sup = d.join("SUPER");
    let mut c = 1;
    for gen in 1..4u64 {
        let t = Tree::open(&d, "x").unwrap();
        t.apply(&[put(1, None, &[(0, Some(&page(c)))], b"")]).unwrap();
        let before = std::fs::read(&sup).unwrap();
        t.compact().unwrap();
        // Nothing followed: both logs say the same.
        let after = std::fs::read(&sup).unwrap();
        assert_ne!(before, after);
        drop(t);
        std::fs::write(&sup, &before).unwrap();
        assert_eq!(all(&Tree::open(&d, "x").unwrap(), 1), [(0, c)].into(), "log {gen}");
        // What is acknowledged now is in the new log only.
        std::fs::write(&sup, &after).unwrap();
        let t = Tree::open(&d, "x").unwrap();
        c += 1;
        t.apply(&[put(1, None, &[(0, Some(&page(c)))], b"")]).unwrap();
        drop(t);
        std::fs::write(&sup, &before).unwrap();
        assert_eq!(all(&Tree::open(&d, "x").unwrap(), 1), [(0, c)].into(), "log {gen}: acknowledged, and forgotten");
        // The start has put it right: it need not be found out again.
        let after = std::fs::read(&sup).unwrap();
        let log = d.join(format!("log-{}", gen % 2));
        let good = std::fs::read(&log).unwrap();
        std::fs::write(&log, vec![0; good.len()]).unwrap();
        assert!(Tree::open(&d, "x").is_err_and(|e| e.to_string().contains(&format!("log-{} is not the log", gen % 2))), "log {gen}");
        std::fs::write(&log, good).unwrap();
        // One of the two places can't be read, either of them.
        for place in 0..2 {
            let mut torn = after.clone();
            torn[place * 4096 + 9] ^= 1;
            std::fs::write(&sup, &torn).unwrap();
            assert_eq!(all(&Tree::open(&d, "x").unwrap(), 1), [(0, c)].into(), "log {gen}, place {place}");
        }
        c += 1;
    }
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// The log was written anew and nothing followed. Then the next rewrite, over the older log, is cut off, and the newest place in SUPER is lost. What
/// is left there names the older log, which lacks its end now: the newer one has to prove by itself that it counts.
#[test]
fn a_rewrite_that_is_cut_off_takes_nothing_with_it() {
    for (name, again) in [("cut-same", false), ("cut-start", true)] {
        let d = dir(name);
        Tree::create_with(&d, "x", 1 << 20, 1 << 20).unwrap();
        let mut t = Tree::open(&d, "x").unwrap();
        t.apply(&[put(1, None, &[(0, Some(&page(1)))], b"")]).unwrap();
        t.rest();
        let old = ["SUPER", "END"].map(|f| (f, std::fs::read(d.join(f)).unwrap()));
        // The newest place there: what it says lags behind the next answer.
        let at = |b: &[u8], n: usize| u64::from_le_bytes(b[n..n + 8].try_into().unwrap());
        let sup = &old[0].1;
        let new = if at(sup, 0) > at(sup, 4096) { 0 } else { 4096 };
        let noted = at(sup, new + 24) as usize;
        t.apply(&[put(1, None, &[(0, Some(&page(2)))], b"")]).unwrap();
        t.compact().unwrap();
        if again {
            // A start in between doesn't make it worse.
            drop(t);
            t = Tree::open(&d, "x").unwrap();
        }
        drop(t);
        let mut log = std::fs::read(d.join("log-0")).unwrap();
        assert!(log[noted..].iter().any(|b| *b != 0), "nothing would be lost");
        log[noted..].fill(0);
        std::fs::write(d.join("log-0"), log).unwrap();
        old.iter().for_each(|(f, b)| std::fs::write(d.join(f), b).unwrap());
        // The other place, which the lost one was written after, says less still.
        let mut b = sup.clone();
        b[4096 - new..][..4096].fill(0);
        std::fs::write(d.join("SUPER"), b).unwrap();
        assert_eq!(all(&Tree::open(&d, "x").unwrap(), 1), [(0, 2)].into(), "{name}: acknowledged, and forgotten");
        std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
    }
}
/// A rewrite was cut off before SUPER named the new log, and a start could not read that log. So work went on in the old one. Later the new one is
/// there again, whole, with a higher number: it was never named, and lacks what was acknowledged since.
#[test]
fn a_rewrite_that_was_never_named_does_not_count_later() {
    let d = dir("unnamed");
    Tree::create_with(&d, "x", 1 << 20, 1 << 20).unwrap();
    let t = Tree::open(&d, "x").unwrap();
    t.apply(&[put(1, None, &[(0, Some(&page(1)))], b"")]).unwrap();
    t.rest();
    let old = ["SUPER", "END"].map(|f| (f, std::fs::read(d.join(f)).unwrap()));
    t.compact().unwrap();
    drop(t);
    let mut new = std::fs::read(d.join("log-1")).unwrap();
    let used: Vec<usize> = (0..new.len() / 4096).filter(|i| new[i * 4096..][..4096].iter().any(|b| *b != 0)).collect();
    assert_eq!(used, [0, 1, 2], "the rewrite, its rest, and what says that SUPER has named it");
    new[2 * 4096..3 * 4096].fill(0);
    old.iter().for_each(|(f, b)| std::fs::write(d.join(f), b).unwrap());
    std::fs::write(d.join("log-1"), vec![0; new.len()]).unwrap();
    let t = Tree::open(&d, "x").unwrap();
    t.apply(&[put(1, None, &[(0, Some(&page(2)))], b"")]).unwrap();
    drop(t);
    std::fs::write(d.join("log-1"), new).unwrap();
    assert_eq!(all(&Tree::open(&d, "x").unwrap(), 1), [(0, 2)].into(), "acknowledged, and forgotten");
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// One file is as it was at any earlier moment, or has its size and only zeros, or is missing. The store was at rest, so SUPER says how far
/// everything went: each start is right, or refused with the directory as it was, or whoever loads a machine is told. `--accept-loss` goes on
/// with what there is, and then the store works.
#[test]
fn an_older_file_is_noticed() {
    let d = dir("older");
    Tree::create_with(&d, "x", 1 << 20, 128 << 10).unwrap();
    const FILES: [&str; 5] = ["SUPER", "END", "data", "log-0", "log-1"];
    let files = || FILES.map(|f| std::fs::read(d.join(f)).unwrap());
    let put_back = |l: &[Vec<u8>; 5]| {
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d).unwrap();
        FILES.iter().zip(l).for_each(|(f, b)| std::fs::write(d.join(f), b).unwrap());
    };
    // One moment each: before and after every change, with a new log now and then, and at once two of them.
    let (mut moments, mut now) = (vec![files()], [0u8; 4]);
    for n in 1..=24u8 {
        let t = Tree::open(&d, "x").unwrap();
        let m = n as usize % 3 + 1;
        t.apply(&[put(m as u64, t.head(m as u64).as_ref(), &[(n as u64 % 5, Some(&page(n)))], &[n])]).unwrap();
        now[m] = n;
        if n % 5 == 0 {
            t.compact().unwrap();
        }
        if n % 10 == 0 {
            t.compact().unwrap();
        }
        drop(t);
        moments.push(files());
    }
    let last = moments.pop().unwrap();
    let (mut right, mut refused, mut told) = (0, 0, 0);
    for (i, f) in FILES.iter().enumerate() {
        let olds = moments.iter().map(|m| Some(m[i].clone())).chain([Some(vec![0; last[i].len()]), None]);
        for (k, old) in olds.enumerate().filter(|o| o.1.as_ref() != Some(&last[i])) {
            put_back(&last);
            match &old {
                Some(b) => std::fs::write(d.join(f), b).unwrap(),
                None => std::fs::remove_file(d.join(f)).unwrap(),
            }
            let there = || FILES.map(|f| std::fs::read(d.join(f)).ok());
            let before = there();
            assert!(Tree::exists(&d) && Tree::create(&d, "x", 1 << 20).is_err(), "{f} {k}: a new store in its place");
            match Tree::open(&d, "x") {
                Err(e) => {
                    refused += 1;
                    assert!(e.to_string().contains("damaged"), "{f} {k}: {e}");
                    assert!(
                        before == there() && std::fs::read_dir(d.parent().unwrap()).unwrap().count() == 1,
                        "{f} {k}: it changed something"
                    );
                    // Without SUPER nobody knows what this is.
                    if *f == "SUPER" || old.is_none() {
                        continue;
                    }
                    let t = Tree::open_with(&d, "x", true).unwrap();
                    t.apply(&[put(7, None, &[(1, Some(&page(77)))], b"new")]).unwrap();
                    drop(t);
                    for _ in 0..2 {
                        assert_eq!(all(&Tree::open(&d, "x").unwrap(), 7), [(1, 77)].into(), "{f} {k}: it doesn't go on");
                    }
                }
                Ok(t) => {
                    let mut quiet = true;
                    for m in 1..=3 {
                        let s = t.head(m).unwrap_or_else(|| panic!("{f} {k}: machine {m} is gone without a word"));
                        assert_eq!(s.meta(), [now[m as usize]], "{f} {k}: machine {m} went back without a word");
                        quiet &= t.load(&s, |_| true, |_, _| ()).is_ok();
                    }
                    *if quiet { &mut right } else { &mut told } += 1;
                }
            }
        }
    }
    println!("{right} right, {refused} refused, {told} told when loaded");
    assert!(right > 20 && refused > 20 && told > 10);
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// The process was killed right after it had answered: SUPER doesn't speak of the last commit yet, `END` does. If the log lacks it, that is said.
/// The control: with an `END` that is as old as SUPER nobody can know, and the start takes it for a write that nobody was told of.
#[test]
fn a_commit_counts_from_the_moment_it_was_answered() {
    let d = dir("answered");
    Tree::create_with(&d, "x", 1 << 20, 128 << 10).unwrap();
    let read = |f: &str| std::fs::read(d.join(f)).unwrap();
    let t = Tree::open(&d, "x").unwrap();
    t.apply(&[put(1, None, &[(1, Some(&page(1)))], b"one")]).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let (sup, end, log) = (read("SUPER"), read("END"), read("log-0"));
    t.apply(&[put(1, t.head(1).as_ref(), &[(1, Some(&page(2)))], b"two")]).unwrap();
    let now = read("END");
    drop(t);
    let whole = read("log-0");
    for (end, log, noticed) in [(&now, &whole, false), (&now, &log, true), (&end, &log, false)] {
        std::fs::write(d.join("SUPER"), &sup).unwrap();
        std::fs::write(d.join("END"), end).unwrap();
        std::fs::write(d.join("log-0"), log).unwrap();
        match Tree::open(&d, "x") {
            Err(e) => assert!(noticed && e.to_string().contains("ends at byte"), "{e}"),
            Ok(t) => assert!(!noticed && t.head(1).unwrap().meta() == if *log == whole { b"two" } else { b"one" }),
        }
    }
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// Those who commit at the same time share the waits for the disk, and each finds its own.
#[test]
fn commits_at_the_same_time_share_flushes() {
    const N: u64 = 16;
    const EACH: u64 = 50;
    let d = dir("group");
    Tree::create(&d, "x", 1 << 20).unwrap();
    let t = Tree::open(&d, "x").unwrap();
    let before = t.flushes.load(std::sync::atomic::Ordering::Relaxed);
    std::thread::scope(|sc| {
        for m in 1..=N {
            let t = &t;
            sc.spawn(move || {
                for i in 1..=EACH {
                    let parent = t.head(m);
                    t.apply(&[put(m, parent.as_ref(), &[(i % 3, Some(&page((m * 7 + i) as u8)))], &i.to_le_bytes())]).unwrap();
                }
            });
        }
    });
    let n = t.flushes.load(std::sync::atomic::Ordering::Relaxed) - before;
    drop(t);
    let t = Tree::open(&d, "x").unwrap();
    for m in 1..=N {
        assert_eq!(t.head(m).unwrap().meta(), EACH.to_le_bytes());
        assert_eq!(all(&t, m), (EACH - 2..=EACH).map(|i| (i % 3, (m * 7 + i) as u8)).collect());
    }
    assert!(n < N * EACH / 2, "{n} flushes for {} commits", N * EACH);
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// Damage anywhere. A start refuses the store, or a machine is what it was, or its loading says that it is damaged. What is loaded is never
/// mixed from two states. The store was at rest, so SUPER says how far the log went, and not even its end may be missing without a word.
#[test]
fn damage_is_never_silent() {
    let d = dir("damage");
    Tree::create_with(&d, "x", 1 << 20, 128 << 10).unwrap();
    let t = Tree::open(&d, "x").unwrap();
    let mut x = 88172645463325252u64;
    let mut below = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % n as u64) as usize
    };
    // Of each machine every state that it had: its number, which is its metadata, and its pages.
    let mut was: BTreeMap<u64, Vec<BTreeMap<u64, u8>>> = BTreeMap::new();
    for n in 0..300u64 {
        let last = below(6) as u64 + 1;
        let of = was.entry(last).or_default();
        let mut pages = of.last().cloned().unwrap_or_default();
        let new: Vec<(u64, Page)> = (0..below(4) + 1).map(|_| (below(12) as u64, page((n % 250) as u8 + 1))).collect();
        pages.extend(new.iter().map(|(k, p)| (*k, p[0])));
        let parent = t.head(last);
        let list: Vec<_> = new.iter().map(|(k, p)| (*k, Some(p))).collect::<BTreeMap<_, _>>().into_iter().collect();
        t.apply(&[put(last, parent.as_ref(), &list, &(of.len() as u32).to_le_bytes())]).unwrap();
        of.push(pages);
    }
    drop(t);
    let files = ["SUPER", "END", "data", "log-0", "log-1"].map(|f| (d.join(f), std::fs::read(d.join(f)).unwrap()));
    let (mut harmless, mut refused, mut told) = (0, 0, 0);
    let rounds = std::env::var("DAMAGE_ROUNDS").map_or(400, |n| n.parse().unwrap());
    for i in 0..rounds {
        for (p, b) in &files {
            std::fs::write(p, b).unwrap();
        }
        let (p, good) = &files[below(5)];
        let mut b = good.clone();
        // Where something is written, most of the time.
        let end = if below(8) == 0 { b.len() } else { b.iter().rposition(|c| *c != 0).unwrap_or(0) + 1 };
        let (at, kind) = (below(end), below(5));
        match kind {
            0 | 1 => b[at] ^= 1 << below(8),
            2 => b[at / 512 * 512..end.min(at / 512 * 512 + 512)].fill(0),
            3 => b[at..end.min(at + 9000)].iter_mut().for_each(|b| *b = below(256) as u8),
            _ => b.truncate(at),
        }
        std::fs::write(p, &b).unwrap();
        let what = format!("round {i}: {}, kind {kind} at {at}", p.file_name().unwrap().display());
        let t = match Tree::open(&d, "x") {
            Ok(t) => t,
            Err(e) => {
                assert!(!e.to_string().is_empty());
                assert!(std::fs::read(p).unwrap() == b, "{what}: refused, and changed");
                refused += 1;
                continue;
            }
        };
        let mut quiet = true;
        for (&m, of) in &was {
            let s = t.head(m).unwrap_or_else(|| panic!("{what}: machine {m} is gone"));
            let n = u32::from_le_bytes(s.meta().try_into().unwrap()) as usize;
            let mut got = BTreeMap::new();
            let loaded = t.load(
                &s,
                |_| true,
                |k, p| {
                    assert!(p.iter().all(|c| *c == p[0]), "{what}: half a page");
                    got.insert(k, p[0]);
                },
            );
            match loaded {
                Err(_) => quiet = false,
                Ok(()) => assert!(got == of[n], "{what}: machine {m}, state {n}: wrong contents"),
            }
            assert_eq!(n + 1, of.len(), "{what}: machine {m} is at an earlier state without a word");
        }
        *if quiet { &mut harmless } else { &mut told } += 1;
    }
    println!("{harmless} harmless, {refused} refused, {told} told when loaded");
    assert!(harmless > 10 && refused > 10 && told > 10);
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// All contents are gone, and the files have their size. SUPER says that they had been there, so every machine stays where it was, and says that
/// it is damaged.
#[test]
fn contents_that_are_gone_take_back_nothing() {
    let d = dir("gone");
    Tree::create(&d, "x", 1 << 20).unwrap();
    let t = Tree::open(&d, "x").unwrap();
    for n in 1..=9u32 {
        for m in 1..=3 {
            let s = t.head(m);
            t.apply(&[put(m, s.as_ref(), &[(n as u64, Some(&page(n as u8)))], &n.to_le_bytes())]).unwrap();
        }
    }
    drop(t);
    let data = d.join("data");
    std::fs::write(&data, vec![0; std::fs::metadata(&data).unwrap().len() as usize]).unwrap();
    // The second start finds what the first one left.
    for _ in 0..2 {
        let t = Tree::open(&d, "x").unwrap();
        for (m, n) in [(1, 9u32), (2, 9), (3, 9)] {
            let s = t.head(m).unwrap();
            assert_eq!(s.meta(), n.to_le_bytes(), "machine {m}");
            assert!(t.load(&s, |_| true, |_, _| ()).is_err(), "machine {m}: nobody is told");
        }
    }
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}

/// State numbers must not come again: `END` isn't flushed, so after a loss of power it may be the one from before the last start, and what it
/// says about contents "below this number" must not be taken for states that got the same numbers since.
#[test]
fn a_note_from_before_the_last_start_says_nothing_of_later_states() {
    let d = dir("again");
    Tree::create(&d, "a", 1 << 20).unwrap();
    let p: Vec<Page> = (0..4).map(page).collect();
    let t = Tree::open(&d, "a").unwrap();
    t.apply(&[put(1, None, &[(0, Some(&p[1]))], b"one")]).unwrap();
    for _ in 0..5 {
        t.apply(&[put(2, None, &[(0, Some(&p[1]))], b"")]).unwrap();
    }
    t.apply(&[Op::Drop(2)]).unwrap();
    t.compact().unwrap();
    drop(t);
    let end = std::fs::read(d.join("END")).unwrap();

    let t = Tree::open(&d, "a").unwrap();
    t.apply(&[put(1, None, &[(0, Some(&p[2]))], b"two")]).unwrap();
    t.rest();
    let before: Vec<_> = ["data", "SUPER", "END"].map(|f| (f, std::fs::read(d.join(f)).unwrap())).into();
    // The record of this one arrives, its contents don't; nobody was told.
    t.apply(&[put(1, None, &[(0, Some(&p[3]))], b"three")]).unwrap();
    drop(t);
    for old in [false, true] {
        for (f, b) in &before {
            std::fs::write(d.join(f), if *f == "END" && old { &end } else { b }).unwrap();
        }
        let c = d.with_extension(format!("cut-{old}"));
        std::fs::create_dir(&c).unwrap();
        for f in ["data", "SUPER", "END", "log-0", "log-1"] {
            std::fs::copy(d.join(f), c.join(f)).unwrap();
        }
        let t = Tree::open(&c, "a").unwrap();
        assert_eq!(t.head(1).unwrap().meta(), b"two", "END from before the last start: {old}");
        assert_eq!(all(&t, 1), [(0, 2)].into(), "END from before the last start: {old}");
    }
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
/// A second rewrite was cut off over the log before the last one, and `SUPER` has lost its newest place, which leaves the note before. That
/// one names the older log, whose end is written over: it must not be taken for all there was.
#[test]
fn a_log_that_is_written_over_is_not_gone_back_to() {
    let d = dir("over");
    Tree::create(&d, "a", 1 << 20).unwrap();
    let meta = [vec![7u8; 9000], vec![8; 40_000]];
    let read = |f: &str| std::fs::read(d.join(f)).unwrap();
    let t = Tree::open(&d, "a").unwrap();
    t.apply(&[0, 1, 2, 3].map(|m| put(m, None, &[], &meta[0]))).unwrap();
    t.rest();
    let (noted, end) = (read("SUPER"), read("log-0").chunks(4096).rposition(|p| p.iter().any(|b| *b != 0)).unwrap() * 4096 + 4096);
    // Acknowledged, and SUPER hasn't said so yet: it lags by some milliseconds.
    t.apply(&[put(0, Some(&t.head(0).unwrap()), &[], &meta[1])]).unwrap();
    let old = read("log-0");
    t.compact().unwrap();
    // Of the next rewrite only what lies behind the last note has arrived.
    t.compact().unwrap();
    drop(t);
    let mut log = read("log-0");
    assert!(log[end..] != old[end..], "the rewrite is too short to show anything");
    log[..end].copy_from_slice(&old[..end]);
    std::fs::write(d.join("log-0"), &log).unwrap();
    std::fs::write(d.join("SUPER"), &noted).unwrap();
    match Tree::open(&d, "a") {
        Err(e) => println!("refused: {e}"),
        Ok(t) => assert_eq!(t.head(0).map(|s| s.meta().to_vec()), Some(meta[1].clone()), "an older state without a word"),
    }
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}

/// Pages that a copy still has are not freed by writing them anew. Counted as freed, a copy and one page less than before are enough to get
/// past any limit, again and again: then one account fills the disk of all.
#[test]
fn copies_are_no_way_past_the_limit() {
    use std::sync::Arc;
    let d = dir("limit");
    Tree::create(&d, "a", 64 << 20).unwrap();
    let t = Tree::open(&d, "a").unwrap();
    let a = Arc::new(Account::new("a", 20 * 4096));
    let p: Vec<Page> = (1..200).map(page).collect();
    let mut n = 0;
    let mut write = |t: &Tree, m: u64, from: u64, pages: u64, gone: u64| {
        n += 1;
        let c: Vec<_> = (0..pages).map(|k| (k, Some(&p[n]))).chain((pages..pages + gone).map(|k| (k, None))).collect();
        t.apply(&[Op::Put(Put { machine: m, parent: t.head(from).as_ref(), changes: &c, meta: b"", account: Some(&a) })]).map(|_| ())
    };
    write(&t, 1, 1, 18, 0).unwrap();
    // One page less than before: that is the way back for whoever is at the limit.
    write(&t, 1, 1, 17, 1).unwrap();
    for i in 0..5 {
        // A copy takes nothing, and all that it has is still there afterwards.
        write(&t, 100 + i, 1, 0, 0).unwrap();
        let e = write(&t, 1, 1, 16, 1).expect_err("above the limit, by way of a copy");
        assert!(no_room(&e), "{e}");
        assert!(a.used() <= a.max(), "{} of {}", a.used(), a.max());
    }
    // Pages may always go, whoever else has them.
    write(&t, 1, 1, 0, 1).unwrap();
    write(&t, 1, 100, 0, 0).unwrap();
    (0..5).for_each(|i| drop(t.apply(&[Op::Drop(100 + i)]).unwrap()));
    write(&t, 1, 1, 16, 1).expect("nobody else has them any more");
    // Of the pages of another machine nothing gets free, nor if both are written in one change.
    write(&t, 2, 1, 0, 0).unwrap();
    assert!(write(&t, 2, 1, 15, 1).is_err());
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}

/// Behind a front a tenant's server has a part of the host, and what the store copies to write is in it: four threads copied up to
/// 4 MiB each, more than the sixteenth of a part of 150 MiB that may wait. Given less, it copies no more at once, and all is there.
#[test]
fn no_more_is_copied_at_once_than_was_given() {
    let d = dir("given");
    Tree::create(&d, "a", 64 << 20).unwrap();
    let t = Tree::open(&d, "a").unwrap();
    t.hold_at_most(256 << 10);
    let p = page(9);
    let many: Vec<_> = (0..2000).map(|k| (k, Some(&p))).collect();
    t.apply(&[put(1, None, &many, b"")]).unwrap();
    let most = t.copied_at_once.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(all(&t, 1), (0..2000).map(|k| (k, 9)).collect(), "what was written");
    assert!(most > 0, "the control: it copied");
    assert!(most <= 256 << 10, "{} KiB were copied at once, with 256 KiB given", most >> 10);
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap();
}
