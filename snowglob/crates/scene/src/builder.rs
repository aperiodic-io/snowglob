//! Runs a recipe, starting from the last step that has been done before.
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest, Sha256};
use snowglob_crystal::{Config, Io, Machine, Spawn};
use snowglob_fs::{Cred, Fs, Limits, ROOT};
use snowglob_mold::{Image, PullRequest};

use crate::error::{Error, Result};
use crate::files::{self, hex, Owner};
use crate::pg::{Pg, PgError};
use crate::recipe::{Action, Copy, Db, Exec, Recipe, Source, Sql, Step, Wait};
use crate::store::{write_down, Base, Header, Info, Known, RandomUse, Service, Store};
use crate::vm::{status_text, Failed, Halt, Rest, Vm};

/// Called after each step.
pub type Progress = Arc<dyn Fn(&Report) + Send + Sync>;
/// How images are found; the default is `snowglob_mold::pull`.
pub type ImageSource = Arc<dyn Fn(&str) -> Result<Image> + Send + Sync>;

#[derive(Clone)]
pub struct Builder {
    store: Option<Store>,
    secret: [u8; 32],
    /// Ask the registry again what the tags mean.
    pub pull: bool,
    /// Use and extend the cache of steps.
    pub cache: bool,
    /// Host time for one build, image download excluded.
    pub limit: Duration,
    pub progress: Option<Progress>,
    pub images: Option<ImageSource>,
}

/// One step of a finished build.
#[derive(Clone, Debug)]
pub struct Report {
    /// 0 is the image.
    pub index: usize,
    pub total: usize,
    pub title: String,
    pub key: String,
    /// Identifies the whole machine after this step.
    pub digest: String,
    pub cached: bool,
    pub host: Duration,
    pub guest_ns: u64,
    /// Pages this step added.
    pub pages: usize,
    pub output: String,
}

/// A sealed machine and how to use it. The machine is private so safe callers cannot run the template itself; `Builder::build` establishes
/// that it is stopped, and shared access and clones preserve that invariant.
#[derive(Clone)]
pub struct Template {
    pub name: String,
    machine: Machine,
    pub services: Vec<Service>,
    pub db: Option<Db>,
    /// Environment of programs started in a fork: the image's with the recipe's on top.
    pub env: Vec<(String, String)>,
    pub workdir: String,
    /// Things the author should look at.
    pub warnings: Vec<String>,
    pub steps: Vec<Report>,
    base: Base,
}

impl Builder {
    /// Keeps steps, image layers and a secret in `dir`.
    pub fn new(dir: PathBuf) -> Result<Builder> {
        let store = Store::open(&dir)?;
        let secret = store.secret()?;
        Ok(Builder { store: Some(store), ..Builder::detached(secret) })
    }
    /// Without a directory: nothing is kept, and images are downloaded each time.
    pub fn detached(secret: [u8; 32]) -> Builder {
        Builder { store: None, secret, pull: false, cache: true, limit: Duration::from_secs(1800), progress: None, images: None }
    }
    /// Delete what has not been used for `age`; returns bytes freed.
    pub fn prune(&self, age: Duration) -> Result<u64> {
        self.store.as_ref().map_or(Ok(0), |s| s.prune(age))
    }

    // ---- images ----

