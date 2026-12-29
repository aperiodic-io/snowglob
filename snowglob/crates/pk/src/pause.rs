//! pause ROOT CPUS TIMES [HOW]...: the host stops our processes and lets them go on. No program in a machine may notice more than the time:
//! nobody dies, and no call is done twice or left out (guest/once.c). HOW: `all` is Ctrl-Z and `fg` in short turns; `long` the same for
//! longer than any limit of our watchdog; `ours` and `theirs` stop only our kernel, or only the confined processes; `trace` attaches a
//! debugger to our kernel for a moment; `freeze` and `freeze2` use the freezer of the
//! host's cgroups, version 1 or 2, as `docker pause` does, and need root.
//! The programs run in a `pk run` of their own. The control: PK_ONCE=1.
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

const SHORT: &str = "echo begun; i=0; while [ $i -lt 1200 ]; do /bin/true || exit 1; i=$((i+1)); done; echo right";
/// The freezers of cgroups version 1 and 2: folder, file, and what to write to stop and to go on.
const FREEZERS: [(&str, &str, &str, &str, &str); 3] = [
    ("freeze", "/sys/fs/cgroup/freezer", "freezer.state", "FROZEN", "THAWED"),
    ("freeze2", "/sys/fs/cgroup/unified", "cgroup.freeze", "1", "0"),
    ("freeze2", "/sys/fs/cgroup", "cgroup.freeze", "1", "0"),
];
/// The one for `how` that this host has, with a group of our own in it.
fn freezer(how: &str) -> Option<(String, &'static str, &'static str, &'static str)> {
    FREEZERS.iter().filter(|f| f.0 == how).find_map(|(_, dir, file, on, off)| {
        let own = format!("{dir}/pk-pause");
        let _ = std::fs::create_dir(&own);
        std::path::Path::new(&own).join(file).exists().then_some((own, *file, *on, *off))
    })
}

/// Everybody `p` has started, and whom they have started.
fn below(p: i32) -> Vec<i32> {
    let parent =
        |d: &str| std::fs::read_to_string(format!("/proc/{d}/stat")).ok()?.rsplit(')').next()?.split(' ').nth(2)?.parse::<i32>().ok();
    let names = || std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().into_string().ok());
    let all: Vec<(i32, i32)> = names().filter_map(|d| Some((d.parse().ok()?, parent(&d)?))).collect();
    let mut out = vec![p];
    let mut i = 0;
    while i < out.len() {
        let of = out[i];
        out.extend(all.iter().filter(|x| x.1 == of).map(|x| x.0));
        i += 1;
    }
    out.split_off(1)
}
/// Stop them for `ms`. False: not possible here. Err: `p` ended meanwhile and was waited for here, with that status.
fn stop(how: &str, p: i32, ms: u64) -> Result<bool, i32> {
    let wait = || std::thread::sleep(Duration::from_millis(ms));
    // SAFETY: plain system calls on our child, which has not been waited for, and on those below it.
    let send = |to: &[i32], s| to.iter().for_each(|t| _ = unsafe { libc::kill(*t, s) });
    let them = match how {
        "all" | "long" => vec![-p],
        "ours" => vec![p],
        "theirs" => below(p),
        "trace" => unsafe {
            // PTRACE_SEIZE, PTRACE_INTERRUPT, and let go. Only the first thread: a debugger takes one after the other as well.
            if libc::ptrace(0x4206, p, 0, 0) != 0 {
                return Ok(false);
            }
            libc::ptrace(0x4207, p, 0, 0);
            // It may have ended just before: then this wait is its last, and nobody may wait for it again.
            let mut st = 0;
            libc::waitpid(p, &mut st, libc::__WALL);
            if libc::WIFEXITED(st) || libc::WIFSIGNALED(st) {
                return Err(st);
            }
            wait();
            libc::ptrace(libc::PTRACE_DETACH, p, 0, 0);
            return Ok(true);
        },
        _ => {
            let Some((own, file, on, off)) = freezer(how) else { return Ok(false) };
            let w = |f: &str, what: &str| std::fs::write(format!("{own}/{f}"), what).is_ok();
            let ok = std::iter::once(p)
                .chain(below(p))
                .all(|t| w("cgroup.procs", &t.to_string()) || !std::path::Path::new(&format!("/proc/{t}")).exists());
            let ok = ok && w(file, on);
            wait();
            return Ok(w(file, off) && ok);
        }
    };
    send(&them, libc::SIGSTOP);
    wait();
    send(&them, libc::SIGCONT);
    Ok(true)
}
pub fn main(a: &[String]) {
    let (cpus, times): (&str, usize) = (&a[1], a[2].parse().unwrap());
    let kinds: [(&str, &str, &str); 4] = [
        ("calls that count", "exec once 40000", "once: 0 wrong"),
        ("short programs", SHORT, "right"),
        ("poll and sockets", "echo begun; exec wake 40000", ", 0 wrong"),
        ("a sleeper", "echo begun; sleep 1; echo right", "right"),
    ];
    let mut hows: Vec<&str> = a[3..].iter().map(|s| s.as_str()).collect();
    if hows.is_empty() {
        hows = vec!["all", "long", "ours", "theirs", "trace", "freeze", "freeze2"];
    }
    let (mut bad, mut few) = (0, false);
    for how in hows {
        if how.starts_with("freeze") && freezer(how).is_none() {
            println!("skipped: {how} needs root and version {} of the host's cgroups", if how == "freeze" { 1 } else { 2 });
            few = true;
            continue;
        }
        for (name, script, want) in kinds {
            let (mut harmed, mut stops) = (vec![], 0);
            for i in 0..times {
                let mut c = Command::new(std::env::current_exe().unwrap());
                c.args(["run", &a[0], cpus, "--", "sh", "-c", script]).env("PK_SECS", "30").process_group(0);
                let mut c = c.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
                // Loading the image takes longer than all the stops together, and there is nobody to harm yet.
                let (mut said, mut out) = (BufReader::new(c.stdout.take().unwrap()), String::new());
                while said.read_line(&mut out).unwrap() > 0 && !out.ends_with("begun\n") {}
                // Not at the same place each time.
                std::thread::sleep(Duration::from_millis(i as u64 * 7 % 40));
                let turns: Vec<u64> = if how == "long" { vec![1500] } else { [30, 2, 5].into_iter().chain([1; 40]).collect() };
                let mut ended = false;
                for ms in turns {
                    if c.try_wait().unwrap().is_some() {
                        break;
                    }
                    match stop(how, c.id() as i32, ms) {
                        Ok(true) => stops += 1,
                        Ok(false) => break,
                        Err(_) => {
                            ended = true;
                            break;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                said.read_to_string(&mut out).unwrap();
                if !ended {
                    c.wait().unwrap();
                }
                if !out.contains(want) {
                    harmed.push(format!("it said only {out:?}"));
                }
            }
            few |= stops < times * if how == "long" { 1 } else { 15 };
            println!(
                "{} {how}, {name}: {} of {times} harmed by {stops} stops {}",
                if harmed.is_empty() { "right" } else { "WRONG" },
                harmed.len(),
                harmed.first().unwrap_or(&String::new())
            );
            bad += harmed.len();
        }
    }
    for (_, dir, ..) in FREEZERS {
        let _ = std::fs::remove_dir(format!("{dir}/pk-pause"));
    }
    let what = if bad > 0 {
        "WRONG"
    } else if few {
        "not enough samples:"
    } else {
        "ok"
    };
    println!("{what} pause: {bad} programs harmed");
    std::process::exit((what != "ok") as i32);
}
