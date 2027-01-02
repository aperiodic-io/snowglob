//! The host's limit for tasks bounds the confined processes (issue 175, a review of #330). Each case runs in a process of its own
//! with the limit lowered: by `RLIMIT_NPROC`, or in a control group with a `pids.max` of its own.
#![cfg(feature = "native")]
mod common;
use common::*;
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Threads for the process of a case, with the 4 lanes that `common` gives each confined process: 1,200 places' worth.
const LIMIT: u64 = 6000;
const ALONE: &str = "SNOWGLOB_TEST_TASKS";

/// With the limit lowered, 600 machines with two processes each take turns. Without a limit for tasks, machines that rest kept
/// up to three quarters of 16,384 confined processes, five tasks each, until the control group of the service had no task left
/// for anybody, the server's own threads included. Now what the engine allows is below the limit, with a quarter left for the
/// rest, and so is what it keeps.
#[test]
#[ignore = "one case, started by the tests below"]
fn one() {
    if std::env::var(ALONE).as_deref() == Ok("nproc") {
        let r = libc::rlimit { rlim_cur: LIMIT, rlim_max: LIMIT };
        // SAFETY: a plain struct. Before anything is started, so that the engine reads this limit.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NPROC, &r) }, 0);
    }
    let Some(bin) = build("two_that_tick") else { return };
    let mut fs = snowglob_fs::Fs::new();
    put_file(&mut fs, "/t", &std::fs::read(&bin).unwrap(), 0o755);
    std::fs::remove_file(bin).ok();
    let mut cpu = cpus();
    let (places, lanes) = (native::places(), native::NCPU.load(Relaxed));
    println!("TASKS {lanes} lanes, {places} places");
    let stop = AtomicBool::new(false);
    let mut most = 0;
    let mut turn = |m: &mut Machine| loop {
        let r = cpu.run(m, 100_000_000, &stop);
        m.events();
        most = most.max(native::live());
        match r {
            Run::Idle { wake_at: Some(t) } => return m.advance_to(t),
            Run::Idle { wake_at: None } | Run::Stopped => panic!("the program ended"),
            Run::Budget | Run::Event => {}
        }
    };
    let mut all: Vec<Machine> = (0..600)
        .map(|_| {
            // SAFETY: no machine has these files; each copy shares the pages of the program.
            let mut m = Machine::new(unsafe { snowglob_flake::at_rest(|| fs.clone()) }, config());
            m.spawn(spawn(&["/t"])).unwrap();
            turn(&mut m);
            m
        })
        .collect();
    all.iter_mut().for_each(&mut turn);
    println!("TASKS at most {most} confined processes live, of {places} places");
    assert!(most <= places, "{most} confined processes live, beyond the {places} that the engine allows");
    assert!(most * (lanes + 1) <= LIMIT / 4 * 3, "{most} confined processes of {} tasks each, beyond three quarters of {LIMIT}", lanes + 1);
    println!("TASKS ok");
}

fn case(cmd: &mut Command) -> std::io::Result<String> {
    let o = cmd.args(["--exact", "one", "--ignored", "--nocapture", "--test-threads=1"]).output()?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    println!("{out}");
    Ok(out)
}

/// `ulimit -u`: each process may lower its own.
#[test]
fn a_low_ulimit_u_bounds_the_confined_processes() {
    let out = case(Command::new(std::env::current_exe().unwrap()).env(ALONE, "nproc")).unwrap();
    assert!(out.contains("TASKS ok") || out.contains("NOT RUN"), "{out}");
}

/// `TasksMax` of a systemd unit, as in packaging/snowglob.service: a control group whose `pids.max` is lower than what is above it.
/// Needs `systemd-run` with a manager that makes scopes; else NOT RUN.
#[test]
fn a_low_pids_max_bounds_the_confined_processes() {
    let me = std::env::current_exe().unwrap();
    let max = format!("TasksMax={LIMIT}");
    // SAFETY: a plain system call.
    let user = ["--user"].iter().filter(|_| unsafe { libc::geteuid() } != 0);
    let mut c = Command::new("systemd-run");
    c.args(user).args(["--scope", "--quiet", "-p", &max, "--"]).arg(me).env(ALONE, "cgroup");
    let out = match case(&mut c) {
        Ok(out) => out,
        Err(e) => return not_run(&format!("no systemd-run: {e}")),
    };
    if !out.contains("TASKS") {
        return not_run(&format!("systemd-run made no scope: {}", out.lines().next().unwrap_or("")));
    }
    assert!(out.contains("TASKS ok") || out.contains("NOT RUN"), "{out}");
}
