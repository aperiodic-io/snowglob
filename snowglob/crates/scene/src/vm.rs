//! Drives a machine from the host: runs it, skips idle time, keeps what programs print.
//!
//! Input goes in only after a decision that follows from the machine's own state, never from the host's clock. That can only end a build.
use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Once;
use std::time::Instant;

use snowglob_crystal::*;
use snowglob_flurry::host as native;

use crate::store::{RandomUse, Service};
use crate::watch;

/// Time between looks at the host's clock, ns.
const CHUNK: u64 = 100_000_000;
/// Of each program's output, this much of the start and the end is kept.
const KEEP: usize = 128 << 10;
const MS: u64 = 1_000_000;
/// Guest time without a pause after which waiting for one is given up.
const BUSY: u64 = 5_000 * MS;

/// Output with the middle left out if there is much of it.
#[derive(Clone, Default)]
pub struct Log {
    head: Vec<u8>,
    tail: Vec<u8>,
    /// Bytes ever printed.
    pub total: usize,
}
impl Log {
    fn push(&mut self, d: &[u8]) {
        self.total += d.len();
        let (a, b) = d.split_at(d.len().min(KEEP - self.head.len()));
        self.head.extend_from_slice(a);
        self.tail.extend_from_slice(b);
        if self.tail.len() > 2 * KEEP {
            self.tail.drain(..self.tail.len() - KEEP);
        }
    }
    pub fn contains(&self, s: &str) -> bool {
        let find = |v: &[u8]| v.windows(s.len().max(1)).any(|w| w == s.as_bytes());
        s.is_empty() || find(&self.head) || find(&self.tail)
    }
    /// All that was kept.
    pub fn text(&self) -> String {
        let gap = self.total - self.head.len() - self.tail.len();
        let gap = if gap > 0 { format!("\n[{gap} bytes left out]\n") } else { String::new() };
        format!("{}{gap}{}", String::from_utf8_lossy(&self.head), String::from_utf8_lossy(&self.tail))
    }
    pub fn last_lines(&self, n: usize) -> String {
        let t = self.text();
        let l: Vec<&str> = t.lines().collect();
        l[l.len().saturating_sub(n)..].join("\n")
    }
}

/// Why waiting ended without what was waited for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Halt {
    /// Every process waits for something that only the outside could provide.
    Stuck,
    GuestTime,
    HostTime,
    Died {
        service: String,
        status: i32,
    },
}
impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Halt::Stuck => f.write_str("every process in the machine is waiting for input and no timer is set"),
            Halt::GuestTime => f.write_str("the time allowed by `timeout` passed in the machine"),
            Halt::HostTime => f.write_str("the build took longer than allowed on this host"),
            Halt::Died { service, status } => write!(f, "the service {service:?} ended with {}", status_text(*status)),
        }
    }
}
pub fn status_text(s: i32) -> String {
    match s {
        127 => "exit status 127 (command not found)".into(),
        126 => "exit status 126 (not executable)".into(),
        0..=128 => format!("exit status {s}"),
        _ => {
            let n = match s - 128 {
                1 => "SIGHUP",
                2 => "SIGINT",
                3 => "SIGQUIT",
                4 => "SIGILL",
                6 => "SIGABRT",
                7 => "SIGBUS",
                8 => "SIGFPE",
                9 => "SIGKILL; the machine may be out of memory, see memory_mib",
                11 => "SIGSEGV",
                13 => "SIGPIPE",
                15 => "SIGTERM",
                _ => "a signal",
            };
            format!("exit status {s} ({n})")
        }
    }
}

#[derive(Default)]
pub struct Conn {
    pub data: Vec<u8>,
    pub closed: bool,
}

/// Start the parent of all confined processes.
fn begin() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get().min(4)) as u64;
        native::NCPU.store(n, Relaxed);
        native::PLAN_FORK.store(2, Relaxed);
        native::know_files();
        native::start();
    });
}

/// How a machine came to rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rest {
    Idle,
    /// Something wakes up more often than the quiet period.
    Timers,
    /// It has been computing for `BUSY` without a pause.
    Busy,
}

