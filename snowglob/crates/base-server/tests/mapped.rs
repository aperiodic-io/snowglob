//! What a machine's confined processes map costs the host memory: page tables, records of mappings, lists in our kernel. A guest
//! decides how much, by reading memory that it never wrote, so it needs a limit. Each case runs in a kernel process of its own.
#![cfg(feature = "native")]
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use snowglob_flurry::host::Layout;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// Pages of the machine: 64 MB.
const LIMIT: usize = 16384;
/// What may be taken beyond that: 32 MB for mappings and a quarter more that is about to go, an eighth of it more for each CPU's own process at work (4 CPUs), and what 64
/// processes cost that map nothing. KiB.
const MOST: u64 = (40 + 16 + 64) << 10;

fn field(path: &str, key: &str) -> u64 {
    let s = std::fs::read_to_string(path).unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok()).unwrap_or(0)
}
/// What the confined processes have, from the host: page tables and mappings, in bytes by our prices. Ours must never be less.
fn real() -> [u64; 2] {
    let (me, mut n) = (std::process::id(), [0; 2]);
    let all: Vec<(u32, u32)> = std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .map(|p: u32| (p, field(&format!("/proc/{p}/status"), "PPid:") as u32))
        .collect();
    for (p, up) in &all {
        if *up != me && !all.iter().any(|(q, u)| q == up && *u == me) {
            continue;
        }
        // Without what each has of its own: our code and stacks, below 64 KB and beyond the guest's addresses.
        let maps = std::fs::read_to_string(format!("/proc/{p}/maps")).unwrap_or_default();
        let guest = maps.lines().filter(|l| {
            l.contains("memfd:")
                && u64::from_str_radix(l.split('-').next().unwrap(), 16).is_ok_and(|a| (0x10000..snowglob_flurry::VA_LIMIT).contains(&a))
        });
        let tables = (field(&format!("/proc/{p}/status"), "VmPTE:") << 10).saturating_sub(OWN_TABLES);
        n[0] += tables;
        n[1] += guest.count() as u64 * native::weigh::MAPPING;
    }
    n
}
/// Tables of a confined process in which no guest has anything mapped, at most.
const OWN_TABLES: u64 = 128 << 10;
fn program(way: &str) -> Spawn {
    let argv = ["/g", way].iter().map(|s| s.as_bytes().to_vec()).collect();
    let (stdin, stdout, stderr) = (Io::Null, Io::Pipe, Io::Pipe);
    Spawn { argv, env: vec![], cwd: b"/".to_vec(), uid: 0, gid: 0, groups: vec![], stdin, stdout, stderr, tty: false }
}
/// How late a timer of 10 ms is beside a guest that keeps its machine at the limit: in that machine, and in another one.
/// cargo test ... --test mapped late -- --ignored --nocapture
#[test]
#[ignore = "a measurement"]
fn late() {
    let Ok(way) = std::env::var("BESIDE") else {
        for way in ["nothing", "looks", "single", "rest", "heirs", "punch"] {
            let mut c = Command::new(std::env::current_exe().unwrap());
            let out = c.args(["--exact", "late", "--ignored", "--nocapture"]).env("BESIDE", way).stderr(Stdio::null()).output().unwrap();
            String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.find("BESIDE").map(|i| &l[i..])).for_each(|l| println!("{l}"));
        }
        return;
    };
    native::NCPU.store(4, Relaxed);
    native::PLAN_FORK.store(2, Relaxed);
    native::start();
    let (bad, other) = (Smp::new(machine(&way), 4, None), Smp::new(machine("timer"), 4, None));
    other.start();
    bad.with(|m, _| m.spawn(program("timer"))).unwrap();
    let listen = |s: &Smp| {
        let mut out = vec![];
        s.drive_for(20_000_000_000, |_, e| {
            if let Event::Output { data, .. } = e {
                out.extend_from_slice(data);
            }
            String::from_utf8_lossy(&out).contains(" us\n")
        });
        String::from_utf8_lossy(&out).lines().find(|l| l.contains("late")).unwrap_or("late: no answer in 20 s").to_string()
    };
    std::thread::scope(|s| {
        let a = s.spawn(|| listen(&bad));
        println!("BESIDE {way:<8} another machine: {}", listen(&other));
        println!("BESIDE {way:<8} the same machine: {}", a.join().unwrap());
    });
    // SAFETY: as below.
    unsafe { libc::_exit(0) }
}
/// Page tables of all processes of the host, all records in its kernel, and our own heap, KiB. The machine's frames are in shared memory and
/// not in here. The first two are what the machine really costs, and whatever else happens on the host.
fn taken() -> [u64; 3] {
    [field("/proc/meminfo", "PageTables:"), field("/proc/meminfo", "SUnreclaim:"), field("/proc/self/status", "RssAnon:")]
}
fn guest() -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("snowglob-mapped-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mapped/guest.c");
    let exe = dir.join("g");
    assert!(Command::new("gcc").args(["-O2", "-static", "-w", src, "-o"]).arg(&exe).status().unwrap().success());
    let b = std::fs::read(&exe).unwrap();
    std::fs::remove_dir_all(dir).ok();
    b
}
fn machine(way: &str) -> Machine {
    let mut fs = snowglob_fs::Fs::new();
    let c = snowglob_fs::Cred::root();
    let i = fs.create(snowglob_fs::ROOT, b"g", 0o755, &c).unwrap();
    fs.write_at(i, 0, &guest()).unwrap();
    fs.mkdir(snowglob_fs::ROOT, b"tmp", 0o1777, &c).unwrap();
    let cfg = Config {
        hostname: "m".into(),
        mem_limit_frames: if way == "laps" { 4 * LIMIT } else { LIMIT },
        max_procs: 64,
        seed: [7; 32],
        wall_ns: 1_750_000_000_000_000_000,
    };
    let mut m = Machine::new(fs, cfg);
    m.spawn(program(way)).unwrap();
    m
}
#[test]
#[ignore = "one case, started by the test below"]
fn one() {
    let (way, cpus) = (std::env::var("WAY").unwrap(), 4);
    native::NCPU.store(cpus as u64, Relaxed);
    native::PLAN_FORK.store(2, Relaxed);
    native::start();
    // One machine, or several for the limit of the tenant.
    let m = machine(&way);
    let many = std::env::var("MANY").ok().and_then(|n| n.parse().ok()).unwrap_or(12);
    let mut more: Vec<_> =
        (1..if way == "lone" { many } else { 1 }).map(|_| Smp::new(unsafe { snowglob_flake::at_rest(|| m.clone()) }, cpus, None)).collect();
    let s = Smp::new(m, cpus, None);
    let mut kept = vec![];
    let (t, before, mut most, mut count, mut own) = (Instant::now(), taken(), [0; 3], 0, 0);
    let (mut looked, mut less) = (0, String::new());
    let time = Duration::from_secs(if way == "laps" { 16 } else { 8 });
    // "cuts" has an end of its own, its 67,000 calls, which took 7 s on one host and 40 s on another: it goes on while calls are
    // made and gives up only once the machine has made none in 20 s. The others look for as long as `time`.
    let (mut calls, mut moved) = (0, Instant::now());
    let going = |calls: &mut u64, moved: &mut Instant| {
        if way != "cuts" {
            return t.elapsed() < time;
        }
        let now = s.with(|m, _| m.usage().syscalls);
        if now != *calls {
            (*calls, *moved) = (now, Instant::now());
        }
        moved.elapsed() < Duration::from_secs(20)
    };
    s.start();
    more.iter().for_each(|s| drop(s.start()));
    let (mut out, mut end) = (vec![], false);
    while !end && going(&mut calls, &mut moved) {
        s.drive_for(50_000_000, |_, e| {
            match e {
                Event::Output { data, .. } => out.extend_from_slice(data),
                Event::Exit { .. } => end = true,
                _ => {}
            }
            end
        });
        let now = taken();
        (0..3).for_each(|i| most[i] = most[i].max(now[i].saturating_sub(before[i])));
        count = count.max(native::weigh::all());
        if std::env::var("LOUD").is_ok() {
            let d: Vec<_> = (0..3).map(|i| now[i].saturating_sub(before[i]) >> 10).collect();
            println!(
                "{:.1} s: tables, slab, heap {d:?} MB, counted {} MB, {calls} calls",
                t.elapsed().as_secs_f64(),
                native::weigh::all() >> 20
            );
        }
        if way == "lone" {
            more.iter().for_each(|s| _ = s.drive_for(20_000_000, |_, _| false));
        }
        if way == "laps" && !out.is_empty() && more.len() < many {
            // Copies of a machine that has all of it mapped already, one after the other.
            s.freeze();
            let c = Smp::new(s.with(|m, _| m.clone()), cpus, None);
            s.thaw();
            drop(c.start());
            if std::env::var("SLEEP").is_ok() {
                // Asleep as soon as it has much: it keeps that, and nothing of it runs any more.
                c.drive_for(150_000_000, |_, _| false);
                c.freeze();
            }
            more.push(c);
        }
        if way == "sparse" && !out.is_empty() && kept.len() < 60 {
            // A snapshot, and a process prepared for the return to it.
            s.freeze();
            let mut m = s.with(|m, _| m.clone());
            s.thaw();
            unsafe { snowglob_flake::at_rest(|| m.expect_return()) };
            kept.push(m);
        }
        // While nothing changes: the count before and after must be the same.
        let c = native::weigh::all();
        let r = real();
        own = own.max(((r[0] + r[1]) >> 10) + now[2].saturating_sub(before[2]));
        let r = r[0] + r[1];
        if native::weigh::all() == c && looked < 40 {
            looked += 1;
            if r > c {
                less = format!("COUNTED {c} bytes, but there are {r}; ");
            }
        }
        // A host that runs out of memory shows nothing any more.
        if own.max(most.iter().sum()) > 1500 << 10 {
            break;
        }
    }
    let frames = s.with(|m, _| m.usage().mem_frames as u64) * 4;
    let [tables, slab, heap] = most;
    println!(
        "MAPPED {way}: {own} KiB of its own, {} KiB on the host = tables {tables} + slab {slab} + heap {heap}; frames {frames}; counted {}, at most {}; {less}{looked} looks; emptied {}; {:.1} s; {:?}",
        tables + slab + heap,
        native::weigh::all() >> 10,
        count >> 10,
        native::STATS.emptied.load(Relaxed),
        t.elapsed().as_secs_f64(),
        String::from_utf8_lossy(&out).trim()
    );
    // SAFETY: the guests are still at work, and nothing here is worth an orderly end.
    unsafe { libc::_exit(0) }
}
/// What the case took at most, in KiB, and all it said: what its own processes have by our prices, and the rise on the whole host. The second
/// sees what nobody thought of, and all others on the host as well: so it counts if it is above `most` five times in a row. What the
/// case itself does it does each time, and what its own processes have counts at once.
fn run(way: &str, env: &[(&str, &str)], most: u64) -> ([u64; 2], String) {
    let mut tries = 0;
    loop {
        tries += 1;
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.args(["--exact", "one", "--ignored", "--nocapture"]).env("WAY", way).envs(env.iter().copied()).stdin(Stdio::null());
        let out = c.output().unwrap();
        let out = String::from_utf8_lossy(&out.stdout);
        let l = out.lines().find_map(|l| l.find("MAPPED").map(|i| l[i..].to_string())).unwrap_or_else(|| panic!("{way}: no result: {out}"));
        let n = |i| l.split_whitespace().nth(i).unwrap().parse::<u64>().unwrap();
        let (own, host) = (n(2), n(7));
        if own > most || host <= most || tries == 5 {
            return ([own, host], l);
        }
        println!("once more, as the host's figures are those of all its processes: {l}");
    }
}
#[test]
fn what_is_mapped_has_a_limit() {
    let mut bad = vec![];
    for way in ["looks", "single", "rest", "heirs", "punch"] {
        let (n, l) = run(way, &[], MOST);
        println!("{l}");
        if n.iter().any(|n| *n > MOST) || l.contains("COUNTED") || !l.contains("started") && way != "heirs" {
            bad.push(l);
        }
    }
    let (n, l) = run("pace", &[], MOST);
    println!("{l}");
    if n.iter().any(|n| *n > MOST) || !l.contains("ok pace") {
        bad.push(l);
    }
    assert!(bad.is_empty(), "more than {MOST} KiB, or nothing ran:\n{}", bad.join("\n"));
}
/// The same with other limits, which only a build for tests can have, and the controls without any.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn other_limits_hold_and_without_them_it_is_noticed() {
    let mut bad = vec![];
    // Twice what a tenant's machines have for mappings, and a quarter of it for snapshots. 64 MB are what this measures of the rest.
    for (way, mb, most) in [("lone", "128", 256 + 64), ("sparse", "256", 64 + 32 + 64)] {
        let (n, l) = run(way, &[("PK_MAPPED", mb)], most << 10);
        println!("{l}");
        if n.iter().any(|n| *n > most << 10) || l.contains("COUNTED") || !l.contains("started") {
            bad.push(l);
        }
        let (n, l) = run(way, &[("PK_WEIGHTLESS", "1")], 0);
        println!("without: {l}");
        assert!(n.iter().all(|n| *n > (2 * most) << 10), "the control found nothing: {l}");
    }
    // Copies that each stay below their own limit, while the one thread that empties the processes of all waits a second before each: the
    // total must not depend on how fast it is. 128 MB, and a quarter more that waits to go; before, 709.
    for asleep in [&[][..], &[("SLEEP", "1")]] {
        let (_, l) = run("laps", &[&[("PK_MAPPED", "128"), ("PK_TARDY", "1000"), ("MANY", "40")], asleep].concat(), u64::MAX);
        println!("{l}");
        let most: u64 = l.split("at most ").nth(1).and_then(|l| l.split(';').next()?.parse().ok()).unwrap();
        if most > 192 << 10 || l.contains("COUNTED") || !l.contains("mapped\"") {
            bad.push(l);
        }
    }
    // The control: without the limit the same measurement must find it.
    for way in ["looks", "rest", "heirs"] {
        let (n, l) = run(way, &[("PK_WEIGHTLESS", "1")], 0);
        println!("without: {l}");
        assert!(n.iter().all(|n| *n > 4 * MOST), "the control found nothing: {l}");
    }
    assert!(bad.is_empty(), "too much, or nothing ran:\n{}", bad.join("\n"));
}
/// Programs that share much memory and have reason to: nobody loses anything.
#[test]
fn an_honest_program_does_not_notice() {
    let (_, l) = run("honest", &[], u64::MAX);
    println!("{l}");
    assert!(l.contains("ok honest") && l.contains("emptied 0;"), "{l}");
}
/// The host gives a process 65,530 mappings, and ends one of ours that needs more. Linux refuses the call, and so do we.
#[test]
fn a_program_that_cuts_its_memory_to_pieces_lives() {
    let (_, l) = run("cuts", &[], u64::MAX);
    println!("{l}");
    assert!(l.contains("ok cuts") && l.contains("then refused"), "{l}");
}
