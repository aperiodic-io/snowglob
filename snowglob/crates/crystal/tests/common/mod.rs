//! Helpers shared by tests and examples: root filesystems and driving a machine to completion.
#![allow(dead_code)]
#[path = "../../../not_run.rs"]
mod not_run;
pub use not_run::not_run;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use snowglob_crystal::*;
use snowglob_fs::{Cred, Fs, ROOT};

/// Unpack `dir/*.tar` in name order; an empty filesystem if `dir` is "-".
pub fn rootfs(dir: &str) -> Fs {
    let mut u = snowglob_mold::Unpacker::new(Fs::new(), 1 << 20);
    if dir != "-" {
        let mut l: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        l.retain(|p| p.extension().is_some_and(|e| e == "tar"));
        l.sort();
        assert!(!l.is_empty(), "no layers in {dir}");
        for p in l {
            u.layer(std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(p).unwrap())).unwrap();
        }
    }
    u.finish().unwrap().0
}

pub fn put_file(fs: &mut Fs, path: &str, data: &[u8], mode: u32) {
    let c = Cred::root();
    let mut at = ROOT;
    let p = Path::new(path);
    for part in p.parent().unwrap().iter().filter(|p| *p != "/") {
        let n = part.to_str().unwrap().as_bytes();
        at = match fs.resolve(at, n, true, &c) {
            Ok(i) => i,
            Err(_) => fs.mkdir(at, n, 0o755, &c).unwrap(),
        };
    }
    let n = p.file_name().unwrap().to_str().unwrap().as_bytes();
    let _ = fs.unlink(at, n, &c);
    let i = fs.create(at, n, mode, &c).unwrap();
    fs.write_at(i, 0, data).unwrap();
}

pub fn config() -> Config {
    begin();
    Config { hostname: "snowglob".into(), mem_limit_frames: 512 << 8, max_procs: 256, seed: [7; 32], wall_ns: 1_750_000_000_000_000_000 }
}

pub fn spawn(argv: &[&str]) -> Spawn {
    Spawn {
        argv: argv.iter().map(|s| s.as_bytes().to_vec()).collect(),
        env: ["PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin", "HOME=/root"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect(),
        cwd: b"/".to_vec(),
        uid: 0,
        gid: 0,
        groups: vec![],
        stdin: Io::Null,
        stdout: Io::Pipe,
        stderr: Io::Pipe,
        tty: false,
    }
}

/// Start the parent of all confined processes. A machine that starts a program needs it too.
fn begin() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let n = std::env::var("CPUS").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
        snowglob_flurry::host::NCPU.store(n, std::sync::atomic::Ordering::Relaxed);
        snowglob_flurry::host::PLAN_FORK.store(2, std::sync::atomic::Ordering::Relaxed);
        snowglob_flurry::host::know_files();
        snowglob_flurry::host::start();
    });
}
pub fn cpus() -> Cpus {
    begin();
    Cpus::new(|| ())
}

pub struct Vm {
    pub m: Machine,
    pub cpu: Cpus,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    pub log: Vec<Event>,
    pub budget: u64,
    /// `until` panics when it is still at work then. Looked at once per `budget`: instructions, or ns with the native engine.
    pub end: Option<std::time::Instant>,
}

impl Vm {
    pub fn new(m: Machine) -> Vm {
        Vm {
            m,
            cpu: cpus(),
            out: vec![],
            err: vec![],
            log: vec![],
            budget: 100_000_000,
            end: Some(std::time::Instant::now() + std::time::Duration::from_secs(60)),
        }
    }
    /// Run for at most `budget`.
    pub fn run(&mut self, budget: u64, stop: &AtomicBool) -> Run {
        self.cpu.run(&mut self.m, budget, stop)
    }
    /// Run until `done` says so, skipping idle time. False if the machine got stuck or stopped.
    pub fn until(&mut self, mut done: impl FnMut(&Event) -> bool) -> bool {
        let stop = AtomicBool::new(false);
        loop {
            assert!(
                self.end.is_none_or(|e| std::time::Instant::now() < e),
                "snowglob hung, not the reference; output so far:\n{}",
                String::from_utf8_lossy(&self.out)
            );
            let r = self.run(self.budget, &stop);
            let mut hit = false;
            for e in self.m.events() {
                hit |= done(&e);
                match e {
                    Event::Output { fd: 2, data, .. } => self.err.extend(data),
                    Event::Output { data, .. } => self.out.extend(data),
                    e => self.log.push(e),
                }
            }
            if hit {
                return true;
            }
            match r {
                Run::Idle { wake_at: Some(t) } => self.m.advance_to(t),
                Run::Idle { wake_at: None } | Run::Stopped => return false,
                Run::Budget | Run::Event => {}
            }
        }
    }
    /// Spawn, run to exit, return the wait status.
    pub fn exec(&mut self, s: Spawn) -> i32 {
        let pid = self.m.spawn(s).unwrap();
        let mut st = None;
        self.until(|e| match e {
            Event::Exit { pid: p, status, .. } if *p == pid => {
                st = Some(*status);
                true
            }
            _ => false,
        });
        st.expect("process did not exit")
    }
}

