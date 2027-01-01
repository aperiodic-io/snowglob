//! `snowglob run` and the small maintenance commands.
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::auth::{Auth, Limits};
use crate::hub::{Cfg, Hub};
use crate::sched::MakeSlot;
use crate::session::{Msg, Op, OpKind, Out, Tap};
use crate::tmpl::{is_postgres, pull, Template, WarmUp};
use crate::util::{lock, Chan, J};
use crate::vm::{Real, Vm};
use crate::wal::Dec;

#[derive(Default)]
pub struct Spec {
    pub image: String,
    pub env: Vec<(String, String)>,
    pub args: Vec<String>,
    pub name: Option<String>,
    pub sandbox: bool,
    /// Wake for the guest's timers even while nobody is connected.
    pub keep_timers: bool,
    /// Sample commands, see `Hub::warm_code`.
    pub samples: Vec<String>,
    /// Those that the operator trusts. Read before the process gives up its access to files.
    pub registries: Vec<crate::registry::Registry>,
}
const NO_LIMITS: Limits = Limits { rps: 1e9, burst: 1e9, in_flight: usize::MAX, max_keys: 0 };

/// Run an image's entrypoint as a machine that sleeps between connections. With a data directory
/// the machine survives anything the host does; starting again continues it.
pub fn run(cfg: Cfg, spec: Spec, make: MakeSlot, kind: Box<dyn Vm>) -> Result<(), String> {
    let t0 = Instant::now();
    crate::serve::prepare();
    // Before the walls, which leave us no way to start a program: one process to start the helper of
    // one image. Without a data directory there is nowhere for a helper to put the files of one.
    if spec.sandbox {
        if let Some(d) = cfg.data.as_deref() {
            crate::pull::start(d, cfg.landlock_optional).map_err(|e| format!("cannot start the image helper: {e}"))?;
        }
        crate::serve::confine(&cfg, &[]).map_err(|e| format!("cannot confine the process: {e}"))?;
    } else {
        crate::serve::reap_children();
    }
    let name = spec.name.clone().unwrap_or_else(|| {
        let base = spec.image.rsplit('/').next().unwrap_or("main");
        base.split([':', '@']).next().unwrap_or("main").into()
    });
    let hub = Hub::open(cfg, Auth::open(None, "local", NO_LIMITS).map_err(|e| e.to_string())?, make, kind).map_err(|e| e.to_string())?;
    static MAIN: AtomicI64 = AtomicI64::new(0);
    static STATUS: AtomicI64 = AtomicI64::new(-1);
    static EXITS: Mutex<Vec<(i64, i32)>> = Mutex::new(Vec::new());
    // Threads that run guests may not wait for a disk, so another one shows the output once that is allowed. The queue is short:
    // a guest that writes faster than somebody reads waits.
    let (out, shown) = std::sync::mpsc::sync_channel::<(Vec<u8>, u64)>(64);
    let h = hub.clone();
    let over = Arc::new(AtomicBool::new(false));
    let ending = over.clone();
    let printer = std::thread::Builder::new().name("output".into()).spawn(move || {
        let mut failed = false;
        for (b, lsn) in shown {
            if b.is_empty() {
                break;
            }
            // A disk that fails may get well: the output waits for that, and the guest for the output.
            failed |= lsn > 0
                && h.keep().is_some_and(|k| loop {
                    if k.commit(lsn) {
                        break false;
                    }
                    if k.lost(lsn) || k.trouble().is_none() || ending.load(Relaxed) {
                        break lsn > k.durable() || k.lost(lsn);
                    }
                });
            if failed {
                eprintln!("snowglob: the state could not be stored; output that depends on it is not shown");
                failed = false;
                continue;
            }
            let _ = std::io::stdout().write_all(&b).and_then(|_| std::io::stdout().flush());
        }
    });
    let mut printer = Some(printer.map_err(|e| e.to_string())?);
    let end = out.clone();
    // Show the rest, after the last state is stored.
    let mut drain = move || {
        // Now it waits for a broken disk only some seconds more.
        over.store(true, Relaxed);
        let _ = end.send((vec![], 0));
        let _ = printer.take().map(|p| p.join());
    };
    let _ = hub.tap.set(Box::new(move |_, pid, t| match t {
        Tap::Output(b, lsn) => {
            if !b.is_empty() {
                let _ = out.send((b.to_vec(), lsn));
            }
        }
        Tap::Exit(s) if pid as i64 == MAIN.load(Relaxed) => STATUS.store(s as i64, Relaxed),
        Tap::Exit(s) => lock(&EXITS).push((pid as i64, s)),
    }));
    let rec = lock(&hub.recovered).clone();
    let cell = hub.cell(&name);
    let resumed = cell.as_ref().is_some_and(|c| lock(&c.core).s.vm.usage().procs > 0);
    let cell = match cell {
        Some(c) => c,
        None => {
            println!("pulling {}", spec.image);
            let img = pull(&spec.image, None, &spec.registries, hub.cfg.largest_image(), u64::MAX, hub.cfg.data.as_deref())?;
            let mut env = crate::tmpl::env_with_home(&img, &img.config.user_spec);
            spec.env.iter().for_each(|(k, v)| crate::session::set_env(&mut env, k, v));
            // SAFETY: this image was just pulled and no machine made from it has run.
            let mut m = Real(unsafe { hub.machine(&img, &Default::default()) }?);
            // SAFETY: this machine was just made from the image and has never run.
            unsafe { snowglob_flake::at_rest(|| m.seal()) };
            // SAFETY: the sealed machine has never run and is stopped before publication and every later copy.
            let mut t = unsafe { Template::from_vm(&name, Box::new(m), env, &img.config.workdir) };
            t.image = Some(spec.image.clone());
            t.sleep_through = is_postgres(&img) && !spec.keep_timers;
            t.samples = spec.samples.clone();
            if is_postgres(&img) {
                t.samples.insert(0, crate::tmpl::SAMPLE_POSTGRES.into());
            }
            t.main = Some((img.config.argv(&spec.args), (img.config.user.uid, img.config.user.gid, img.config.user.groups.clone())));
            // SAFETY: the machine was sealed above and has never run; publication stores only this stopped template.
            let t = unsafe { hub.add_template(t) }?;
            println!("pulled in {:.1} s; starting", t0.elapsed().as_secs_f64());
            let (c, _, _) = hub.create(Some(&name), &t, &[], Default::default(), None, true, "").map_err(|e| e.1)?;
            c
        }
    };
    let start = |kind| {
        let reply = Arc::new(Chan::default());
        let op = Op { kind, timeout: Duration::MAX, t0: Instant::now(), stream: false, ephemeral: false, reply: reply.clone() };
        cell.send_away(&hub, Msg::Op(op));
        match reply.recv(Duration::from_secs(30)) {
            Some(Out::Val { r: Ok(j), .. }) => Ok(j.get("pid").u64().unwrap_or(0) as i64),
            Some(Out::Val { r: Err(e), .. }) => Err(e.1),
            _ => Err("the machine did not start".to_string()),
        }
    };
    // Postgres builds caches when the first session starts. Have one before the state is sealed, so
    // that no client pays for it.
    let mut warm = resumed || cell.template.main.is_none() || !lock(&cell.core).s.env.iter().any(|e| e.0 == "PG_MAJOR");
    let mut probe = None;
    // Code for the sample commands: before the first start is announced, or behind a resumed machine.
    let compile = || {
        let c = lock(&cell.core);
        // SAFETY: acquiring the core lock waits for `drive` to park the guest between turns.
        let (vm, env, cwd, t) = (unsafe { c.s.vm.dup() }, c.s.env.clone(), "/".to_string(), &cell.template);
        drop(c);
        // SAFETY: the source is a stopped copy made between guest turns; only its disposable copies run in the worker.
        unsafe { hub.warm_code(vec![WarmUp { vm, env, cwd, shell: t.shell.clone(), rpc: None, samples: t.samples.clone() }]) }
    };
    let mut compiling = if resumed { compile().map(|_| None) } else { Ok(None) }.map_err(|e| e.to_string())?;
    let mut compiled = resumed || cell.template.samples.is_empty();
    if resumed {
        println!("resumed {name} in {:.1} ms ({} log records)", rec.ms, rec.records);
    } else {
        let (argv, user) = cell.template.main.clone().ok_or("this session was not made by 'snowglob run'")?;
        let env = (*lock(&cell.core).s.env).clone();
        MAIN.store(start(OpKind::Main { argv, env, user })?, Relaxed);
    }
    let _ = std::io::stdout().flush();
    let mut announced = false;
    let mut sealed = resumed;
    while !crate::serve::terminated(Duration::from_millis(if sealed { 500 } else { 20 })) {
        let status = STATUS.load(Relaxed);
        if status >= 0 {
            hub.shutdown();
            drain();
            println!("{name} exited with status {status}");
            std::process::exit(status as i32);
        }
        if let Some(pid) = probe {
            let Some(status) = lock(&EXITS).iter().find(|e| e.0 == pid).map(|e| e.1) else { continue };
            // It fails while the server is still starting.
            (probe, warm) = (None, status == 0);
        }
        if (announced && sealed) || cell.mode() != "asleep" {
            continue;
        }
        if !warm && t0.elapsed() < Duration::from_secs(600) {
            let (up, mut env) = {
                let core = lock(&cell.core);
                (core.s.svcs.contains_key(&5432), (*core.s.env).clone())
            };
            if up {
                let get = |k: &str| env.iter().find(|e| e.0 == k).map(|e| e.1.clone()).filter(|v| !v.is_empty());
                let user = get("POSTGRES_USER").unwrap_or_else(|| "postgres".into());
                let db = get("POSTGRES_DB").unwrap_or_else(|| user.clone());
                if let Some(p) = get("POSTGRES_PASSWORD") {
                    env.push(("PGPASSWORD".into(), p));
                }
                let argv = ["psql", "-Xqw", "-o", "/dev/null", "-U", &user, "-d", &db, "-c", "select 1"].map(String::from).to_vec();
                probe = Some(start(OpKind::Main { argv, env, user: (0, 0, vec![]) })?);
            }
            continue;
        }
        if !compiled {
            let h: &mut std::thread::JoinHandle<()> = match &mut compiling {
                Some(h) => h,
                n => n.insert(compile().map_err(|e| e.to_string())?),
            };
            compiled = h.is_finished();
            continue;
        }
        let mut core = lock(&cell.core);
        if core.bound.values().any(|b| b.host_port != 0) || hub.cfg.publish.is_empty() {
            if !sealed {
                // The initialised state becomes the starting point.
                // SAFETY: acquiring the core lock waits for `drive` to park the guest between turns.
                unsafe { hub.checkpoint(&cell, &mut core) };
                sealed = true;
            }
            announced = true;
            let u = core.s.vm.usage();
            for (p, b) in core.bound.iter().filter(|b| b.1.host_port != 0) {
                println!("{name} listens on {}:{} (guest port {p})", hub.cfg.expose_ip, b.host_port);
            }
            println!("ready after {:.1} s; asleep in {} MiB", t0.elapsed().as_secs_f64(), u.ram_kib >> 10);
            let _ = std::io::stdout().flush();
        }
    }
    println!("saving {name}");
    hub.shutdown();
    drain();
    Ok(())
}

