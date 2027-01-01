//! A guest on several CPUs. `pk run ROOT CPUS -- argv...`, `pk bench CASE...`
mod bench;
mod cr;
mod crash;
mod damage;
mod handed;
mod hoard;
mod jobs;
mod late;
mod lives;
mod output;
mod panics;
mod pause;
mod prof;
mod rest;
mod returns;
mod secrets;
mod snap;
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use snowglob_flurry::host::Layout;
use snowglob_flurry::host::{self as native, STATS};
use std::io::Write;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Copy a machine that no CPU has.
///
/// # Safety
/// No guest of `m` may run or begin while the copy is made.
pub(crate) unsafe fn twin(m: &Machine) -> Machine {
    // SAFETY: the caller keeps every guest of `m` out for the copy.
    unsafe { snowglob_flake::at_rest(|| m.clone()) }
}
fn load_dir(fs: &mut snowglob_fs::Fs, host: &std::path::Path, to: snowglob_fs::Ino, top: bool) {
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    // An ordinary user cannot read everything: such files are there, but empty.
    let Ok(d) = std::fs::read_dir(host) else { return eprintln!("cannot read {}", host.display()) };
    let mut v: Vec<_> = d.map(|e| e.unwrap()).collect();
    v.sort_by_key(|e| e.file_name());
    for e in v {
        let (n, md) = (e.file_name(), e.metadata().unwrap());
        let (n, ty) = (n.as_bytes(), md.file_type());
        if top && [&b"proc"[..], b"sys", b"dev"].contains(&n) {
            continue;
        }
        let root = snowglob_fs::Cred::root();
        let ino = if ty.is_symlink() {
            fs.symlink(to, n, std::fs::read_link(e.path()).unwrap().as_os_str().as_bytes(), &root).unwrap();
            continue;
        } else if ty.is_dir() {
            let d = fs.mkdir(to, n, md.mode() & 0o7777, &root).unwrap();
            load_dir(fs, &e.path(), d, false);
            d
        } else if ty.is_file() {
            let f = fs.create(to, n, md.mode() & 0o7777, &root).unwrap();
            let b = std::fs::read(e.path()).unwrap_or_else(|x| {
                eprintln!("{}: {x}", e.path().display());
                vec![]
            });
            if !b.is_empty() {
                fs.write_at(f, 0, &b).unwrap();
            }
            f
        } else {
            continue;
        };
        fs.chown(ino, Some(md.uid()), Some(md.gid()), &root).unwrap();
        fs.chmod(ino, md.mode() & 0o7777, &root).unwrap();
        let _ = fs.utimens(ino, snowglob_fs::SetTime::Omit, snowglob_fs::SetTime::At(md.mtime() * 1_000_000_000), &root);
    }
}
pub fn image(root: &str) -> Machine {
    let mb = std::env::var("PK_MB").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(4096);
    image_of(root, mb * 256, std::env::var("PK_PROCS").ok().and_then(|v| v.parse().ok()).unwrap_or(512))
}
pub fn image_of(root: &str, mem_limit_frames: usize, max_procs: usize) -> Machine {
    let wall_ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
    let conf = Config { hostname: "pk".into(), mem_limit_frames, max_procs, seed: [7; 32], wall_ns };
    let mut fs = snowglob_fs::Fs::new();
    fs.set_time(wall_ns as i64);
    load_dir(&mut fs, root.as_ref(), snowglob_fs::ROOT, true);
    Machine::new(fs, conf)
}
pub const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
pub fn spec(argv: &[String], uid: u32) -> Spawn {
    let env = [format!("PATH={PATH}"), "HOME=/tmp".into(), "PGUSER=postgres".into()];
    Spawn {
        argv: argv.iter().map(|a| a.as_bytes().to_vec()).collect(),
        env: env.map(|e| e.into_bytes()).to_vec(),
        cwd: b"/tmp".to_vec(),
        uid,
        gid: uid,
        groups: vec![uid],
        stdin: Io::Null,
        stdout: Io::Pipe,
        stderr: Io::Pipe,
        tty: false,
    }
}
/// Run a command to its end: status, output, ms.
pub fn exec(s: &Smp, sp: Spawn, show: bool) -> (i32, Vec<u8>, f64) {
    let t = Instant::now();
    let pid = s.with(|m, _| m.spawn(sp)).expect("spawn");
    let (mut out, mut st) = (Vec::new(), -1);
    let ok = s.drive(|_, e| match e {
        Event::Output { data, .. } => {
            if show {
                std::io::stdout().write_all(data).unwrap();
            }
            out.extend_from_slice(data);
            false
        }
        Event::Exit { pid: p, status, .. } if *p == pid => {
            st = *status;
            true
        }
        _ => false,
    });
    if !ok {
        eprintln!("nothing can run any more:\n{}", s.show());
    }
    (st, out, t.elapsed().as_secs_f64() * 1e3)
}
pub fn stats(s: &Smp) -> Vec<(&'static str, u64)> {
    STATS.all().into_iter().chain(s.times.all()).collect()
}
pub fn line(new: &[(&str, u64)], old: &[(&str, u64)]) -> String {
    new.iter().zip(old).filter(|(a, b)| a.1 > b.1).map(|(a, b)| format!("{}={}", a.0, a.1 - b.1)).collect::<Vec<_>>().join(" ")
}
pub fn smp(m: Machine, n: usize) -> (Arc<Smp>, Vec<std::thread::JoinHandle<()>>) {
    let s = Smp::new(m, n, None);
    let t = s.start();
    (s, t)
}
/// grow ROOT: holes are used before new memory, and what is free goes back to the host while the machine lives. Control: PK_NOTRIM=1.
fn grow(root: &str) {
    native::NCPU.store(4, Relaxed);
    let m = image(root);
    let held = || {
        // SAFETY: our own file.
        unsafe {
            let mut st: libc::stat = std::mem::zeroed();
            assert_eq!(libc::fstat(snowglob_flake::arena_fd(), &mut st), 0);
            (st.st_blocks as u64 * 512 / 4096) as usize
        }
    };
    let (s, t) = smp(m, 4);
    let start = held();
    let (mut most, mut left) = (0, vec![]);
    for _ in 0..6 {
        // Files of a page each between files of many, and only some go: the rest is full of holes.
        let c = "cd /tmp; for i in 1 2 3 4; do (for j in $(seq 60); do dd if=/dev/zero of=a$i.$j bs=4096 count=1; dd if=/dev/zero of=b$i.$j bs=65536 count=16; done 2>/dev/null; rm -f b$i.*) & done; wait; rm -f a?.*";
        assert_eq!(exec(&s, spec(&["sh", "-c", c].map(String::from), 0), false).0, 0);
        most = most.max(held());
        std::thread::sleep(std::time::Duration::from_millis(900));
        left.push(held());
    }
    s.finish(t);
    let ok = most < start + 80_000 && left.iter().all(|&l| l < start + 26_000);
    println!("{} grow: pages of the host at the start {start}, at most {most}, after each round {left:?}", if ok { "ok" } else { "WRONG" });
    std::process::exit(!ok as i32);
}
/// unread ROOT: a machine whose memory is read when somebody looks, and one page of it cannot be. The machine ends, and nothing
/// that was made from zeros comes out; the one beside it goes on. The same for a guest in a long sleep, whose process is prepared
/// while nothing runs: it must not get pages that nobody has read yet, not even where all of them can be. Control: PK_READON=1.
fn unread(root: &str) {
    use snowglob_flake::{cold::Source, Frame, PAGE_SIZE};
    use std::collections::HashMap;
    struct Pages(usize);
    impl Source for Pages {
        fn read(&self, key: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
            to.fill(b'A');
            key as usize != self.0
        }
    }
    #[derive(Default)]
    struct Kept(HashMap<u64, Frame>, u64, Vec<Frame>);
    impl snowglob_fs::PageSink for Kept {
        fn page(&mut self, f: &Frame) -> u64 {
            let mut p = [0; PAGE_SIZE];
            assert!(f.peek(&mut p), "a page of an image could not be read");
            if p.iter().all(|&b| b == b'A') {
                self.1 += 1;
                return 1 << 62 | (self.1 - 1);
            }
            self.0.insert(self.0.len() as u64, f.clone());
            self.0.len() as u64 - 1
        }
    }
    impl snowglob_fs::PageSource for Kept {
        fn page(&mut self, id: u64) -> Option<Frame> {
            if id >> 62 == 1 {
                self.2.get(id as usize & 0xffff).cloned()
            } else {
                self.0.get(&id).cloned()
            }
        }
    }
    native::NCPU.store(4, Relaxed);
    let m = image(root);
    let (mut bad, mut told, mut whole) = (0, 0, 0);
    for (how, nap) in [("write", "1000"), ("sum", "1000"), ("write", "300000"), ("sum", "300000")] {
        let (s, t) = smp(unsafe { twin(&m) }, 4);
        let pid = s.with(|m, _| m.spawn(spec(&["evil", "tell", how, nap].map(String::from), 0))).unwrap();
        s.drive(|_, e| matches!(e, Event::Output { data, .. } if data.ends_with(b"ready\n")));
        let (mut kept, mut rec) = (Kept::default(), vec![]);
        s.freeze();
        s.with(|m, _| m.encode(None, &mut rec, &mut kept));
        s.thaw();
        s.finish(t);
        assert_eq!(kept.1, 64, "pages of the guest");
        // 64: all can be read.
        for k in (0..=64).step_by(4) {
            let from: Arc<dyn Source> = Arc::new(Pages(k));
            kept.2 = Frame::cold(&from, &(0..64).collect::<Vec<_>>());
            let m = Machine::decode(None, &rec, &mut kept).unwrap();
            kept.2.clear();
            let (s, t) = smp(m, 4);
            s.with(|m, _| m.spawn(spec(&["/usr/bin/env", "touch", "/tmp/go"].map(String::from), 0))).unwrap();
            let (mut out, mut end) = (vec![], None);
            s.drive_for(5_000_000_000, |_, e| match e {
                Event::Output { pid: p, data, .. } if *p == pid => {
                    out.extend_from_slice(data);
                    false
                }
                Event::Exit { pid: p, status, .. } if *p == pid => {
                    end = Some(*status);
                    true
                }
                _ => false,
            });
            let zeros = out.iter().filter(|&&b| b != b'A').count();
            told += zeros;
            let all = if how == "write" { 64 * PAGE_SIZE } else { 64 };
            let right = if k == 64 { !s.lost() && end == Some(0) && out.len() == all } else { s.lost() && end.is_none() };
            whole += (k == 64 && right) as usize;
            if !right || zeros > 0 {
                bad += 1;
                println!(
                    "  {how} after naps of {nap} us, page {k}: ended for it {}, exit {end:?}, {} bytes, {zeros} of them wrong",
                    s.lost(),
                    out.len()
                );
            }
            s.finish(t);
        }
    }
    println!(
        "{} unread: {bad} of 68 runs not as they should be, {told} wrong bytes came out, {whole} of 4 without a bad page went through",
        if bad == 0 { "ok" } else { "WRONG" }
    );
}
/// leak ROOT: do pages come back when snapshots and machines go, whichever host thread lets go of them?
fn leak(root: &str) {
    native::NCPU.store(2, Relaxed);
    let m = image(root);
    let live = || snowglob_flake::arena_stats().0;
    let mut seen = vec![];
    for _ in 0..4 {
        let (s, t) = smp(unsafe { twin(&m) }, 2);
        let mut old = vec![];
        for _ in 0..4 {
            s.freeze();
            old.push(s.with(|m, _| m.clone()));
            s.thaw();
            assert_eq!(exec(&s, spec(&["dd", "if=/dev/zero", "of=/tmp/f", "bs=1M", "count=20"].map(String::from), 0), false).0, 0);
        }
        drop(old);
        s.finish(t);
        seen.push(live());
    }
    let more = seen[3].saturating_sub(seen[1]);
    println!("{} leak: live pages after each machine {seen:?}", if more < 1000 { "ok" } else { "WRONG" });
}
/// hostdrop ROOT CPUS: the host replaces pages that a guest reads, from the callback of `drive`. See `hostfile` in guest/evil.c.
/// `what`: hostfile (mapped) or hostread (read with calls).
fn hostdrop(root: &str, n: usize, what: &str) {
    native::NCPU.store(n as u64, Relaxed);
    let pages = if what == "hostread" { 8 } else { 64u64 };
    let page = |round: u64| (0..pages).flat_map(|j| [0xabcd << 48 | round << 16 | j; 512]).flat_map(u64::to_le_bytes).collect::<Vec<u8>>();
    let mut m = image(root);
    let cred = snowglob_fs::Cred::root();
    let tmp = m.fs().resolve(snowglob_fs::ROOT, b"/tmp", true, &cred).unwrap();
    let ino = m.fs_mut().create(tmp, b"hostfile", 0o644, &cred).unwrap();
    m.fs_mut().write_at(ino, 0, &page(0)).unwrap();
    let (s, t) = smp(m, n);
    watch(&s, 30);
    let pid = s.with(|m, _| m.spawn(spec(&["evil", what].map(String::from), 0))).unwrap();
    let (mut round, mut replaced) = (0, 0);
    // For hostread: when each write was finished, and all that the guest says.
    let (mut done, mut said) = (vec![0u64], String::new());
    // SAFETY: reads a counter.
    let tsc = || unsafe { std::arch::x86_64::_rdtsc() };
    // Before each round a copy of the files, made as a snapshot is, with the machine stopped. It shares the pages, so the next write has to
    // replace them, and that and the end of the copy happen in the callback, while the guest reads.
    let mut over = false;
    while !over {
        s.freeze();
        let mut old = Some(s.with(|m, _| m.fs().clone()));
        s.thaw();
        let more = s.drive(|m, e| match e {
            Event::Output { data, .. } => {
                if what == "hostread" {
                    said.push_str(&String::from_utf8_lossy(data));
                } else if data.len() > 9 {
                    print!("{}", String::from_utf8_lossy(data).trim_start_matches(['.', '\n']));
                }
                round += 1;
                m.fs_mut().write_at(ino, 0, &page(round & 0xffff_ffff)).unwrap();
                replaced += old.take().is_some() as u32;
                done.push(tsc());
                true
            }
            Event::Exit { pid: p, .. } => {
                over |= *p == pid;
                over
            }
            _ => false,
        });
        over |= !more;
    }
    println!("{} hostdrop: {replaced} of {round} rounds replaced shared pages", if replaced >= 20 { "ok" } else { "WRONG" });
    s.finish(t);
    if what != "hostread" {
        return;
    }
    // Our kernel holds its lock until this callback is over. So a read that began
    // after the write of round n was finished must find n or a later one. Two reads that differ prove nothing: the host may be late.
    let reads: Vec<(usize, u64)> = said
        .lines()
        .filter_map(|l| l.strip_prefix("read ")?.split_once(' '))
        .map(|(n, t)| (n.parse().unwrap(), t.parse().unwrap()))
        .collect();
    let is_old = |(n, t): &(usize, u64)| done.get(n + 1).is_some_and(|d| d < t);
    let old: Vec<_> = reads.iter().filter(|r| is_old(r)).map(|(n, t)| (n, t - done[n + 1])).collect();
    let back = reads.windows(2).filter(|w| w[1].0 < w[0].0).count();
    let late = reads.chunks(2).filter(|c| c.len() == 2 && c[0].0 < c[1].0 && !is_old(&c[0])).count();
    let ok = old.is_empty() && back == 0 && reads.len() >= 40 && said.contains("short 0");
    println!(
        "{} hostread: {} reads, {} old contents, {back} times back to older ones; the host was late {late} times; round and cycles too old {:?}",
        if ok { "ok" } else { "WRONG" },
        reads.len(),
        old.len(),
        &old[..old.len().min(5)]
    );
}
/// herd ROOT CPUS: threads that wake each other for nothing (PK_HERD=1) must not keep the host or other programs out.
fn herd(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(root), n);
    // Judged by progress, not by the clock: on a busy host of 4 CPUs the 100 programs took 13 s, here 2 s. A herd that keeps the
    // others out lets no step end at all (the control with PK_ROUNDS); one step of 20 s is caught as well.
    // Steps that ended, and when the last one did (ms since the start); the longest wait for one is said at the end.
    use std::sync::atomic::AtomicU64;
    static STEPS: AtomicU64 = AtomicU64::new(0);
    static LAST: AtomicU64 = AtomicU64::new(0);
    static LONGEST: AtomicU64 = AtomicU64::new(0);
    static T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let ms = || T0.get_or_init(Instant::now).elapsed().as_millis() as u64;
    ms();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(1));
        let since = ms().saturating_sub(LAST.load(Relaxed));
        if since > 20_000 {
            println!("WRONG herd: no step ended in 20 s, {} of 202 did", STEPS.load(Relaxed));
            std::process::exit(1);
        }
    });
    let step = move || {
        let now = ms();
        LONGEST.fetch_max(now - LAST.swap(now, Relaxed), Relaxed);
        STEPS.fetch_add(1, Relaxed)
    };
    let sh = |c: &str| spec(&["sh", "-c", c].map(String::from), 0);
    let pid = s.with(|m, _| m.spawn(sh("mkfifo /tmp/ff; for i in 1 2 3 4; do echo x > /tmp/ff & done; wait"))).unwrap();
    s.drive_for(300_000_000, |_, _| false);
    step();
    let mut worst = 0.0f64;
    for _ in 0..100 {
        let t = Instant::now();
        s.with(|_, _| ());
        worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
        step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Each program that ends says so: a line of output is a step.
    let (t0, pid2) =
        (Instant::now(), s.with(|m, _| m.spawn(sh("i=0; while [ $i -lt 100 ]; do /bin/true; i=$((i+1)); echo; done"))).expect("spawn"));
    let mut st = -1;
    s.drive(|_, e| match e {
        Event::Output { data, .. } => {
            data.iter().filter(|b| **b == b'\n').for_each(|_| _ = step());
            false
        }
        Event::Exit { pid: p, status, .. } if *p == pid2 => {
            st = *status;
            true
        }
        _ => false,
    });
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    step();
    let t0 = Instant::now();
    s.freeze();
    let stop = t0.elapsed().as_secs_f64() * 1e3;
    s.thaw();
    s.with(|m, _| m.kill(-(pid as i32), 9)).ok();
    println!(
        "{} herd: the host waited {worst:.2} ms at most, a stop took {stop:.2} ms, 100 other programs {ms:.0} ms, a step {} ms at most",
        if st == 0 && worst < 200.0 { "ok" } else { "WRONG" },
        LONGEST.load(Relaxed)
    );
    s.finish(t);
}
/// many ROOT CPUS MACHINES -- PROG...: the same program in so many machines at once; sums what they print, with the host's CPU time.
fn many(a: &[String]) {
    let (n, k): (usize, usize) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    let m = image(&a[1]);
    let all: Vec<_> = (0..k).map(|_| smp(unsafe { twin(&m) }, n)).collect();
    let cpu = || {
        [libc::RUSAGE_SELF].map(|w| {
            // SAFETY: a plain struct.
            let mut r: libc::rusage = unsafe { std::mem::zeroed() };
            unsafe { libc::getrusage(w, &mut r) };
            [r.ru_utime, r.ru_stime].map(|t| t.tv_sec as f64 + t.tv_usec as f64 / 1e6).iter().sum::<f64>()
        })[0]
    };
    // Workers are children of the zygote: their time is seen in what the whole host used.
    let host = || {
        std::fs::read_to_string("/proc/stat")
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .skip(1)
            .map(|x| x.parse::<f64>().unwrap())
            .enumerate()
            .filter(|x| x.0 != 3 && x.0 != 4 && x.0 < 8)
            .map(|x| x.1)
            .sum::<f64>()
            / 100.0
    };
    let (c0, h0, t) = (cpu(), host(), Instant::now());
    let out: Vec<_> = std::thread::scope(|s| {
        all.iter()
            .map(|x| s.spawn(|| exec(&x.0, spec(&a[5..], 0), false)))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect()
    });
    let (c, h, ms) = (cpu() - c0, host() - h0, t.elapsed().as_secs_f64());
    let (mut sum, mut late) = (0u64, 0u64);
    for o in &out {
        let v: Vec<u64> = String::from_utf8_lossy(&o.1).split_whitespace().filter_map(|x| x.parse().ok()).collect();
        assert!(o.0 == 0 && v.len() == 2, "{o:?}");
        (sum, late) = (sum + v[0], late + v[1]);
    }
    println!(
        "{k} machines, {ms:.1} s: {:.0} rounds/s, wake {} us late, CPUs busy {:.2}, of it our kernel {:.2}",
        sum as f64 / ms,
        late / k as u64,
        h / ms,
        c / ms
    );
    for (s, t) in all {
        s.finish(t);
    }
}
/// heir ROOT CPUS: guests wreck their confined processes and end; later processes, of the same machine and of others, must not notice.
fn heir(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let m = image(root);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(30));
        println!("WRONG heir: no end after 30 s");
        std::process::exit(1);
    });
    let run = |s: &Arc<Smp>, w: &str| {
        let r = exec(s, spec(&["evil", w, "marks"].map(String::from), 0), false);
        (r.0 == 0, String::from_utf8_lossy(&r.1).trim().replace('\n', " "))
    };
    let mut bad = 0;
    for round in 0..3 {
        let (a, at) = smp(unsafe { twin(&m) }, n);
        let mess = run(&a, "mess");
        let same = run(&a, "sane");
        a.finish(at);
        let (b, bt) = smp(unsafe { twin(&m) }, n);
        let other = run(&b, "sane");
        b.finish(bt);
        println!("  round {round}: {} | same machine: {} | another machine: {}", mess.1, same.1, other.1);
        bad += [mess.0, same.0, other.0].iter().filter(|x| !**x).count();
    }
    println!("{} heir: {bad} of 9 runs broken", if bad == 0 { "ok" } else { "WRONG" });
    std::process::exit((bad != 0) as i32);
}
/// whose ROOT CPUS: a program takes what a pool of small mappings gives out by mistake (see guest/own/poolstale.c). Beside it a process of the
/// same machine and one of another machine use memory and give it back: nothing of theirs may be found there, and nobody may write to theirs.
fn whose(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let m = image(root);
    let ((a, at), (b, bt)) = (smp(unsafe { twin(&m) }, n), smp(m, n));
    watch(&a, 60);
    let run = |s: &Arc<Smp>, w: [&str; 3]| {
        let r = exec(s, spec(&w.map(String::from), 0), false);
        (r.0 == 0, String::from_utf8_lossy(&r.1).trim().to_string())
    };
    let r = std::thread::scope(|t| {
        let other = t.spawn(|| run(&b, ["/own/poolstale", "machine", "7"]));
        std::thread::sleep(std::time::Duration::from_millis(300));
        [run(&a, ["/own/poolstale", "whose", "6"]), other.join().unwrap()]
    });
    a.finish(at);
    b.finish(bt);
    let ok = r.iter().all(|r| r.0);
    println!("{} whose: {} | another machine: {}", if ok { "ok" } else { "WRONG" }, r[0].1.replace('\n', ", beside it "), r[1].1);
    std::process::exit(!ok as i32);
}
/// estate ROOT CPUS: a machine opens a file and ends; later machines get the places of its processes and look for its contents there. Our side
/// looks as well, at all that a place consists of: control pages and commands. With PK_SPILL=1 our kernel leaves the file there, by mistake:
/// then the owner must see it, and nobody else.
fn estate(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    native::CHECK_WIPE.store(true, Relaxed);
    let m = image(root);
    let run = |w: &str| {
        let (s, t) = smp(unsafe { twin(&m) }, n);
        let r = exec(&s, spec(&["shared", w].map(String::from), 0), false);
        s.finish(t);
        if r.0 == 0 {
            String::from_utf8_lossy(&r.1).trim().parse::<u32>().ok()
        } else {
            None
        }
    };
    let (mut had, mut found, mut broken) = (0, 0, 0);
    for _ in 0..10 {
        match (run("leave"), run("seek")) {
            (Some(a), Some(b)) => (had, found) = (had + a, found + b),
            _ => broken += 1,
        }
    }
    let w = native::WIPED.each_ref().map(|w| w.load(Relaxed));
    let spilled = std::env::var_os("PK_SPILL").is_some();
    let ok = broken == 0 && (if spilled { had >= 100 } else { had == 0 }) && found == 0 && w[0] >= 20 && w[1..] == [0; 2];
    println!("{} estate: the owner saw its file there {had} times of 200, processes of later machines {found} times of 120, broken runs {broken}; in {} places before use, words left in control pages {}, commands {}", if ok { "ok" } else { "WRONG" }, w[0], w[1], w[2]);
    std::process::exit(!ok as i32);
}
/// greedy ROOT CPUS: one machine wants more processes than there are; it and an ordinary one beside it must go on.
fn greedy(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let m = image(root);
    let ((a, _at), (b, _bt)) = (smp(unsafe { twin(&m) }, n), smp(m, n));
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(30));
        println!("WRONG greedy: no end after 30 s");
        std::process::exit(1);
    });
    let sane = |s: &Arc<Smp>| {
        let r = exec(s, spec(&["evil", "sane"].map(String::from), 0), false);
        (r.0 == 0, String::from_utf8_lossy(&r.1).trim().replace('\n', " "))
    };
    let before = sane(&b);
    let r = std::thread::scope(|t| {
        let g = t.spawn(|| exec(&a, spec(&["evil", "greedy"].map(String::from), 0), false));
        std::thread::sleep(std::time::Duration::from_millis(700));
        let beside = sane(&b);
        (g.join().unwrap(), beside)
    });
    let after = (sane(&a), sane(&b));
    println!("  greedy: {:?} {}", r.0 .0, String::from_utf8_lossy(&r.0 .1).trim());
    println!("  the other: before {} | meanwhile {} | after {}", before.1, r.1 .1, after.1 .1);
    println!("  greedy one afterwards: {}", after.0 .1);
    let ok = before.0 && r.1 .0 && after.0 .0 && after.1 .0 && r.0 .0 == 0;
    println!("{} greedy", if ok { "ok" } else { "WRONG" });
    std::process::exit(!ok as i32);
}
/// crowd ROOT CPUS MACHINES FILES: our process may open so many files. So many machines that each want 200 processes, and an ordinary one beside them. Whom does it hit when the
/// host has no more? PK_NEW=1: the ordinary one is a new machine each time, without used processes of its own.
fn crowd(root: &str, n: usize, k: usize, files: u64) {
    let r = libc::rlimit { rlim_cur: files, rlim_max: files };
    // SAFETY: a plain struct. Before anything is started, so that our kernel sees this limit.
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &r) }, 0, "the host allows fewer files");
    native::know_files();
    native::NCPU.store(n as u64, Relaxed);
    let m = image(root);
    let (b, _bt) = smp(unsafe { twin(&m) }, n);
    let all: Vec<_> = (0..k).map(|_| smp(unsafe { twin(&m) }, n)).collect();
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(90));
        println!("WRONG crowd: no end after 90 s, {} confined processes", native::live());
        std::process::exit(1);
    });
    let new = std::env::var("PK_NEW").is_ok();
    let sane = || {
        let own = new.then(|| smp(unsafe { twin(&m) }, n));
        let r = exec(own.as_ref().map_or(&b, |o| &o.0), spec(&["evil", "sane"].map(String::from), 0), false);
        if let Some((s, t)) = own {
            s.finish(t);
        }
        // The verdict is ours: one of its programs may be ended when our kernel does not know the limit.
        (r.0 == 0, String::from_utf8_lossy(&r.1).trim().replace('\n', " ").replace("WRONG", "ended:"))
    };
    let (before, t0) = (sane(), Instant::now());
    let (most, stop) = (std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicBool::new(false));
    let (runs, ends) = std::thread::scope(|t| {
        t.spawn(|| {
            while !stop.load(Relaxed) {
                most.fetch_max(native::live(), Relaxed);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        let g: Vec<_> = all.iter().map(|a| t.spawn(|| exec(&a.0, spec(&["evil", "greedy"].map(String::from), 0), false))).collect();
        let mut runs = vec![];
        while g.iter().any(|g| !g.is_finished()) {
            // The machine is lost with its files if our kernel crashed: then nothing can be started any more.
            let r =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(sane)).unwrap_or((false, "nothing can be started any more".into()));
            let end = !r.0;
            runs.push(r);
            if end {
                break;
            }
        }
        let r: Vec<_> = g.into_iter().map(|g| g.join().map(|r| r.0)).collect();
        stop.store(true, Relaxed);
        (runs, r)
    });
    // A machine is lost if nothing runs in it any more. That its greedy program was ended is less, and has a reason of its own.
    let short: Vec<_> =
        ends.iter().filter(|r| !matches!(r, Ok(0))).map(|r| r.as_ref().map_or("a panic".into(), |c| c.to_string())).collect();
    let goes_on = |a: &Smp| exec(a, spec(&["evil", "sane"].map(String::from), 0), false).0 == 0;
    let lost = all
        .iter()
        .zip(&ends)
        .filter(|(a, r)| r.is_err() || !std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| goes_on(&a.0))).unwrap_or(false))
        .count();
    let after = std::panic::catch_unwind(std::panic::AssertUnwindSafe(sane)).unwrap_or((false, "nothing can be started any more".into()));
    println!(
        "  at most {} confined processes; {lost} of {k} greedy machines lost, their programs ended before the end: {short:?}, {:.1} s",
        most.load(Relaxed),
        t0.elapsed().as_secs_f64()
    );
    println!(
        "  the neighbour: before {} | {} runs meanwhile, last: {} | after {}",
        before.1,
        runs.len(),
        runs.last().map_or("-", |r| &r.1),
        after.1
    );
    // The others are gone now. Can new machines start again?
    for (s, t) in all {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.finish(t)));
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    let files = std::fs::read_dir("/proc/self/fd").unwrap().count();
    let mut fine = 0;
    for _ in 0..5 {
        let (s, _t) = smp(unsafe { twin(&m) }, n);
        let r =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| exec(&s, spec(&["evil", "sane"].map(String::from), 0), false).0 == 0));
        fine += r.unwrap_or(false) as u32;
    }
    println!("  the others gone: {} processes, {files} open files; {fine} of 5 new machines run", native::live());
    // PK_FILES=0: our kernel meets the limit instead of knowing it. Then a program may be ended for want of a process, but no machine.
    let ended = runs.iter().filter(|r| !r.0).count() + !after.0 as usize;
    println!("  programs of the neighbour that were ended: {ended}");
    let ended = ended + short.len();
    let ok = before.0 && lost == 0 && fine == 5 && (ended == 0 || std::env::var("PK_FILES").is_ok_and(|v| v == "0"));
    println!("{} crowd: the neighbour {}", if ok { "ok" } else { "WRONG" }, if ok { "went on" } else { "or another machine was hit" });
    std::process::exit(!ok as i32);
}
/// relapse ROOT CPUS: a guest turns hostile after a snapshot and wrecks its process; back at the snapshot it must run on well.
fn relapse(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let m = image(root);
    let mut bad = 0;
    for round in 0..8 {
        let (s, t) = smp(unsafe { twin(&m) }, n);
        watch(&s, 25);
        let pid = s.with(|m, _| m.spawn(spec(&["evil", "turn"].map(String::from), 0))).unwrap();
        s.drive_for(300_000_000, |_, _| false);
        s.freeze();
        let mut good = s.with(|m, _| m.clone());
        s.thaw();
        if round % 2 == 1 {
            unsafe { snowglob_flake::at_rest(|| good.expect_return()) };
        }
        s.with(|m, _| m.spawn(spec(&["touch", "/tmp/turn"].map(String::from), 0))).unwrap();
        s.drive_for(150_000_000, |_, _| false);
        s.freeze();
        let mut new = unsafe { twin(&good) };
        let old = s.with(|m, c| {
            c.adopt(m, &mut new);
            std::mem::replace(m, new)
        });
        s.thaw();
        drop(old);
        let r = snap::end(&s, pid);
        println!("  round {round}: after going back: {r}");
        bad += !r.contains(": ok turn") as u32;
        s.finish(t);
    }
    println!("{} relapse: {bad} of 8 broken after going back", if bad == 0 { "ok" } else { "WRONG" });
    std::process::exit((bad != 0) as i32);
}
/// back ROOT CPUS MB: time to go back to a snapshot, and until the program that holds so much answers again.
fn back(root: &str, n: usize, mb: &str) {
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(root), n);
    let pid = s.with(|m, _| m.spawn(spec(&["evil", "beat", mb].map(String::from), 0))).unwrap();
    let answer = |s: &Smp| s.drive(|_, e| matches!(e, Event::Output { .. }));
    answer(&s);
    s.freeze();
    let mut good = s.with(|m, _| m.clone());
    s.thaw();
    // PK_PREPARE=0: nothing is prepared.
    if !std::env::var("PK_PREPARE").is_ok_and(|v| v == "0") {
        let tables = || {
            std::fs::read_to_string("/proc/meminfo")
                .unwrap()
                .lines()
                .find_map(|l| l.strip_prefix("PageTables:")?.trim().strip_suffix(" kB")?.parse::<i64>().ok())
                .unwrap()
        };
        let (t, before) = (Instant::now(), tables());
        unsafe { snowglob_flake::at_rest(|| good.expect_return()) };
        let took = t.elapsed().as_secs_f64() * 1e3;
        s.drive_for(200_000_000, |_, _| false);
        println!("planned in {took:.2} ms, page tables of the prepared process {} KB", tables() - before);
    }
    let pause = std::env::var("PK_PAUSE").ok().and_then(|v| v.parse().ok()).unwrap_or(5);
    let (mut a, mut b) = (vec![], vec![]);
    for _ in 0..100 {
        s.drive_for(pause * 1_000_000, |_, _| false);
        let t = Instant::now();
        s.freeze();
        let mut new = unsafe { twin(&good) };
        let old = s.with(|m, c| {
            c.adopt(m, &mut new);
            std::mem::replace(m, new)
        });
        s.thaw();
        a.push(t.elapsed().as_secs_f64() * 1e3);
        answer(&s);
        b.push(t.elapsed().as_secs_f64() * 1e3);
        drop(old);
    }
    for v in [&mut a, &mut b] {
        v.sort_by(f64::total_cmp);
    }
    println!("back with {mb} MB: {:.2} ms, 99th {:.2}; with the first answer {:.2}, 99th {:.2}", a[50], a[98], b[50], b[98]);
    s.with(|m, _| m.kill(-(pid as i32), 9)).ok();
    s.finish(t);
}
/// copies ROOT CPUS MB COPIES [TIMES]: from a running program that holds so much, start copies at once, until each has answered. 10 times, or
/// TIMES: the first ones of a program scatter by more than 10 %, so take 300 before you call a difference one.
fn copies(a: &[String]) {
    let (n, k): (usize, usize) = (a[2].parse().unwrap(), a[4].parse().unwrap());
    let times: usize = a.get(5).map_or(10, |x| x.parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    native::prepare(8);
    let (s, t) = smp(image(&a[1]), n);
    let pid = s.with(|m, _| m.spawn(spec(&["evil", "beat", &a[3]].map(String::from), 0))).unwrap();
    let answer = |s: &Smp| s.drive(|_, e| matches!(e, Event::Output { .. }));
    answer(&s);
    s.freeze();
    let good = s.with(|m, _| m.clone());
    s.thaw();
    s.with(|m, _| m.kill(-(pid as i32), 9)).ok();
    s.finish(t);
    let (mut first, mut all) = (vec![], vec![]);
    for _ in 0..times {
        let t = Instant::now();
        let ms: Vec<f64> = std::thread::scope(|sc| {
            let h: Vec<_> = (0..k)
                .map(|i| {
                    let good = &good;
                    sc.spawn(move || {
                        let (s, th) = smp(unsafe { snowglob_flake::at_rest(|| good.instantiate([i as u8; 32])) }, n);
                        answer(&s);
                        let ms = t.elapsed().as_secs_f64() * 1e3;
                        s.with(|m, _| m.kill(-(pid as i32), 9)).ok();
                        s.finish(th);
                        ms
                    })
                })
                .collect();
            h.into_iter().map(|h| h.join().unwrap()).collect()
        });
        first.push(ms.iter().copied().fold(f64::MAX, f64::min));
        all.push(ms.iter().copied().fold(0.0, f64::max));
    }
    first.sort_by(f64::total_cmp);
    all.sort_by(f64::total_cmp);
    println!(
        "{k} copies of {} MB: first answer {:.3} ms, all {:.3} (99 % {:.3}, worst of {times}: {:.3})",
        a[3],
        first[times / 2],
        all[times / 2],
        all[times * 99 / 100],
        all[times - 1]
    );
}
/// first ROOT CPUS MB: a Python that has many modules loaded and holds MB of random bytes answers cells, as a code interpreter does. After
/// going back to a snapshot, when is its first right answer there, and what does it cost? For comparison the next answer, and the one before.
fn first(root: &str, n: usize, mb: &str) {
    const REPL: &str = "import contextlib,io,os\nspace={}\nfor p in ('/tmp/i','/tmp/o'):\n  if not os.path.exists(p): os.mkfifo(p)\nwhile True:\n  cell=open('/tmp/i').read().strip()\n  out=io.StringIO()\n  with contextlib.redirect_stdout(out): exec(compile(open(cell).read(),'<cell>','exec'),space)\n  open('/tmp/o','w').write(out.getvalue())\n";
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(root), n);
    s.with(|m, _| m.spawn(spec(&["python3", "-c", REPL].map(String::from), 0))).unwrap();
    // One command, with the numbers of what happened meanwhile.
    let ask = |cell: &str, want: &str| {
        let c =
            format!("until [ -p /tmp/o ]; do sleep .02; done; cat > /tmp/c.py <<'EOF'\n{cell}\nEOF\necho /tmp/c.py > /tmp/i; cat /tmp/o");
        s.with(|m, _| m.spawn(spec(&["sh".into(), "-c".into(), c], 0))).unwrap();
        let mut got = String::new();
        s.drive(|_, e| {
            if let Event::Output { data, .. } = e {
                got += &String::from_utf8_lossy(data);
            }
            got.ends_with('\n')
        });
        assert_eq!(got.trim(), want);
    };
    ask(&format!("import os,zlib,asyncio,unittest,email.mime.text,http.server,json,decimal,ssl,ctypes,xml.dom.minidom,multiprocessing,pytest\nbig=bytearray(os.urandom({mb}<<20)); c=zlib.crc32(big); n=41; print('up')"), "up");
    s.freeze();
    let mut good = s.with(|m, _| m.clone());
    s.thaw();
    if !std::env::var("PK_PREPARE").is_ok_and(|v| v == "0") {
        unsafe { snowglob_flake::at_rest(|| good.expect_return()) };
    }
    let mut rows: Vec<Vec<(f64, Vec<u64>)>> = vec![vec![]; 3];
    for _ in 0..12 {
        let mut timed = |i: usize, f: &dyn Fn()| {
            let (a, t) = (native::STATS.all(), Instant::now());
            f();
            let ms = t.elapsed().as_secs_f64() * 1e3;
            rows[i].push((ms, native::STATS.all().iter().zip(a).map(|(x, y)| x.1 - y.1).collect()));
        };
        ask("n += 1; print(n)", "42");
        timed(0, &|| ask("n += 1; print(n)", "43"));
        ask("big[0] ^= 1; n += 100; print(n, zlib.crc32(big) != c)", "143 True");
        s.drive_for(300_000_000, |_, _| false);
        let back = || {
            s.freeze();
            let mut new = unsafe { twin(&good) };
            let old = s.with(|m, c| {
                c.adopt(m, &mut new);
                std::mem::replace(m, new)
            });
            s.thaw();
            drop(old);
        };
        timed(1, &back);
        timed(2, &|| ask("n += 1; print(n)", "42"));
        back(); // as at the start, for the next round
    }
    for (what, mut r) in ["a plain question", "the return", "the first question after it"].iter().zip(rows) {
        r.sort_by(|a, b| a.0.total_cmp(&b.0));
        let m = r.len() / 2;
        let names = native::STATS.all();
        let mean = |i: usize| r.iter().map(|x| x.1[i]).sum::<u64>() / r.len() as u64;
        println!(
            "{what}: {:.1} ms ({:.1} to {:.1});{}",
            r[m].0,
            r[0].0,
            r[r.len() - 1].0,
            (0..names.len()).filter(|&i| mean(i) > 0).map(|i| format!(" {} {}", names[i].0, mean(i))).collect::<String>()
        );
    }
    s.finish(t);
}
/// stored ROOT PROG...: when the program says "ready" the machine is encoded, and it, a copy and two machines decoded from that go on once /tmp/go exists. All must end with "ok".
fn stored(a: &[String]) {
    use snowglob_flake::Frame;
    #[derive(Default)]
    struct Kept(std::collections::HashMap<u64, Frame>);
    impl snowglob_fs::PageSink for Kept {
        fn page(&mut self, f: &Frame) -> u64 {
            let id = self.0.len() as u64 + 1;
            self.0.insert(id, f.clone());
            id
        }
    }
    impl snowglob_fs::PageSource for Kept {
        fn page(&mut self, id: u64) -> Option<Frame> {
            self.0.get(&id).cloned()
        }
    }
    let (s, t) = smp(image(&a[1]), 1);
    let pid = s.with(|m, _| m.spawn(spec(&a[2..], 0))).unwrap();
    s.drive(|_, e| matches!(e, Event::Output { data, .. } if data.ends_with(b"ready\n")) || matches!(e, Event::Exit { .. }));
    let (mut kept, mut rec, mut bad) = (Kept::default(), vec![], 0);
    s.freeze();
    let copy = s.with(|m, _| {
        m.encode(None, &mut rec, &mut kept);
        unsafe { twin(m) }
    });
    s.thaw();
    s.finish(t);
    let mut again = |n: &str| (n.to_string(), Machine::decode(None, &rec, &mut kept).unwrap());
    let all =
        vec![again("stored"), again("stored, second"), ("copy".to_string(), unsafe { twin(&copy) }), ("copy, second".to_string(), copy)];
    for (name, m) in all {
        let (s, t) = smp(m, 1);
        s.with(|m, _| m.spawn(spec(&[a[2].clone(), "go".into()], 0))).unwrap();
        let r = snap::end(&s, pid);
        println!("  {name}: {r}");
        bad += !r.contains("ok") as u32;
        s.finish(t);
    }
    println!("{} stored: {bad} of 4 machines lost something", if bad == 0 { "ok" } else { "WRONG" });
}
/// held ROOT MB PROG...: a machine of MB megabytes whose guest fills all queues it can get and says "full". What did our own process grow by, what does
/// the machine count, and is all given back when the guest has ended? Pages of guests are in shared memory and not in this number.
fn held(a: &[String]) {
    let own = || {
        std::fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("RssAnon:")?.trim().strip_suffix(" kB")?.parse::<usize>().ok())
            .unwrap()
            / 1024
    };
    // The whole host, for what lies in its kernel and in the confined processes: right only while nothing else grows.
    let host = || {
        let t = std::fs::read_to_string("/proc/meminfo").unwrap();
        ["AnonPages:", "Shmem:", "Slab:", "PageTables:", "KernelStack:"]
            .map(|k| t.lines().find_map(|l| l.strip_prefix(k)?.trim().strip_suffix(" kB")?.parse::<i64>().ok()).unwrap())
            .iter()
            .sum::<i64>()
            / 1024
    };
    let mb: usize = a[2].parse().unwrap();
    std::env::set_var("PK_MB", &a[2]);
    let m = image(&a[1]);
    native::NCPU.store(2, Relaxed);
    let (s, t) = smp(m, 2);
    watch(&s, 100);
    s.with(|m, _| m.spawn(spec(&["/bin/flood".into(), "0".into()], 0))).unwrap();
    s.drive(|_, e| matches!(e, Event::Exit { .. }));
    let counted = || s.with(|m, _| m.usage().mem_frames) / 256;
    let (own0, counted0, host0) = (own(), counted(), host());
    let pid = s.with(|m, _| m.spawn(spec(&a[3..], 0))).unwrap();
    let (mut said, mut ended) = (vec![], false);
    s.drive(|_, e| {
        if let Event::Output { data, .. } = e {
            said.extend_from_slice(data);
        }
        ended |= matches!(e, Event::Exit { pid: p, .. } if *p == pid);
        ended || said.ends_with(b"full\n")
    });
    let (own1, counted1, host1) = (own() - own0, counted(), host() - host0);
    if !ended {
        s.drive(|_, e| matches!(e, Event::Exit { pid: p, .. } if *p == pid));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    let counted2 = counted();
    s.finish(t);
    // Half of the machine for queues, and what our own tables need for its files and sockets.
    let ok = !ended && own1 <= mb / 2 + 24 && counted1 + 24 >= own1 && counted1 <= mb && counted2 <= counted0 + 1;
    print!("{}", String::from_utf8_lossy(&said));
    println!("{} held: with {mb} MB, our process grew by {own1} MB, the host by {host1}; the machine counted {counted0} MB before, {counted1} full, {counted2} after", if ok { "ok" } else { "WRONG" });
    std::process::exit(!ok as i32);
}
/// again ROOT CPUS ROUNDS PROG...: take a snapshot of the running program, let it go on, go back, let it go on, and so on; a copy of each
/// tenth snapshot runs to its end too. All must end well, so PROG must have more to do than it can in ROUNDS, on any host: a number of steps, not a time. Every second snapshot has its next processes prepared.
fn again(a: &[String]) {
    let (n, rounds): (usize, u64) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(&a[1]), n);
    // Only for what hangs: with the book, on a busy host, the returns alone take most of a minute.
    watch(&s, 120);
    let pid = s.with(|m, _| m.spawn(spec(&a[4..], 0))).unwrap();
    s.drive_for(50_000_000, |_, _| false);
    let (mut copies, mut done) = (vec![], 0);
    for i in 0..rounds {
        s.freeze();
        let mut good = s.with(|m, _| m.clone());
        s.thaw();
        if good.processes().is_empty() {
            println!("WRONG again: the program ended after {done} returns, before the last one");
            std::process::exit(1);
        }
        if i % 10 == 5 {
            copies.push(unsafe { twin(&good) });
        }
        if i % 2 == 1 {
            unsafe { snowglob_flake::at_rest(|| good.expect_return()) };
        }
        s.drive_for((1 + i * 7 % 13) * 1_000_000, |_, _| false);
        s.freeze();
        let mut new = unsafe { twin(&good) };
        let old = s.with(|m, c| {
            c.adopt(m, &mut new);
            std::mem::replace(m, new)
        });
        s.thaw();
        drop(old);
        s.drive_for((1 + i * 5 % 11) * 1_000_000, |_, _| false);
        done += 1;
    }
    let r = snap::end(&s, pid);
    s.finish(t);
    let mut bad = !r.contains("exit Some(0): ") as u32;
    println!("  after {done} returns: {}", r.chars().take(300).collect::<String>());
    let mut took = vec![];
    for m in &copies {
        let (s, t) = smp(unsafe { twin(m) }, n);
        let t0 = Instant::now();
        let r = snap::end(&s, pid);
        took.push(t0.elapsed().as_millis());
        if !r.contains("exit Some(0): ") {
            bad += 1;
            println!("  a copy: {}", r.chars().take(300).collect::<String>());
        }
        s.finish(t);
    }
    book();
    println!(
        "{} again: {done} returns, {} copies, {bad} ended badly; ms for each: {took:?}",
        if bad == 0 && done > 9 { "ok" } else { "WRONG" },
        copies.len()
    );
    std::process::exit((bad != 0) as i32);
}
/// What the book of mappings has seen: a run in which nothing happened shows nothing.
/// IM_CALLS=1 (a build with `hostile`): each kind of call, the most time in our kernel first, as `scripts/dogfood.py` reads it.
fn calls_by_time() {
    let c = snowglob_crystal::CALLS.lock().unwrap();
    let mut v: Vec<_> = c.iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1 .1));
    for ((name, errno), (n, ns)) in v {
        eprintln!("call {name:?} errno {errno} count {n} ns {ns}");
    }
}
fn book() {
    #[cfg(feature = "hostile")]
    if snowglob_flake::book::on() {
        let [pages, runs, frames] = snowglob_flake::book::seen();
        let [taken, compared] = snowglob_flake::book::fitted();
        eprintln!("book: {pages} pages mapped, {runs} times a program ran, {frames} frames given back, {compared} pages of {taken} prepared processes compared");
    }
}
/// harm ROOT CPUS CMD...: what one machine that runs CMD (sh) again and again takes from another one that runs `victim`.
fn harm(a: &[String]) {
    let n: usize = a[2].parse().unwrap();
    native::NCPU.store(n as u64, Relaxed);
    let m = image(&a[1]);
    let ((v, vt), (h, ht)) = (smp(unsafe { twin(&m) }, n), smp(m, n));
    let mut pid = 0;
    if !a[3].is_empty() {
        let c = format!("while :; do {}; done", a[3]);
        pid = h.with(|m, _| m.spawn(spec(&["sh", "-c", &c].map(String::from), 0))).unwrap();
        let h = h.clone();
        std::thread::spawn(move || h.drive_for(60_000_000_000, |_, _| false));
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let r = exec(&v, spec(&["victim", "3"].map(String::from), 0), false);
    println!("{:32} steps, p99 us, worst us: {}", a[3], String::from_utf8_lossy(&r.1).trim());
    let _ = (pid, ht, vt);
    std::process::exit(0);
}
/// hostile ROOT CPUS [ROUNDS] [NEIGHBOUR...]: a hostile confined side writes anything into the shared
/// control pages; our kernel's reading of them (native::frame / store / load) must never touch a byte
/// outside them, and an honest neighbour machine, running in the same process on the same arena, goes on.
/// The fuzzer's control page is bordered by PROT_NONE guard pages, so an out-of-bounds read or write
/// faults the process at once (a found bug); the whole run is also under a wall-clock timeout for hangs.
/// Control: take the uc/fp bounds check out of native::frame and this crashes on the first wild pointer.
/// PK_SEED sets the seed. The default neighbour command is `victim 2`.
#[cfg(feature = "hostile")]
fn hostile(a: &[String]) {
    let n: usize = a[2].parse().unwrap();
    let rounds: u64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1_000_000);
    let nb: Vec<String> = if a.len() > 4 { a[4..].to_vec() } else { ["victim", "2"].map(String::from).to_vec() };
    native::NCPU.store(n as u64, Relaxed);
    let m = image(&a[1]);
    // The honest neighbour: a real machine, same process, same arena, running real guest work throughout.
    let (good, gt) = smp(m, n);
    native::fp_size(); // a real confined process defines the frame layout the fuzzer forges
    let neigh = {
        let g = good.clone();
        let nb = nb.clone();
        std::thread::spawn(move || exec(&g, spec(&nb.iter().map(|s| s.clone()).collect::<Vec<_>>(), 0), false))
    };
    // Hammer the control-page reading on `n` threads beside the neighbour.
    let seed0: u64 = std::env::var("PK_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x9e37_79b9_7f4a_7c15);
    let t = Instant::now();
    let fuzz: Vec<_> = (0..n.max(1))
        .map(|i| {
            let seed = seed0 ^ (i as u64).wrapping_mul(0x0100_0000_01b3);
            std::thread::spawn(move || native::fuzz_frame(seed, rounds))
        })
        .collect();
    let (mut acc, mut rej) = (0u64, 0u64);
    for h in fuzz {
        let (a, r) = h.join().expect("a fuzz thread panicked");
        acc += a;
        rej += r;
    }
    let secs = t.elapsed().as_secs_f64();
    // The neighbour must have run to a clean end while the fuzzer hammered the kernel.
    let (st, out, nms) = neigh.join().expect("neighbour thread panicked");
    let alive = st == 0 && !out.is_empty();
    println!(
        "{} hostile: {} thread(s) x {} rounds = {} forged ({} frames accepted, {} rejected) in {:.1}s; neighbour `{}` exit={} {:.0}ms out={}B alive={}",
        if alive { "ok" } else { "WRONG" }, n.max(1), rounds, acc + rej, acc, rej, secs, nb.join(" "), st, nms, out.len(), alive
    );
    let _ = gt;
    std::process::exit(if alive { 0 } else { 1 });
}
/// orphans [ROUNDS]: our process is ended while it starts confined processes, in every second round their parent first. None may stay:
/// one that lost its parent before it asked to end with it would wait for ever, on a whole CPU.
fn orphans(rounds: u64) {
    use std::io::BufRead;
    // Fields of /proc/PID/stat after the name: state, parent, group, session.
    let stat = |p: i32| -> Vec<String> {
        std::fs::read_to_string(format!("/proc/{p}/stat"))
            .unwrap_or_default()
            .rsplit(')')
            .next()
            .unwrap()
            .split_whitespace()
            .map(String::from)
            .collect()
    };
    let of = |field: usize, id: u32| -> Vec<i32> {
        let all = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok());
        all.filter(|p| {
            let s = stat(*p);
            s.len() > field && s[0] != "Z" && s[field] == id.to_string()
        })
        .collect()
    };
    // SAFETY: plain system calls, on processes that we started.
    let end = |v: &[i32]| v.iter().for_each(|&p| _ = unsafe { libc::kill(p, libc::SIGKILL) });
    let (mut left, mut hit) = (0, 0);
    for i in 0..rounds {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("starts")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut l = String::new();
        std::io::BufReader::new(c.stdout.take().unwrap()).read_line(&mut l).unwrap();
        std::thread::sleep(std::time::Duration::from_micros(20_000 + i * 113));
        if i % 2 == 0 {
            end(&of(1, c.id()));
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        c.kill().unwrap();
        c.wait().unwrap();
        let t = Instant::now();
        let mut v = of(3, c.id());
        while !v.is_empty() && t.elapsed().as_secs() < 2 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            v = of(3, c.id());
        }
        end(&v);
        (left, hit) = (left + v.len(), hit + !v.is_empty() as u32);
    }
    println!("{} orphans: {rounds} rounds, {left} processes stayed, in {hit} rounds", if left == 0 { "ok" } else { "WRONG" });
}
/// The other half: starts confined processes until somebody ends it.
fn starts() {
    // SAFETY: a plain system call.
    unsafe { libc::setsid() };
    native::NCPU.store(4, Relaxed);
    native::prepare(1);
    println!("begins");
    loop {
        native::prepare(4);
        native::end_ready();
    }
}
/// Prepared processes must not outlive their plan: a later plan at the same address would start with another program's pages.
fn plans() {
    let (had, back, wrong) = native::plan_twice();
    println!(
        "{} plans: {had} prepared, {back} given back, a later plan at the same address finds {wrong:?}",
        if (had, back, wrong) == (2, 2, Some(0)) { "ok" } else { "WRONG" }
    );
}
/// A machine that hangs says where: one that still runs after `secs` s. With PK_LONG=S it may run for S s as long as it does something, and
/// hangs when for `secs` s no call has come to our kernel: so a slow host is not taken for a hang.
pub fn watch(s: &Arc<Smp>, secs: u64) {
    let long = std::env::var("PK_LONG").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let s = Arc::downgrade(s);
    let calls = || snowglob_crystal::smp::NR.iter().map(|n| n.load(Relaxed)).sum::<u64>();
    std::thread::spawn(move || {
        let (start, first) = (Instant::now(), calls());
        let (mut seen, mut since) = (first, start);
        while s.strong_count() > 0 {
            std::thread::sleep(Duration::from_millis(50));
            let now = calls();
            if long > 0 && now != seen {
                (seen, since) = (now, Instant::now());
            }
            let (all, quiet) = (start.elapsed().as_secs(), since.elapsed().as_secs());
            if quiet < secs && (long == 0 || all < long) {
                continue;
            }
            if let Some(s) = s.upgrade() {
                let rest = if long > 0 { format!(", {} calls, none for {quiet} s", now - first) } else { String::new() };
                eprintln!("still running after {all} s{rest}:\n{}", s.show());
                std::process::exit(3);
            }
        }
    });
}
/// grip ROOT CPUS ROUNDS: how long a new program waits for a CPU while each has a guest that never stops by itself. Only the watchdog
/// ends their time slices, after 20 ms; what the host itself wants (`with`, `freeze`) interrupts them without it.
fn grip(root: &str, n: usize, rounds: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let m = image(root);
    // While PK_DOZE holds it up, the watchdog cannot help anybody.
    let limit = 100.0 + std::env::var("PK_DOZE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let mut all = vec![];
    for _ in 0..rounds {
        let (s, t) = smp(unsafe { twin(&m) }, n);
        for _ in 0..n {
            s.with(|m, _| m.spawn(spec(&["spin".to_string()], 0))).unwrap();
        }
        // Nobody asks meanwhile: that would wake others.
        std::thread::sleep(std::time::Duration::from_millis(230));
        let (b, w) = (Instant::now(), Arc::downgrade(&s));
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if w.strong_count() > 0 {
                println!("WRONG grip: a program waits for 5 s, and perhaps for ever");
                std::process::exit(1);
            }
        });
        let pid = s.with(|m, _| m.spawn(spec(&["/bin/true".to_string()], 0))).unwrap();
        s.drive(|_, e| matches!(e, Event::Exit { pid: p, .. } if *p == pid));
        all.push(b.elapsed().as_secs_f64() * 1e3);
        s.finish(t);
        // Clear enough, and each costs a second.
        if all.iter().filter(|t| **t > limit).count() == 3 {
            break;
        }
    }
    all.sort_by(f64::total_cmp);
    let rounds = all.len();
    let late = all.iter().filter(|t| **t > limit).count();
    println!("{} grip: {rounds} times a program wanted a CPU from guests that never stop; it took {:.1} ms (median), {:.1} at most, {late} times over {limit}", if late == 0 { "ok" } else { "WRONG" }, all[rounds / 2], all[rounds - 1]);
    std::process::exit((late != 0) as i32);
}
/// Refuses what was asked, with a status of its own.
fn wrong() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2)
}
const USAGE: &str = "pk run ROOT CPUS -- PROGRAM [ARGUMENT...]    run a program of the folder ROOT in a machine with CPUS cores

