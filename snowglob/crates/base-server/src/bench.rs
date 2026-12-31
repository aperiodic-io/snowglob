//! `snowglob bench`: what a machine costs, from the clone alone to complete pieces of work.
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::{burst, pick};
use crate::auth::{Auth, Limits};
use crate::hub::{Cfg, Hub};
use crate::obj;
use crate::sched::MakeSlot;
use crate::session::{Mode, Msg, Op, OpKind, Out};
use crate::tmpl::BuildRequest;
use crate::util::{unix_ns, Chan, J};
use crate::vm::Vm;

fn row(name: &str, v: &mut [u64]) {
    v.sort_unstable();
    let us = |q| pick(v, q).map_or(f64::NAN, |x| x as f64 / 1e3);
    println!("{name:<44} {:>10.2} {:>10.2} {:>10.2} {:>10.2}   n={}", us(0.0), us(0.5), us(0.95), us(0.99), v.len());
}

/// (first output, everything) in ns for one command on a machine of its own.
pub fn once(hub: &Arc<Hub>, cmd: &str) -> Result<(u64, u64), String> {
    let t = hub.template("default").map_err(|e| e.1)?;
    let ch = Arc::new(Chan::default());
    let t0 = Instant::now();
    let cell = hub.ephemeral(&t, &[], "").unwrap_or_else(|e| panic!("{}", e.1));
    let kind = OpKind::Exec { cmd: cmd.into(), env: vec![] };
    let op = Op { kind, timeout: Duration::from_secs(120), t0, stream: true, ephemeral: true, reply: ch.clone() };
    cell.send(hub, Msg::Op(op), Mode::Request);
    let mut first = None;
    loop {
        match ch.recv(Duration::from_secs(130)) {
            Some(Out::Data { .. }) => {
                first.get_or_insert_with(|| t0.elapsed().as_nanos() as u64);
            }
            Some(Out::Done(d)) => {
                let all = t0.elapsed().as_nanos() as u64;
                if d.code != 0 || d.error.is_some() {
                    return Err(format!("{cmd}: status {}, {:?} {}", d.code, d.error, d.output));
                }
                return Ok((first.unwrap_or(all), all));
            }
            Some(Out::Val { r, .. }) => return Err(r.err().map_or("unexpected reply".into(), |e| e.1)),
            None => return Err(format!("{cmd}: no answer")),
        }
    }
}

pub fn bench(cfg: Cfg, make: MakeSlot, kind: Box<dyn Vm>, save: bool) -> Result<(), String> {
    let none = Limits { rps: 1e9, burst: 1e9, in_flight: usize::MAX, max_keys: 0 };
    let hub = Hub::open(cfg, Auth::open(None, "local", none).map_err(|e| e.to_string())?, make, kind).map_err(|e| e.to_string())?;
    if hub.template("default").is_err() {
        let image = hub.cfg.default_image.clone();
        hub.build(BuildRequest {
            name: "default".into(),
            image,
            size_mib: hub.cfg.largest_image(),
            auth: None,
            samples: vec![],
            size: Default::default(),
        })?;
        let t = Instant::now();
        while hub.template("default").is_err_and(|e| e.0 != 422) && t.elapsed() < Duration::from_secs(600) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let t = hub.template("default").map_err(|e| e.1)?;
    println!("{:<44} {:>10} {:>10} {:>10} {:>10}", "microseconds", "min", "p50", "p95", "p99");
    let mut clone = Vec::new();
    for _ in 0..2000 {
        let t0 = Instant::now();
        // SAFETY: `Template`'s constructors require rest for every copy; only the short-lived copy is mutable.
        let m = unsafe { t.vm().dup() };
        clone.push(t0.elapsed().as_nanos() as u64);
        drop(m);
    }
    row("clone a machine", &mut clone);
    // Bursts of one do not queue, so this is the latency of a single boot.
    let mut boot: Vec<u64> = (0..500).flat_map(|_| burst(&hub, &t, 1, "").summon).collect();
    if boot.is_empty() {
        return Err("no machine completed the boot command".into());
    }
    row("boot: dispatch to first guest instruction", &mut boot);
    let mut shell = Vec::new();
    for (label, cmd, n) in [
        ("sh: echo", "echo hello", 200),
        ("sh: 1k loop iterations", "echo start; i=0; while [ $i -lt 1000 ]; do i=$((i+1)); done; echo $i", 50),
        ("sh: 10k loop iterations", "echo start; i=0; while [ $i -lt 10000 ]; do i=$((i+1)); done; echo $i", 20),
        ("sh: 100k loop iterations", "echo start; i=0; while [ $i -lt 100000 ]; do i=$((i+1)); done; echo $i", 5),
    ] {
        let mut r = (0..n).map(|_| once(&hub, cmd)).collect::<Result<Vec<_>, _>>()?;
        row(&format!("{label}, first output"), &mut r.iter().map(|x| x.0).collect::<Vec<_>>());
        let mut all: Vec<u64> = r.drain(..).map(|x| x.1).collect();
        row(&format!("{label}, complete"), &mut all);
        if shell.is_empty() {
            shell = all;
        }
    }
    for n in [100, 1000] {
        let mut b = burst(&hub, &t, n, "");
        let failed = n - b.done.len();
        row(&format!("burst of {n}, boot"), &mut b.summon);
        println!("{:<44} {:>10.0} machines/s, {failed} failed", "", b.done.len() as f64 / b.wall.as_secs_f64());
    }
    let mut native = Vec::new();
    for _ in 0..200 {
        let t0 = Instant::now();
        let o = std::process::Command::new("/bin/sh").args(["-c", "echo hello"]).output().map_err(|e| e.to_string())?;
        native.push(t0.elapsed().as_nanos() as u64);
        assert_eq!(o.stdout, b"hello\n");
    }
    row("host process, no isolation: sh -c echo", &mut native);
    if save {
        let r = |id: &str, name: &str, v: &[u64]| {
            let us = |q| pick(v, q).map(|x| x as f64 / 1e3);
            obj! {
                "id" => id, "name" => name, "cold_p50_us" => us(0.5), "cold_p95_us" => us(0.95), "warm_p50_us" => J::Null,
                "idle_bytes" => J::Null, "sample_count" => v.len(),
            }
        };
        let j = obj! {
            // No name of the host: the console shows this to anybody, without a key.
            "measured_at" => date(unix_ns() / 1_000_000_000), "host" => J::Null,
            "method" => "Time from the request to start until the complete output of sh -c 'echo hello', one at a time.",
            "rows" => vec![r("snowglob", "snowglob", &shell), r("process", "Host process (no isolation)", &native)],
        };
        let dir = hub.cfg.data.as_ref().ok_or("--save needs a data directory")?;
        crate::wal::write_atomic(&dir.join("comparison.json"), j.to_string().as_bytes()).map_err(|e| e.to_string())?;
    }
    hub.shutdown();
    Ok(())
}

/// Calendar date of a Unix time, by counting days in 400-year cycles that start in March.
fn date(unix: u64) -> String {
    let z = unix / 86_400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    format!("{:04}-{m:02}-{d:02}", yoe + era * 400 + (m <= 2) as u64)
}

#[test]
fn dates() {
    for (t, d) in [(0, "1970-01-01"), (951_782_400, "2000-02-29"), (1_709_251_199, "2024-02-29"), (1_798_761_599, "2026-12-31")] {
        assert_eq!(date(t), d);
    }
}
