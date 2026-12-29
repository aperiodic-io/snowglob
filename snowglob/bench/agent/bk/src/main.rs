//! The common base of the native-execution prototype (snowglob/arch/base, several CPUs) behind PROTOCOL.md. Requests on stdin, answers on
//! stdout, one JSON object per line. Every session has a host thread for its requests and, once it has run something, BK_CPUS more for its guest.
use snowglob_flurry::native::{self, STATS};
use snowglob_crystal::smp::Smp;
use snowglob_crystal::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

static ENV: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
static SESSIONS: Mutex<BTreeMap<String, Sender<Value>>> = Mutex::new(BTreeMap::new());
/// Commands with a time limit: when, on which machine, which process.
static LIMITS: Mutex<Vec<(Instant, Weak<Smp>, Pid)>> = Mutex::new(Vec::new());

fn knob(k: &str, d: u64) -> u64 {
    std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d)
}
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn say(id: &Value, r: Result<Value, String>) {
    let mut a = r.unwrap_or_else(|e| json!({"ok": false, "error": e}));
    a["id"] = id.clone();
    if a.get("ok").is_none() {
        a["ok"] = json!(true);
    }
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{a}");
    let _ = o.flush();
}
/// Every new sandbox gets random numbers of its own.
fn instance(m: &Machine) -> Machine {
    static N: AtomicU64 = AtomicU64::new(1);
    let mut seed = [0; 32];
    seed[..8].copy_from_slice(&N.fetch_add(1, Relaxed).to_le_bytes());
    snowglob_flake::at_rest(|| m.instantiate(seed))
}

enum State {
    /// Has run nothing yet, or nothing since it was branched off: no threads, no confined processes.
    Cold(Box<Machine>),
    Live(Arc<Smp>, Vec<JoinHandle<()>>),
}
struct Session {
    st: Option<State>,
    saved: BTreeMap<String, Machine>,
}
impl Session {
    fn live(&mut self) -> Arc<Smp> {
        self.st = match self.st.take() {
            Some(State::Cold(m)) => {
                let s = Smp::new(*m, Cpus::new(), native::NCPU.load(Relaxed) as usize);
                let t = s.start();
                Some(State::Live(s, t))
            }
            x => x,
        };
        let Some(State::Live(s, _)) = &self.st else { unreachable!() };
        s.clone()
    }
    /// With every CPU stopped between two instructions.
    fn still<R>(&mut self, f: impl FnOnce(&mut Machine, Option<&mut Cpus>) -> R) -> R {
        match self.st.as_mut().unwrap() {
            State::Cold(m) => f(m, None),
            State::Live(s, _) => {
                s.freeze();
                let r = s.with(|m, c| f(m, Some(c)));
                s.thaw();
                r
            }
        }
    }
    fn run(&mut self, cmd: &str, limit: f64) -> Result<(i32, String), String> {
        let s = self.live();
        let sp = Spawn { argv: vec![b"/bin/sh".to_vec(), b"-c".to_vec(), cmd.into()], env: ENV.get().unwrap().clone(), cwd: b"/work".to_vec(), uid: 0, gid: 0, groups: vec![], stdin: Io::Null, stdout: Io::Pipe, stderr: Io::Pipe, tty: false };
        let pid = s.with(|m, _| m.spawn(sp)).map_err(|e| format!("spawn: {e:?}"))?;
        let until = Instant::now() + Duration::from_secs_f64(limit);
        LIMITS.lock().unwrap().push((until, Arc::downgrade(&s), pid));
        let (mut out, mut code) = (vec![], None);
        let ended = s.drive(|_, e| match e {
            Event::Output { pid: p, data, .. } if *p == pid => {
                out.extend_from_slice(data);
                false
            }
            Event::Exit { pid: p, status, .. } if *p == pid => {
                code = Some(*status);
                true
            }
            _ => false,
        });
        LIMITS.lock().unwrap().retain(|l| l.2 != pid || l.1.as_ptr() != Arc::as_ptr(&s));
        let out = String::from_utf8_lossy(&out).into_owned();
        if !ended {
            return Err(format!("deadlock: nothing can run any more:\n{}\noutput so far: {out}", s.show()));
        }
        if Instant::now() > until {
            return Err(format!("time limit; output so far: {out}"));
        }
        Ok((code.unwrap(), out))
    }
    fn serve(&mut self, q: &Value) -> Result<Value, String> {
        let text = |k: &str| q[k].as_str().unwrap_or("").to_string();
        let limit = q["timeout_s"].as_f64().unwrap_or(60.0);
        let must = |r: (i32, String)| if r.0 == 0 { Ok(json!({})) } else { Err(format!("exit {}: {}", r.0, r.1)) };
        let n = text("name");
        match q["op"].as_str().unwrap_or("") {
            "exec" => self.run(&text("command"), limit).map(|(c, o)| json!({"code": c, "output": o})),
            "start" => must(self.run(&format!("setsid sh -c {} > /tmp/{n}.log 2>&1 < /dev/null & echo $! > /tmp/{n}.pid", quote(&text("command"))), limit)?),
            "stop" => must(self.run(&format!("p=$(cat /tmp/{n}.pid); kill -- -$p; i=0; while kill -0 -- -$p 2>/dev/null && [ $i -lt 500 ]; do sleep 0.01; i=$((i+1)); done; kill -9 -- -$p 2>/dev/null; rm /tmp/{n}.pid"), limit)?),
            "checkpoint" => {
                let m = self.still(|m, _| m.clone());
                self.saved.insert(text("checkpoint"), m);
                Ok(json!({}))
            }
            "rewind" => {
                let then = self.saved.get(&text("checkpoint")).ok_or("no such checkpoint")?;
                let mut new = snowglob_flake::at_rest(|| then.clone());
                let old = self.still(|m, c| {
                    if let Some(c) = c {
                        c.adopt(m, &mut new);
                    }
                    std::mem::replace(m, new)
                });
                drop(old);
                Ok(json!({}))
            }
            "branch" => {
                let to: Vec<String> = q["to"].as_array().ok_or("to?")?.iter().map(|t| t.as_str().unwrap_or("").into()).collect();
                let v: Vec<Machine> = self.still(|m, _| to.iter().map(|_| instance(m)).collect());
                to.into_iter().zip(v).for_each(|(t, m)| open(t, m));
                Ok(json!({}))
            }
            o => Err(format!("unsupported: {o}")),
        }
    }
}
/// A new session with its own thread.
fn open(name: String, m: Machine) {
    let (tx, rx): (_, Receiver<Value>) = channel();
    SESSIONS.lock().unwrap().insert(name.clone(), tx);
    std::thread::spawn(move || {
        let mut s = Session { st: Some(State::Cold(Box::new(m))), saved: BTreeMap::new() };
        for q in rx {
            if q["op"] == "destroy" {
                if let Some(State::Live(s, t)) = s.st.take() {
                    // The counters of `native` are those of the whole program so far; the times are this session's.
                    eprintln!("{name}: {}", STATS.all().into_iter().chain(s.times.all()).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "));
                    drop(s.finish(t));
                }
                s.saved.clear();
                return say(&q["id"], Ok(json!({})));
            }
            let r = s.serve(&q);
            say(&q["id"], r);
        }
    });
}

fn hello(q: &Value) -> Result<(Value, Machine), String> {
    let root = q["root_x86_64"].as_str().ok_or("no root")?;
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
    let mut tar = std::process::Command::new("tar").args(["--sort=name", "--exclude=./dev/*", "-C", root, "-cf", "-", "."]).stdout(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut u = snowglob_mold::Unpacker::new(snowglob_fs::Fs::new(), 1 << 20);
    u.layer(std::io::BufReader::with_capacity(1 << 20, tar.stdout.take().unwrap())).map_err(|e| format!("{e:?}"))?;
    tar.wait().map_err(|e| e.to_string())?;
    let fs = u.finish().map_err(|e| format!("{e:?}"))?.0;
    let mut m = Machine::new(fs, Config { hostname: "bk".into(), mem_limit_frames: 1 << 20, max_procs: 512, seed: [7; 32], wall_ns: ns });
    if knob("BK_LAYOUT", 1) == 1 {
        m.lay_out();
    } else {
        m.seal();
    }
    let env = q["env"].as_object().ok_or("no env")?.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or("")).into_bytes()).collect();
    let _ = ENV.set(env);
    Ok((json!({"name": "native-base", "rewinds": ["files", "rows", "processes", "memory"]}), m))
}

