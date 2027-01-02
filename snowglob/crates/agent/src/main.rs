//! The common base behind snowglob/bench/agent/PROTOCOL.md: requests on stdin, answers on stdout, one JSON object per line.
//! Every session is a machine with NK_CPUS CPUs (all of the host's by default) and has a thread that waits for its commands.
use serde_json::{json, Value};
use snowglob_crystal::smp::{Hold, Smp};
use snowglob_crystal::*;
use snowglob_flurry::host as native;
use snowglob_flurry::host::Layout;
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
struct Shared {
    env: Vec<Vec<u8>>,
    to: Mutex<BTreeMap<String, Sender<Value>>>,
    count: Mutex<u8>,
    n: usize,
}
impl Shared {
    fn open(self: &Arc<Shared>, name: &str, from: &Machine) {
        let seed = {
            let mut c = self.count.lock().unwrap();
            *c = c.wrapping_add(1);
            [*c; 32]
        };
        // SAFETY: `from` is a sealed template or a stopped copy; the new instance has no CPUs yet.
        let m = unsafe { snowglob_flake::at_rest(|| from.instantiate(seed)) };
        let (tx, rx) = channel();
        self.to.lock().unwrap().insert(name.into(), tx);
        let all = self.clone();
        std::thread::spawn(move || {
            let smp = Smp::new(m, all.n, None);
            let threads = smp.start();
            let mut s = Session { smp, all, saved: BTreeMap::new() };
            s.work(rx);
            let Session { smp, .. } = s;
            if std::env::var("PK_STATS").is_ok() {
                eprintln!(
                    "{}",
                    native::STATS.all().into_iter().chain(smp.times.all()).map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
                );
            }
            smp.finish(threads);
        });
    }
}
struct Session {
    smp: Arc<Smp>,
    all: Arc<Shared>,
    saved: BTreeMap<String, Machine>,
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

fn hello(q: &Value) -> Result<(Machine, Shared), String> {
    let root = q["root_x86_64"].as_str().ok_or("no root")?;
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64;
    let mut tar = std::process::Command::new("tar")
        .args(["--sort=name", "--exclude=./dev/*", "-C", root, "-cf", "-", "."])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut u = snowglob_mold::Unpacker::new(snowglob_fs::Fs::new(), 1 << 20);
    u.layer(std::io::BufReader::with_capacity(1 << 20, tar.stdout.take().unwrap())).map_err(|e| format!("{e:?}"))?;
    tar.wait().map_err(|e| e.to_string())?;
    let fs = u.finish().map_err(|e| format!("{e:?}"))?.0;
    let mut m = Machine::new(fs, Config { hostname: "nk".into(), mem_limit_frames: 1 << 20, max_procs: 512, seed: [7; 32], wall_ns: ns });
    // As in the prototype's own measurements: runs of consecutive frames, and children that start with their parent's mappings.
    let knob = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    native::PLAN_FORK.store(knob("NK_PLAN", 2), Relaxed);
    // SAFETY: this machine was just unpacked and has not run.
    unsafe {
        snowglob_flake::at_rest(|| {
            if knob("NK_LAYOUT", 1) == 1 {
                m.lay_out();
            } else {
                m.seal();
            }
        })
    };
    let env = q["env"].as_object().ok_or("no env")?.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or("")).into_bytes()).collect();
    Ok((m, Shared { env, ..Shared::default() }))
}
impl Session {
    fn work(&mut self, rx: Receiver<Value>) {
        for q in rx {
            say(&q["id"], self.serve(&q));
            if q["op"] == "destroy" {
                return;
            }
        }
    }
    /// Run a command to its end.
    fn run(&self, q: &Value, cmd: &str) -> Result<(i32, String), String> {
        let sp = Spawn {
            argv: vec![b"/bin/sh".to_vec(), b"-c".to_vec(), cmd.into()],
            env: self.all.env.clone(),
            cwd: b"/work".to_vec(),
            uid: 0,
            gid: 0,
            groups: vec![],
            stdin: Io::Null,
            stdout: Io::Pipe,
            stderr: Io::Pipe,
            tty: false,
        };
        let pid = self.smp.with(|m, _| m.spawn(sp)).map_err(|e| format!("spawn: {e:?}"))?;
        let (mut out, mut st, t) = (Vec::new(), None, Instant::now());
        let limit = q["timeout_s"].as_f64().unwrap_or(60.0);
        self.smp.drive_for((limit * 1e9) as u64, |_, e| {
            match e {
                Event::Output { pid: p, data, .. } if *p == pid => out.extend_from_slice(data),
                Event::Exit { pid: p, status, .. } if *p == pid => st = Some(*status),
                _ => {}
            }
            st.is_some()
        });
        let out = String::from_utf8_lossy(&out).into_owned();
        match st {
            Some(s) => Ok((s, out)),
            None => {
                let late = t.elapsed().as_secs_f64() >= limit;
                eprintln!("{}", self.smp.show());
                let _ = self.smp.with(|m, _| m.kill(pid as i32, 9));
                Err(format!("{}; output so far: {out}", if late { "time limit" } else { "deadlock: nothing can run any more" }))
            }
        }
    }
    /// The machine with every register in it.
    fn still<R>(&self, f: impl FnOnce(&mut Machine, &mut Hold) -> R) -> R {
        self.smp.freeze();
        let r = self.smp.with(f);
        self.smp.thaw();
        r
    }
    fn serve(&mut self, q: &Value) -> Result<Value, String> {
        let text = |k: &str| q[k].as_str().unwrap_or("").to_string();
        let quiet =
            |r: Result<(i32, String), String>| r.and_then(|(s, out)| if s == 0 { Ok(json!({})) } else { Err(format!("exit {s}: {out}")) });
        match q["op"].as_str().unwrap_or("") {
            "exec" => self.run(q, &text("command")).map(|(s, out)| json!({"code": s, "output": out})),
            "start" => {
                let n = text("name");
                quiet(
                    self.run(
                        q,
                        &format!("setsid sh -c {} > /tmp/{n}.log 2>&1 < /dev/null & echo $! > /tmp/{n}.pid", quote(&text("command"))),
                    ),
                )
            }
            "stop" => {
                let n = text("name");
                quiet(self.run(q, &format!("p=$(cat /tmp/{n}.pid); kill -- -$p; i=0; while kill -0 -- -$p 2>/dev/null && [ $i -lt 500 ]; do sleep 0.01; i=$((i+1)); done; kill -9 -- -$p 2>/dev/null; rm /tmp/{n}.pid")))
            }
            "checkpoint" => {
                let mut c = self.still(|m, _| m.clone());
                // Only the newest one has processes ready.
                self.saved.values_mut().for_each(Machine::forget_return);
                // SAFETY: `c` is a stopped copy made by `still`, not the running session.
                unsafe { snowglob_flake::at_rest(|| c.expect_return()) };
                self.saved.insert(text("checkpoint"), c);
                Ok(json!({}))
            }
            "rewind" => {
                let then = self.saved.get(&text("checkpoint")).ok_or("no such checkpoint")?;
                // SAFETY: a saved checkpoint has no CPUs of its own.
                let mut new = unsafe { snowglob_flake::at_rest(|| then.clone()) };
                drop(self.still(|m, c| {
                    c.adopt(m, &mut new);
                    std::mem::replace(m, new)
                }));
                Ok(json!({}))
            }
            "branch" => {
                let to = q["to"].as_array().ok_or("to?")?;
                let m = self.still(|m, _| m.clone());
                to.iter().for_each(|t| self.all.open(t.as_str().unwrap_or(""), &m));
                Ok(json!({}))
            }
            "destroy" => Ok(json!({})),
            o => Err(format!("unsupported: {o}")),
        }
    }
}

