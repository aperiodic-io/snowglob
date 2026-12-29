//! The native-execution prototype behind PROTOCOL.md: requests on stdin, answers on stdout, one JSON object per line.
//!
//! The prototype can run one guest process at a time in a host process (its watchdog knows only one), so all sessions
//! share one thread and take turns. Branches therefore do not use more than one processor.
use snowglob_flurry::native::{self, NativeEngine};
use snowglob_crystal::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// A command in progress.
struct Job {
    id: Value,
    pid: Pid,
    out: Vec<u8>,
    until: Instant,
    /// Answer with code and output; otherwise a failure is an error.
    exec: bool,
}
struct Session {
    m: Machine,
    job: Option<Job>,
    saved: BTreeMap<String, Machine>,
    /// Guest time and host time that belong together.
    t: (u64, Instant),
    /// Nothing to do before this moment; `None`: until something is started.
    rest: Option<Option<Instant>>,
}
impl Session {
    fn new(m: Machine) -> Session {
        Session { t: (m.now(), Instant::now()), m, job: None, saved: BTreeMap::new(), rest: None }
    }
    fn set(&mut self, m: Machine) {
        self.t = (m.now(), Instant::now());
        self.m = m;
        self.rest = None;
    }
}
struct All {
    cpus: Cpus,
    eng: NativeEngine,
    base: Option<Machine>,
    env: Vec<Vec<u8>>,
    s: BTreeMap<String, Session>,
    seed: u8,
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
fn say(id: &Value, r: Result<Value, String>) {
    let mut a = match r {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": e}),
    };
    a["id"] = id.clone();
    if a.get("ok").is_none() {
        a["ok"] = json!(true);
    }
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{a}");
    let _ = o.flush();
}

impl All {
    fn hello(&mut self, q: &Value) -> Result<Value, String> {
        let root = q["root_x86_64"].as_str().ok_or("no root")?;
        let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
        let mut tar = std::process::Command::new("tar").args(["--sort=name", "--exclude=./dev/*", "-C", root, "-cf", "-", "."]).stdout(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let mut u = snowglob_mold::Unpacker::new(snowglob_fs::Fs::new(), 1 << 20);
        u.layer(std::io::BufReader::with_capacity(1 << 20, tar.stdout.take().unwrap())).map_err(|e| format!("{e:?}"))?;
        tar.wait().map_err(|e| e.to_string())?;
        let fs = u.finish().map_err(|e| format!("{e:?}"))?.0;
        let mut m = Machine::new(fs, Config { hostname: "nk".into(), mem_limit_frames: 1 << 20, max_procs: 512, seed: [7; 32], wall_ns: ns });
        // As in the prototype's own measurements: runs of consecutive frames, and children that start with their parent's mappings.
        let knob = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        native::PLAN_FORK.store(knob("NK_PLAN", 0), std::sync::atomic::Ordering::Relaxed);
        if knob("NK_LAYOUT", 1) == 1 {
            m.lay_out();
        } else {
            m.seal();
        }
        self.base = Some(m);
        self.env = q["env"].as_object().ok_or("no env")?.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or("")).into_bytes()).collect();
        Ok(json!({"name": "native-kernel", "rewinds": ["files", "rows", "processes", "memory"]}))
    }
    fn get(&mut self, q: &Value) -> Result<&mut Session, String> {
        let n = q["session"].as_str().unwrap_or("");
        self.s.get_mut(n).ok_or(format!("no session {n}"))
    }
    fn begin(&mut self, q: &Value, cmd: &str, exec: bool) -> Result<(), String> {
        let env = self.env.clone();
        let s = self.get(q)?;
        if s.job.is_some() {
            return Err("this session is busy".into());
        }
        let pid = s
            .m
            .spawn(Spawn { argv: vec![b"/bin/sh".to_vec(), b"-c".to_vec(), cmd.into()], env, cwd: b"/work".to_vec(), uid: 0, gid: 0, groups: vec![], stdin: Io::Null, stdout: Io::Pipe, stderr: Io::Pipe, tty: false })
            .map_err(|e| format!("spawn: {e:?}"))?;
        let limit = q["timeout_s"].as_f64().unwrap_or(60.0);
        s.job = Some(Job { id: q["id"].clone(), pid, out: vec![], until: Instant::now() + Duration::from_secs_f64(limit), exec });
        s.rest = None;
        Ok(())
    }
    /// `None`: the answer comes when the command has ended.
    fn serve(&mut self, q: &Value) -> Option<Result<Value, String>> {
        let text = |k: &str| q[k].as_str().unwrap_or("").to_string();
        let name = text("session");
        let started = |r: Result<(), String>| r.err().map(Err);
        Some(match q["op"].as_str().unwrap_or("") {
            "hello" => self.hello(q),
            "create" => {
                self.seed = self.seed.wrapping_add(1);
                let m = snowglob_flake::at_rest(|| self.base.as_ref().unwrap().instantiate([self.seed; 32]));
                self.s.insert(name, Session::new(m));
                Ok(json!({}))
            }
            "exec" => return started(self.begin(q, &text("command"), true)),
            "start" => {
                let n = text("name");
                return started(self.begin(q, &format!("setsid sh -c {} > /tmp/{n}.log 2>&1 < /dev/null & echo $! > /tmp/{n}.pid", quote(&text("command"))), false));
            }
            "stop" => {
                let n = text("name");
                return started(self.begin(q, &format!("p=$(cat /tmp/{n}.pid); kill -- -$p; i=0; while kill -0 -- -$p 2>/dev/null && [ $i -lt 500 ]; do sleep 0.01; i=$((i+1)); done; kill -9 -- -$p 2>/dev/null; rm /tmp/{n}.pid"), false));
            }
            "checkpoint" => self.get(q).map(|s| {
                let c = snowglob_flake::at_rest(|| s.m.clone());
                s.saved.insert(text("checkpoint"), c);
                json!({})
            }),
            "rewind" => (|| {
                let All { cpus, s, .. } = self;
                let s = s.get_mut(&name).ok_or("no such session")?;
                let then = s.saved.get(&text("checkpoint")).ok_or("no such checkpoint")?;
                let mut new = snowglob_flake::at_rest(|| then.clone());
                cpus.adopt(&mut s.m, &mut new);
                s.set(new);
                Ok(json!({}))
            })(),
            "branch" => (|| {
                for t in q["to"].as_array().ok_or("to?")? {
                    self.seed = self.seed.wrapping_add(1);
                    let from = &self.s.get(&name).ok_or("no such session")?.m;
                    let m = snowglob_flake::at_rest(|| from.instantiate([self.seed; 32]));
                    self.s.insert(t.as_str().unwrap_or("").into(), Session::new(m));
                }
                Ok(json!({}))
            })(),
            "destroy" => {
                eprintln!("{name}: {}", native::STATS.all().iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "));
                self.s.remove(&name).map(|_| json!({})).ok_or("no such session".into())
            }
            // The harness measures: this program and the confined processes are in a cgroup of their own.
            "stats" => Ok(json!({"cpu_s": null, "memory_bytes": null, "written_bytes": 0})),
            o => Err(format!("unsupported: {o}")),
        })
    }
    /// One turn for every session that has something to do. When to look again.
    fn turn(&mut self) -> Option<Instant> {
        static STOP: AtomicBool = AtomicBool::new(false);
        let mut next: Option<Instant> = None;
        let mut soon = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
        for s in self.s.values_mut() {
            let now = Instant::now();
            if s.job.as_ref().is_some_and(|j| now > j.until) {
                let j = s.job.take().unwrap();
                let _ = s.m.kill(j.pid as i32, 9);
                say(&j.id, Err(format!("time limit; output so far: {}", String::from_utf8_lossy(&j.out))));
            }
            match s.rest {
                Some(None) => {
                    s.job.iter().for_each(|j| soon(j.until));
                    continue;
                }
                Some(Some(t)) if t > now => {
                    soon(t);
                    continue;
                }
                _ => {}
            }
            // Guest time follows the host's clock while other sessions run or nothing does.
            let at = s.t.0 + (now - s.t.1).as_nanos() as u64;
            if at > s.m.now() {
                s.m.advance_to(at);
            }
            self.eng.rested();
            let r = s.m.run_on(&mut self.cpus, &mut self.eng, 10_000_000, &STOP);
            s.rest = None;
            for e in s.m.events() {
                match (e, &mut s.job) {
                    (Event::Output { pid, data, .. }, Some(j)) if pid == j.pid => j.out.extend(data),
                    (Event::Exit { pid, status, .. }, Some(j)) if pid == j.pid => {
                        let j = s.job.take().unwrap();
                        let out = String::from_utf8_lossy(&j.out);
                        say(&j.id, if j.exec { Ok(json!({"code": status, "output": out})) } else if status == 0 { Ok(json!({})) } else { Err(format!("exit {status}: {out}")) });
                    }
                    _ => {}
                }
            }
            if let Run::Idle { wake_at } = r {
                let host = |w: u64| s.t.1 + Duration::from_nanos(w.saturating_sub(s.t.0));
                s.rest = Some(wake_at.map(host));
                if wake_at.is_none() && s.job.is_some() {
                    let j = s.job.take().unwrap();
                    say(&j.id, Err(format!("deadlock: nothing can run any more; output so far: {}", String::from_utf8_lossy(&j.out))));
                }
                wake_at.into_iter().for_each(|w| soon(host(w)));
            } else {
                soon(now);
            }
        }
        next
    }
}

fn main() {
    let (tx, rx) = channel::<Value>();
    std::thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            let _ = tx.send(serde_json::from_str(&l).expect("a JSON object"));
        }
    });
    // Kernel and guest hand over to each other at every system call. On one processor that takes a few microseconds, across two
    // about ten times that, because the other one has gone to sleep. NK_CPU=-1 leaves it to the host.
    let cpu = std::env::var("NK_CPU").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(2);
    if cpu >= 0 {
        // SAFETY: plain system call on a local set.
        unsafe {
            let mut s: libc::cpu_set_t = std::mem::zeroed();
            libc::CPU_SET(cpu as usize, &mut s);
            libc::sched_setaffinity(0, std::mem::size_of_val(&s), &s);
        }
    }
    snowglob_flake::prefault(20000);
    let mut a = All { cpus: Cpus::new(), eng: NativeEngine::new(), base: None, env: vec![], s: BTreeMap::new(), seed: 0 };
    native::prepare(4);
    loop {
        let q = match a.turn() {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
        };
        match q {
            Ok(q) => {
                if let Some(r) = a.serve(&q) {
                    say(&q["id"], r);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