fn main() {
    let n = knob("BK_CPUS", 4);
    native::NCPU.store(n, Relaxed);
    native::PLAN_FORK.store(knob("BK_PLAN", 2), Relaxed); // as in the prototype's own program
    snowglob_flake::prefault(20000);
    // From this thread, which lives as long as the program: the confined processes die with it.
    native::prepare(4);
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(100));
        let now = Instant::now();
        let late: Vec<_> = LIMITS.lock().unwrap().iter().filter(|l| l.0 < now).map(|l| (l.1.clone(), l.2)).collect();
        for (s, pid) in late {
            if let Some(s) = s.upgrade() {
                let _ = s.with(|m, _| m.kill(pid as i32, 9));
            }
        }
    });
    let mut base = None;
    for l in std::io::stdin().lines().map_while(Result::ok) {
        let q: Value = serde_json::from_str(&l).expect("a JSON object");
        let name = q["session"].as_str().unwrap_or("").to_string();
        match q["op"].as_str().unwrap_or("") {
            "hello" => {
                let r = hello(&q).map(|(a, m)| {
                    base = Some(m);
                    a
                });
                say(&q["id"], r);
            }
            "create" => {
                open(name, instance(base.as_ref().expect("hello first")));
                say(&q["id"], Ok(json!({})));
            }
            // The harness measures: this program and the confined processes are in a cgroup of their own.
            "stats" => {
                let (live, touched) = snowglob_flake::arena_stats();
                say(&q["id"], Ok(json!({"cpu_s": null, "memory_bytes": null, "written_bytes": 0, "live_bytes": live * 4096, "touched_bytes": touched * 4096})))
            }
            op => {
                let mut s = SESSIONS.lock().unwrap();
                let to = if op == "destroy" { s.remove(&name) } else { s.get(&name).cloned() };
                drop(s);
                if to.is_none_or(|t| t.send(q.clone()).is_err()) {
                    say(&q["id"], Err(format!("no session {name}")));
                }
            }
        }
    }
    std::process::exit(0);
}
