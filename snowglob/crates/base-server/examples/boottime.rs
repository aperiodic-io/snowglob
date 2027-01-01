//! Where the time of a boot goes: `boottime DATA` with a data directory to keep the template in.
use std::sync::Arc;
use std::time::{Duration, Instant};

use snowglob_base_server::auth::{Auth, Limits};
use snowglob_base_server::hub::{Cfg, Hub};
use snowglob_base_server::session::{Mode, Msg, Op, OpKind, Out};
use snowglob_base_server::util::Chan;
use snowglob_base_server::vm::{Input, Real, Slot};

fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let l = Limits { rps: 1e9, burst: 1e9, in_flight: 100, max_keys: 1 };
    snowglob_base_server::vm::prepare().unwrap();
    let make = Box::new(Slot::plain);
    let c = snowglob_crystal::Config { hostname: "x".into(), mem_limit_frames: 1, max_procs: 1, seed: [0; 32], wall_ns: 0 };
    let kind = Box::new(Real(snowglob_crystal::Machine::new(snowglob_fs::Fs::new(), c)));
    let hub = Hub::open(Cfg { data: Some(dir.into()), ..Default::default() }, Auth::open(None, "local", l).unwrap(), make, kind).unwrap();
    if hub.template("default").is_err() {
        let image = hub.cfg.default_image.clone();
        hub.build(snowglob_base_server::tmpl::BuildRequest {
            name: "default".into(),
            image,
            size_mib: 4096,
            auth: None,
            samples: vec![],
            size: Default::default(),
        })
        .unwrap();
        while hub.template("default").is_err() {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let t = hub.template("default").unwrap();
    let mut names = vec![];
    let mut v: Vec<Vec<u64>> = vec![];
    for round in 0..500 {
        let mut k = 0;
        let mut at = Instant::now();
        let mut put = |n: &'static str, ns: Option<u64>| {
            if round == 0 {
                names.push(n);
                v.push(vec![]);
            }
            v[k].push(ns.unwrap_or(at.elapsed().as_nanos() as u64));
            k += 1;
            at = Instant::now();
        };
        // SAFETY: the template's private machine has no guest CPUs; only the disposable copy runs.
        let mut m = unsafe { t.vm().dup() };
        put("dup", None);
        m.apply(&Input::Identity { wall: 1, seed: [1; 32] });
        put("identity", None);
        let argv = vec!["/bin/sh".into(), "-c".into(), "echo 1".into()];
        let i = Input::Spawn { argv, env: (*t.env).clone(), cwd: "/work".into(), user: (0, 0, vec![]), stdin: false };
        put("make spawn", None);
        assert!(m.apply(&i) > 0);
        put("apply spawn", None);
        drop(m);
        put("drop", None);
        let cell = hub.ephemeral(&t, &[], "").map_err(|e| e.1).unwrap();
        put("ephemeral", None);
        let reply = Arc::new(Chan::default());
        let kind = OpKind::Rpc { code: Some("print(1)".into()), payload: None, env: vec![] };
        let op = Op { kind, timeout: Duration::from_secs(9), t0: Instant::now(), stream: false, ephemeral: true, reply: reply.clone() };
        cell.send(&hub, Msg::Op(op), Mode::Request);
        let Some(Out::Done(d)) = reply.recv(Duration::from_secs(9)) else { panic!() };
        assert_eq!(d.output, "1\n");
        put("rpc total", Some(d.summon_ns));
        let ex = d.exec_ns;
        drop((d, cell));
        put("rpc drop", Some(ex));
    }
    for (n, mut s) in names.into_iter().zip(v) {
        s.sort();
        let n = match n {
            "rpc total" => "rpc: send to first instruction",
            "rpc drop" => "rpc: execution",
            n => n,
        };
        println!("{n:32} min {:8} p50 {:8} p99 {:8} ns", s[0], s[s.len() / 2], s[s.len() * 99 / 100]);
    }
    hub.shutdown();
}
