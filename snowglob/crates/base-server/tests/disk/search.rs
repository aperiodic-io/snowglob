//! The power fails at any moment, in one case of three again while the server starts, and one block of any file is damaged as well: only zeros, a
//! wrong bit, or what it had earlier. The same for both stores, over the API. Then the server has to refuse the directory, or say of a session
//! that something is missing, or have all that was acknowledged.
//!
//! With one limit, for every program: if a loss of power at an earlier moment leaves the same disk, nobody can tell, and what counts is what had
//! been acknowledged by then (`honest`). That is worked out from the recorded calls, not from anything the server notes.
//!
//! In the suite only without damage. SNOWGLOB_SEARCH=N: so many recordings, with damage, and a count of what went wrong. SNOWGLOB_SEARCH_SEED=N.
use super::each::{beside, call, make_long, start};
use super::model::{copy, random, Disk, Lost, Model, PG};
use super::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Times are places in the notes. `u64::MAX`: never.
const NEVER: u64 = u64::MAX;
#[derive(Clone, Default, Debug)]
struct Said {
    /// Asked to append this; acknowledged, or shown, by then.
    told: Vec<(u32, u64)>,
    /// Its creation was acknowledged, its deletion asked for, and acknowledged.
    made: Option<u64>,
    gone: Option<(u64, u64)>,
}
type All = BTreeMap<String, Said>;