pub fn recover(cfg: Cfg, make: MakeSlot, kind: Box<dyn Vm>) -> Result<(), String> {
    crate::serve::prepare();
    // The zygote was started by `engine()` before this was called; reap it when it ends.
    // Nothing here waits for a child, so the default handler is not needed.
    crate::serve::reap_children();
    // Nothing may be exposed or resumed here, only brought up to date.
    let cfg = Cfg { publish: vec![(0, 0)], ..cfg };
    let hub = Hub::open(cfg, Auth::open(None, "local", NO_LIMITS).map_err(|e| e.to_string())?, make, kind).map_err(|e| e.to_string())?;
    let r = lock(&hub.recovered).clone();
    hub.shutdown();
    println!("{} sessions, {} records in {:.1} ms", r.sessions, r.records, r.ms);
    r.failed.iter().for_each(|f| println!("failed: {f}"));
    if r.failed.is_empty() {
        Ok(())
    } else {
        Err(format!("{} sessions could not be recovered completely", r.failed.len()))
    }
}

pub fn inspect(dir: &Path) -> Result<(), String> {
    let mut l: Vec<_> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    l.sort();
    for p in l {
        let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let len = std::fs::metadata(&p).map_or(0, |m| m.len());
        if n.starts_with("s-") && !n.ends_with(".bad") {
            match crate::image::ImageFile::load(&p) {
                Ok((_, meta, pages)) => {
                    let mut d = Dec(&meta);
                    let (engine, lsn, name) = (d.s().unwrap_or_default(), d.u().unwrap_or(0), d.s().unwrap_or_default());
                    println!("checkpoint {n}: session {name}, log position {lsn}, {} pages, {} KiB, {engine}", pages.0.len(), len >> 10);
                }
                Err(e) => println!("checkpoint {n}: {e}"),
            }
        } else if n.starts_with("t-") {
            println!("template {n}: {} KiB", len >> 10);
        } else if n.starts_with("cpu-") && p.is_dir() {
            println!("made on another kind of processor, in {n}:");
            inspect(&p)?;
        }
    }
    let names = [
        "version", "create", "input", "push", "undo", "branch", "checkout", "meta", "mark", "delete", "image", "pop", "timers", "trim",
        "roll",
    ];
    let mut counts = vec![(0u64, 0u64); names.len()];
    let end = crate::wal::scan(dir, |_, b| {
        if let Some(c) = counts.get_mut(b[0] as usize) {
            *c = (c.0 + 1, c.1 + b.len() as u64);
        }
    })
    .map_err(|e| e.to_string())?;
    println!("log ends at {end}");
    for (n, c) in names.iter().zip(counts).filter(|(_, c)| c.0 > 0) {
        println!("  {n}: {} records, {} bytes", c.0, c.1);
    }
    Ok(())
}

