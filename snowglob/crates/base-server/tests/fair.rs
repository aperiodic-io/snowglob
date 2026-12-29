//! Who gets the CPUs when there are not enough? A thread that woke up must be quick, and nobody may live on that: see
//! crystal/src/queue.rs. Each case runs in a kernel process of its own.
#![cfg(feature = "native")]
#[path = "../../not_run.rs"]
mod not_run;
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;

fn guest() -> Vec<u8> {
    let exe = std::env::temp_dir().join(format!("snowglob-fair-{}", std::process::id()));
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fair/guest.c");
    assert!(Command::new("gcc").args(["-O2", "-static", "-w", "-pthread", src, "-o"]).arg(&exe).status().unwrap().success());
    let b = std::fs::read(&exe).unwrap();
    std::fs::remove_file(exe).ok();
    b
}
#[test]
#[ignore = "one case, started by the test below"]
fn one() {
    let way = std::env::var("WAY").unwrap();
    let cpus: usize = std::env::var("CPUS").unwrap().parse().unwrap();
    native::NCPU.store(cpus as u64, Relaxed);
    native::start();
    let mut fs = snowglob_fs::Fs::new();
    let i = fs.create(snowglob_fs::ROOT, b"g", 0o755, &snowglob_fs::Cred::root()).unwrap();
    fs.write_at(i, 0, &guest()).unwrap();
    let cfg = Config { hostname: "m".into(), mem_limit_frames: 65536, max_procs: 64, seed: [7; 32], wall_ns: 1_750_000_000_000_000_000 };
    let mut m = Machine::new(fs, cfg);
    let argv = vec![b"/g".to_vec(), way.into_bytes()];
    let (stdin, stdout, stderr) = (Io::Null, Io::Pipe, Io::Pipe);
    m.spawn(Spawn { argv, env: vec![], cwd: b"/".to_vec(), uid: 0, gid: 0, groups: vec![], stdin, stdout, stderr, tty: false }).unwrap();
    let s = Smp::new(m, cpus, None);
    s.start();
    let mut out = vec![];
    // It ends when its programs have computed 12 s together, however long the host takes for that.
    s.drive_for(120_000_000_000, |_, e| {
        if let Event::Output { data, .. } = e {
            out.extend_from_slice(data);
        }
        matches!(e, Event::Exit { .. })
    });
    println!("FAIR {}", String::from_utf8_lossy(&out).trim());
    // SAFETY: nothing here is worth an orderly end.
    unsafe { libc::_exit(0) }
}
/// Order 0 is ours, 1 in turn, 2 whoever wakes first.
fn run(way: &str, order: u8) -> String {
    run_on(4, way, order)
}
fn run_on(cpus: usize, way: &str, order: u8) -> String {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "one", "--ignored", "--nocapture"])
        .env("WAY", way)
        .env("PK_FIFO", order.to_string())
        .env("CPUS", cpus.to_string())
        .stdin(Stdio::null());
    let out = String::from_utf8_lossy(&c.output().unwrap().stdout).into_owned();
    let l = out.lines().find_map(|l| l.find("FAIR").map(|i| l[i + 5..].to_string())).unwrap_or_else(|| panic!("{way}: no result: {out}"));
    println!("{way:<6} order {order}, {cpus} CPUs: {l}");
    l
}
fn after(l: &str, what: &str) -> f64 {
    l.split(what)
        .nth(1)
        .and_then(|s| s.split_whitespace().next()?.trim_end_matches(';').parse().ok())
        .unwrap_or_else(|| panic!("no {what:?} in {l:?}"))
}
/// What the one that got least got of its share.
fn least(l: &str) -> f64 {
    after(l, "least ") / after(l, "share ")
}
/// One test, as the cases would take the CPUs from each other.
#[test]
fn quick_for_who_wakes_and_fair_to_all() {
    // All its numbers are shares of 4 CPUs.
    let cpus = std::thread::available_parallelism().unwrap().get();
    if cpus < 4 {
        return not_run::not_run(&format!("needs 4 CPUs, and there are {cpus}"));
    }
    // A timer beside 20 that compute, late by what they computed since it was due. Linux: 2.8 ms at p99.
    assert!(after(&run("timer", 0), "p99 ") < 6400.0);
    assert!(least(&run("none", 0)) > 0.8);
    // Sleeps 0.1 ms of every 2 and has no more than the others for it. Linux: 1,309 ms of 1,200.
    let l = run("cheat", 0);
    assert!(after(&l, "others ") < 1.25 * after(&l, "share ") && least(&l) > 0.75, "{l}");
    // Exec from a second thread gives that one the number of the first, but no new clock.
    let l = run("swap", 0);
    assert!(after(&l, "others ") > 0.3 * after(&l, "share ") && after(&l, "others ") < 1.08 * after(&l, "share "), "{l}");
    // Four pairs that wake each other for ever, and one that starts others for ever: the rest goes on.
    assert!(least(&run("pairs", 0)) > 0.75);
    let l = run("spawn", 0);
    assert!(least(&l) > 0.5, "{l}");
    // What short programs used is known to who waited for them.
    let (said, told) = (after(&l, "said "), after(&l, "told "));
    assert!(said > 1000.0 && told > 0.97 * said, "time was lost when they ended: {l}");
}
/// The controls of the test above, with other orders of the queue.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn other_orders_are_late_or_unfair() {
    let cpus = std::thread::available_parallelism().unwrap().get();
    if cpus < 4 {
        return not_run::not_run(&format!("needs 4 CPUs, and there are {cpus}"));
    }
    assert!(after(&run("timer", 1), "p99 ") > 6400.0, "the control: in turn it is late, or this measures nothing");
    // On one CPU: there only the queue says who comes next. With several, a busy host wakes their threads late, and whoever lives on being woken
    // gains less than on a quiet one.
    for way in ["pairs", "cheat"] {
        let (ours, first) = (run_on(1, way, 0), run_on(1, way, 2));
        assert!(least(&ours) > 0.75, "{ours}");
        assert!(least(&first) < 0.4, "the control: whoever woke is always first, and the others get their share? {first}");
    }
}