The other commands are tests and measurements; tests/native/test.sh and src/main.rs show what each takes.";
fn main() {
    let (inner, own): (&[&str], &[&str]) = include!(concat!(env!("OUT_DIR"), "/switches.rs"));
    for (n, _) in std::env::vars().filter(|(n, _)| n.starts_with("PK_") || n.starts_with("NK_")) {
        if inner.contains(&&n[..]) && !cfg!(feature = "hostile") {
            eprintln!("pk: only a build with --features hostile reads the switch {n}");
            std::process::exit(2);
        }
        if !inner.contains(&&n[..]) && !own.contains(&&n[..]) {
            eprintln!("pk: nothing reads the switch {n}");
            std::process::exit(2);
        }
    }
    native::know_files();
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(|c| &c[..]) {
        Some("--help" | "-h" | "help") => return println!("{USAGE}"),
        None => wrong(),
        _ => {}
    }
    let env = |n: &str, d: u64| std::env::var(n).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    native::PLAN_FORK.store(env("PK_PLAN", 2), Relaxed);
    native::AHEAD_WRITE.store(env("PK_AHEAD", 128), Relaxed);
    if a[0] == "heir" {
        return heir(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "output" {
        return output::output(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "grip" {
        return grip(&a[1], a[2].parse().unwrap(), a[3].parse().unwrap());
    }
    if a[0] == "relapse" {
        return relapse(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "back" {
        return back(&a[1], a[2].parse().unwrap(), &a[3]);
    }
    if a[0] == "whose" {
        return whose(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "estate" {
        return estate(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "hoard" {
        return hoard::main(&a[1], a[2].parse().unwrap(), a[3].parse().unwrap(), &a[4..]);
    }
    if a[0] == "greedy" {
        return greedy(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "crowd" {
        return crowd(&a[1], a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap());
    }
    if a[0] == "copies" {
        return copies(&a);
    }
    if a[0] == "first" {
        return first(&a[1], a[2].parse().unwrap(), &a[3]);
    }
    if a[0] == "stored" {
        return stored(&a);
    }
    if a[0] == "held" {
        return held(&a);
    }
    if a[0] == "again" {
        return again(&a);
    }
    if a[0] == "harm" {
        return harm(&a);
    }
    #[cfg(feature = "hostile")]
    if a[0] == "hostile" {
        return hostile(&a);
    }
    if a[0] == "grow" {
        return grow(&a[1]);
    }
    if a[0] == "damage" {
        return damage::main(&a[1..]);
    }
    if a[0] == "late" {
        return late::main(&a[1..]);
    }
    if a[0] == "unread" {
        return unread(&a[1]);
    }
    if a[0] == "leak" {
        return leak(&a[1]);
    }
    if a[0] == "hostdrop" {
        return hostdrop(&a[1], a[2].parse().unwrap(), a.get(3).map_or("hostfile", |w| w));
    }
    if a[0] == "herd" {
        return herd(&a[1], a[2].parse().unwrap());
    }
    if a[0] == "many" {
        return many(&a);
    }
    if a[0] == "orphans" {
        return orphans(a.get(1).map_or(200, |n| n.parse().unwrap()));
    }
    if a[0] == "starts" {
        return starts();
    }
    if a[0] == "plans" {
        return plans();
    }
    if a[0] == "bench" {
        return bench::main(&a[1..]);
    }
    if a[0] == "stubs" {
        // Cost of a confined process with this many lanes.
        native::NCPU.store(a[1].parse().unwrap(), Relaxed);
        let mem = || {
            std::fs::read_to_string("/proc/meminfo")
                .unwrap()
                .lines()
                .filter(|l| ["MemAvailable", "KernelStack", "Slab", "PageTables"].contains(&l.split(':').next().unwrap()))
                .map(|l| l.split_whitespace().nth(1).unwrap().parse::<i64>().unwrap())
                .collect::<Vec<_>>()
        };
        native::prepare(1);
        let (b, t) = (mem(), Instant::now());
        native::prepare(200);
        let us = t.elapsed().as_secs_f64() * 1e6 / 200.0;
        let d: Vec<_> = mem().iter().zip(&b).map(|(x, y)| (x - y) / 200).collect();
        println!("{} lanes: {us:.0} us to start, KiB each: available {} slab {} stacks {} tables {}", a[1], d[0], d[1], d[2], d[3]);
        return;
    }
    if a[0] == "lives" {
        return lives::main(&a[1..]);
    }
    if a[0] == "crash" {
        return crash::main(&a[1]);
    }
    if a[0] == "jobs" {
        return jobs::main(&a[1], a[2].parse().unwrap(), &a[3]);
    }
    if a[0] == "panics" {
        return panics::main(&a[1]);
    }
    if a[0] == "secrets" {
        return secrets::main(&a[1..]);
    }
    if a[0] == "pause" {
        return pause::main(&a[1..]);
    }
    if a[0] == "copied" {
        return handed::copied(&a[1..]);
    }
    if a[0] == "handed" {
        return handed::main(&a[1..]);
    }
    if a[0] == "returns" {
        return returns::main(&a[1..]);
    }
    if a[0] == "rest" {
        return rest::main(&a[1..]);
    }
    if a[0] == "cr" {
        return cr::main(&a[1..]);
    }
    if a[0] == "snap" {
        return snap::main(&a[1..]);
    }
    set_trace(std::env::var("PK_TRACE").is_ok());
    let (n, cut) = match (a.get(2).and_then(|n| n.parse::<usize>().ok()), a.iter().position(|x| x == "--")) {
        (Some(n), Some(cut)) if a[0] == "run" && n > 0 && cut > 2 && cut + 1 < a.len() => (n, cut),
        _ => wrong(),
    };
    native::NCPU.store(n as u64, Relaxed);
    snowglob_flake::prefault(20000);
    let (s, t) = smp(image(&a[1]), n);
    watch(&s, env("PK_SECS", 50));
    if env("PK_PROF", 0) > 0 {
        prof::start();
    }
    if env("PK_MEM", 0) > 0 {
        let ms = env("PK_MEM", 0);
        std::thread::spawn(move || loop {
            eprintln!("memory: {:?}", snowglob_flake::arena_stats());
            std::thread::sleep(std::time::Duration::from_millis(ms));
        });
    }
    for i in 0..env("PK_N", 1) {
        let old = stats(&s);
        let (st, _, ms) = exec(&s, spec(&a[cut + 1..], env("PK_UID", 0) as u32), i == 0);
        eprintln!("exit {st}, {ms:.2} ms\n    {}", line(&stats(&s), &old));
        eprintln!("memory: {:?}", snowglob_flake::arena_stats());
    }
    let mut c: Vec<_> = snowglob_crystal::smp::NR.iter().enumerate().map(|(i, x)| (x.load(Relaxed), i)).filter(|x| x.0 > 999).collect();
    c.sort_by(|a, b| b.cmp(a));
    let mut l: Vec<_> =
        snowglob_crystal::smp::LONGEST.iter().enumerate().map(|(i, x)| (x.load(Relaxed) / 1000, i)).filter(|x| x.0 > 999).collect();
    l.sort_by(|a, b| b.cmp(a));
    book();
    eprintln!("longest under the lock, ms: {}", l.iter().map(|x| format!("{}={:.1}", x.1, x.0 as f64 / 1e3)).collect::<Vec<_>>().join(" "));
    eprintln!("calls: {}", c.iter().map(|x| format!("{}={}", x.1, x.0)).collect::<Vec<_>>().join(" "));
    calls_by_time();
    if env("PK_PROF", 0) > 0 {
        prof::dump();
    }
    s.finish(t);
}
