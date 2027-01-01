//! returns ROOT CPUS SECS: a tree of snapshots that a machine goes back to in any order, each with a process prepared (guest/back.c). What
//! changed between a snapshot and the first run of a process must be seen, also if the snapshot is of a machine that itself came from one
//! and has not run that process since: then both share a plan. Some snapshots go while a process is being prepared for them; from some
//! another machine starts beside. After each return the program must go on with exactly the next round.
//! PK_END=1: before every other return the host ends the processes that wait. The machine must not notice.
use crate::*;
use snowglob_flurry::host::Layout;

struct Snap(Machine, u32);
/// Rounds until `stop`: each must be the one after `last`, and right. `Err` says what came instead.
fn follow(s: &Smp, last: &mut u32, ns: u64, rounds: u32) -> Result<(), String> {
    let (mut wrong, mut n) = (None, 0);
    s.drive_for(ns, |_, e| {
        if let Event::Output { data, .. } = e {
            for l in String::from_utf8_lossy(data).lines() {
                let mut w = l.split(' ');
                (*last, n) = (*last + 1, n + 1);
                if w.next().and_then(|v| v.parse().ok()) != Some(*last) || w.next() != Some("ok") {
                    wrong.get_or_insert_with(|| format!("round {last}: {l}"));
                }
            }
        }
        wrong.is_some() || n >= rounds
    });
    wrong.map_or(Ok(()), Err)
}
pub fn main(a: &[String]) {
    let (n, secs): (usize, u64) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(&a[0]), n);
    watch(&s, secs + 30);
    s.with(|m, _| m.spawn(spec(&["back".into()], 0))).unwrap();
    let mut seed = std::env::var("PK_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1u64);
    let mut any = move |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let (mut last, mut snaps, mut bad, mut n_ret, mut beside) = (0, Vec::<Snap>::new(), vec![], 0, 0);
    let end = Instant::now() + std::time::Duration::from_secs(secs);
    let armed = STATS.armed.load(Relaxed);
    let (end_them, mut ended, mut hit) = (std::env::var("PK_END").is_ok_and(|v| v == "1"), 0, 0);
    bad.extend(follow(&s, &mut last, 5_000_000_000, 5).err());
    while Instant::now() < end && bad.len() < 5 {
        let r = match any(8) {
            0..=1 => follow(&s, &mut last, any(12_000_000), u32::MAX),
            2..=3 => {
                s.freeze();
                // Output that is not fetched yet belongs to the snapshot as well: it comes again after a return.
                let mut m = s.with(|m, _| m.clone());
                s.thaw();
                unsafe { snowglob_flake::at_rest(|| m.expect_return()) };
                if snaps.len() == 6 {
                    snaps.swap_remove(any(6) as usize);
                }
                snaps.push(Snap(m, last));
                Ok(())
            }
            4..=6 if !snaps.is_empty() => {
                let k = &snaps[any(snaps.len() as u64) as usize];
                s.freeze();
                let mut new = unsafe { crate::twin(&k.0) };
                let killed = if end_them && any(2) == 0 { native::end_armed(std::env::var("PK_NOWAIT").is_err()) } else { 0 };
                let used = STATS.armed.load(Relaxed);
                let old = s.with(|m, c| {
                    c.adopt(m, &mut new);
                    std::mem::replace(m, new)
                });
                s.thaw();
                drop(old);
                (last, n_ret) = (k.1, n_ret + 1);
                // Sometimes the sleeper does not run before the next snapshot or return.
                if any(3) == 0 {
                    Ok(())
                } else {
                    let before = last;
                    let r = follow(&s, &mut last, 5_000_000_000, 1 + any(3) as u32);
                    ended += killed;
                    hit += (killed > 0 && STATS.armed.load(Relaxed) > used) as u32;
                    if last == before {
                        r.and(Err(format!("nothing after round {last}, {killed} ended")))
                    } else {
                        r
                    }
                }
            }
            7 if !snaps.is_empty() => {
                let k = &snaps[any(snaps.len() as u64) as usize];
                let (b, bt) = smp(unsafe { crate::twin(&k.0) }, n);
                let mut at = k.1;
                let r = follow(&b, &mut at, 5_000_000_000, 3);
                b.finish(bt);
                beside += 1;
                if at == k.1 {
                    Err("a machine beside stands still".into())
                } else {
                    r
                }
            }
            _ => Ok(()),
        };
        bad.extend(r.err());
    }
    let armed = STATS.armed.load(Relaxed) - armed;
    s.finish(t);
    bad.iter().for_each(|b| println!("  {b}"));
    // A run in which nothing was prepared says nothing.
    let few = n_ret <= 50 || beside <= 5 || armed <= n_ret / 4 || end_them && hit <= 20;
    let what = if !bad.is_empty() {
        "WRONG"
    } else if few {
        "not enough samples:"
    } else {
        "ok"
    };
    let gone = if end_them { format!(", {ended} ended while they waited, {hit} returns took a dead one") } else { String::new() };
    crate::book();
    println!("{what} returns: {n_ret} returns, {beside} machines beside, {armed} prepared processes used{gone}, {} not right", bad.len());
    std::process::exit((what != "ok") as i32);
}