    fn fetch(&self, name: &str) -> Result<Image> {
        if let Some(f) = &self.images {
            return f(name);
        }
        let mut r = PullRequest::new(name);
        r.platform = "linux/amd64".into();
        r.cache_dir = self.store.as_ref().map(Store::blobs);
        snowglob_mold::pull(&r).map_err(|e| Error::new(format!("cannot get the image {name:?}: {e}")))
    }
    /// Digest of what `name` means. A tag keeps its meaning until `pull` is set, so that a build
    /// that is entirely cached needs no network and does not change by itself.
    fn pin(&self, name: &str, have: &mut HashMap<String, Image>, asked: &mut HashMap<String, String>) -> Result<String> {
        if let Some(d) = asked.get(name) {
            return Ok(d.clone());
        }
        let note = format!("image-{}", hex(&Sha256::digest(name)[..12]));
        let old = self.store.as_ref().filter(|_| !self.pull).and_then(|s| s.note::<(String, String)>(&note));
        let d = match old {
            Some((n, d)) if n == name => d,
            _ => {
                let i = self.fetch(name)?;
                let d = i.digest.to_string();
                have.insert(name.into(), i);
                if let Some(s) = &self.store {
                    s.set_note(&note, &(name, &d))?;
                }
                d
            }
        };
        asked.insert(name.into(), d.clone());
        Ok(d)
    }
    #[allow(unsafe_code)]
    fn image(&self, name: &str, digest: &str, have: &mut HashMap<String, Image>) -> Result<Image> {
        if let Some(i) = have.get(name) {
            // SAFETY: the builder calls this between guest turns, while its confined CPUs are parked.
            return Ok(unsafe { snowglob_flake::at_rest(|| i.clone()) });
        }
        let i = if self.images.is_some() {
            self.fetch(name)?
        } else {
            let r = snowglob_mold::Reference::parse(name)?;
            self.fetch(&format!("{}/{}@{digest}", r.registry, r.repository))?
        };
        if i.digest.to_string() != digest {
            return Err(Error::new(format!("the image {name:?} is now {}, not {digest}; build with `pull`", i.digest)));
        }
        // SAFETY: the image is local to this build and no guest is running while it is cached.
        have.insert(name.into(), unsafe { snowglob_flake::at_rest(|| i.clone()) });
        Ok(i)
    }

    /// Key 0 is the image and everything that applies to the whole machine; each further key covers
    /// one step and the key before it.
    fn keys(&self, r: &Recipe, have: &mut HashMap<String, Image>, pins: &mut HashMap<String, String>) -> Result<Vec<String>> {
        let hash = |v: serde_json::Value| hex(&Sha256::digest(v.to_string())[..20]);
        let secret = hex(&Sha256::digest([b"id", &self.secret[..]].concat()));
        let d = self.pin(&r.image, have, pins).map_err(|e| e.at(r.file.display().to_string()))?;
        let whole = (&r.hostname, r.time_ns, r.memory_mib, r.disk_mib, r.processes, r.quiet_ns);
        let mut keys = vec![hash(serde_json::json!([env!("SNOWGLOB_TEMPLATE_ENGINE"), secret, d, whole]))];
        for s in &r.steps {
            let from = match &s.action {
                Action::Copy(Copy { from: Source::Image { image, .. }, .. }) => {
                    Some(self.pin(image, have, pins).map_err(|e| place(e, r, s))?)
                }
                _ => None,
            };
            keys.push(hash(serde_json::json!([keys.last(), s.action, from])));
        }
        Ok(keys)
    }
    /// Seed for one purpose. Same purpose, same recipe, same cache directory: same bytes.
    fn seed(&self, what: &str) -> [u8; 32] {
        Sha256::new().chain_update(b"seed").chain_update(self.secret).chain_update(what).finalize().into()
    }

    // ---- building ----