/// Root goes on as the owner of `dir`, for good. What it makes there then belongs to the server, and what the server may have laid there leads
/// to nothing the server couldn't reach itself.
fn as_owner(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let Ok(m) = std::fs::metadata(dir) else { return Ok(()) };
    let ok = |r: i32| if r == 0 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
    // SAFETY: no pointers are used, and the C library does it for all threads.
    unsafe {
        if libc::geteuid() != 0 || m.uid() == 0 {
            return Ok(());
        }
        ok(libc::setgroups(0, std::ptr::null()))?;
        ok(libc::setgid(m.gid()))?;
        ok(libc::setuid(m.uid()))
    }
}
pub fn keys(dir: &Path, tenant: Option<&str>, op: &str, arg: &str) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    // Without a tenant this is about a server that has only one.
    let sub = tenant.map_or(dir.into(), |t| crate::front::tenant_dir(dir, t));
    let tenant = tenant.unwrap_or("local");
    if !crate::auth::valid_name(tenant) {
        return Err("tenant names are 1-64 letters, digits, '-', '_' or '.'".into());
    }
    as_owner(dir).map_err(e)?;
    std::fs::create_dir_all(&sub).map_err(e)?;
    let a = Auth::open(Some(&sub), tenant, Limits { max_keys: 1000, ..NO_LIMITS }).map_err(e)?;
    match op {
        "add" | "manager" | "admin" => {
            let (secret, k) = a.make_with(arg, op == "admin", op != "add").map_err(e)?;
            println!("{secret}\n{} for tenant {tenant}; the key is shown once", k.id);
        }
        "list" => {
            for k in a.all() {
                let state = if k.active.load(Relaxed) { "active" } else { "revoked" };
                let kind = if k.admin {
                    "admin"
                } else if k.may_manage() {
                    "manager"
                } else {
                    "key"
                };
                println!("{}  {}...  {state:7}  {kind:7}  {}  {}", k.id, k.prefix, k.tenant, k.label);
            }
        }
        "revoke" => {
            a.all().iter().find(|k| k.id == arg).ok_or("no such key")?;
            a.revoke(arg).map_err(e)?;
        }
        _ => return Err("operations are add, manager, admin, list and revoke".into()),
    }
    Ok(())
}

