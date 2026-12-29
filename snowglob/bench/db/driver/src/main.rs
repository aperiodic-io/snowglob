//! Load generator: N tests on W workers. Each test gets an isolated database from a provider, runs a script
//! over TCP, checks the answers and gives the database back. Prints one JSON object.
use postgres::{Client, Config, NoTls, SimpleQueryMessage};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

type R<T> = Result<T, String>;
fn e2s(e: impl std::fmt::Display + std::fmt::Debug) -> String {
    format!("{e:?}").chars().take(400).collect()
}

struct Opts(std::collections::HashMap<String, String>);
impl Opts {
    fn s(&self, k: &str) -> &str {
        self.0.get(k).map(|s| &**s).unwrap_or("")
    }
    fn n(&self, k: &str, d: usize) -> usize {
        self.0.get(k).map_or(d, |v| v.parse().unwrap_or_else(|_| panic!("--{k} wants a number")))
    }
}

/// What a worker keeps between tests.
#[derive(Default)]
struct Worker {
    admin: Option<Client>,
    http: Option<BufReader<TcpStream>>,
}
/// A database handed to one test.
#[derive(Default)]
struct Lease {
    port: u16,
    db: String,
    name: String,
    child: Option<Child>,
    /// Use the worker's own connection instead of a new one.
    shared: bool,
}

fn pg(port: u16, db: &str) -> R<Client> {
    let mut c = Config::new();
    c.host("127.0.0.1").port(port).user("postgres").dbname(db).connect_timeout(Duration::from_secs(120));
    c.connect(NoTls).map_err(e2s)
}
fn retry(port: u16, db: &str, limit: Duration) -> R<Client> {
    let t = Instant::now();
    loop {
        match pg(port, db) {
            Ok(c) => return Ok(c),
            Err(e) if t.elapsed() > limit => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}
fn http(w: &mut Worker, o: &Opts, method: &str, path: &str, body: &str) -> R<(u16, Value)> {
    if w.http.is_none() {
        let s = TcpStream::connect(o.s("snowglob")).map_err(e2s)?;
        s.set_nodelay(true).map_err(e2s)?;
        w.http = Some(BufReader::new(s));
    }
    let c = w.http.as_mut().unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        o.s("key"),
        body.len()
    );
    c.get_mut().write_all(req.as_bytes()).map_err(e2s)?;
    let (mut line, mut len, mut st) = (String::new(), 0usize, 0u16);
    loop {
        line.clear();
        if c.read_line(&mut line).map_err(e2s)? == 0 {
            return Err("server closed the connection".into());
        }
        let l = line.trim_end();
        if st == 0 {
            st = l.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or("bad status line")?;
        } else if l.is_empty() {
            break;
        } else if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().map_err(e2s)?;
            }
        }
    }
    let mut b = vec![0; len];
    c.read_exact(&mut b).map_err(e2s)?;
    Ok((st, serde_json::from_slice(&b).unwrap_or(Value::Null)))
}
fn run(c: &mut Command) -> R<()> {
    let o = c.stdin(Stdio::null()).output().map_err(e2s)?;
    o.status.success().then_some(()).ok_or_else(|| format!("{c:?}: {}", String::from_utf8_lossy(&o.stderr).chars().take(300).collect::<String>()))
}
fn postgres_as_user(o: &Opts, dir: &str, port: u16) -> R<Child> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(format!("{}/postgres", o.s("bin")));
    c.args(["-D", dir, "-p", &port.to_string()]).uid(o.n("uid", 0) as u32).gid(o.n("gid", 0) as u32);
    let log = std::fs::File::create(format!("{dir}/log")).map_err(e2s)?;
    c.stdin(Stdio::null()).stdout(log.try_clone().unwrap()).stderr(log).spawn().map_err(e2s)
}