    /// Build a sealed template whose own machine has no running guest.
    ///
    /// # Safety
    /// No guest outside this build may run or begin while it clones or reads an image or cached machine. In particular, images returned by
    /// `self.images` must not share pages with a running machine outside the build.
    ///
    /// ```compile_fail,E0133
    /// use snowglob_scene::{Builder, Recipe};
    /// fn f(builder: &Builder, recipe: &Recipe) { let _ = builder.build(recipe); }
    /// ```
    #[allow(unsafe_code)]
    pub unsafe fn build(&self, r: &Recipe) -> Result<Template> {
        let (mut have, mut pins) = (HashMap::new(), HashMap::new());
        let keys = self.keys(r, &mut have, &mut pins)?;
        let store = self.store.as_ref().filter(|_| self.cache);
        let mut steps: Vec<Report> = Vec::new();
        let title = |i: usize| if i == 0 { format!("image {}", r.image) } else { r.steps[i - 1].title.clone() };
        let mut report = |s: Report| {
            if let Some(p) = &self.progress {
                p(&s);
            }
            steps.push(s);
        };

        // The latest step that can be loaded; damaged ones are built again.
        let mut t0 = Instant::now();
        let found =
            store.and_then(|s| (0..keys.len()).rev().find_map(|i| s.header(&keys[i]).and_then(|_| s.load(&keys[i])).map(|m| (i, m))));
        let (done, mut m, mut info, mut known) = match found {
            Some((i, (m, h, known))) => {
                for k in 0..=i {
                    let digest = store.and_then(|s| s.header(&keys[k])).map(|h| h.digest).unwrap_or_default();
                    let host = if k == i { t0.elapsed() } else { Duration::ZERO };
                    report(Report {
                        index: k,
                        total: keys.len(),
                        title: title(k),
                        key: keys[k].clone(),
                        digest,
                        cached: true,
                        host,
                        guest_ns: 0,
                        pages: 0,
                        output: String::new(),
                    });
                }
                (i + 1, m, h.info, known)
            }
            None => {
                let img = self.image(&r.image, &pins[&r.image], &mut have)?;
                t0 = Instant::now();
                let (m, base) = self.machine(r, &img, &keys[0]).map_err(|e| e.at(r.file.display().to_string()))?;
                (0, m, Info { base, ..Info::default() }, Known::default())
            }
        };
        // SAFETY: a loaded template is sealed and a new machine has not started; no guest is running here.
        unsafe { snowglob_flake::at_rest(|| m.seal()) };
        let mut vm = Vm::new(m);
        vm.give_up = Some(Instant::now() + self.limit);
        (vm.services, vm.random) = (info.services.clone(), info.random.clone());
        for i in done..keys.len() {
            let g0 = vm.m.now();
            let mut output = String::new();
            if i > 0 {
                t0 = Instant::now();
                let s = &r.steps[i - 1];
                vm.m.reseed(self.seed(&keys[i]));
                vm.deadline = vm.m.now().saturating_add(s.timeout_ns);
                output = self.act(&mut vm, &info.base, &s.action, &mut have, &pins).map_err(|e| place(explain(e, &vm), r, s))?;
                if let Action::Sql(q) = &s.action {
                    // Postgres drops its catalog cache file when catalogs change, and the next session
                    // makes a new one. Let that be this one, not each fork's.
                    sql(&mut vm, &Sql { text: "SELECT 1".into(), ..q.clone() }).map_err(|e| place(explain(e, &vm), r, s))?;
                }
                vm.deadline = u64::MAX;
                let rest = vm.settle(r.quiet_ns).map_err(|h| place(explain(Error::new(format!("after the step, {h}")), &vm), r, s))?;
                let note = match rest {
                    Rest::Idle => None,
                    Rest::Timers => Some(format!(
                        "{}: something wakes up at least every {} ms; forks will not sleep for long",
                        s.title,
                        r.quiet_ns / 1_000_000
                    )),
                    Rest::Busy => Some(format!("{}: the machine does not stop computing; every fork will use a whole processor", s.title)),
                };
                // Only the state at the end counts.
                info.notes = note.into_iter().collect();
                // SAFETY: `settle` has returned and parked every confined CPU before this seal.
                unsafe { snowglob_flake::at_rest(|| vm.m.seal()) };
            }
            let live: BTreeMap<u32, String> = vm.m.processes().iter().filter_map(|p| Some((p.0, vm.command(p.0)?))).collect();
            vm.random.retain(|u| live.get(&u.pid) == Some(&u.command));
            (info.services, info.random) = (vm.services.clone(), vm.random.clone());
            let w = write_down(&vm.m, &mut known)?;
            if let Some(s) = store {
                let parent = i.checked_sub(1).map(|p| keys[p].clone());
                let h = Header {
                    key: keys[i].clone(),
                    parent,
                    title: title(i),
                    pages: w.new_pages(),
                    state_len: w.state.len(),
                    digest: w.digest.clone(),
                    info: info.clone(),
                };
                s.save(&h, &w)?;
            }
            report(Report {
                index: i,
                total: keys.len(),
                title: title(i),
                key: keys[i].clone(),
                pages: w.new_pages(),
                digest: w.digest,
                cached: false,
                host: t0.elapsed(),
                guest_ns: vm.m.now() - g0,
                output,
            });
        }
        drop(known);

        let mut env: BTreeMap<_, _> = info.base.env.iter().cloned().collect();
        env.extend(r.env.clone());
        let mut t = Template {
            name: r.name.clone(),
            machine: vm.m,
            services: info.services.clone(),
            db: r.db.clone(),
            env: env.into_iter().collect(),
            workdir: info.base.workdir.clone(),
            warnings: vec![],
            steps,
            base: info.base.clone(),
        };
        t.warnings = self.warnings(r, &t, &info, keys.last().expect("the image has a key"))?;
        Ok(t)
    }