impl Vm {
    pub fn wait_listen(&mut self, port: u16) -> bool {
        self.m.listening().contains(&port) || self.until(|e| matches!(e, Event::Listen { port: p } if *p == port))
    }
    /// Open a host connection and return its id.
    pub fn dial(&mut self, port: u16) -> ConnId {
        self.m.connect(port, "10.0.2.2:50000".parse().unwrap()).unwrap()
    }
}

/// A minimal Postgres client speaking the simple query protocol over a host connection.
pub struct Pg {
    conn: ConnId,
    buf: Vec<u8>,
}
impl Pg {
    pub fn connect(vm: &mut Vm) -> Pg {
        let conn = vm.dial(5432);
        Pg::startup(vm, conn)
    }
    pub fn raw(conn: ConnId) -> Pg {
        Pg { conn, buf: vec![] }
    }
    pub fn startup(vm: &mut Vm, conn: ConnId) -> Pg {
        let mut p = Pg::raw(conn);
        p.hello(vm);
        p.ready(vm);
        p
    }
    pub fn hello(&mut self, vm: &mut Vm) {
        let mut b = vec![0, 0, 0, 0, 0, 3, 0, 0];
        b.extend(b"user\0postgres\0database\0postgres\0\0");
        let n = b.len() as u32;
        b[..4].copy_from_slice(&n.to_be_bytes());
        self.send(vm, &b);
    }
    pub fn send(&self, vm: &mut Vm, mut b: &[u8]) {
        while !b.is_empty() {
            let n = vm.m.conn_send(self.conn, b);
            b = &b[n..];
            if n == 0 {
                let mut turns = 1;
                vm.until(|_| std::mem::take(&mut turns) == 0);
            }
        }
    }
    /// Read messages up to ReadyForQuery; returns data rows, or errors as text.
    fn ready(&mut self, vm: &mut Vm) -> Vec<String> {
        let mut rows = vec![];
        loop {
            while self.buf.len() >= 5 {
                let n = u32::from_be_bytes(self.buf[1..5].try_into().unwrap()) as usize + 1;
                if self.buf.len() < n {
                    break;
                }
                let m: Vec<u8> = self.buf.drain(..n).collect();
                match m[0] {
                    b'Z' => return rows,
                    b'D' | b'E' | b'N' => rows.push(String::from_utf8_lossy(&m[if m[0] == b'D' { 11 } else { 5 }..]).into_owned()),
                    _ => {}
                }
            }
            let (c, buf) = (self.conn, &mut self.buf);
            let mut closed = false;
            let ok = vm.until(|e| match e {
                Event::ConnData { conn, data } if *conn == c => {
                    buf.extend(data);
                    true
                }
                Event::ConnClosed { conn } if *conn == c => {
                    closed = true;
                    true
                }
                _ => false,
            });
            assert!(ok && !closed, "connection lost: {}", String::from_utf8_lossy(&vm.err));
        }
    }
    pub fn query(&mut self, vm: &mut Vm, q: &str) -> Vec<String> {
        let mut b = vec![b'Q'];
        b.extend((q.len() as u32 + 5).to_be_bytes());
        b.extend(q.as_bytes());
        b.push(0);
        self.send(vm, &b);
        self.ready(vm)
    }
}