/// Minimal HTTP client for plain-HTTP servers. Returns status and body.
pub struct Client {
    host: String,
    key: String,
    s: std::io::BufReader<std::net::TcpStream>,
}
impl Client {
    pub fn new(host: &str, key: &str) -> std::io::Result<Client> {
        let s = std::net::TcpStream::connect(host)?;
        s.set_nodelay(true)?;
        Ok(Client { host: host.into(), key: key.into(), s: std::io::BufReader::new(s) })
    }
    /// How long `call` waits for the server to send or take something before it fails. Without one it waits without end.
    pub fn deadline(&mut self, d: std::time::Duration) -> std::io::Result<()> {
        self.s.get_mut().set_read_timeout(Some(d))?;
        self.s.get_mut().set_write_timeout(Some(d))
    }
    pub fn call(&mut self, method: &str, path: &str, body: &[u8]) -> std::io::Result<(u16, Vec<u8>)> {
        use std::io::BufRead;
        let mut m = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\n\r\n",
            self.host,
            self.key,
            body.len()
        )
        .into_bytes();
        m.extend_from_slice(body);
        self.s.get_mut().write_all(&m)?;
        let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "malformed reply");
        let (mut status, mut len) = (0, 0);
        loop {
            let mut l = String::new();
            if self.s.read_line(&mut l)? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            let l = l.trim_end();
            if l.is_empty() {
                break;
            }
            if status == 0 {
                status = l.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
            } else if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().map_err(|_| bad())?;
            }
        }
        let mut b = vec![0; len];
        self.s.read_exact(&mut b)?;
        Ok((status, b))
    }
}
pub fn client_exec(session: Option<String>, cmd: &str) -> Result<(), String> {
    let url = std::env::var("SNOWGLOB_URL").unwrap_or_else(|_| "http://127.0.0.1:8787".into());
    let host = url.strip_prefix("http://").ok_or("SNOWGLOB_URL must start with http://")?.trim_end_matches('/');
    let key = std::env::var("SNOWGLOB_API_KEY").map_err(|_| {
        "set SNOWGLOB_API_KEY to an API key. The server printed one at its first start; on its host, 'snowglob keys add LABEL' makes another"
    })?;
    let name = session.clone().unwrap_or_else(|| "once".into());
    if !crate::auth::valid_name(&name) {
        return Err(format!("{name:?} cannot be the name of a session: 1 to 64 letters, digits, '-', '_' or '.'"));
    }
    let mut c =
        Client::new(host, &key).map_err(|e| format!("{host}: {e}. Does 'snowglob serve' run there? SNOWGLOB_URL says where it is"))?;
    let q = crate::obj! {"command" => cmd, "create_if_missing" => true, "ephemeral" => session.is_none(), "timeout_ms" => 3_600_000};
    let (_, b) = c.call("POST", &format!("/v1/sessions/{name}/exec"), q.to_string().as_bytes()).map_err(|e| e.to_string())?;
    let j = J::parse(&b)?;
    print!("{}", j.get("result").get("output").str().unwrap_or(""));
    if let Some(e) = j.get("error").str() {
        return Err(e.into());
    }
    std::process::exit(j.get("result").get("exit_code").u64().unwrap_or(1) as i32)
}