    /// The image's files, and nothing running.
    #[allow(unsafe_code)]
    fn machine(&self, r: &Recipe, img: &Image, key: &str) -> Result<(Machine, Base)> {
        // SAFETY: this is a fresh image before its machine has been started.
        let mut fs = unsafe { snowglob_flake::at_rest(|| img.fs.clone()) };
        let c = Cred::root();
        fs.set_time(r.time_ns as i64);
        for (d, mode) in [("tmp", 0o1777), ("run", 0o755)] {
            match fs.mkdir(ROOT, d.as_bytes(), mode, &c) {
                Ok(_) | Err(snowglob_fs::Errno::EEXIST) => {}
                Err(e) => return Err(Error::new(format!("cannot create /{d}: {e}"))),
            }
        }
        img.config.ensure_workdir(&mut fs).map_err(|e| Error::new(format!("cannot create {}: {e}", img.config.workdir)))?;
        for v in &img.config.volumes {
            files::mkdirs(&mut fs, v.as_bytes(), &Owner { uid: 0, gid: 0, mode: None })
                .map_err(|e| Error::new(format!("cannot create {v}: {e}")))?;
        }
        let used = fs.usage().bytes;
        fs.set_limits(Limits { bytes: used + (r.disk_mib << 20), inodes: 4 << 20 });
        let cfg = Config {
            hostname: r.hostname.clone(),
            mem_limit_frames: (used / 4096 + (r.memory_mib + r.disk_mib) * 256) as usize,
            max_procs: r.processes,
            seed: self.seed(key),
            wall_ns: r.time_ns,
        };
        let base = Base {
            env: img.config.env.clone(),
            workdir: img.config.workdir.clone(),
            argv: img.config.argv(&[]),
            user: img.config.user_spec.clone(),
        };
        Ok((Machine::new(fs, cfg), base))
    }