fn main() {
    native::know_files();
    snowglob_flake::prefault(20000);
    let n = std::env::var("NK_CPUS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    native::NCPU.store(n as u64, Relaxed);
    // On this thread, which lasts: the confined processes die with the one that started the first.
    native::prepare(4);
    let mut base: Option<(Machine, Arc<Shared>)> = None;
    for l in std::io::stdin().lines().map_while(Result::ok) {
        let q: Value = serde_json::from_str(&l).expect("a JSON object");
        let name = q["session"].as_str().unwrap_or("");
        let r = match q["op"].as_str().unwrap_or("") {
            "hello" => hello(&q).map(|(m, mut s)| {
                s.n = n;
                base = Some((m, Arc::new(s)));
                json!({"name": "common-base", "rewinds": ["files", "rows", "processes", "memory"]})
            }),
            // The harness measures: this program and the confined processes are in a cgroup of their own.
            "stats" => Ok(json!({"cpu_s": null, "memory_bytes": null, "written_bytes": 0})),
            op => match &base {
                None => Err("hello comes first".into()),
                Some((m, all)) if op == "create" => {
                    all.open(name, m);
                    Ok(json!({}))
                }
                Some((_, all)) => {
                    let to = if op == "destroy" { all.to.lock().unwrap().remove(name) } else { all.to.lock().unwrap().get(name).cloned() };
                    match to.map(|t| t.send(q.clone())) {
                        Some(Ok(())) => continue,
                        _ => Err(format!("no session {name}")),
                    }
                }
            },
        };
        say(&q["id"], r);
    }
}