/// Boot the Postgres image in `dir` until its real server accepts connections.
pub fn boot_pg(dir: &str) -> Machine {
    let mut m = Machine::new(rootfs(dir), config());
    let mut s = spawn(&["docker-entrypoint.sh", "postgres"]);
    for e in ["PGDATA=/var/lib/postgresql/data", "POSTGRES_HOST_AUTH_METHOD=trust", "LANG=en_US.utf8"] {
        s.env.push(e.into());
    }
    m.spawn(s).unwrap();
    let mut vm = Vm::new(m);
    // The entrypoint first runs a temporary server without TCP; wait for the real one.
    let mut tcp = false;
    let ok = vm.until(|e| match e {
        Event::Output { data, .. } => tcp && String::from_utf8_lossy(data).contains("ready to accept connections"),
        Event::Listen { port: 5432 } => {
            tcp = true;
            false
        }
        _ => false,
    });
    assert!(ok, "{}\n{}", String::from_utf8_lossy(&vm.out), String::from_utf8_lossy(&vm.err));
    vm.m
}
/// Run until everything waits for more than 10 ms.
pub fn settle(vm: &mut Vm) {
    let stop = AtomicBool::new(false);
    loop {
        let r = vm.run(1 << 40, &stop);
        vm.m.events();
        match r {
            Run::Idle { wake_at: Some(t) } if t < vm.m.now() + 10_000_000 => vm.m.advance_to(t),
            Run::Idle { .. } => return,
            _ => {}
        }
    }
}

/// Whether the host's `/proc/sys/FILE` says `ours`, what our machine answers there. A Linux set otherwise answers otherwise, which is
/// a difference of the setup, not a finding: then NOT RUN, with the command that sets the host as ours. Ubuntu from 24.04 on sets
/// vm.max_map_count to 1048576 and fs.suid_dumpable to 2.
#[track_caller]
pub fn host_is_set(file: &str, ours: &str) -> bool {
    let host = std::fs::read_to_string(format!("/proc/sys/{file}")).unwrap_or_default();
    let same = host.trim() == ours;
    if !same {
        not_run(&format!("the host's {file} is {:?}, ours {ours}: sysctl -w {}={ours}", host.trim(), file.replace('/', ".")));
    }
    same
}
/// Compile `tests/guest/NAME.c` for the processor that runs it; None (with a notice) if there is no compiler.
pub fn build(name: &str) -> Option<std::path::PathBuf> {
    let src = format!("{}/tests/guest/{name}.c", env!("CARGO_MANIFEST_DIR"));
    let out = std::env::temp_dir().join(format!("snowglob-{name}.{}.{:?}", std::process::id(), std::thread::current().id()));
    match std::process::Command::new("gcc").args(["-static", "-O1", "-w", &src, "-lpthread", "-o"]).arg(&out).status() {
        Ok(s) => assert!(s.success(), "{name} does not compile"),
        Err(_) => {
            not_run("no gcc");
            return None;
        }
    }
    Some(out)
}
/// A machine with nothing but the program, as `/t`.
pub fn machine(bin: &Path) -> Machine {
    let mut fs = Fs::new();
    put_file(&mut fs, "/t", &std::fs::read(bin).unwrap(), 0o755);
    Machine::new(fs, config())
}

#[derive(Default)]
pub struct Pages(pub Vec<snowglob_flake::Frame>);
impl PageSink for Pages {
    fn page(&mut self, f: &snowglob_flake::Frame) -> u64 {
        self.0.push(f.clone());
        self.0.len() as u64 - 1
    }
}
impl PageSource for Pages {
    fn page(&mut self, id: u64) -> Option<snowglob_flake::Frame> {
        self.0.get(id as usize).cloned()
    }
}
pub fn rest<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: these tests copy machines between Cpus::run calls, which park every confined CPU.
    unsafe { snowglob_flake::at_rest(f) }
}
/// Encoded state with page ids replaced by order and contents appended.
pub fn image(m: &Machine) -> Vec<u8> {
    rest(|| {
        let (mut v, mut p) = (vec![], Pages::default());
        m.encode(None, &mut v, &mut p);
        p.0.iter().for_each(|f| v.extend_from_slice(unsafe { f.bytes() }));
        v
    })
}
/// Saved and read back.
pub fn reload(m: &Machine) -> Machine {
    rest(|| {
        let (mut v, mut p) = (vec![], Pages::default());
        m.encode(None, &mut v, &mut p);
        Machine::decode(None, &v, &mut p).expect("own encoding rejected")
    })
}