    fn act(
        &self,
        vm: &mut Vm,
        base: &Base,
        a: &Action,
        have: &mut HashMap<String, Image>,
        pins: &HashMap<String, String>,
    ) -> Result<String> {
        match a {
            Action::Copy(c) => {
                match &c.from {
                    Source::Host(f) => {
                        let u = snowglob_mold::resolve_user(vm.m.fs(), c.owner.as_deref().unwrap_or("0:0"))?;
                        files::put(vm.m.fs_mut(), f, &c.to, &Owner { uid: u.uid, gid: u.gid, mode: c.mode })
                    }
                    Source::Image { image, paths } => {
                        let i = self.image(image, &pins[image], have)?;
                        let many = paths.len() > 1 || c.to.ends_with('/');
                        paths.iter().try_for_each(|p| {
                            let is_dir = |fs: &Fs| {
                                fs.resolve(ROOT, p.as_bytes(), true, &Cred::root())
                                    .and_then(|i| fs.stat(i))
                                    .is_ok_and(|s| s.kind == snowglob_fs::Kind::Dir)
                            };
                            let to = match p.trim_end_matches('/').rsplit('/').next() {
                                Some(n) if many && !is_dir(&i.fs) => format!("{}/{n}", c.to.trim_end_matches('/')),
                                _ => c.to.clone(),
                            };
                            files::graft(&i.fs, p, vm.m.fs_mut(), &to, c.overwrite)
                        })
                    }
                }
                .map_err(|(p, e)| {
                    Error::new(format!("cannot copy to {p}: {e}{}", if e == snowglob_fs::Errno::ENOSPC { "; see disk_mib" } else { "" }))
                })?;
                Ok(String::new())
            }
            Action::Run(e) => run(vm, base, e),
            Action::Start(s) => {
                let spawn = spawn(vm.m.fs(), base, &s.exec, true)?;
                let pid = vm.m.spawn(spawn).map_err(|e| Error::new(format!("cannot start {:?}: {e}", command(base, &s.exec))))?;
                vm.services.push(Service { name: s.service.clone(), pid, reseeds: s.reseeds });
                if let Some(w) = &s.wait {
                    wait(vm, base, w, Some(pid))?;
                }
                Ok(vm.log(pid).text())
            }
            Action::Wait(w) => wait(vm, base, w, None).map(|()| String::new()),
            Action::Sql(q) => sql(vm, q),
            Action::Send(s) => {
                let pid = vm
                    .services
                    .iter()
                    .find(|x| x.name == s.service)
                    .map(|x| x.pid)
                    .ok_or_else(|| Error::new(format!("no service named {:?}", s.service)))?;
                send(vm, pid, s.text.as_bytes(), &s.until)
                    .map_err(|h| Error::new(format!("no {:?} in the answer of {}: {h}", s.until, s.service)))
            }
        }
    }

    // ---- after the last step ----

    /// Programs that drew random bytes, and probes that give the same answer in two forks.
    #[allow(unsafe_code)]
    fn warnings(&self, r: &Recipe, t: &Template, info: &Info, last: &str) -> Result<Vec<String>> {
        let mut out = info.notes.clone();
        out.extend(random_warnings(&t.machine.processes(), info));
        if r.distinct.is_empty() && r.db.is_none() {
            return Ok(out);
        }
        let id = serde_json::json!([last, r.distinct, r.db]).to_string();
        let note = format!("probe-{}", hex(&Sha256::digest(id)[..12]));
        let store = self.store.as_ref().filter(|_| self.cache);
        if let Some(v) = store.and_then(|s| s.note::<Vec<String>>(&note)) {
            out.extend(v);
            return Ok(out);
        }
        // Forks that differ in nothing but the seed.
        let mut answers = Vec::new();
        for n in ["one", "two"] {
            let mut all = Vec::new();
            let fresh = || {
                // SAFETY: the sealed template is not running; each instance is an independent copy-on-write machine.
                let mut vm = t.vm(unsafe { snowglob_flake::at_rest(|| t.machine.instantiate(self.seed(&format!("{last}{n}")))) });
                vm.give_up = Some(Instant::now() + self.limit);
                vm.deadline = vm.m.now() + 300_000_000_000;
                vm
            };
            for (i, a) in r.distinct.iter().enumerate() {
                let mut vm = fresh();
                let r = self.act(&mut vm, &t.base, a, &mut HashMap::new(), &HashMap::new());
                all.push((format!("[[distinct]] {}", i + 1), r.map_err(|e| explain(e, &vm).at(format!("[[distinct]] {}", i + 1)))?));
            }
            if let Some(db) = &r.db {
                let mut vm = fresh();
                let mut ask = || -> Result<_, PgError> {
                    let mut pg = Pg::connect(&mut vm, db)?;
                    let row = pg.query(&mut vm, "SELECT gen_random_uuid(), random()", None)?;
                    let row = row.first().map(|r| r.iter().flatten().cloned().collect::<Vec<_>>()).unwrap_or_default();
                    Ok((row, hex(pg.cancel.get(4..).unwrap_or_default())))
                };
                let (row, cancel) = ask().map_err(|e| explain(Error::new(e.to_string()), &vm))?;
                for (n, v) in ["gen_random_uuid() on a new connection", "random() on a new connection"].into_iter().zip(row) {
                    all.push((n.to_string(), v));
                }
                all.push(("the cancel key of the next connection (it matters if clients of one fork can reach another)".into(), cancel));
            }
            answers.push(all);
        }
        let same = answers[0].iter().zip(&answers[1]).filter(|(a, b)| a.1 == b.1);
        let same: Vec<String> =
            same.map(|(a, _)| format!("two forks with different seeds agree on {}: {}", a.0, a.1.trim().replace('\0', " "))).collect();
        if let Some(s) = store {
            s.set_note(&note, &same)?;
        }
        out.extend(same);
        Ok(out)
    }
}