fn acquire(o: &Opts, w: &mut Worker, i: usize) -> R<Lease> {
    let port = o.n("port", 5432) as u16;
    let own = 20000 + (i % 20000) as u16;
    match o.s("provider") {
        "template" => {
            if w.admin.is_none() {
                w.admin = Some(pg(port, "postgres")?);
            }
            let db = format!("t{i}");
            let st = o.s("strategy");
            w.admin.as_mut().unwrap().batch_execute(&format!("CREATE DATABASE {db} TEMPLATE seed STRATEGY {st}")).map_err(e2s)?;
            Ok(Lease { port, db, ..Default::default() })
        }
        "rollback" => {
            if w.admin.is_none() {
                w.admin = Some(pg(port, "seed")?);
            }
            w.admin.as_mut().unwrap().batch_execute("BEGIN").map_err(e2s)?;
            Ok(Lease { shared: true, ..Default::default() })
        }
        "datadir" => {
            let dir = format!("{}/d{i}", o.s("work"));
            run(Command::new("cp").args(["-a", &format!("--reflink={}", if o.s("reflink").is_empty() { "never" } else { o.s("reflink") }), o.s("seeddir"), &dir]))?;
            let child = Some(postgres_as_user(o, &dir, own)?);
            Ok(Lease { port: own, db: "seed".into(), name: dir, child, ..Default::default() })
        }
        "initdb" => {
            use std::os::unix::process::CommandExt;
            let dir = format!("{}/d{i}", o.s("work"));
            let mut c = Command::new(format!("{}/initdb", o.s("bin")));
            c.args(["-D", &dir, "-A", "trust", "-U", "postgres", "--no-sync", "--locale=C", "-E", "UTF8"]);
            run(c.uid(o.n("uid", 0) as u32).gid(o.n("gid", 0) as u32))?;
            let mut f = std::fs::OpenOptions::new().append(true).open(format!("{dir}/postgresql.conf")).map_err(e2s)?;
            f.write_all(&std::fs::read(o.s("conf")).map_err(e2s)?).map_err(e2s)?;
            let child = Some(postgres_as_user(o, &dir, own)?);
            let mut c = retry(own, "postgres", Duration::from_secs(60))?;
            c.batch_execute("CREATE DATABASE seed").map_err(e2s)?;
            let mut c = pg(own, "seed")?;
            for s in statements(o.s("seedsql"))? {
                c.batch_execute(&s).map_err(e2s)?;
            }
            Ok(Lease { port: own, db: "seed".into(), name: dir, child, ..Default::default() })
        }
        "container" => {
            let name = format!("dbbench-{i}");
            run(Command::new("docker").args(["run", "-d", "--name", &name, "-p", &format!("127.0.0.1:{own}:5432"), o.s("image")]))?;
            Ok(Lease { port: own, db: "seed".into(), name, ..Default::default() })
        }
        "snowglob" => {
            let name = format!("f{i}");
            let (st, j) = http(w, o, "POST", &format!("/v1/sessions/{}/fork", o.s("parent")), &json!({"session_id": name}).to_string())?;
            if st >= 300 {
                return Err(format!("fork: {st} {j}"));
            }
            let t = Instant::now();
            loop {
                let (_, j) = http(w, o, "GET", &format!("/v1/sessions/{name}/services"), "")?;
                let p = j["services"].as_array().and_then(|a| a.iter().find(|s| s["port"] == 5432)).and_then(|s| s["tap_port"].as_u64());
                match p {
                    Some(p) if p > 0 => return Ok(Lease { port: p as u16, db: "seed".into(), name, ..Default::default() }),
                    _ if t.elapsed().as_secs() > 30 => return Err(format!("no service: {j}")),
                    _ => std::thread::sleep(Duration::from_millis(1)),
                }
            }
        }
        p => Err(format!("unknown provider {p}")),
    }
}
fn release(o: &Opts, w: &mut Worker, l: &mut Lease) -> R<()> {
    match o.s("provider") {
        "template" => w.admin.as_mut().unwrap().batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", l.db)).map_err(e2s),
        "rollback" => w.admin.as_mut().unwrap().batch_execute("ROLLBACK").map_err(e2s),
        "datadir" | "initdb" => {
            if let Some(mut c) = l.child.take() {
                // Immediate shutdown: nobody needs the data any more.
                unsafe { libc::kill(c.id() as i32, libc::SIGQUIT) };
                c.wait().map_err(e2s)?;
            }
            std::fs::remove_dir_all(&l.name).map_err(e2s)
        }
        "container" => run(Command::new("docker").args(["rm", "-f", "-v", &l.name])),
        _ => {
            let (st, j) = http(w, o, "DELETE", &format!("/v1/sessions/{}", l.name), "")?;
            if st < 300 { Ok(()) } else { Err(format!("delete: {st} {j}")) }
        }
    }
}