fn record(addr: (&str, &str), mode: &str, all: &mut All, disk: &Disk, r: &mut u64, steps: u32) {
    let mut forks = 0;
    // With pages kept, another file in turn as well: a page that one state leaves alone and the next one changes.
    let more = |k: u32| if mode.starts_with("kept-") { format!("; append /work/g{} {k},", k % 2) } else { String::new() };
    for k in 1000..1000 + steps {
        let names: Vec<String> = all.iter().filter(|s| s.1.gone.is_none()).map(|s| s.0.clone()).collect();
        let s = names[random(r) as usize % names.len()].clone();
        match random(r) % 12 {
            0..=7 => {
                // Several at once: they share flushes.
                let first = s.clone();
                let mut who = vec![s];
                who.extend(names.iter().filter(|n| **n != first).take(random(r) as usize % 3).cloned());
                let one = |s: String| {
                    let r = Client::new(addr.0, addr.1).and_then(|mut c| exec(&mut c, &s, &format!("append /work/f {k},{}", more(k))));
                    (s, if r.is_ok_and(|r| r.0 == 0) { disk.now() } else { NEVER })
                };
                let ok: Vec<(String, u64)> = std::thread::scope(|t| {
                    let l: Vec<_> = who.into_iter().map(|s| t.spawn(|| one(s))).collect();
                    l.into_iter().map(|t| t.join().unwrap()).collect()
                });
                ok.into_iter().for_each(|(s, at)| all.get_mut(&s).unwrap().told.push((k, at)));
            }
            8 => drop(call(addr, "POST", &format!("/{s}/park"), "")),
            9 | 10 if forks < 5 => {
                forks += 1;
                let f = format!("g{k}");
                let made = call(addr, "POST", &format!("/{s}/fork"), &format!("{{\"session_id\":\"{f}\"}}")).is_some_and(|r| r.0 < 300);
                let at = if made { disk.now() } else { NEVER };
                let told = all[&s].told.iter().map(|t| (t.0, if t.1 == NEVER { NEVER } else { at })).collect();
                all.insert(f, Said { told, made: made.then_some(at), gone: None });
            }
            _ if names.len() > 2 && s != "a" => {
                let asked = disk.now();
                let ok = call(addr, "DELETE", &format!("/{s}"), "").is_some_and(|r| r.0 < 300);
                all.get_mut(&s).unwrap().gone = Some((asked, if ok { disk.now() } else { NEVER }));
            }
            // The stores note where they are when it has been quiet for a moment.
            _ => std::thread::sleep(Duration::from_millis([5, 30, 700][random(r) as usize % 3])),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Is {
    Right,
    Refused,
    Told,
    /// And when the oldest thing that is missing was acknowledged.
    Wrong(String, u64),
}
/// Compared with what had been acknowledged at `then`.
fn look(dir: &Path, key: &str, mode: &str, all: &All, then: u64, damaged: bool) -> Is {
    let port = free_port();
    let _ = std::fs::remove_file(dir.with_extension("log"));
    let Some(_s) = start(dir, port, mode, None) else {
        return if damaged { Is::Refused } else { Is::Wrong(format!("does not start: {}", log_of(dir)), 0) };
    };
    let addr = (&*format!("127.0.0.1:{port}"), key);
    let mut is = Is::Right;
    for (s, said) in all {
        let there = match call(addr, "GET", &format!("/{s}"), "") {
            Some((200, _)) => true,
            Some((404, _)) => false,
            Some((409, _)) if damaged => {
                is = Is::Told;
                continue;
            }
            r => return Is::Wrong(format!("{s}: answers {r:?}"), 0),
        };
        if there && said.gone.is_some_and(|g| g.1 <= then) {
            return Is::Wrong(format!("{s} is back"), said.gone.unwrap().1);
        }
        let acknowledged = |t: &&(u32, u64)| t.1 <= then;
        if !there {
            if said.gone.is_none() && (said.made.is_some_and(|m| m <= then) || said.told.iter().any(|t| acknowledged(&t))) {
                let first = said.told.iter().map(|t| t.1).chain(said.made).filter(|t| *t > 0).min();
                return Is::Wrong(format!("{s} is lost"), first.unwrap_or(0));
            }
            continue;
        }
        let j = match call(addr, "POST", &format!("/{s}/exec"), "{\"command\":\"cat /work/f\"}") {
            Some((200, j)) => j,
            Some((409, _)) if damaged => {
                is = Is::Told;
                continue;
            }
            r => return Is::Wrong(format!("{s}: answers a command with {r:?}"), 0),
        };
        let r = j.get("result");
        let got = if r.get("exit_code").u64() == Some(0) { r.get("output").str().unwrap_or("").to_string() } else { String::new() };
        let Ok(got) = got.split_terminator(',').map(str::parse).collect::<Result<Vec<u32>, _>>() else {
            return Is::Wrong(format!("{s} has garbage: {got:?}"), 0);
        };
        if !got.windows(2).all(|w| w[0] < w[1]) || got.iter().any(|g| !said.told.iter().any(|t| t.0 == *g)) {
            return Is::Wrong(format!("{s} has garbage: {got:?}"), 0);
        }
        let lost: Vec<_> = said.told.iter().filter(acknowledged).filter(|t| !got.contains(&t.0)).collect();
        if let Some(first) = lost.iter().map(|t| t.1).min() {
            return Is::Wrong(format!("{s} is older: without {:?}", lost.iter().map(|t| t.0).collect::<Vec<_>>()), first);
        }
    }
    is
}

/// A disk after a loss of power, and how it came to be: the recording, and which file is where.
struct Left {
    model: Model,
    places: BTreeMap<PathBuf, usize>,
}
fn page(f: &[u8], no: u64) -> &[u8] {
    f.get((no * PG) as usize..((no + 1) * PG).min(f.len() as u64) as usize).unwrap_or(&[])
}
/// Until the first answer after the flush that first brought this page, that flush could as well have been the last one: what is written side
/// by side ends in any order. If the power had failed then, the page could be missing or torn, and the disk would be the same, unless
/// something is on it that was written later. (A later name doesn't count: files are made on the side, ahead of time.) Returns that moment,
/// just before the answer. `answers`: all of them, in order. `past`: one recording, or two if the power failed again in a start.
fn honest(dir: &Path, past: &[Left], answers: &[u64], file: &Path, no: u64, is: &[u8]) -> Result<u64, String> {
    let same = |v: &[u8], is: &[u8]| !is.is_empty() && v.len() >= is.len() && v[..is.len()] == *is;
    let (mut is, mut flushed) = (is.to_vec(), None);
    for l in past.iter().rev() {
        let Some(v) = l.places.get(file).and_then(|f| l.model.files[*f].was.get(&no)) else { continue };
        let n = v.iter().rposition(|v| same(&v.is, &is)).ok_or("nobody wrote that page")?;
        // The first one: a page takes all with it that ever was there, and the last one of a log is written again with each record.
        flushed = v[..=n].iter().filter(|v| v.wrote > 0).find_map(|v| v.flushed);
        // In a start nobody is told anything, so what it wrote says no more than what was there.
        let n = is.len();
        is.copy_from_slice(&v[0].is[..n]);
    }
    // The last write that is on the disk, but for this page.
    let mut last = (0, String::new());
    for (i, l) in past.iter().enumerate() {
        for (name, f) in &l.places {
            let Ok(b) = std::fs::read(dir.join(name)) else { continue };
            for (p, v) in l.model.files[*f].was.iter().filter(|(p, _)| name != file || **p != no) {
                let is = page(&b, *p);
                // As it was written first: later ones may have had the same again.
                let wrote = v.iter().find(|v| same(&v.is, is)).filter(|v| v.wrote > 0 && is.iter().any(|x| *x != 0)).map(|v| v.wrote);
                if let Some(t) = wrote.map(|t| if i == 0 { t } else { NEVER }).filter(|t| *t > last.0) {
                    last = (t, format!("recording {i} wrote page {p} of {} later", name.display()));
                }
            }
        }
    }
    let flushed = flushed.ok_or("it is from before the recording")?;
    let then = *answers.iter().find(|a| **a > flushed).ok_or("nobody was told since")?;
    if last.0 >= then {
        return Err(last.1);
    }
    Ok(then - 1)
}
/// Nothing stays of what was there.
fn fresh(from: &Path, to: &Path) {
    let _ = std::fs::remove_dir_all(to);
    copy(from, to);
}
/// One block of one file is not as it should be. Returns what was done, and the page as it was.
fn damage(dir: &Path, past: &[Left], r: &mut u64) -> Option<(String, PathBuf, u64, Vec<u8>)> {
    let l = &past[random(r) as usize % past.len()];
    // Mostly where something was written last.
    let mut recent: Vec<(u64, &PathBuf, u64)> = vec![];
    for (name, f) in &l.places {
        recent.extend(l.model.files[*f].was.iter().map(|(p, v)| (v.last().unwrap().wrote, name, *p)));
    }
    recent.sort();
    let (name, no) = if !recent.is_empty() && !random(r).is_multiple_of(3) {
        let (_, n, p) = recent[recent.len() - 1 - random(r) as usize % recent.len().min(10)];
        (n.clone(), p)
    } else {
        let names: Vec<_> = l.places.keys().filter(|n| *n != Path::new("keys.json")).collect();
        let n = names.get(random(r) as usize % names.len().max(1))?;
        let b = std::fs::read(dir.join(n)).ok()?;
        let used: Vec<u64> = (0..(b.len() as u64).div_ceil(PG)).filter(|p| page(&b, *p).iter().any(|x| *x != 0)).collect();
        ((*n).clone(), *used.get(random(r) as usize % used.len().max(1))?)
    };
    if name == Path::new("keys.json") {
        return None;
    }
    let mut b = std::fs::read(dir.join(&name)).ok()?;
    let is = page(&b, no).to_vec();
    if is.iter().all(|x| *x == 0) {
        return None;
    }
    let mut new = is.clone();
    let how = match random(r) % 3 {
        0 => {
            new.fill(0);
            "zeros"
        }
        1 => {
            let used = is.iter().rposition(|x| *x != 0).unwrap() + 1;
            new[random(r) as usize % used] ^= 1 << (random(r) % 8);
            "a wrong bit"
        }
        _ => {
            let v = l.places.get(&name).and_then(|f| l.model.files[*f].was.get(&no))?;
            let old = &v[random(r) as usize % v.len()].is;
            new.clone_from_slice(old.get(..is.len())?);
            "an earlier version"
        }
    };
    if new == is {
        return None;
    }
    b[(no * PG) as usize..][..new.len()].copy_from_slice(&new);
    std::fs::write(dir.join(&name), b).unwrap();
    Some((format!("{how} in {}, page {no}", name.display()), name, no, is))
}

fn search(name: &str, mode: &'static str) {
    let mode = really(mode);
    let rounds: Option<u64> = std::env::var("SNOWGLOB_SEARCH").ok().map(|n| n.parse().unwrap());
    let seed: u64 = std::env::var("SNOWGLOB_SEARCH_SEED").map_or(1, |n| n.parse().unwrap());
    let mut s = Server::new(name, mode);
    let addr = format!("127.0.0.1:{}", s.port);
    let mut before = All::new();
    make_long((&addr, &s.key));
    for (k, n) in ["a", "b", "c"].into_iter().enumerate() {
        let ok = Client::new(&addr, &s.key).and_then(|mut c| exec(&mut c, n, &format!("append /work/f {k},"))).unwrap().0 == 0;
        assert!(ok);
        before.insert(n.into(), Said { told: vec![(k as u32, 0)], made: Some(0), gone: None });
    }
    std::thread::sleep(Duration::from_millis(1500));
    s.crash();
    let lib = Disk::library(&s.dir);
    let count = Mutex::new([[0u64; 5]; 3]);
    let (wrong, next) = (Mutex::new(vec![]), AtomicU32::new(0));
    let one = |id: u32| {
        let round = next.fetch_add(1, SeqCst) as u64;
        if round >= rounds.unwrap_or(2) {
            return false;
        }
        let mut r = (seed * 1000 + round) * 2 + 1;
        for _ in 0..5 {
            random(&mut r);
        }
        let d = |x: &str| beside(&s.dir, &format!("s{id}{x}"));
        let (dir, cut, again, bad) = (d(""), d("-cut"), d("-again"), d("-bad"));
        fresh(&s.dir, &dir);
        let disk = Disk::new(&lib, &dir, &s.dir);
        disk.fault(None, 0, 0);
        let (port, mut all) = (free_port(), before.clone());
        let run = start(&dir, port, mode, Some(&disk)).unwrap();
        // What time it was at which place in the notes, in ms.
        let (clock, done, began) = (Mutex::new(vec![]), AtomicBool::new(false), Instant::now());
        std::thread::scope(|t| {
            t.spawn(|| {
                while !done.load(SeqCst) {
                    clock.lock().unwrap().push((disk.now(), began.elapsed().as_millis() as u64));
                    std::thread::sleep(Duration::from_millis(2));
                }
            });
            record((&format!("127.0.0.1:{port}"), &s.key), mode, &mut all, &disk, &mut r, 40);
            done.store(true, SeqCst);
        });
        let clock = clock.into_inner().unwrap();
        let time = |at: u64| clock.iter().find(|c| c.0 >= at).or(clock.last()).unwrap().1;
        // A quiet moment, in which both stores note where they are.
        std::thread::sleep(Duration::from_millis(if rounds.is_some() { 1500 } else { 0 }));
        drop(run);
        if !disk.killed() {
            return true;
        }
        let times = disk.times();
        let mut answers: Vec<u64> =
            all.values().flat_map(|s| s.told.iter().map(|t| t.1).chain(s.made).chain(s.gone.map(|g| g.1))).collect();
        answers.retain(|a| *a != NEVER);
        answers.sort();
        for k in 0..if rounds.is_some() { 80 } else { 6 } {
            // The first 20: no loss of power, and it was quiet before. What is damaged then has to be noticed.
            let quiet = rounds.is_some() && k < 20;
            let mut now = times[random(&mut r) as usize % times.len()];
            let mut lost = [Lost::All, Lost::Contents, Lost::Some(random(&mut r) >> 1)][random(&mut r) as usize % 3];
            if quiet {
                (now, lost) = (disk.now(), Lost::Nothing);
            }
            let model = disk.model_until(now).unwrap();
            let places = model.after(lost, &cut);
            let (mut past, mut at) = (vec![Left { model, places }], &cut);
            let mut how = format!("round {round}, cut at {now} of {}, {lost:?}", disk.now());
            if !quiet && random(&mut r).is_multiple_of(3) {
                fresh(&cut, &again);
                let two = Disk::new(&lib, &again, &cut);
                two.fault(None, 0, 0);
                drop(start(&again, free_port(), mode, Some(&two)));
                if !two.killed() {
                    continue;
                }
                let t = two.times();
                if !t.is_empty() {
                    let now = t[random(&mut r) as usize % t.len()];
                    let lost = [Lost::All, Lost::Contents, Lost::Some(random(&mut r) >> 1)][random(&mut r) as usize % 3];
                    let model = two.model_until(now).unwrap();
                    let places = model.after(lost, &d("-two"));
                    past.push(Left { model, places });
                    let _ = std::fs::remove_dir_all(&again);
                    std::fs::rename(d("-two"), &again).unwrap();
                    how += &format!(", again in the start at {now} of {}, {lost:?}", two.now());
                    at = &again;
                }
            }
            // First the disk as it is, then with one thing damaged.
            for n in 0..if rounds.is_some() { 6 } else { 1 } {
                fresh(at, &bad);
                let what = if n == 0 { None } else { damage(&bad, &past, &mut r) };
                if n > 0 && what.is_none() {
                    continue;
                }
                let then = what.as_ref().map(|(_, f, no, is)| honest(at, &past, &answers, f, *no, is));
                let (then, why) = match then {
                    Some(Ok(t)) => (Some(t).filter(|t| *t < now), String::new()),
                    Some(Err(w)) => (None, w),
                    None => (None, String::new()),
                };
                let is = look(&bad, &s.key, mode, &all, then.unwrap_or(now), n > 0);
                let mut c = count.lock().unwrap();
                let c = &mut c[if n > 0 && quiet { 2 } else { (n > 0) as usize }];
                c[4] += then.is_some() as u64;
                c[match &is {
                    Is::Right => 0,
                    Is::Refused => 1,
                    Is::Told => 2,
                    Is::Wrong(w, first) => {
                        let what = what.map_or("not damaged".into(), |w| w.0);
                        let l = format!("{w}; {how}; {what}{}", if then.is_some() { ", as after an earlier cut" } else { "" })
                            + &format!("; the first of it {} ms old; {why}", time(now).saturating_sub(time(*first)));
                        println!("WRONG {l}");
                        wrong.lock().unwrap().push(l);
                        3
                    }
                }] += 1;
            }
        }
        for d in [&dir, &cut, &again, &bad] {
            let _ = std::fs::remove_dir_all(d);
            let _ = std::fs::remove_file(d.with_extension("log"));
        }
        true
    };
    std::thread::scope(|t| {
        for id in 0..if rounds.is_some() { 8 } else { 2 } {
            let one = &one;
            t.spawn(move || while one(id) {});
        }
    });
    let _ = std::fs::remove_file(&lib);
    for (c, what) in count.into_inner().unwrap().iter().zip(["only cut", "cut and one thing damaged", "only one thing damaged"]) {
        println!("{mode}, {what}: right {}, refused {}, told {}, wrong {}; as after an earlier cut {}", c[0], c[1], c[2], c[3], c[4]);
    }
    assert_eq!(wrong.into_inner().unwrap(), [""; 0]);
}
#[test]
fn power_fails_at_any_moment_delta() {
    search("search", "delta");
}
/// With a machine that hands over only the pages that changed, and a checkpoint after nearly each command: a checkpoint that was frozen
/// earlier has pages under numbers that the log doesn't know, and counts only with the log up to the newest state (b9cd85f).
#[test]
fn power_fails_at_any_moment_delta_pages_kept() {
    search("searchk", "kept-delta");
}
#[test]
fn power_fails_at_any_moment_tree() {
    search("searcht", "tree");
}