impl Template {
    /// Shared access to the stopped template machine. Mutable access stays private so safe callers cannot invalidate `fork`'s rest invariant.
    pub fn machine(&self) -> &Machine {
        &self.machine
    }
    /// A new machine with its own randomness and the present time. The seed must be secret, random
    /// and never used twice.
    pub fn fork(&self, seed: [u8; 32]) -> Machine {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        self.fork_at(seed, now)
    }
    #[allow(unsafe_code)]
    pub fn fork_at(&self, seed: [u8; 32], wall_ns: u64) -> Machine {
        // SAFETY: the private machine was sealed and stopped by `build`; safe callers have only shared access, and clones preserve that.
        let mut m = unsafe { snowglob_flake::at_rest(|| self.machine.instantiate(seed)) };
        m.set_wall(wall_ns);
        m
    }
    /// Something to run a machine with.
    pub fn vm(&self, m: Machine) -> Vm {
        let mut vm = Vm::new(m);
        vm.services = self.services.clone();
        vm
    }
    /// Run a command in `vm` as a `run` step would; returns its output.
    pub fn run(&self, vm: &mut Vm, argv: &[&str]) -> Result<String> {
        run(
            vm,
            &self.base,
            &Exec { argv: argv.iter().map(|s| s.to_string()).collect(), env: self.env.iter().cloned().collect(), ..Exec::default() },
        )
    }
    /// Run SQL in `vm`; returns the rows of the last statement, tab separated.
    pub fn sql(&self, vm: &mut Vm, text: &str) -> Result<String> {
        let db = self.db.clone().ok_or_else(|| Error::new("the recipe has no database"))?;
        sql(vm, &Sql { text: text.into(), db, origin: None })
    }
    /// Write to a service's standard input and return its output up to and including `until`.
    pub fn send(&self, vm: &mut Vm, service: &str, text: &[u8], until: &str) -> Result<String> {
        let s = self.services.iter().find(|s| s.name == service).ok_or_else(|| Error::new(format!("no service named {service:?}")))?;
        send(vm, s.pid, text, until).map_err(|h| Error::new(h.to_string()))
    }
}

// ---- actions ----

fn place(e: Error, r: &Recipe, s: &Step) -> Error {
    let i = r.steps.iter().position(|x| std::ptr::eq(x, s)).unwrap_or(0) + 1;
    e.at(format!("{}:{}: step {i} of {}, {}", r.file.display(), s.line, r.steps.len(), s.title))
}
/// Add what the machine can say to an error.
fn explain(e: Error, vm: &Vm) -> Error {
    let mut e = e;
    for s in &vm.services {
        let l = vm.log(s.pid);
        if l.total > 0 {
            e = e.with(format!("last output of the service {:?}", s.name), l.last_lines(25));
        }
    }
    e.with("processes in the machine", vm.processes())
}
fn halted(what: &str, h: Halt) -> Error {
    Error::new(format!("{what}: {h}"))
}