/// Statements end with a line that ends in `;;`.
fn statements(path: &str) -> R<Vec<String>> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let plain = |s: &str| s.trim().lines().skip_while(|l| l.starts_with("-- ")).collect::<Vec<_>>().join("\n");
    Ok(t.split(";;\n").map(plain).filter(|s| !s.is_empty()).collect())
}
/// Rows of `check:` statements, which must come out the same for every provider.
fn work(c: &mut Client, script: &[String], i: usize, repeat: usize, nested: bool) -> R<Vec<String>> {
    let mut out = vec![];
    for r in 0..repeat {
        for s in script {
            let (check, s) = match s.strip_prefix("--check\n") {
                Some(s) if r + 1 == repeat => (true, s),
                Some(_) => continue,
                None => (false, &**s),
            };
            let mut s = s.replace(":i:", &i.to_string()).replace(":r:", &r.to_string());
            if nested {
                // What Django, Rails and SQLAlchemy do when a test runs inside a transaction of its own.
                s = match &*s { "BEGIN" => "SAVEPOINT t".into(), "COMMIT" => "RELEASE t".into(), _ => s };
            }
            let rows = c.simple_query(&s).map_err(|e| format!("{}: {}", s.chars().take(80).collect::<String>(), e2s(e)))?;
            if check {
                for m in rows {
                    if let SimpleQueryMessage::Row(r) = m {
                        out.push((0..r.len()).map(|i| r.get(i).unwrap_or("NULL")).collect::<Vec<_>>().join("|"));
                    }
                }
            }
        }
    }
    Ok(out)
}

