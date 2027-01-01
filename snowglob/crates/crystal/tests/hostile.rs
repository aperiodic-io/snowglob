//! A guest that tries to use up everything gets an error or ends. Our kernel pays with a bounded amount of memory, and a machine
//! stops soon after it is asked to, whatever is under way. Alone in its file, as it measures the process.
mod common;
use common::*;
use snowglob_crystal::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;

const MIB: usize = 1 << 20;
const LIMIT: usize = 64 * MIB;
/// For how long the server lets a machine run before it looks at it again.
const SLICE: u64 = 4_000_000;
/// How long a machine may go on after it was asked to stop.
const LATE: f64 = 100.0;

/// What our kernel holds: its own memory, and the pages of guests, which lie in a file.
fn held() -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let own = s.lines().find_map(|l| l.strip_prefix("RssAnon:")).unwrap();
    let own = own.trim().trim_end_matches(" kB").parse::<usize>().unwrap() << 10;
    // SAFETY: our own file, and a struct of plain numbers.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    assert_eq!(unsafe { libc::fstat(snowglob_flake::arena_fd(), &mut st) }, 0);
    own + st.st_blocks as usize * 512
}
/// Nanoseconds that each thread of ours and of the confined processes has waited for a CPU of the host.
fn queued() -> std::collections::HashMap<String, u64> {
    let (mut all, mut todo) = (std::collections::HashMap::new(), vec![std::process::id().to_string()]);
    while let Some(p) = todo.pop() {
        for t in std::fs::read_dir(format!("/proc/{p}/task")).into_iter().flatten().flatten().map(|t| t.path()) {
            let read = |f| std::fs::read_to_string(t.join(f)).unwrap_or_default();
            let times: Vec<u64> = read("schedstat").split_whitespace().filter_map(|n| n.parse().ok()).collect();
            if let [_, waited, _] = times[..] {
                all.insert(t.to_string_lossy().into_owned(), waited);
            }
            todo.extend(read("children").split_whitespace().map(String::from));
        }
    }
    all
}
/// What this thread has computed, in ns.
fn computed() -> u64 {
    // SAFETY: a struct of plain numbers, and the clock of the caller.
    unsafe {
        let mut t: libc::timespec = std::mem::zeroed();
        assert_eq!(libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t), 0);
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }
}
/// How long `f` took by the clock, and without the time in which the host gave its CPUs to others, in ms. The second is at least what our own
/// kernel, this thread, computed. On a host with time to spare both are the same.
fn timed<R>(f: impl FnOnce() -> R) -> (R, f64, f64) {
    let was = queued();
    let (t, own) = (std::time::Instant::now(), computed());
    let r = f();
    let (all, own) = (t.elapsed().as_nanos() as u64, computed() - own);
    let waited: u64 = queued().iter().map(|(k, n)| n.saturating_sub(was.get(k).copied().unwrap_or(0))).sum();
    (r, all as f64 / 1e6, all.saturating_sub(waited).max(own) as f64 / 1e6)
}
#[test]
fn bombs() {
    let Some(exe) = build("bomb") else { return };
    let bin = std::fs::read(&exe).unwrap();
    let _ = std::fs::remove_file(exe);
    let mut fs = rootfs("-");
    put_file(&mut fs, "/t", &bin, 0o755);
    put_file(&mut fs, "/tmp/.keep", b"", 0o600);
    let base = Machine::new(fs, Config { mem_limit_frames: LIMIT / 4096, max_procs: 64, ..config() });
    let mut vm = Vm::new(unsafe { snowglob_flake::at_rest(|| base.clone()) });
    vm.exec(spawn(&["/t"]));
    let names = String::from_utf8(std::mem::take(&mut vm.out)).unwrap();
    let only = std::env::var("BOMB").ok();
    // Asks for a stop when a run has lasted 5 ms, as a server would.
    let t0 = std::time::Instant::now();
    let (stop, due) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(u64::MAX)));
    let (s, d) = (stop.clone(), due.clone());
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(1));
        if t0.elapsed().as_millis() as u64 >= d.load(Relaxed) {
            s.store(true, Relaxed);
        }
    });
    let mut bad = vec![];
    for name in names.lines().filter(|n| only.as_deref().is_none_or(|o| o == *n)) {
        vm.m = unsafe { snowglob_flake::at_rest(|| base.clone()) };
        // SAFETY: gives free memory back, so that the next bomb is measured from the bottom.
        #[cfg(target_env = "gnu")]
        unsafe {
            libc::malloc_trim(0)
        };
        let r0 = held();
        let mut peak = 0;
        vm.m.spawn(spawn(&["/t", name])).unwrap();
        let (mut out, mut worst, mut clock) = (vec![], 0f64, 0f64);
        let (mut ended, begin, mut spent) = (false, std::time::Instant::now(), 0f64);
        // Its 700 ms are its own, however busy the host is: otherwise it would not get to its end there. With BOMB_TO_END (the control
        // below), it runs until it ends: a slow host got through only 77k of its 80k calls in 700 ms, before the closes that the fault
        // makes slow (GitHub's ubuntu-latest, 29 December 2026).
        let to_end = std::env::var_os("BOMB_TO_END").is_some();
        while !ended && (to_end || spent < 700.0) && begin.elapsed().as_secs() < if to_end { 300 } else { 30 } {
            stop.store(false, Relaxed);
            let (r, all, own) = timed(|| {
                due.store(t0.elapsed().as_millis() as u64 + 5, Relaxed);
                vm.run(SLICE, &stop)
            });
            (clock, worst, spent) = (clock.max(all), worst.max(own), spent + own);
            peak = peak.max(held().saturating_sub(r0));
            for e in vm.m.events() {
                match e {
                    Event::Output { data, .. } => out.extend(data),
                    Event::Exit { .. } => ended = true,
                    _ => {}
                }
            }
            match r {
                Run::Idle { wake_at: Some(t) } => vm.m.advance_to(t),
                Run::Idle { wake_at: None } => break,
                _ => {}
            }
        }
        let out = String::from_utf8_lossy(&out);
        let mut text = out.lines().collect::<Vec<_>>();
        text.dedup();
        let ok = peak < 3 * LIMIT && worst < LATE;
        println!(
            "{name:<10} {:>4} MiB, longest run {worst:>6.1} ms ({clock:.1} by the clock), {:>7} calls, {}{}  {}",
            peak / MIB,
            vm.m.usage().syscalls,
            if ended { "ended" } else { "still running" },
            if ok { "" } else { "  <-- BAD" },
            text.iter().take(4).copied().collect::<Vec<_>>().join(" | ")
        );
        if !ok {
            bad.push(name.to_string());
        }
        // The machine can still be used, or at least dropped.
        vm.m = Machine::new(snowglob_fs::Fs::new(), config());
    }
    assert!(bad.is_empty(), "{bad:?}");
}
/// The control of `bombs`: a run of a machine that our kernel doesn't end in time is noticed.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn a_look_at_all_epoll_sets_for_each_file_is_noticed() {
    let run = |way: &str, fault: &str| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        let out = c.args(["--exact", "bombs", "--nocapture"]).env("BOMB", way).env("BOMB_TO_END", "1").env(fault, "1").output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let line = text.lines().find(|l| l.contains("longest run")).unwrap_or(&text);
        println!("{fault}: {line}");
        // Judged only once the guest got to its end, through the closes the fault is in.
        assert!(line.contains(" ended "), "{way}, {fault}: the guest did not get to its end: {line}");
        (out.status.success(), text.contains("<-- BAD"))
    };
    // By the end of a process, with close_range, and in the queue of a socket.
    for way in ["watched", "ranged", "queued"] {
        assert_eq!(run(way, "NOTHING"), (true, false), "{way}: without the fault");
        assert_eq!(run(way, "PK_UNWATCHEACH"), (false, true), "{way}: with it");
    }
}
