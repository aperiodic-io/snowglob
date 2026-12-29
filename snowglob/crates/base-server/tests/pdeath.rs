//! A set-uid exec must clear the parent-death signal, as on Linux. Otherwise an ordinary user picks the
//! signal a root program is sent: arm PR_SET_PDEATHSIG, exec a set-uid-root binary, then end the parent --
//! a signal the user could not have sent that root process with kill(2). Same class as the CLONE_PARENT
//! exit-signal bug. The guest (tests/pdeath/guest.c) plays it out; the kernel is right iff the root helper
//! lives to print "alive". Native engine, one real guest, run in a child process so the engine's global
//! state is its own.
#![cfg(feature = "native")]
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

fn guest() -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("snowglob-pdeath-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/pdeath/guest.c");
    let exe = dir.join("g");
    assert!(Command::new("gcc").args(["-O2", "-static", "-w", src, "-o"]).arg(&exe).status().unwrap().success());
    let b = std::fs::read(&exe).unwrap();
    std::fs::remove_dir_all(dir).ok();
    b
}

fn machine() -> Machine {
    let mut fs = snowglob_fs::Fs::new();
    let c = snowglob_fs::Cred::root();
    let i = fs.create(snowglob_fs::ROOT, b"g", 0o755, &c).unwrap();
    fs.write_at(i, 0, &guest()).unwrap();
    fs.mkdir(snowglob_fs::ROOT, b"tmp", 0o1777, &c).unwrap();
    let cfg = Config { hostname: "m".into(), mem_limit_frames: 16384, max_procs: 64, seed: [7; 32], wall_ns: 1_750_000_000_000_000_000 };
    let mut m = Machine::new(fs, cfg);
    let argv = vec![b"/g".to_vec()];
    m.spawn(Spawn {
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
    })
    .unwrap();
    m
}

/// The run itself, in a child process: start the native engine, drive the one machine to exit, print the
/// guest's output on one `PDEATH` line.
#[test]
#[ignore = "started by the test below, in a child process"]
fn one() {
    let cpus = 4;
    native::NCPU.store(cpus as u64, Relaxed);
    native::PLAN_FORK.store(2, Relaxed);
    native::start();
    let s = Smp::new(machine(), cpus, None);
    s.start();
    let (t, mut out, mut end) = (Instant::now(), Vec::new(), false);
    while t.elapsed() < Duration::from_secs(10) && !end {
        s.drive_for(50_000_000, |_, e| {
            match e {
                Event::Output { data, .. } => out.extend_from_slice(data),
                Event::Exit { .. } => end = true,
                _ => {}
            }
            end
        });
    }
    println!("PDEATH {}", String::from_utf8_lossy(&out).replace('\n', "|"));
    // SAFETY: the engine's helper processes are still live; nothing here is worth an orderly teardown.
    unsafe { libc::_exit(0) }
}

#[test]
fn a_set_uid_exec_clears_the_parent_death_signal() {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "one", "--ignored", "--nocapture"]);
    let o = c.output().unwrap();
    let text = String::from_utf8_lossy(&o.stdout);
    let line = text.lines().find_map(|l| l.find("PDEATH ").map(|i| l[i + 7..].to_string())).unwrap_or_else(|| panic!("no result:\n{text}"));
    // Each line below is exactly what Linux 6.18 printed for the scenario (confirmed by running the same
    // program natively as root): the image elevated to the stated euid, came up non-dumpable (dumpable 0, so
    // the uid-1000 user cannot read its /proc/PID/mem or ptrace it), and survived its parent's death (its
    // "alive<tag>" was printed, i.e. the parent-death signal was cleared across the exec).
    //   s1: euid changed 1000 -> 0 -- a change AND secure. Fails if neither clear fires.
    //   s2: euid stayed 0 (no change) but != ruid -- secure only. Fails a change-of-ids-only rule.
    //   s3: euid changed 0 -> 1000, ends == ruid -- a change, NOT secure. Fails a secureexec-only rule.
    assert!(
        line.contains("A euid=0 dumpable=0 aliveA"),
        "s1 (id-changing secure exec): signal not cleared, or not elevated / stayed dumpable: {line:?}"
    );
    assert!(
        line.contains("B euid=0 dumpable=0 aliveB"),
        "s2 (no-change secure exec, euid != ruid): signal not cleared, or not elevated / stayed dumpable: {line:?}"
    );
    assert!(
        line.contains("C euid=1000 dumpable=0 aliveC"),
        "s3 (de-escalating set-uid exec, euid changed but == ruid): signal not cleared, or stayed dumpable: {line:?}"
    );
}
