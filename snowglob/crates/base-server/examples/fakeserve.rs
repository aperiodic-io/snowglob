//! The API server around the scripted guest, for tests: `fakeserve DATA PORT delta|acked|tree|off|multi`.
use snowglob_base_server::hub::{Cfg, Durability, Store};
use snowglob_base_server::serve::{serve, Options};
use snowglob_base_server::tmpl::Template;
use snowglob_base_server::vm::{fake::Fake, Input, Slot, Vm};

fn main() -> std::io::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    // With several tenants the front starts this program as `fakeserve serve --worker T --data D`.
    let worker = (a[1] == "serve").then(|| a[3].clone());
    let data = if worker.is_some() { &a[5] } else { &a[1] };
    let listen = ([127, 0, 0, 1], a[2].parse().unwrap_or(0)).into();
    if a[3] == "multi" {
        return snowglob_base_server::front::run(data.into(), listen, 256, vec![], Some(false), None);
    }
    snowglob_base_server::serve::prepare();
    snowglob_base_server::vm::prepare()?;
    let durability = match a.get(3).map(String::as_str) {
        _ if worker.is_some() => Durability::Delta,
        Some("delta" | "acked" | "tree") => Durability::Delta,
        Some("off") => Durability::Off,
        o => panic!("no such mode: {o:?}"),
    };
    // For the tests of a full share.
    let num = |n: &str| a.iter().position(|a| a == n).map_or(0, |i| a[i + 1].parse().unwrap());
    let limits = snowglob_base_server::session::Limits {
        stored_mib: num("--session-stored-mib"),
        life_s: num("--max-lifetime"),
        ..Cfg::default().limits
    };
    let cfg = Cfg {
        limits,
        key_stored_mib: num("--key-stored-mib"),
        data: Some(data.into()),
        durability,
        acked: a[3] == "acked",
        store: if a[3] == "tree" { Store::Tree } else { Store::Files },
        store_mib: Some(std::env::var("STORE_MIB").map_or(64, |n| n.parse().unwrap())),
        lost_max: std::env::var("SNOWGLOB_FAKE_LOST").map_or(100_000, |n| n.parse().unwrap()),
        ckpt_work: std::env::var("SNOWGLOB_FAKE_CKPT_WORK").map_or(30_000, |n| n.parse().unwrap()),
        late: std::time::Duration::from_secs(2),
        late_ns: 0,
        segment_bytes: 64 << 10,
        slots: 2,
        demo: true,
        // The console's own tests need it; SNOWGLOB_FAKE_CONSOLE=0 is a server started without --console.
        console: std::env::var("SNOWGLOB_FAKE_CONSOLE").map_or(true, |v| v != "0"),
        behind_front: worker.is_some(),
        tenant_kib: std::env::var("FAKE_TENANT_KIB").map_or(8 << 20, |n| n.parse().unwrap()),
        proxies: std::env::var("FAKE_PROXY").iter().map(|a| a.parse().unwrap()).collect(),
        public: std::env::var("FAKE_PUBLIC").ok(),
        landlock_optional: a.get(4).is_some_and(|a| a == "--allow-no-landlock"),
        accept_loss: a.get(4).is_some_and(|a| a == "--accept-loss"),
        ..Default::default()
    };
    let socket = std::env::var_os("FAKE_SOCKET").map(Into::into);
    let mut o = Options { listen, max_conns: 256, worker, socket, ..Default::default() };
    // Tests ask as fast as they can, and mean something else by a refusal.
    (o.limits.rps, o.limits.burst) = (1e9, 1e9);
    let make = Box::new(Slot::plain);
    // SNOWGLOB_FAKE_KEEPS: it keeps the pages that didn't change, as a real machine does. Most tests count on all pages being new.
    let fake = || if std::env::var_os("SNOWGLOB_FAKE_KEEPS").is_some() { Fake::that_keeps_pages() } else { Fake::default() };
    serve(cfg, o, make, Box::new(fake()), |hub| {
        // As if somebody built "other" again at each start.
        let other = std::env::var_os("SNOWGLOB_FAKE_OTHER").map(|_| "other");
        // A second one, which a customer has prepared.
        let more = std::env::var("FAKE_TEMPLATE").ok();
        for name in ["default"].into_iter().chain(more.as_deref()).filter(|n| hub.template(n).is_err()).chain(other) {
            let mut vm = fake();
            let env = vec![("PATH".to_string(), "/bin".to_string())];
            let w = Input::Spawn { argv: vec!["python3".into()], env: env.clone(), cwd: "/work".into(), user: (0, 0, vec![]), stdin: true };
            let pid = vm.apply(&w);
            // SAFETY: the scripted fake has no guest CPUs.
            let mut t = unsafe { Template::from_vm(name, Box::new(vm), env, "/work") };
            (t.python, t.rpc) = (Some("python3".into()), Some(pid as u32));
            if std::env::var_os("FAKE_LARGE").is_some() {
                t.disk_kib = (snowglob_base_server::image::IN_MEMORY >> 10) + 1;
            }
            // It says so itself, and tries again when a machine is wanted.
            // SAFETY: the scripted fake has no guest CPUs.
            let _ = unsafe { hub.add_template(t) };
        }
    })
}
