//! Review 3: pages written in place through shared mappings (anonymous, a file, and by a forked child) are a machine's own: a copy finds
//! what was there when it was made, and the original's later writes stay with the original. tests/copies.rs's frame, with another guest.
#![cfg(feature = "native")]
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;

fn machine() -> Machine {
    machine_of("guest.c")
}
fn machine_of(guest: &str) -> Machine {
    let dir = std::env::temp_dir().join(format!("snowglob-r3shared-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (format!("{}/tests/review3_shared/{guest}", env!("CARGO_MANIFEST_DIR")), dir.join("g"));
    assert!(Command::new("gcc").args(["-O2", "-static", "-w", &src, "-o"]).arg(&exe).status().unwrap().success());
    let mut fs = snowglob_fs::Fs::new();
    let i = fs.create(snowglob_fs::ROOT, b"g", 0o755, &snowglob_fs::Cred::root()).unwrap();
    fs.write_at(i, 0, &std::fs::read(&exe).unwrap()).unwrap();
    std::fs::remove_dir_all(dir).ok();
    let cfg = Config { hostname: "m".into(), mem_limit_frames: 16384, max_procs: 8, seed: [7; 32], wall_ns: 1_750_000_000_000_000_000 };
    let mut m = Machine::new(fs, cfg);
    let (stdin, stdout, stderr) = (Io::Null, Io::Pipe, Io::Pipe);
    m.spawn(Spawn {
        argv: vec![b"/g".to_vec()],
        env: vec![],
        cwd: b"/".to_vec(),
        uid: 0,
        gid: 0,
        groups: vec![],
        stdin,
        stdout,
        stderr,
        tty: false,
    })
    .unwrap();
    m
}
/// Let `s` run for three more rounds, so that it has looked at each page twice and written to it. What it says if it doesn't get there.
fn go(s: &Smp) -> Result<(), String> {
    let (mut out, mut end) = (vec![], false);
    let done = |out: &[u8]| String::from_utf8_lossy(out).matches("round\n").count() >= 3;
    s.drive_for(20_000_000_000, |_, e| {
        match e {
            Event::Output { data, .. } => out.extend_from_slice(data),
            Event::Exit { .. } => end = true,
            _ => {}
        }
        end || done(&out)
    });
    let said = String::from_utf8_lossy(&out);
    if said.contains("WRONG") || end || !done(&out) {
        Err(said.lines().last().unwrap_or("nothing in 20 s").to_string())
    } else {
        Ok(())
    }
}
#[test]
#[ignore = "one case, started by the tests below"]
fn one() {
    native::NCPU.store(2, Relaxed);
    native::start();
    let copy = |s: &Smp| {
        s.freeze();
        let c = Smp::new(s.with(|m, _| m.clone()), 2, None);
        s.thaw();
        c
    };
    let first = Smp::new(machine(), 2, None);
    first.start();
    let mut bad = go(&first).err().map(|e| format!("before any copy: {e}")).into_iter().collect::<Vec<_>>();
    for i in 0..10 {
        // `later` stays as it is while the other two write; then it goes on, and must find what was there when it was made.
        let (now, later) = (copy(&first), copy(&first));
        for (who, s) in [("the original", &first), ("a copy", &now), ("a copy that waited", &later), ("the original, again", &first)] {
            if !std::ptr::eq(s, &first) {
                s.start();
            }
            bad.extend(go(s).err().map(|e| format!("{who}, {i}: {e}")));
        }
        if !bad.is_empty() {
            break;
        }
    }
    println!("COPIES {}", if bad.is_empty() { "ok".into() } else { bad.join("; ") });
    // SAFETY: the guests are still at work, and nothing here is worth an orderly end.
    unsafe { libc::_exit(0) }
}
#[test]
#[ignore = "one case, started by the tests below"]
fn idle() {
    native::NCPU.store(2, Relaxed);
    native::start();
    let copy = |s: &Smp| {
        s.freeze();
        let c = Smp::new(s.with(|m, _| m.clone()), 2, None);
        s.thaw();
        c
    };
    let first = Smp::new(machine_of("idle.c"), 2, None);
    first.start();
    let mut bad = go(&first).err().map(|e| format!("before any copy: {e}")).into_iter().collect::<Vec<_>>();
    // Seven processes each, and copies that went on keep their places: six rounds stay within the host's processes.
    for i in 0..6 {
        // `later` stays as it is while the other two write; then it goes on, and must find what was there when it was made.
        let (now, later) = (copy(&first), copy(&first));
        for (who, s) in [("the original", &first), ("a copy", &now), ("a copy that waited", &later), ("the original, again", &first)] {
            if !std::ptr::eq(s, &first) {
                s.start();
            }
            bad.extend(go(s).err().map(|e| format!("{who}, {i}: {e}")));
        }
        if !bad.is_empty() {
            break;
        }
    }
    println!("COPIES {}", if bad.is_empty() { "ok".into() } else { bad.join("; ") });
    // SAFETY: the guests are still at work, and nothing here is worth an orderly end.
    unsafe { libc::_exit(0) }
}
/// Returns to snapshots, as a session's history and branches make them: each snapshot is planned (`expect_return`), copies of it run
/// from prepared processes, the original writes on between them, and old snapshots go. Each machine must find what it wrote itself.
#[test]
#[ignore = "one case, started by the test below"]
fn returns() {
    use snowglob_flurry::host::Layout;
    native::NCPU.store(2, Relaxed);
    native::start();
    let first = Smp::new(machine(), 2, None);
    first.start();
    let mut bad = go(&first).err().map(|e| format!("before any snapshot: {e}")).into_iter().collect::<Vec<_>>();
    let mut kept = std::collections::VecDeque::new();
    for i in 0..12 {
        first.freeze();
        let mut snap = first.with(|m, _| m.clone());
        first.thaw();
        unsafe { snowglob_flake::at_rest(|| snap.expect_return()) };
        // The original goes on while the plan is made; then returns, one after another, each a copy of the snapshot.
        bad.extend(go(&first).err().map(|e| format!("the original, {i}: {e}")));
        for k in 0..3 {
            let r = Smp::new(unsafe { snowglob_flake::at_rest(|| snap.clone()) }, 2, None);
            r.start();
            bad.extend(go(&r).err().map(|e| format!("return {k} to snapshot {i}: {e}")));
            bad.extend(go(&first).err().map(|e| format!("the original after return {k} to {i}: {e}")));
            drop(r);
        }
        // Two snapshots are kept, as a history keeps the newest.
        kept.push_back(snap);
        if kept.len() > 2 {
            drop(kept.pop_front());
        }
        if !bad.is_empty() {
            break;
        }
    }
    // Not a test of nothing: returns took processes that were prepared for them.
    let armed = native::STATS.all().iter().find(|x| x.0 == "armed").map_or(0, |x| x.1);
    if armed == 0 && bad.is_empty() {
        bad.push("no return took a prepared process".into());
    }
    println!("COPIES {}", if bad.is_empty() { "ok".into() } else { bad.join("; ") });
    // SAFETY: as in `one`.
    unsafe { libc::_exit(0) }
}
fn run(env: &[(&str, &str)]) -> String {
    let (l, said) = run_one("one", env);
    assert!(!l.is_empty(), "no result: {said}");
    l
}
/// Its result, empty if it didn't come that far, and what it complained of.
fn run_one(what: &str, env: &[(&str, &str)]) -> (String, String) {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", what, "--ignored", "--nocapture"]).envs(env.iter().copied()).stdin(Stdio::null());
    let out = c.output().unwrap();
    let all = String::from_utf8_lossy(&out.stdout).into_owned();
    let l = all.lines().find_map(|l| l.find("COPIES").map(|i| l[i..].to_string()));
    let l = l.unwrap_or_default();
    println!("{l}");
    (l, String::from_utf8_lossy(&out.stderr).into_owned())
}
#[test]
fn review3_what_one_machine_writes_through_shared_mappings_no_copy_sees() {
    assert_eq!(run(&[]), "COPIES ok");
}
/// The control: a copy that leaves the original its rights to write (PK_NOSHARE=1) is found.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn review3_a_copy_that_leaves_rights_to_write_through_shared_mappings_is_noticed() {
    let l = run(&[("PK_NOSHARE", "1")]);
    // A copy then reads the original's words, or its machine ends: either way a copy, not the original before any.
    assert!(l != "COPIES ok" && (l.contains("a copy") || l.contains("the original, again")), "the control found nothing: {l}");
    assert!(!l.contains("before any copy"), "not the copies' fault: {l}");
}
#[test]
fn review3_returns_to_snapshots_find_only_their_own_pages() {
    let (l, said) = run_one("returns", &[]);
    assert_eq!(l, "COPIES ok", "{said}");
}
/// Processes that wait in the original while it is copied write on later: the copy must not see it.
#[test]
fn review3_what_waiting_processes_of_the_original_write_later_no_copy_sees() {
    let (l, said) = run_one("idle", &[]);
    assert_eq!(l, "COPIES ok", "{said}");
}
/// The control of the test above: with the rights left at a copy (PK_NOSHARE=1), what waiting processes write shows in the copies.
/// Where it lands decides how: a word that is wrong, or a copy that stops, when it lands in what the copy's own kernel keeps. Either is a
/// copy's failure, which the test above, without the fault, never has (20 of 20 under load, two at a time on two CPUs); a control that
/// asked for the word alone missed 4 of 20 so.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn review3_rights_left_to_waiting_processes_at_a_copy_are_noticed() {
    let (l, said) = run_one("idle", &[("PK_NOSHARE", "1")]);
    assert!(l != "COPIES ok" && l.contains("a copy"), "the control found nothing: {l} {said}");
    assert!(!l.contains("before any copy") && !l.starts_with("COPIES the original"), "not the copies' fault: {l}");
}
