//! `pk rest ROOT WHAT`: machines without threads and confined processes of their own. Each part prints ok or WRONG.
use crate::*;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Duration;
fn sh(cmd: &str) -> Spawn {
    spec(&["/usr/bin/env", "sh", "-c", cmd].map(String::from), 0)
}
fn new(m: &Machine, tenant: u64, n: usize) -> Arc<Smp> {
    let s = Smp::new(unsafe { crate::twin(m) }, n, Some(tenant));
    s.start();
    s
}
fn evil(mode: &str, word: u64) -> Spawn {
    spec(&["evil".into(), mode.into(), word.to_string()], 0)
}
fn made(s: &Smp) -> usize {
    s.with(|_, c| c.made())
}
fn p(v: &mut [f64], q: usize) -> f64 {
    v.sort_by(f64::total_cmp);
    v[(v.len() - 1) * q / 100]
}
fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}
fn done(ok: bool, what: String) -> ! {
    println!("{} {what}", if ok { "ok" } else { "WRONG" });
    std::process::exit(!ok as i32)
}
pub fn main(a: &[String]) {
    let n = 4;
    native::NCPU.store(n as u64, Relaxed);
    native::prepare(1);
    let mut m = image(&a[0]);
    // SAFETY: the image has not been given to a CPU yet.
    unsafe { snowglob_flake::at_rest(|| m.seal()) };
    match a[1].as_str() {
        // A program that reads the clock all the time goes on in a copy, and in a copy of that, 2 ms later each. Its clock stands
        // still in between and never goes back. A thread may be stopped just between the counter and the time that belongs to it.
        "clock" => {
            let (mut s, mut out, mut k) = (new(&m, 1, n), vec![], 0);
            let old: Vec<String> = a[2..].to_vec();
            s.with(|m, _| m.spawn(spec(&[&["mono".to_string(), "2".into()][..], &old].concat(), 0))).unwrap();
            let end = loop {
                let mut st = None;
                s.drive_for(3_000_000, |_, e| {
                    match e {
                        Event::Output { data, .. } => out.extend_from_slice(data),
                        Event::Exit { status, .. } => st = Some(*status),
                        _ => {}
                    }
                    st.is_some()
                });
                if st.is_some() || k > 5000 {
                    break st;
                }
                s.freeze();
                let copy = s.with(|m, _| m.clone());
                std::thread::sleep(Duration::from_millis(2));
                (s, k) = (new(&copy, 1, n), k + 1);
            };
            done(end == Some(0) && k > 100, format!("clock: {k} copies of copies; {}", String::from_utf8_lossy(&out).trim()));
        }
        // Everything in the machine waits for a timer while the machine is copied again and again. Time goes on all the same, although
        // nobody asks for it or looks at the machine in between: a copy that stood still would wait for ever.
        "still" => {
            let mut v = unsafe { crate::twin(&m) };
            v.spawn(spec(&["sleep", "0.3"].map(String::from), 0)).unwrap();
            let (t, mut k) = (Instant::now(), 0);
            while v.events().is_empty() && ms(t) < 3000.0 {
                let s = new(&v, 1, n);
                std::thread::sleep(Duration::from_millis(2));
                (v, k) = (s.finish(vec![]), k + 1);
            }
            let t = ms(t);
            done(k > 20 && (300.0..1500.0).contains(&t), format!("still: `sleep 0.3` ended after {t:.0} ms, in {k} copies of copies"));
        }
        // Timers wake a machine that has given everything back, on time.
        "timers" => {
            let v: Vec<_> = (0..40).map(|i| new(&m, i, n)).collect();
            // The same with a sleep of nothing says what starting the two programs on 40 machines at once costs; the rest is the timers'.
            let round = |secs: &str, k: usize| -> Vec<f64> {
                let cmd = format!("sleep {secs}");
                std::thread::scope(|s| {
                    let h: Vec<_> = v
                        .iter()
                        .map(|x| {
                            let cmd = &cmd;
                            s.spawn(move || {
                                (0..k)
                                    .map(|_| {
                                        let t = Instant::now();
                                        assert_eq!(exec(x, sh(cmd), false).0, 0);
                                        ms(t) - 1e3 * secs.parse::<f64>().unwrap()
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .collect();
                    h.into_iter().flat_map(|h| h.join().unwrap()).collect()
                })
            };
            round("0", 1); // The first processes of each machine.
            let (mut none, mut late) = (round("0", 5), round("0.3", 5));
            let threads = snowglob_crystal::smp::crew().0;
            let (n50, n99, lo, p50, p99) = (p(&mut none, 50), p(&mut none, 99), p(&mut late, 0), p(&mut late, 50), p(&mut late, 99));
            done(lo >= 0.0 && p50 < n50 + 10.0 && p99 < n99 + 30.0, format!("40 machines slept 5 times 0.3 s: late by {lo:.1} ms at least, p50 {p50:.1}, p99 {p99:.1}; with sleep 0 p50 {n50:.1}, p99 {n99:.1}; {threads} threads"));
        }
        // A resting machine has no CPUs, its processes go on where they were, and a clone of it does too.
        "gone" => {
            let s = new(&m, 1, n);
            // Lines are added, since `>` empties the file first and a reader may come in between, here as on Linux.
            exec(&s, sh("echo 0 > /tmp/n; (i=1; while :; do sleep 0.4; echo $i >> /tmp/n; i=$((i+1)); done) > /dev/null 2>&1 &"), false);
            let get = |s: &Smp| -> i32 { String::from_utf8(exec(s, sh("tail -n 1 /tmp/n"), false).1).unwrap().trim().parse().unwrap() };
            let (a, mut least) = (get(&s), 9);
            for _ in 0..170 {
                std::thread::sleep(Duration::from_millis(10));
                least = least.min(made(&s));
            }
            s.freeze();
            let c = new(&s.with(|m, _| m.clone()), 1, n);
            s.thaw();
            std::thread::sleep(Duration::from_millis(900));
            let (b, d) = (get(&s), get(&c));
            done(
                least == 0 && b > a + 2 && (b - d).abs() <= 1,
                format!("counted {a}, then {b}, its clone {d}; CPUs kept at the least {least}"),
            );
        }
        // A copy of a machine, or another one in its place, while its CPUs run would be torn, or would have CPUs that write to pages it
        // believes to be its own. That must end the process, not go on. A stopped machine is copied and replaced as ever.
        "early" => {
            let run = |how: &str| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["rest", &a[0], how])
                    .stderr(std::process::Stdio::null())
                    .status()
                    .unwrap()
            };
            let v = ["early-clone", "early-swap", "early-frozen"].map(run);
            done(
                !v[0].success() && !v[1].success() && v[2].success(),
                format!("while CPUs run: copied {}, replaced {}; stopped before, both {}", v[0], v[1], v[2]),
            );
        }
        "early-clone" | "early-swap" | "early-frozen" => {
            let s = new(&m, 1, n);
            s.with(|m, _| (0..n).for_each(|_| _ = m.spawn(sh("while :; do :; done")).unwrap()));
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(5));
                if a[1] == "early-frozen" {
                    s.freeze();
                }
                if a[1] != "early-swap" {
                    drop(s.with(|m, _| m.clone()));
                }
                if a[1] != "early-clone" {
                    let mut back = unsafe { crate::twin(&m) };
                    (0..n).for_each(|_| _ = back.spawn(sh("while :; do :; done")).unwrap());
                    drop(s.with(|m, c| {
                        c.adopt(m, &mut back);
                        std::mem::replace(m, back)
                    }));
                }
                if a[1] == "early-frozen" {
                    s.thaw();
                }
            }
            done(true, "nothing stopped it".into());
        }
        // One tenant uses all host threads; what does another wait?
        "busy" => {
            let hogs: usize = a.get(2).map_or(16, |v| v.parse().unwrap());
            let quiet = new(&m, 1, n);
            let time = |k: usize| {
                (0..k)
                    .map(|_| {
                        std::thread::sleep(Duration::from_millis(5));
                        let t = Instant::now();
                        assert_eq!(exec(&quiet, sh("true"), false).0, 0);
                        ms(t)
                    })
                    .collect::<Vec<_>>()
            };
            let mut alone = time(150);
            let v: Vec<_> = (0..hogs)
                .map(|i| {
                    let s = new(&m, 2 + i as u64 % 2, n);
                    s.with(|m, _| {
                        for _ in 0..n {
                            m.spawn(sh("while :; do :; done")).unwrap();
                        }
                    });
                    s
                })
                .collect();
            std::thread::sleep(Duration::from_millis(300));
            let mut with = time(150);
            let r = format!("`true`: alone p50 {:.2} p99 {:.2}, beside {hogs} machines that compute on {n} CPUs each p50 {:.2} p99 {:.2} ms, {:?} threads and queue", p(&mut alone, 50), p(&mut alone, 99), p(&mut with, 50), p(&mut with, 99), snowglob_crystal::smp::crew());
            drop(v);
            done(p(&mut with, 99) < 500.0, r);
        }
        // Machines that wake every second must not start confined processes every time, and give them back when that ends. Control: PK_HOLD=0.
        "ticks" => {
            let v: Vec<_> = (0..20).map(|i| new(&m, i, n)).collect();
            v.iter().for_each(|s| {
                exec(s, evil("tick", 8), false);
            });
            std::thread::sleep(Duration::from_millis(3500));
            let a = STATS.stubs.load(Relaxed) + STATS.reused.load(Relaxed);
            std::thread::sleep(Duration::from_millis(3000));
            let b = STATS.stubs.load(Relaxed) + STATS.reused.load(Relaxed) - a;
            std::thread::sleep(Duration::from_millis(7500));
            let kept: usize = v.iter().map(|s| made(s)).sum();
            let ended = v.iter().filter(|s| exec(s, sh("cat /tmp/end"), false).1 == b"end\n").count();
            done(
                b <= 5 && kept == 0 && ended == 20,
                format!(
                    "20 machines that wake every second took {b} confined processes in 3 s, {ended} ended; CPUs kept 6 s later: {kept}"
                ),
            );
        }
        // Put to rest again and again while copies are taken and it goes back to them. Control: PK_TORN=1, copies without stopping it.
        "snap" => {
            let torn = std::env::var("PK_TORN").is_ok();
            let s = new(&m, 1, n);
            // Bursts of work in several processes with pauses between; it checks itself.
            let work = |k: u32| {
                sh(&format!("i=0; x=; while [ $i -lt 250 ]; do i=$((i+1)); x=$x$i; echo $x > /tmp/a{k}; cat /tmp/a{k} > /tmp/b{k}; [ \"$(cat /tmp/b{k})\" = $x ] || echo bad $i; [ $((i % 4)) = 0 ] && sleep 0.00$((i % 7)); done; echo end $i ${{#x}}"))
            };
            let pids: Vec<u32> = s.with(|m, _| (0..3).map(|k| m.spawn(work(k)).unwrap()).collect());
            let (stop, rests, amid, frozen) = (AtomicBool::new(false), AtomicU64::new(0), AtomicU64::new(0), AtomicBool::new(false));
            let mut keep = vec![];
            let mut backs = 0;
            std::thread::scope(|sc| {
                for _ in 0..2 {
                    sc.spawn(|| {
                        while !stop.load(Relaxed) {
                            let f = frozen.load(Relaxed);
                            if s.rest() {
                                rests.fetch_add(1, Relaxed);
                                amid.fetch_add((f && frozen.load(Relaxed)) as u64, Relaxed);
                            }
                            std::thread::sleep(Duration::from_micros(30));
                        }
                    });
                }
                for i in 0..400 {
                    std::thread::sleep(Duration::from_micros(500 + i * 37 % 2500));
                    if !torn {
                        s.freeze();
                    }
                    frozen.store(true, Relaxed);
                    let copy = s.with(|m, _| m.clone());
                    std::thread::sleep(Duration::from_micros(i * 13 % 200));
                    if i % 40 == 7 {
                        let h = snap::sum(&copy);
                        keep.push((copy, h));
                    } else if i % 40 == 27 && !torn {
                        let mut back = unsafe { crate::twin(&keep.last().unwrap().0) };
                        drop(s.with(|m, c| {
                            c.adopt(m, &mut back);
                            std::mem::replace(m, back)
                        }));
                        backs += 1;
                    }
                    frozen.store(false, Relaxed);
                    if !torn {
                        s.thaw();
                    }
                }
                stop.store(true, Relaxed);
            });
            let same = keep.iter().filter(|(m, h)| snap::sum(m) == *h).count();
            // The copies and the original come to the same end.
            let copies = keep.len();
            let all: Vec<Arc<Smp>> = keep.into_iter().map(|(m, _)| new(&m, 1, n)).chain([s]).collect();
            let mut right = 0;
            let t = Instant::now();
            for (i, s) in all.iter().enumerate() {
                for (k, e) in snap::ends(s, &pids).into_iter().enumerate() {
                    if e.0 == Some(0) && e.1 == b"end 250 642\n" {
                        right += 1;
                    } else {
                        println!(
                            "machine {i} of {}, process {k}, after {:.1} s: {:?} {:?}",
                            all.len(),
                            t.elapsed().as_secs_f64(),
                            e.0,
                            String::from_utf8_lossy(&e.1)
                        );
                        println!("{}", s.show());
                    }
                }
            }
            let (rests, amid) = (rests.into_inner(), amid.into_inner());
            done(same == copies && right == all.len() * 3 && amid > 20, format!("{rests} rests, {amid} of them while a copy was taken, {backs} returns; {same} of {copies} copies unchanged; {right} of {} processes came to the right end in {:.0} s", all.len() * 3, t.elapsed().as_secs_f64()));
        }
        w => panic!("rest {w}?"),
    }
}
