//! Machines that rest between their turns keep their confined processes for as long as the host allows them (issue 175).
#![cfg(feature = "native")]
mod common;
use common::*;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

/// Issue 175: with about 550 machines that each start a process every second, every command ran into its time limit of 30 s.
/// Of all machines together at most 1,024 confined processes were kept, whatever the host allowed, and above that the machine
/// that had rested longest gave its processes up. Machines that wake in turn always find the next one to wake the one that rested
/// longest: so each turn ended the processes of the next, and that one had to start all of its own anew, one after the other
/// through the one parent of them all. Here 600 machines with two processes each take turns on one worker, as the server's do.
/// Once each has run, a round of turns may start few processes, not two for each machine.
#[test]
fn machines_that_take_turns_keep_their_processes() {
    const N: u64 = 600;
    let Some(bin) = build("two_that_tick") else { return };
    let mut fs = snowglob_fs::Fs::new();
    put_file(&mut fs, "/t", &std::fs::read(&bin).unwrap(), 0o755);
    std::fs::remove_file(bin).ok();
    let mut cpu = cpus();
    // What the host allows, beyond a quarter kept for machines that run (`slots_native::take`).
    if native::places() / 4 * 3 < 2 * N + 100 {
        return not_run(&format!("the host allows {} confined processes, and this needs {}", native::places(), (2 * N + 100) * 4 / 3));
    }
    let stop = AtomicBool::new(false);
    // Until both of its programs sleep; then its clock goes on to when they wake, for its next turn.
    let mut turn = |m: &mut Machine| loop {
        let r = cpu.run(m, 100_000_000, &stop);
        m.events();
        match r {
            Run::Idle { wake_at: Some(t) } => return m.advance_to(t),
            Run::Idle { wake_at: None } | Run::Stopped => panic!("the program ended"),
            Run::Budget | Run::Event => {}
        }
    };
    let mut all: Vec<Machine> = (0..N)
        .map(|_| {
            // SAFETY: no machine has these files; each copy shares the pages of the program.
            let mut m = Machine::new(unsafe { snowglob_flake::at_rest(|| fs.clone()) }, config());
            m.spawn(spawn(&["/t"])).unwrap();
            turn(&mut m);
            m
        })
        .collect();
    all.iter_mut().for_each(&mut turn);
    let (before, t0) = (native::STATS.stubs.load(Relaxed), Instant::now());
    for _ in 0..2 {
        all.iter_mut().for_each(&mut turn);
    }
    let started = native::STATS.stubs.load(Relaxed) - before;
    println!(
        "{N} machines, two rounds of turns: {started} confined processes started, {:.2} s; {} live, the host allows {}",
        t0.elapsed().as_secs_f64(),
        native::live(),
        native::places()
    );
    assert!(started < N / 10, "machines lost their processes between their turns: {started} started in two rounds of {N} machines");
}
