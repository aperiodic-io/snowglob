//! The second review: hostile guests on the real engine, `smp.rs` and all. Each runs in a process of its own (`one`, below),
//! as a fault may end or hang the whole kernel process, which is what these tests are about.
#![cfg(feature = "native")]
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn put_file(fs: &mut snowglob_fs::Fs, dir: &str, name: &str, data: &[u8]) {
    let c = snowglob_fs::Cred::root();
    let at = match dir {
        "" => snowglob_fs::ROOT,
        d => fs
            .resolve(snowglob_fs::ROOT, d.as_bytes(), true, &c)
            .or_else(|_| fs.mkdir(snowglob_fs::ROOT, d.as_bytes(), 0o1777, &c))
            .unwrap(),
    };
    let i = fs.create(at, name.as_bytes(), 0o755, &c).unwrap();
    fs.write_at(i, 0, data).unwrap();
}
fn config() -> Config {
    Config { hostname: "snowglob".into(), mem_limit_frames: 512 << 8, max_procs: 256, seed: [7; 32], wall_ns: 1_750_000_000_000_000_000 }
}
fn spawn(argv: &[&str]) -> Spawn {
    let argv = argv.iter().map(|s| s.as_bytes().to_vec()).collect();
    Spawn {
        argv,
        env: vec![],
        cwd: b"/".to_vec(),
        uid: 0,
        gid: 0,
        groups: vec![],
        stdin: Io::Null,
        stdout: Io::Pipe,
        stderr: Io::Pipe,
        tty: false,
    }
}
fn guest() -> &'static str {
    static EXE: OnceLock<String> = OnceLock::new();
    EXE.get_or_init(|| {
        let exe = std::env::temp_dir().join(format!("snowglob-second-{}", std::process::id())).to_str().unwrap().to_owned();
        let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/second/guest.c");
        assert!(Command::new("gcc").args(["-static", "-O1", "-w", "-pthread", "-o", &exe, src]).status().unwrap().success());
        exe
    })
}
fn exec(s: &Smp, argv: &[&str]) -> (i32, String) {
    let pid = s.with(|m, _| m.spawn(spawn(argv))).expect("spawn");
    let (mut out, mut st) = (vec![], -1);
    s.drive(|_, e| match e {
        Event::Output { data, .. } => {
            out.extend_from_slice(data);
            false
        }
        Event::Exit { pid: p, status, .. } if *p == pid => {
            st = *status;
            true
        }
        _ => false,
    });
    (st, String::from_utf8_lossy(&out).into_owned())
}
fn machine(exe: &str) -> Machine {
    let mut fs = snowglob_fs::Fs::new();
    put_file(&mut fs, "", "g", &std::fs::read(exe).unwrap());
    put_file(&mut fs, "tmp", ".keep", b"");
    Machine::new(fs, config())
}
/// The other half of all tests: the guest named in SECOND, and then an honest one in another machine of the same tenant.
#[test]
#[ignore = "one case, started by the tests below"]
fn one() {
    let (exe, args, cpus) =
        (std::env::var("SECOND_EXE").unwrap(), std::env::var("SECOND").unwrap(), std::env::var("SECOND_CPUS").unwrap().parse().unwrap());
    native::NCPU.store(cpus as u64, Relaxed);
    native::start();
    let mut argv = vec!["/g"];
    argv.extend(args.split(' '));
    let s = Smp::new(machine(&exe), cpus, None);
    s.start();
    let e = exe.clone();
    let beside = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        let n = Smp::new(machine(&e), cpus, None);
        n.start();
        println!("neighbour: {:?}", exec(&n, &["/g", "hello"]));
    });
    let calls = || s.with(|m, _| m.usage().syscalls);
    let before = calls();
    let (st, out) = exec(&s, &argv);
    println!("hostile: {st} {out}\nour kernel saw: {}", calls() - before);
    println!("machine: {:?}", exec(&s, &["/g", "hello"]));
    beside.join().unwrap();
}
/// Status and output; what is still at work after `secs` is ended and says so.
fn run(args: &str, cpus: usize, env: &[(&str, &str)], secs: u64) -> String {
    let exe = guest();
    let out = std::env::temp_dir().join(format!("snowglob-second-{}-{:?}.out", std::process::id(), std::thread::current().id()));
    let f = std::fs::File::create(&out).unwrap();
    let mut c = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "one", "--ignored", "--nocapture"])
        .env("SECOND", args)
        .env("SECOND_EXE", exe)
        .env("SECOND_CPUS", cpus.to_string())
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(f.try_clone().unwrap())
        .stderr(f)
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(secs);
    let how = loop {
        if let Some(s) = c.try_wait().unwrap() {
            break format!("{s}");
        }
        if Instant::now() > end {
            c.kill().unwrap();
            c.wait().unwrap();
            break "HUNG".into();
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let s = String::from_utf8_lossy(&std::fs::read(&out).unwrap()).into_owned();
    let _ = std::fs::remove_file(out);
    println!("---- {args}, {cpus} CPUs: {how}\n{s}");
    format!("{how}\n{s}")
}
/// The kernel process and everybody else in it went on, whatever became of the guest.
fn well(r: &str) -> bool {
    r.contains("exit status: 0")
        && r.contains("neighbour: (0, \"ok hello")
        && r.contains("machine: (0, \"ok hello")
        && !r.contains("WRONG")
        && !r.contains("panicked")
}

/// What a program writes into the control pages of its confined process moves none of its descriptors, and ends nothing but the program.
#[test]
fn no_word_of_a_guest_moves_a_descriptor() {
    for cpus in [1, 4] {
        let r = run("forge", cpus, &[], 20);
        assert!(well(&r) && r.contains("ok forge: 200 rounds"), "{cpus} CPUs");
    }
}
/// Every call on an opened file is answered by our kernel, where filters, rights and other processes count, and never in the guest's process.
#[test]
fn calls_on_opened_files_reach_our_kernel() {
    for cpus in [1, 4] {
        let r = run("calls", cpus, &[], 20);
        let number =
            |before: &str| r.split(before).nth(1).and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u64>().ok()).unwrap();
        let (made, seen) = (number("ok calls: "), number("our kernel saw: "));
        assert!(well(&r) && made >= 3000 && seen >= made, "{cpus} CPUs: {made} made, {seen} seen");
    }
}
