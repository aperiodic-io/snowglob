//! Real programs on N CPUs, each run alternating with the same files natively. Start under `taskset`; see bench.sh.
use crate::*;
use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

fn med(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}
pub fn main(a: &[String]) {
    let n: usize = a[0].parse().unwrap();
    native::NCPU.store(n as u64, Relaxed);
    let sh = |c: &str| vec!["/bin/sh".to_string(), "-c".into(), c.into()];
    let mt = |m: &str, u: usize| sh(&format!("exec mt {m} {u} 400"));
    // name, image, uid, command, runs, result is a rate
    let mut all: BTreeMap<&str, (&str, u32, Vec<String>, usize, bool)> = BTreeMap::new();
    all.insert("pytest", ("xpy", 0, sh(&format!("cd /work && exec python3 -m pytest -q -n {n} -p no:cacheprovider")), 5, false));
    all.insert("python", ("xpy", 0, sh("exec python3 -c 'print(1)'"), 15, false));
    all.insert("make", ("xcc", 0, sh(&format!("cd /work && make -s -B -j{n}")), 5, false));
    all.insert("pgbench", ("xpg", 70, sh(&format!("/bench.sh {} 1", 4)), 3, true));
    for m in ["pipe", "futex", "mutex", "mem", "call", "cpu"] {
        all.insert(m, ("xpg", 0, mt(m, n), 5, true));
        all.insert(Box::leak(format!("{m}1").into_boxed_str()), ("xpg", 0, mt(m, 1), 5, true));
    }
    snowglob_flake::prefault(20000);
    for name in &a[1..] {
        let (im, uid, cmd, runs, rate) = &all[name.as_str()];
        let pid = Command::new("docker").args(["inspect", "-f", "{{.State.Pid}}", im]).output().unwrap().stdout;
        let root = format!("/proc/{}/root", String::from_utf8_lossy(&pid).trim());
        let (s, t) = smp(image(&root), n);
        watch(&s, 55);
        let (mut x, mut y): (Vec<Vec<f64>>, Vec<Vec<f64>>) = (vec![], vec![]);
        let mut old = stats(&s);
        let runs = std::env::var("PK_RUNS").ok().and_then(|r| r.parse().ok()).unwrap_or(*runs);
        for i in 0..runs + 1 {
            let t = Instant::now();
            let r = std::ffi::CString::new(root.clone()).unwrap();
            let mut c = Command::new(&cmd[0]);
            c.args(&cmd[1..]).env_clear().env("PATH", PATH).env("HOME", "/tmp").env("PGUSER", "postgres").stdin(Stdio::null());
            // SAFETY: only system calls between fork and exec.
            let o = unsafe {
                c.pre_exec(move || {
                    if libc::chroot(r.as_ptr()) + libc::chdir(c"/tmp".as_ptr()) == 0 {
                        Ok(())
                    } else {
                        Err(std::io::Error::last_os_error())
                    }
                })
            }
            .uid(0);
            let id = *uid;
            let o = unsafe {
                o.pre_exec(move || if libc::setgid(id) + libc::setuid(id) == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) })
            }
            .output()
            .unwrap();
            let nat = t.elapsed().as_secs_f64() * 1e3;
            let (code, out, ours) = exec(&s, spec(cmd, *uid), false);
            let (a, b) = (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&out).into_owned());
            if Some(code) != o.status.code() || i == 0 && std::env::var("PK_SHOW").is_ok() {
                println!(
                    "{name}: exit {code}, native {:?}\n--- ours\n{b}\n--- native\n{a}{}",
                    o.status,
                    String::from_utf8_lossy(&o.stderr)
                );
            }
            let nums = |s: &str| s.split_whitespace().filter_map(|w| w.parse().ok()).collect::<Vec<f64>>();
            if i == 0 {
                old = stats(&s);
            } else {
                x.push(if *rate { nums(&a) } else { vec![nat] });
                y.push(if *rate { nums(&b) } else { vec![ours] });
            }
        }
        for k in 0..x[0].len().min(y.iter().map(|y| y.len()).min().unwrap()) {
            let (a, b) = (med(&mut x.iter().map(|x| x[k]).collect::<Vec<_>>()), med(&mut y.iter().map(|y| y[k]).collect::<Vec<_>>()));
            let (what, r) = if *rate { ("/s", a / b) } else { ("ms", b / a) };
            println!("{name:<8} {n} cpu  native {a:>10.1} {what}  ours {b:>10.1} {what}  {r:.2}x slower  n {runs}");
        }
        if std::env::var("PK_LINE").is_ok() {
            println!("    {} runs: {}", runs, line(&stats(&s), &old));
        }
        s.finish(t);
    }
}
