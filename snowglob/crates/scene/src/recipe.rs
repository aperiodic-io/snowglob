//! The template file: TOML in, checked steps out. See `docs/TEMPLATES.md`.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::files::{inside, Body, Files};

const SEC: u64 = 1_000_000_000;

#[derive(Clone, Debug)]
pub struct Recipe {
    pub name: String,
    pub image: String,
    pub hostname: String,
    /// Clock of the machine when it is created, ns since the epoch. Forks get the present.
    pub time_ns: u64,
    pub memory_mib: u64,
    pub disk_mib: u64,
    pub processes: usize,
    /// The machine counts as settled when no timer is due for this long.
    pub quiet_ns: u64,
    pub env: BTreeMap<String, String>,
    pub steps: Vec<Step>,
    pub distinct: Vec<Action>,
    /// The template's own database, if a step uses SQL.
    pub db: Option<Db>,
    /// Shown in errors.
    pub file: PathBuf,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub title: String,
    pub line: usize,
    /// Time of the machine, which skips idle periods.
    pub timeout_ns: u64,
    pub action: Action,
}

/// Serialized, this is the part of a step that decides its result, and so part of its key.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Copy(Copy),
    Run(Exec),
    Start(Start),
    Wait(Wait),
    Sql(Sql),
    Send(Send),
}
#[derive(Clone, Debug, Serialize)]
pub struct Copy {
    pub to: String,
    pub owner: Option<String>,
    pub mode: Option<u32>,
    pub overwrite: bool,
    pub from: Source,
}
#[derive(Clone, Debug, Serialize)]
pub enum Source {
    Host(#[serde(serialize_with = "digest")] Files),
    Image { image: String, paths: Vec<String> },
}
fn digest<S: serde::Serializer>(f: &Files, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&f.digest())
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct Exec {
    /// Empty: what the image starts by default.
    pub argv: Vec<String>,
    /// On top of the image's.
    pub env: BTreeMap<String, String>,
    pub cwd: Option<String>,
    pub user: Option<String>,
    pub stdin: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Start {
    pub service: String,
    pub exec: Exec,
    pub wait: Option<Wait>,
    /// The author vouches that every fork reseeds the program's random generators.
    pub reseeds: bool,
}
/// Everything given must hold.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Wait {
    pub port: Option<u16>,
    pub file: Option<String>,
    /// Text in the output of the service being started (or of any).
    pub output: Option<String>,
    pub sql: Option<Sql>,
    pub run: Option<Exec>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Sql {
    pub text: String,
    pub db: Db,
    /// Where the text came from, for errors.
    #[serde(skip)]
    pub origin: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Db {
    pub user: String,
    pub password: Option<String>,
    pub database: String,
    pub port: u16,
}
#[derive(Clone, Debug, Serialize)]
pub struct Send {
    pub service: String,
    pub text: String,
    pub until: String,
}

// ---- as written ----

#[derive(Deserialize)]
#[serde(untagged)]
enum Command {
    Shell(String),
    Argv(Vec<String>),
}
impl Command {
    fn argv(self) -> Vec<String> {
        match self {
            Command::Shell(s) => vec!["/bin/sh".into(), "-c".into(), s],
            Command::Argv(v) => v,
        }
    }
    fn list(self) -> Vec<String> {
        match self {
            Command::Shell(s) => vec![s],
            Command::Argv(v) => v,
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    name: Option<String>,
    image: String,
    hostname: Option<String>,
    time: Option<String>,
    memory_mib: Option<u64>,
    disk_mib: Option<u64>,
    processes: Option<usize>,
    quiet_ms: Option<u64>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    postgres: Option<RawDb>,
    #[serde(default)]
    step: Vec<toml::Spanned<RawStep>>,
    /// Refused with a word of explanation.
    #[serde(default)]
    warm: Vec<toml::Spanned<toml::Table>>,
    #[serde(default)]
    distinct: Vec<toml::Spanned<RawStep>>,
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawDb {
    user: Option<String>,
    password: Option<String>,
    database: Option<String>,
    port: Option<u16>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWait {
    port: Option<u16>,
    file: Option<String>,
    output: Option<String>,
    sql: Option<String>,
    run: Option<Command>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    name: Option<String>,
    // One of these
    copy: Option<Command>,
    run: Option<Command>,
    start: Option<Command>,
    wait: Option<RawWait>,
    sql: Option<String>,
    migrate: Option<String>,
    send: Option<String>,
    // and what belongs to it
    to: Option<String>,
    from_image: Option<String>,
    owner: Option<String>,
    mode: Option<String>,
    overwrite: Option<bool>,
    env: Option<BTreeMap<String, String>>,
    cwd: Option<String>,
    user: Option<String>,
    stdin: Option<String>,
    reseeds: Option<bool>,
    database: Option<String>,
    exclude: Option<String>,
    until: Option<String>,
    timeout: Option<u64>,
}

/// Order in which people number files: `2_x` before `10_x`.
pub fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(s: &str) -> impl Iterator<Item = (Option<u128>, &str)> {
        s.as_bytes().chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit()).map(|c| {
            // Splits only next to a digit, so never inside a character.
            let t = std::str::from_utf8(c).unwrap_or("");
            (t.parse().ok(), t)
        })
    }
    let key = |p: (Option<u128>, _)| (p.0.is_none(), p);
    parts(a).map(key).cmp(parts(b).map(key)).then_with(|| a.cmp(b))
}
/// `*` stands for any run of characters.
pub fn matches(pattern: &str, s: &str) -> bool {
    let mut p = pattern.split('*');
    let Some(mut rest) = s.strip_prefix(p.next().unwrap_or("")) else { return false };
    let mut p = p.peekable();
    if p.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(x) = p.next() {
        if p.peek().is_none() {
            return rest.ends_with(x);
        }
        let Some(i) = rest.find(x) else { return false };
        rest = &rest[i + x.len()..];
    }
    true
}

/// `YYYY-MM-DD` with an optional `THH:MM:SSZ`, as ns since the epoch.
fn time(s: &str) -> Option<u64> {
    let (d, t) = s.split_once('T').unwrap_or((s, "00:00:00Z"));
    let nums = |s: &str, sep: char| s.split(sep).map(|x| x.parse::<u64>().ok()).collect::<Option<Vec<_>>>();
    let (d, t) = (nums(d, '-')?, nums(t.strip_suffix('Z')?, ':')?);
    let (&[y, m, d], &[h, mi, s]) = (&d[..], &t[..]) else { return None };
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let len = [31, 28 + leap as u64, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1970..2262).contains(&y) || !(1..=12).contains(&m) || d == 0 || d > len[m as usize - 1] || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    let days = (y - 1970) * 365 + (y - 1969) / 4 - (y - 1901) / 100 + (y - 1601) / 400 + len[..m as usize - 1].iter().sum::<u64>() + d - 1;
    Some((days * 86400 + h * 3600 + mi * 60 + s) * SEC)
}

struct Parser {
    dir: PathBuf,
    env: BTreeMap<String, String>,
    db: Db,
    budget: u64,
    services: Vec<String>,
}

impl Recipe {
    pub fn load(file: &Path) -> Result<Recipe> {
        let text = std::fs::read_to_string(file).map_err(|e| Error::new(format!("cannot read {}: {e}", file.display())))?;
        Recipe::parse(&text, file)
    }
    /// `file` is used for messages; paths in the text are relative to its directory.
    pub fn parse(text: &str, file: &Path) -> Result<Recipe> {
        let line = |at: usize| 1 + text.as_bytes()[..at.min(text.len())].iter().filter(|b| **b == b'\n').count();
        let place = |at: usize| format!("{}:{}", file.display(), line(at));
        let raw: RawFile = toml::from_str(text).map_err(|e| {
            let m = e.message().trim_end().to_string();
            Error::new(m).at(e.span().map_or(file.display().to_string(), |s| place(s.start)))
        })?;
        let here = |m: String| Error::new(m).at(file.display().to_string());
        let dir = match file.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let stem = if file.file_stem().is_some_and(|s| s != "template") { file.file_stem() } else { dir.file_name() };
        let name = raw.name.unwrap_or_else(|| stem.map_or("template".into(), |s| s.to_string_lossy().into_owned()));
        let t = raw.time.as_deref().unwrap_or("2026-01-01");
        let time_ns = time(t).ok_or_else(|| here(format!("time {t:?} is not of the form 2026-01-31 or 2026-01-31T12:00:00Z")))?;
        let uses_db = |s: &toml::Spanned<RawStep>| {
            let s = s.get_ref();
            s.sql.is_some() || s.migrate.is_some() || s.wait.as_ref().is_some_and(|w| w.sql.is_some())
        };
        let has_db = raw.postgres.is_some() || raw.step.iter().any(uses_db);
        let d = raw.postgres.unwrap_or_default();
        let var = |k: &str| raw.env.get(k).cloned();
        let user = d.user.or_else(|| var("POSTGRES_USER")).unwrap_or("postgres".into());
        let db = Db {
            password: d.password.or_else(|| var("POSTGRES_PASSWORD")),
            database: d.database.or_else(|| var("POSTGRES_DB")).unwrap_or(user.clone()),
            port: d.port.unwrap_or(5432),
            user,
        };
        let mut p = Parser { dir, env: raw.env.clone(), db: db.clone(), budget: Files::budget(), services: vec![] };
        let mut steps = Vec::new();
        for s in raw.step {
            let at = s.span().start;
            p.step(s.into_inner(), line(at), &mut steps).map_err(|e| e.at(place(at)))?;
        }
        if let Some(w) = raw.warm.first() {
            let e = Error::new("[[warm]] is gone: programs run natively, and there is no translated code to prepare; for effects that forks should have use a step");
            return Err(e.at(place(w.span().start)));
        }
        let mut distinct = Vec::new();
        for s in raw.distinct {
            let at = s.span().start;
            let mut one = Vec::new();
            p.step(s.into_inner(), line(at), &mut one).map_err(|e| e.at(place(at)))?;
            for s in one {
                if !matches!(s.action, Action::Run(_) | Action::Sql(_) | Action::Send(_)) {
                    return Err(Error::new("only `run`, `sql` and `send` can be used here").at(place(at)));
                }
                distinct.push(s.action);
            }
        }
        Ok(Recipe {
            name,
            image: raw.image,
            hostname: raw.hostname.unwrap_or("snowglob".into()),
            time_ns,
            memory_mib: raw.memory_mib.unwrap_or(1024).clamp(16, 1 << 20),
            disk_mib: raw.disk_mib.unwrap_or(1024).clamp(1, 1 << 20),
            processes: raw.processes.unwrap_or(256),
            quiet_ns: raw.quiet_ms.unwrap_or(1000) * 1_000_000,
            env: raw.env,
            steps,
            distinct,
            db: has_db.then_some(db),
            file: file.into(),
        })
    }
}

impl Parser {
    fn sql(&self, text: String, database: &Option<String>, origin: Option<String>) -> Sql {
        let mut db = self.db.clone();
        if let Some(d) = database {
            db.database = d.clone();
        }
        Sql { text, db, origin }
    }
    fn wait(&self, w: RawWait, database: &Option<String>) -> Result<Wait> {
        if w.port.is_none() && w.file.is_none() && w.output.is_none() && w.sql.is_none() && w.run.is_none() {
            return Err(Error::new("`wait` needs at least one of port, file, output, sql, run"));
        }
        Ok(Wait {
            port: w.port,
            file: w.file,
            output: w.output,
            sql: w.sql.map(|s| self.sql(s, database, None)),
            run: w.run.map(|r| Exec { argv: r.argv(), env: self.env.clone(), ..Exec::default() }),
        })
    }
    fn step(&mut self, s: RawStep, line: usize, out: &mut Vec<Step>) -> Result<()> {
        let kinds = [
            ("copy", s.copy.is_some(), &["to", "from_image", "owner", "mode", "overwrite"][..]),
            ("run", s.run.is_some(), &["env", "cwd", "user", "stdin"]),
            ("start", s.start.is_some(), &["env", "cwd", "user", "wait", "reseeds", "database"]),
            ("sql", s.sql.is_some(), &["database"]),
            ("migrate", s.migrate.is_some(), &["database", "exclude"]),
            ("send", s.send.is_some(), &["to", "until"]),
            ("wait", s.wait.is_some() && s.start.is_none(), &["database"]),
        ];
        let used: Vec<_> = kinds.iter().filter(|k| k.1).collect();
        let [(kind, _, allowed)] = used[..] else {
            let names = kinds.map(|k| k.0).join(", ");
            return Err(Error::new(match used.len() {
                0 => format!("a step needs one of: {names}"),
                _ => format!("a step does one thing, but this has {}", used.iter().map(|k| k.0).collect::<Vec<_>>().join(" and ")),
            }));
        };
        let given = [
            ("to", s.to.is_some()),
            ("from_image", s.from_image.is_some()),
            ("owner", s.owner.is_some()),
            ("mode", s.mode.is_some()),
            ("overwrite", s.overwrite.is_some()),
            ("env", s.env.is_some()),
            ("cwd", s.cwd.is_some()),
            ("user", s.user.is_some()),
            ("stdin", s.stdin.is_some()),
            ("reseeds", s.reseeds.is_some()),
            ("database", s.database.is_some()),
            ("exclude", s.exclude.is_some()),
            ("until", s.until.is_some()),
        ];
        if let Some((n, _)) = given.iter().find(|(n, g)| *g && !allowed.contains(n)) {
            return Err(Error::new(format!("`{n}` has no meaning for `{kind}`")));
        }
        let timeout_ns = s.timeout.unwrap_or(300).saturating_mul(SEC);
        let mut push = |title: String, action| out.push(Step { title: s.name.clone().unwrap_or(title), line, timeout_ns, action });
        let exec = |argv: Vec<String>, env: &BTreeMap<String, String>| {
            let mut env = env.clone();
            env.extend(s.env.clone().unwrap_or_default());
            Exec { argv, env, cwd: s.cwd.clone(), user: s.user.clone(), stdin: s.stdin.clone() }
        };
        if let Some(c) = s.copy {
            let paths = c.list();
            let to = s.to.ok_or_else(|| Error::new("`copy` needs `to`"))?;
            if !to.starts_with('/') {
                return Err(Error::new(format!("`to` must be an absolute path, not {to:?}")));
            }
            let mode = s
                .mode
                .map(|m| {
                    u32::from_str_radix(&m, 8).ok().filter(|m| *m < 0o10000).ok_or_else(|| Error::new(format!("mode {m:?} is not octal")))
                })
                .transpose()?;
            let title = format!("copy {} to {to}", paths.join(" "));
            let from = match s.from_image {
                Some(image) if s.owner.is_none() && mode.is_none() => Source::Image { image, paths: paths.clone() },
                Some(_) => return Err(Error::new("files from an image keep their owner and mode")),
                None => {
                    let mut all = Files::default();
                    let into = to.ends_with('/') || paths.len() > 1;
                    for p in &paths {
                        let mut f = Files::read(&self.dir, p, &mut self.budget)?;
                        if into && f.0.first().is_some_and(|e| e.body != Body::Dir) {
                            f.0[0].path = Path::new(p).file_name().unwrap_or_default().to_string_lossy().into_owned().into_bytes();
                        }
                        all.0.append(&mut f.0);
                    }
                    Source::Host(all)
                }
            };
            push(title, Action::Copy(Copy { to, owner: s.owner, mode, overwrite: s.overwrite.unwrap_or(true), from }));
        } else if let Some(r) = s.run {
            let title = match &r {
                Command::Shell(s) => format!("run {}", s.trim().lines().next().unwrap_or("")),
                Command::Argv(v) => format!("run {}", v.join(" ")),
            };
            let argv = r.argv();
            if argv.is_empty() {
                return Err(Error::new("`run` needs a command"));
            }
            push(title, Action::Run(exec(argv, &self.env)));
        } else if let Some(c) = s.start {
            let argv = c.argv();
            let words = if let [a, b, c] = &argv[..] {
                if a == "/bin/sh" && b == "-c" {
                    c.clone()
                } else {
                    argv.join(" ")
                }
            } else {
                argv.join(" ")
            };
            let service = s.name.clone().unwrap_or_else(|| format!("service{}", self.services.len() + 1));
            if self.services.contains(&service) {
                return Err(Error::new(format!("there is already a service named {service:?}")));
            }
            self.services.push(service.clone());
            let wait = s.wait.map(|w| self.wait(w, &s.database)).transpose()?;
            let title = format!("start {}", if words.is_empty() { "the image's command" } else { &words });
            push(title, Action::Start(Start { service, exec: exec(argv, &self.env), wait, reseeds: s.reseeds.unwrap_or(false) }));
        } else if let Some(w) = s.wait {
            push("wait".into(), Action::Wait(self.wait(w, &s.database)?));
        } else if let Some(q) = s.sql {
            let title = format!("sql {}", q.trim().lines().next().unwrap_or(""));
            push(title, Action::Sql(self.sql(q, &s.database, None)));
        } else if let Some(mut text) = s.send {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            let service = s.to.ok_or_else(|| Error::new("`send` needs `to`, the name of a service"))?;
            if !self.services.contains(&service) {
                return Err(Error::new(format!("no service named {service:?} is started before this")));
            }
            let until = s.until.ok_or_else(|| Error::new("`send` needs `until`, the text that ends the answer"))?;
            push(format!("send to {service}"), Action::Send(Send { service, text, until }));
        } else if let Some(m) = s.migrate {
            let files = self.migrations(&m, s.exclude.as_deref())?;
            for f in files {
                let mut b = Files::read(&self.dir, &f, &mut self.budget)?;
                let Some(Body::File(b)) = b.0.pop().map(|e| e.body) else { return Err(Error::new(format!("{f} is not a file"))) };
                let text = String::from_utf8(b).map_err(|_| Error::new(format!("{f} is not UTF-8")))?;
                push(f.clone(), Action::Sql(self.sql(text, &s.database, Some(f))));
            }
        }
        Ok(())
    }
    /// Files named by `dir`, `dir/*.sql` or a single path, in natural order.
    fn migrations(&self, m: &str, exclude: Option<&str>) -> Result<Vec<String>> {
        let (dir, pat) = match m.rsplit_once('/') {
            Some((d, p)) if p.contains('*') => (d, p),
            None if m.contains('*') => (".", m),
            _ if inside(&self.dir, m)?.is_dir() => (m.trim_end_matches('/'), "*.sql"),
            _ => return Ok(vec![m.into()]),
        };
        let d = inside(&self.dir, dir)?;
        let l = std::fs::read_dir(&d).map_err(|e| Error::new(format!("cannot read {}: {e}", d.display())))?;
        let mut v: Vec<String> = l
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.') && matches(pat, n) && !exclude.is_some_and(|x| matches(x, n)))
            .collect();
        if v.is_empty() {
            return Err(Error::new(format!("no file matches {m:?}")));
        }
        v.sort_by(|a, b| natural(a, b));
        Ok(v.into_iter().map(|n| if dir == "." { n } else { format!("{dir}/{n}") }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Recipe> {
        Recipe::parse(s, Path::new("/nowhere/x.toml"))
    }
    fn fails(s: &str) -> String {
        parse(s).unwrap_err().to_string()
    }
    #[test]
    fn times() {
        assert_eq!(time("1970-01-01"), Some(0));
        assert_eq!(time("2000-03-01T00:00:01Z"), Some(951_868_801 * SEC));
        assert_eq!(time("2026-01-01"), Some(1_767_225_600 * SEC));
        assert_eq!(time("2100-03-01"), Some(4_107_542_400 * SEC));
        for s in ["", "2026", "2026-02-30", "2026-13-01", "2026-01-01T00:00:00", "2026-01-01T24:00:00Z", "1969-01-01"] {
            assert_eq!(time(s), None, "{s}");
        }
    }
    #[test]
    fn names() {
        let mut v = ["10_b.sql", "9_a.sql", "1_a.sql", "V2__x.sql", "V10__x.sql", "01_c.sql", "ä1", "ä"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["01_c.sql", "1_a.sql", "9_a.sql", "10_b.sql", "V2__x.sql", "V10__x.sql", "ä", "ä1"]);
        assert!(matches("*.sql", "a.sql") && matches("a*b*c", "aXbYbc") && matches("x", "x") && matches("*", ""));
        assert!(!matches("*.sql", "a.sql~") && !matches("x", "xy") && !matches("a*a", "a"));
    }
    #[test]
    fn steps() {
        let r = parse(
            "image='pg'\n[env]\nPOSTGRES_DB='app'\nA='1'\n[[step]]\nstart=[]\nname='db'\nwait={port=5432, sql='select 1'}\n\
             [[step]]\nrun='true'\nenv={A='2'}\n[[step]]\nsql='select 2'\ndatabase='other'\n\
             [[distinct]]\nsend='x'\nto='db'\nuntil='y'",
        )
        .unwrap();
        assert_eq!((&*r.name, r.steps.len(), r.distinct.len()), ("x", 3, 1));
        assert_eq!(r.db.unwrap().database, "app");
        let Action::Run(e) = &r.steps[1].action else { panic!() };
        assert_eq!((&e.env["A"][..], &e.argv[2][..], r.steps[1].line), ("2", "true", 9));
        let Action::Sql(q) = &r.steps[2].action else { panic!() };
        assert_eq!(q.db.database, "other");
        // How a step is named and how long it may take do not change its result.
        let j = |s: &str| serde_json::to_string(&parse(s).unwrap().steps[0].action).unwrap();
        assert_eq!(j("image='a'\n[[step]]\nrun='x'"), j("image='a'\n[[step]]\nrun='x'\nname='n'\ntimeout=5"));
        assert_ne!(j("image='a'\n[[step]]\nrun='x'"), j("image='a'\n[[step]]\nrun='x'\nuser='u'"));
    }
    #[test]
    fn mistakes() {
        let step = |s: &str| fails(&format!("image='a'\n\n[[step]]\n{s}"));
        assert!(step("").contains("x.toml:3: a step needs one of"), "{}", step(""));
        assert!(step("run='a'\nsql='b'").contains("run and sql"));
        assert!(step("run='a'\nto='/b'").contains("`to` has no meaning for `run`"));
        assert!(step("rum='a'").contains("rum"));
        assert!(step("copy='/etc/passwd'\nto='/x'").contains("outside"));
        assert!(step("copy='x'\nto='x'").contains("absolute"));
        assert!(step("send='x'\nto='db'\nuntil='y'").contains("no service named"));
        assert!(step("start='x'\nwait={}").contains("at least one of"));
        assert!(fails("image='a'\ntime='tomorrow'").contains("tomorrow"));
        assert!(fails("name='a'").contains("image"));
        assert!(fails("image='a'\n[[distinct]]\nstart='x'").contains("only `run`"));
        assert!(fails("image='a'\n[[warm]]\nrun='x'").contains("x.toml:2: [[warm]] is gone"));
    }
}