fn command(base: &Base, e: &Exec) -> String {
    if e.argv.is_empty() {
        base.argv.join(" ")
    } else {
        e.argv.join(" ")
    }
}
fn spawn(fs: &Fs, base: &Base, e: &Exec, stdin: bool) -> Result<Spawn> {
    let argv = if e.argv.is_empty() { &base.argv } else { &e.argv };
    if argv.is_empty() {
        return Err(Error::new("the image has no default command"));
    }
    let u = snowglob_mold::resolve_user(fs, e.user.as_deref().unwrap_or(&base.user))?;
    let mut env: BTreeMap<String, String> = [("HOME".to_string(), u.home)].into();
    env.extend(base.env.iter().cloned());
    env.extend(e.env.clone());
    Ok(Spawn {
        argv: argv.iter().map(|a| a.as_bytes().to_vec()).collect(),
        env: env.iter().map(|(k, v)| format!("{k}={v}").into_bytes()).collect(),
        cwd: e.cwd.as_ref().unwrap_or(&base.workdir).as_bytes().to_vec(),
        uid: u.uid,
        gid: u.gid,
        groups: u.groups,
        stdin: if stdin { Io::Pipe } else { Io::Null },
        stdout: Io::Pipe,
        stderr: Io::Pipe,
        tty: false,
    })
}
/// Status and output of a command.
fn try_run(vm: &mut Vm, base: &Base, e: &Exec) -> Result<(i32, String)> {
    let s = spawn(vm.m.fs(), base, e, e.stdin.is_some())?;
    let next = vm.logs.keys().next_back().copied().unwrap_or(0);
    match vm.exec(s, e.stdin.as_deref().map(str::as_bytes)) {
        Ok((pid, status)) => {
            vm.exits.remove(&pid);
            Ok((status, vm.logs.remove(&pid).unwrap_or_default().text()))
        }
        Err(Failed::Spawn(x)) => Err(Error::new(format!("cannot start {:?}: {x}", command(base, e)))),
        Err(Failed::Halt(h)) => {
            let out = vm
                .logs
                .iter()
                .filter(|l| *l.0 > next && !vm.services.iter().any(|s| s.pid == *l.0))
                .map(|l| l.1.last_lines(40))
                .collect::<String>();
            Err(halted("the command did not finish", h).with("output of the command", out))
        }
    }
}
fn run(vm: &mut Vm, base: &Base, e: &Exec) -> Result<String> {
    match try_run(vm, base, e)? {
        (0, out) => Ok(out),
        (s, out) => {
            let l: Vec<&str> = out.lines().collect();
            Err(Error::new(format!("the command ended with {}", status_text(s)))
                .with("output of the command", l[l.len().saturating_sub(40)..].join("\n")))
        }
    }
}
fn sql(vm: &mut Vm, q: &Sql) -> Result<String> {
    let what = |e: PgError| match e {
        PgError::Halt(h) => halted("no answer from the database", h),
        e => Error::new(e.to_string()),
    };
    let mut pg = Pg::connect(vm, &q.db).map_err(|e| {
        let e = what(e);
        Error::new(format!("cannot connect to the database {:?} as {:?}: {}", q.db.database, q.db.user, e.message))
    })?;
    let r = pg.script(vm, &q.text).map_err(|(line, e)| {
        let e = what(e);
        let (first, rest) = e.message.split_once('\n').unwrap_or((&e.message, ""));
        let at = q.origin.as_ref().map_or_else(|| format!("line {line} of the SQL"), |o| format!("{o}:{line}"));
        let text = q.text.lines().nth(line - 1).unwrap_or("").trim();
        Error::new(format!("{at}: {first}")).with("statement near", text).with("the server adds", rest)
    });
    let out = r.map(|rows| {
        let row = |r: &Vec<Option<String>>| r.iter().map(|c| c.as_deref().unwrap_or("NULL")).collect::<Vec<_>>().join("\t");
        rows.iter().map(row).collect::<Vec<_>>().join("\n")
    })?;
    pg.close(vm).map_err(what)?;
    Ok(out)
}
fn send(vm: &mut Vm, pid: u32, text: &[u8], until: &str) -> Result<String, Halt> {
    vm.logs.remove(&pid);
    let mut left = text;
    while !left.is_empty() {
        let n = vm.m.write_stdin(pid, left);
        left = &left[n..];
        if n == 0 {
            vm.sleep(100_000)?;
        }
    }
    vm.until(|vm| vm.logs.get(&pid).filter(|l| l.contains(until)).map(|l| l.text()))
}
/// Wait until everything holds, in the order of the fields.
fn wait(vm: &mut Vm, base: &Base, w: &Wait, service: Option<u32>) -> Result<()> {
    if let Some(p) = w.port {
        vm.until(|vm| vm.m.listening().contains(&p).then_some(())).map_err(|h| halted(&format!("nothing listens on port {p}"), h))?;
    }
    if let Some(s) = &w.output {
        let has = |vm: &mut Vm| match service {
            Some(p) => vm.logs.get(&p).is_some_and(|l| l.contains(s)),
            None => vm.logs.values().any(|l| l.contains(s)),
        };
        vm.until(|vm| has(vm).then_some(())).map_err(|h| halted(&format!("{s:?} was not printed"), h))?;
    }
    if let Some(f) = &w.file {
        while vm.m.fs().resolve(ROOT, f.as_bytes(), true, &Cred::root()).is_err() {
            vm.sleep(20_000_000).map_err(|h| halted(&format!("the file {f} did not appear"), h))?;
        }
    }
    if let Some(q) = &w.sql {
        sql(vm, q)?;
    }
    if let Some(e) = &w.run {
        loop {
            let (status, out) = try_run(vm, base, e)?;
            if status == 0 {
                break;
            }
            vm.sleep(100_000_000).map_err(|h| {
                halted(&format!("{:?} still ends with {}", command(base, e), status_text(status)), h).with("its last output", out)
            })?;
        }
    }
    Ok(())
}