pub struct Vm {
    pub m: Machine,
    cpus: Cpus,
    pub logs: BTreeMap<Pid, Log>,
    pub exits: BTreeMap<Pid, i32>,
    pub conns: BTreeMap<ConnId, Conn>,
    pub services: Vec<Service>,
    pub random: Vec<RandomUse>,
    /// Host time at which every wait gives up.
    pub give_up: Option<Instant>,
    /// Guest time at which the current step gives up.
    pub deadline: u64,
}

impl Vm {
    pub fn new(mut m: Machine) -> Vm {
        begin();
        m.watch_random();
        Vm {
            m,
            cpus: Cpus::new(|| ()),
            logs: BTreeMap::new(),
            exits: BTreeMap::new(),
            conns: BTreeMap::new(),
            services: vec![],
            random: vec![],
            give_up: None,
            deadline: u64::MAX,
        }
    }
    /// Continue with another machine, keeping caches.
    pub fn swap(&mut self, mut m: Machine) -> Machine {
        m.watch_random();
        self.logs.clear();
        self.exits.clear();
        self.conns.clear();
        std::mem::replace(&mut self.m, m)
    }

    /// Let the machine run for at most `ns`.
    fn turn(&mut self, ns: u64) -> Run {
        let r = self.cpus.run(&mut self.m, ns, &AtomicBool::new(false));
        for d in self.m.drawn() {
            self.note(&d);
        }
        for e in self.m.events() {
            match e {
                Event::Output { pid, data, .. } => self.logs.entry(pid).or_default().push(&data),
                Event::Exit { pid, status, .. } => {
                    self.exits.insert(pid, status);
                }
                Event::ConnData { conn, data } => self.conns.entry(conn).or_default().data.extend(data),
                Event::ConnClosed { conn } => self.conns.entry(conn).or_default().closed = true,
                Event::Listen { .. } | Event::Unlisten { .. } | Event::Accepted { .. } | Event::Sync => {}
                // `set_outbound` stays off here, so guests cannot ask for connections or names.
                Event::ConnGone { .. } | Event::Dial { .. } | Event::Datagram { .. } => {}
            }
        }
        r
    }
    fn note(&mut self, h: &Drawn) {
        let pid = h.pid;
        // Who has ended took it along.
        let Some(cmd) = self.command(pid) else { return };
        let via = watch::via(&self.m, pid, h).unwrap_or_default();
        match self.random.iter_mut().find(|r| (r.pid, &r.command, &r.via) == (pid, &cmd, &via)) {
            Some(r) => (r.calls, r.bytes, r.largest) = (r.calls + 1, r.bytes + h.bytes, r.largest.max(h.bytes)),
            None => self.random.push(RandomUse { pid, command: cmd, via, calls: 1, bytes: h.bytes, largest: h.bytes }),
        }
        // Programs that have ended take what they knew with them.
        if self.random.len() > 256 {
            let live: Vec<Pid> = self.m.processes().iter().map(|p| p.0).collect();
            self.random.retain(|r| live.contains(&r.pid));
        }
    }
    pub fn command(&self, pid: Pid) -> Option<String> {
        let p = self.m.processes().into_iter().find(|p| p.0 == pid)?;
        let a: Vec<_> = p.2.split(|b| *b == 0).map(String::from_utf8_lossy).collect();
        let mut s = a.join(" ").trim().to_string();
        if s.len() > 200 {
            let end = (0..=200).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0);
            s.truncate(end);
            s += "...";
        }
        Some(s)
    }

    /// Run until `done` returns something. Input may only be given from outside, after this returns.
    pub fn until<T>(&mut self, mut done: impl FnMut(&mut Vm) -> Option<T>) -> Result<T, Halt> {
        loop {
            if let Some(t) = done(self) {
                return Ok(t);
            }
            self.check()?;
            match self.turn(CHUNK) {
                Run::Idle { wake_at } => {
                    // What just happened may be what we wait for.
                    if let Some(t) = done(self) {
                        return Ok(t);
                    }
                    self.check()?;
                    let Some(t) = wake_at else { return Err(Halt::Stuck) };
                    self.m.advance_to(t.min(self.deadline));
                }
                _ => continue,
            }
        }
    }
    fn check(&self) -> Result<(), Halt> {
        for s in &self.services {
            if let Some(status) = self.exits.get(&s.pid) {
                return Err(Halt::Died { service: s.name.clone(), status: *status });
            }
        }
        if self.give_up.is_some_and(|t| Instant::now() >= t) {
            return Err(Halt::HostTime);
        }
        if self.m.now() >= self.deadline {
            return Err(Halt::GuestTime);
        }
        Ok(())
    }
    /// Let `ns` of guest time pass.
    pub fn sleep(&mut self, ns: u64) -> Result<(), Halt> {
        let end = self.m.now().saturating_add(ns);
        while self.m.now() < end {
            self.check()?;
            let left = end - self.m.now();
            if let Run::Idle { wake_at } = self.turn(left.min(CHUNK)) {
                self.m.advance_to(wake_at.unwrap_or(end).min(end));
            }
        }
        Ok(())
    }
    /// Run until nothing is due for `quiet` ns, for at most a minute of guest time.
    pub fn settle(&mut self, quiet: u64) -> Result<Rest, Halt> {
        let end = self.m.now().saturating_add(60_000 * MS);
        let mut paused = self.m.now();
        loop {
            self.check()?;
            if let Run::Idle { wake_at } = self.turn(CHUNK) {
                let now = self.m.now();
                match wake_at {
                    Some(t) if t < now.saturating_add(quiet) => {
                        self.m.advance_to(t);
                        paused = self.m.now();
                    }
                    _ => {
                        self.check()?;
                        return Ok(Rest::Idle);
                    }
                }
            }
            if self.m.now() >= paused.saturating_add(BUSY) {
                return Ok(Rest::Busy);
            }
            if self.m.now() >= end {
                return Ok(Rest::Timers);
            }
        }
    }
    /// Run a program to its end; returns pid and exit status.
    pub fn exec(&mut self, s: Spawn, stdin: Option<&[u8]>) -> Result<(Pid, i32), Failed> {
        let pid = self.m.spawn(s).map_err(Failed::Spawn)?;
        let mut left = stdin;
        loop {
            // A full pipe takes the rest once the program has read some.
            let had = left.map_or(0, <[u8]>::len);
            if let Some(d) = left {
                let n = self.m.write_stdin(pid, d);
                left = Some(&d[n..]).filter(|d| !d.is_empty());
                if left.is_none() {
                    self.m.close_stdin(pid);
                }
            }
            if left.is_none() {
                return self.until(|vm| vm.exits.get(&pid).copied()).map(|s| (pid, s)).map_err(Failed::Halt);
            }
            if left.map_or(0, <[u8]>::len) == had {
                self.sleep(MS / 10).map_err(Failed::Halt)?;
            }
            if let Some(s) = self.exits.get(&pid) {
                return Ok((pid, *s));
            }
        }
    }
    pub fn log(&self, pid: Pid) -> Log {
        self.logs.get(&pid).cloned().unwrap_or_default()
    }
    /// A list of live processes for messages.
    pub fn processes(&self) -> String {
        let l = self.m.processes();
        let mut s: String = l.iter().take(30).map(|p| format!("{:>5} {}\n", p.0, self.command(p.0).unwrap_or_default())).collect();
        if l.len() > 30 {
            s += &format!("      and {} more", l.len() - 30);
        }
        s
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failed {
    Spawn(Errno),
    Halt(Halt),
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_keeps_both_ends() {
        let mut l = Log::default();
        for i in 0..200_000 {
            l.push(format!("line {i}\n").as_bytes());
        }
        assert!(l.contains("line 1\n") && l.contains("line 199999\n") && !l.contains("line 100000\n"));
        assert!(l.head.len() + l.tail.len() <= 3 * KEEP + 100);
        assert_eq!(l.last_lines(2), "line 199998\nline 199999");
        assert!(l.text().contains("bytes left out"));
    }
}