fn cpu_ticks() -> (u64, u64) {
    let s = std::fs::read_to_string("/proc/stat").unwrap();
    let v: Vec<u64> = s.lines().next().unwrap().split_whitespace().skip(1).map(|x| x.parse().unwrap()).collect();
    // busy = user nice system irq softirq; steal is reported on its own.
    (v[0] + v[1] + v[2] + v[5] + v[6], v[7])
}
fn mem_available() -> u64 {
    let s = std::fs::read_to_string("/proc/meminfo").unwrap();
    s.lines().find(|l| l.starts_with("MemAvailable")).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap()
}
fn sectors_written() -> u64 {
    let s = std::fs::read_to_string("/proc/diskstats").unwrap();
    s.lines().filter_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f[2] == "vda").then(|| f[9].parse::<u64>().unwrap())
    }).sum()
}
fn fs_used(path: &str) -> u64 {
    let c = std::ffi::CString::new(path).unwrap();
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if path.is_empty() || unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return 0;
    }
    (s.f_blocks - s.f_bfree) * s.f_frsize / 1024
}
fn pct(v: &[f64]) -> Value {
    if v.is_empty() {
        return Value::Null;
    }
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f64| (v[((v.len() as f64 * p).ceil() as usize).clamp(1, v.len()) - 1] * 1000.0).round() / 1000.0;
    json!({"min": q(0.0), "p50": q(0.5), "p95": q(0.95), "max": q(1.0), "mean": (v.iter().sum::<f64>() / v.len() as f64 * 1000.0).round() / 1000.0})
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let o = Arc::new(Opts(a.chunks(2).map(|c| (c[0].trim_start_matches("--").to_string(), c.get(1).cloned().unwrap_or_default())).collect()));
    let (n, workers, first) = (o.n("n", 1), o.n("workers", 4), o.n("first", 0));
    let workers = workers.min(n);
    let hold = o.s("hold") == "1";
    let script = Arc::new(statements(o.s("script")).unwrap());
    let repeat = o.n("repeat", 1);
    let next = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(Mutex::new(Vec::<(usize, [f64; 5], Vec<String>)>::new()));
    let errors = Arc::new(Mutex::new(Vec::<String>::new()));
    let held = Arc::new(Barrier::new(workers + 1));
    let (stop, low) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(u64::MAX)));
    let (mem0, disk0, used0) = (mem_available(), sectors_written(), fs_used(o.s("fs")));
    let peak_fs = Arc::new(AtomicU64::new(used0));
    let sampler = {
        let (stop, low, peak, o) = (stop.clone(), low.clone(), peak_fs.clone(), o.clone());
        std::thread::spawn(move || {
            while !stop.load(Relaxed) {
                low.fetch_min(mem_available(), Relaxed);
                peak.fetch_max(fs_used(o.s("fs")), Relaxed);
                std::thread::sleep(Duration::from_millis(20));
            }
        })
    };
    let load0 = std::fs::read_to_string("/proc/loadavg").unwrap();
    let (c0, st0) = cpu_ticks();
    let t0 = Instant::now();
    let ts: Vec<_> = (0..workers)
        .map(|_| {
            let (o, script, next, done, errors, held) = (o.clone(), script.clone(), next.clone(), done.clone(), errors.clone(), held.clone());
            std::thread::spawn(move || {
                let mut w = Worker::default();
                let mut kept = vec![];
                loop {
                    let k = next.fetch_add(1, Relaxed);
                    if k >= n {
                        break;
                    }
                    let i = first + k;
                    let t = Instant::now();
                    let mut l = match acquire(&o, &mut w, i) {
                        Ok(l) => l,
                        Err(e) => {
                            errors.lock().unwrap().push(format!("acquire {i}: {e}"));
                            continue;
                        }
                    };
                    let acq = t.elapsed().as_secs_f64() * 1e3;
                    let t = Instant::now();
                    let mut own = None;
                    if !l.shared {
                        match retry(l.port, &l.db, Duration::from_secs(120)) {
                            Ok(c) => own = Some(c),
                            Err(e) => errors.lock().unwrap().push(format!("connect {i}: {e}")),
                        }
                    }
                    let con = t.elapsed().as_secs_f64() * 1e3;
                    let mut r = [acq, con, 0.0, 0.0, 0.0];
                    if l.shared || own.is_some() {
                        let c = if l.shared { w.admin.as_mut().unwrap() } else { own.as_mut().unwrap() };
                        let t = Instant::now();
                        if let Err(e) = c.simple_query("SELECT 1") {
                            errors.lock().unwrap().push(format!("first {i}: {}", e2s(e)));
                        }
                        r[2] = t.elapsed().as_secs_f64() * 1e3;
                        let t = Instant::now();
                        match work(c, &script, i, repeat, l.shared) {
                            Ok(out) => {
                                r[3] = t.elapsed().as_secs_f64() * 1e3;
                                done.lock().unwrap().push((i, r, out));
                            }
                            Err(e) => errors.lock().unwrap().push(format!("work {i}: {e}")),
                        }
                    }
                    if hold {
                        kept.push((l, own));
                        continue;
                    }
                    drop(own);
                    let t = Instant::now();
                    if let Err(e) = release(&o, &mut w, &mut l) {
                        errors.lock().unwrap().push(format!("release {i}: {e}"));
                    }
                    let rel = t.elapsed().as_secs_f64() * 1e3;
                    if let Some(d) = done.lock().unwrap().iter_mut().find(|d| d.0 == i) {
                        d.1[4] = rel;
                    }
                }
                held.wait();
                held.wait();
                for (mut l, c) in kept {
                    drop(c);
                    if let Err(e) = release(&o, &mut w, &mut l) {
                        errors.lock().unwrap().push(format!("release: {e}"));
                    }
                }
            })
        })
        .collect();
    held.wait();
    let wall = t0.elapsed().as_secs_f64();
    let (c1, st1) = cpu_ticks();
    let all_held = mem_available();
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) };
    held.wait();
    ts.into_iter().for_each(|t| t.join().unwrap());
    stop.store(true, Relaxed);
    sampler.join().unwrap();
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    let mut d = done.lock().unwrap().clone();
    d.sort_by_key(|d| d.0);
    let col = |k: usize| pct(&d.iter().map(|d| d.1[k]).collect::<Vec<_>>());
    let mut checks: std::collections::BTreeMap<String, usize> = Default::default();
    d.iter().for_each(|d| *checks.entry(d.2.join(" ; ")).or_default() += 1);
    let errs = errors.lock().unwrap().clone();
    let out = json!({
        "n": n, "workers": workers, "hold": hold, "ok": d.len(), "failed": n - d.len().min(n),
        "errors": errs.iter().take(5).collect::<Vec<_>>(), "error_count": errs.len(),
        "wall_s": wall, "cpu_s": (c1 - c0) as f64 / hz, "steal_s": (st1 - st0) as f64 / hz,
        "driver_cpu_s": ru.ru_utime.tv_sec as f64 + ru.ru_utime.tv_usec as f64 / 1e6 + ru.ru_stime.tv_sec as f64 + ru.ru_stime.tv_usec as f64 / 1e6,
        "peak_mem_mib": mem0.saturating_sub(low.load(Relaxed)) / 1024, "end_mem_mib": mem0 as i64 / 1024 - all_held as i64 / 1024,
        "disk_written_mib": (sectors_written() - disk0) / 2048, "peak_fs_mib": (peak_fs.load(Relaxed) - used0) / 1024,
        "ms": {"acquire": col(0), "connect": col(1), "first_query": col(2), "work": col(3), "release": col(4)},
        "checks": checks, "load_before": load0.trim(),
    });
    println!("{out}");
}