/// One line per program that read random bytes and did not promise to forget them.
fn random_warnings(live: &[(u32, u32, Vec<u8>)], info: &Info) -> Vec<String> {
    let service = |mut pid: u32| {
        // The service that a process belongs to: its nearest forebear that is one.
        for _ in 0..live.len() + 1 {
            if let Some(s) = info.services.iter().find(|s| s.pid == pid) {
                return Some(s);
            }
            pid = live.iter().find(|p| p.0 == pid)?.1;
        }
        None
    };
    let mut groups: BTreeMap<&str, Vec<&RandomUse>> = BTreeMap::new();
    for u in info.random.iter().filter(|u| keeps(u) && !service(u.pid).is_some_and(|s| s.reseeds)) {
        groups.entry(&u.command).or_default().push(u);
    }
    let line = |(command, uses): (&str, Vec<&RandomUse>)| {
        let mut pids: Vec<_> = uses.iter().map(|u| u.pid).collect();
        let mut via: Vec<_> = uses.iter().map(|u| &*u.via).collect();
        pids.sort();
        via.sort();
        pids.dedup();
        via.dedup();
        let pids: Vec<_> = pids.iter().map(u32::to_string).collect();
        let bytes: u64 = uses.iter().map(|u| u.bytes).sum();
        let whose = uses.first().and_then(|u| service(u.pid)).map_or(String::new(), |s| format!(" of the service {:?}", s.name));
        format!(
            "{command:?}{whose} (pid {}) read {bytes} random bytes through {} before the seal. If they seeded a generator, all forks repeat its \
             output. Start the program after the fork, or make it reseed there and set `reseeds = true`",
            pids.join(", "),
            via.join(", ")
        )
    };
    groups.into_iter().map(line).collect()
}

/// Whether bytes read this way tend to stay in a program: not the key that glibc's allocator uses to
/// notice double frees, nor Python's secret for hashing strings.
fn keeps(u: &RandomUse) -> bool {
    let py = u.command.split(' ').next().is_some_and(|c| c.rsplit('/').next().is_some_and(|c| c.starts_with("python")));
    !(u.bytes > 0 && u.largest <= 8 || py && u.largest == 24 && u.calls == 1)
}
