//! Builds on real images. Needs `SNOWGLOB_TEMPLATE_CACHE`, a directory that keeps downloaded layers (the
//! steps go elsewhere), and the network the first time. Skips, loudly, without it.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use snowglob_scene::{Builder, Recipe, Template};

static BUILD: Mutex<()> = Mutex::new(());

/// A directory with a recipe and a cache of its own; the images are unpacked once per process.
struct Dir {
    path: PathBuf,
    ran: Arc<Mutex<Vec<String>>>,
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
fn blobs() -> Option<PathBuf> {
    Some(std::env::var_os("SNOWGLOB_TEMPLATE_CACHE").expect("set SNOWGLOB_TEMPLATE_CACHE to a directory for images").into())
}
impl Dir {
    fn new() -> Option<Dir> {
        static N: AtomicUsize = AtomicUsize::new(0);
        blobs()?;
        let path = std::env::temp_dir().join(format!("snowglob-scene-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
        std::fs::create_dir_all(&path).unwrap();
        Some(Dir { path, ran: Arc::default() })
    }
    fn write(&self, name: &str, text: &str) {
        let p = self.path.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn builder(&self) -> Builder {
        let mut b = Builder::new(self.path.join("cache")).unwrap();
        let ran = self.ran.clone();
        b.progress = Some(Arc::new(move |r| {
            if !r.cached {
                ran.lock().unwrap().push(r.title.clone())
            }
        }));
        b.images = Some(Arc::new(|name| {
            type Images = std::collections::HashMap<String, snowglob_mold::Image>;
            static HAVE: OnceLock<Mutex<Images>> = OnceLock::new();
            let mut have = HAVE.get_or_init(Default::default).lock().unwrap();
            if let Some(i) = have.get(name) {
                return Ok(i.clone());
            }
            let mut r = snowglob_mold::PullRequest::new(name);
            r.platform = "linux/amd64".into();
            r.cache_dir = blobs().map(|b| b.join("blobs"));
            let i = snowglob_mold::pull(&r)?;
            have.insert(name.into(), i.clone());
            Ok(i)
        }));
        b
    }
    fn recipe(&self, text: &str) -> Recipe {
        Recipe::parse(text, &self.path.join("t.toml")).unwrap()
    }
    /// The template, and which steps ran.
    fn build(&self, text: &str) -> (Template, Vec<String>) {
        let _serial = BUILD.lock().unwrap_or_else(|e| e.into_inner());
        self.ran.lock().unwrap().clear();
        // SAFETY: the build lock keeps these cached images from being used by another running build.
        let t = unsafe { self.builder().build(&self.recipe(text)) }.unwrap_or_else(|e| panic!("{e}"));
        let ran = self.ran.lock().unwrap().clone();
        (t, ran)
    }
    fn error(&self, text: &str) -> String {
        let _serial = BUILD.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the build lock keeps these cached images from being used by another running build.
        match unsafe { self.builder().build(&self.recipe(text)) } {
            Ok(_) => panic!("this should have failed"),
            Err(e) => e.to_string(),
        }
    }
}

const PY: &str = "image = 'python:3.12-alpine'\n";
fn last(t: &Template) -> String {
    t.steps.last().unwrap().digest.clone()
}

#[test]
#[ignore = "needs SNOWGLOB_TEMPLATE_CACHE=DIR"]
fn only_what_changed_runs() {
    let Some(d) = Dir::new() else { return };
    d.write("f/a", "one");
    let two = format!("{PY}[[step]]\ncopy='f'\nto='/f'\n[[step]]\nrun='cat /f/a > /b; head -c 9 /dev/urandom >> /b'\nname='b'\n");
    let (_, ran) = d.build(&two);
    assert_eq!(ran, ["image python:3.12-alpine", "copy f to /f", "b"]);
    assert!(d.build(&two).1.is_empty());

    // A step more is built on what was read back from disk.
    let three = format!("{two}[[step]]\nstart='sleep 1000'\nname='c'\n");
    let (t, ran) = d.build(&three);
    assert_eq!(ran, ["c"]);
    assert_eq!(
        t.run(&mut t.vm(t.fork([1; 32])), &["sh", "-c", "head -c 3 /b; wc -c < /b; ps | grep -c 'sleep 100[0]'"]).unwrap(),
        "one12\n1\n"
    );
    // Names do not matter, contents do.
    assert!(d.build(&three.replace("'b'", "'renamed'")).1.is_empty());
    d.write("f/a", "two");
    let (u, ran) = d.build(&three);
    assert_eq!(ran, ["copy f to /f", "b", "c"]);
    assert_ne!(last(&t), last(&u));
    d.write("f/a", "one");
    let (v, ran) = d.build(&three);
    assert!(ran.is_empty() && last(&v) == last(&t));
    // A damaged file is built again, and what is based on it as well.
    let file = d.path.join("cache/steps").join(&t.steps[2].key);
    let mut bytes = std::fs::read(&file).unwrap();
    let at = bytes.len() - 100;
    bytes[at] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    let (w, ran) = d.build(&three);
    assert_eq!(ran, ["b", "c"]);
    assert_eq!(w.run(&mut w.vm(w.fork([1; 32])), &["head", "-c", "3", "/b"]).unwrap(), "one");

    // Pruning keeps what recent steps need.
    let b = d.builder();
    assert_eq!(b.prune(std::time::Duration::from_secs(3600)).unwrap(), 0);
    assert!(d.build(&three).1.is_empty());
    assert!(b.prune(std::time::Duration::ZERO).unwrap() > 40 << 20);
    assert_eq!(d.build(&three).1.len(), 4);
}

#[test]
#[ignore = "needs SNOWGLOB_TEMPLATE_CACHE=DIR"]
fn failures_say_what_happened() {
    let Some(d) = Dir::new() else { return };
    let step = |s: &str| d.error(&format!("{PY}\n[[step]]\n{s}"));
    let has = |e: String, l: &[&str]| l.iter().for_each(|x| assert!(e.contains(x), "no {x:?} in: {e}"));

    has(step("run='echo out; echo err >&2; exit 3'"), &["t.toml:3: step 1 of 1, run echo out", "exit status 3", "    out", "    err"]);
    has(step("run=['nothing','-x']"), &["cannot start \"nothing -x\"", "ENOENT"]);
    has(step("run='nothing'"), &["exit status 127 (command not found)", "nothing: not found"]);
    has(step("run='kill -9 $$'"), &["SIGKILL"]);
    // Nobody will ever write to that pipe.
    has(step("run='echo before; mkfifo /p; cat /p'"), &["waiting for input", "before", "cat /p"]);
    has(step("run='echo before; while :; do :; done'\ntimeout=1"), &["`timeout`", "before"]);
    has(step("run='while :; do sleep 5; done'\ntimeout=60"), &["`timeout`"]);
    has(
        step("start='echo hello; sleep 1; exit 7'\nname='web'\nwait={port=80}"),
        &["nothing listens on port 80", "service \"web\" ended with exit status 7", "hello"],
    );
    has(step("start='echo hello; sleep 1000'\nwait={output='ready'}\ntimeout=9"), &["\"ready\" was not printed", "hello", "sleep 1000"]);
    has(step("start='exit 0'"), &["after the step", "ended with exit status 0"]);
    has(step("run='true'\nuser='nobody2'"), &["nobody2"]);
    has(step("copy='/x'\nfrom_image='python:3.12-alpine'\nto='/y'"), &["/x", "ENOENT"]);
    has(d.error(&format!("disk_mib=8\n{PY}[[step]]\nrun='dd if=/dev/zero of=/big bs=1M count=20'")), &["No space left on device"]);
    has(d.error(&format!("{PY}[[distinct]]\nrun='exit 4'")), &["[[distinct]] 1", "exit status 4"]);
    // Terminal escapes in guest output stay out of the operator's terminal.
    assert!(!step("run='printf \"\\033[2Jx\"; exit 1'").contains('\x1b'));
}

#[test]
#[ignore = "needs SNOWGLOB_TEMPLATE_CACHE=DIR"]
fn repeated_randomness_is_found() {
    let Some(d) = Dir::new() else { return };
    d.write(
        "w.py",
        "import random, sys\nfor l in sys.stdin:\n    if 'seed' in l: random.seed()\n    print(random.random(), 'end', flush=True)\n",
    );
    let r = |line: &str| {
        format!(
            "{PY}[[step]]\ncopy='w.py'\nto='/w.py'\n[[step]]\nstart=['python3','/w.py']\nname='w'\n\
             [[step]]\nrun='true'\n[[distinct]]\nsend='{line}'\nto='w'\nuntil='end'\n"
        )
    };
    let (t, _) = d.build(&r("x"));
    assert_eq!(t.warnings.len(), 2, "{:?}", t.warnings);
    assert!(t.warnings[0].contains("/w.py") && t.warnings[0].contains("service \"w\""), "{:?}", t.warnings);
    assert!(t.warnings[1].contains("two forks with different seeds agree on [[distinct]] 1"), "{:?}", t.warnings);
    // The cached build warns as well.
    assert_eq!(d.build(&r("x")).0.warnings, t.warnings);
    let (t, _) = d.build(&r("seed").replace("name='w'", "name='w'\nreseeds=true"));
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);

    let ask = |seed: u8| {
        let mut vm = t.vm(t.fork([seed; 32]));
        t.send(&mut vm, "w", b"seed\n", "end").unwrap()
    };
    assert_ne!(ask(1), ask(2));
    // A program that has ended, and one that never asked, are no reason to warn.
    let (t, _) = d.build(&format!("{PY}[[step]]\nrun='python3 -c \"import random\"'\n[[step]]\nstart='sleep 999'\n"));
    assert!(t.warnings.is_empty(), "{:?}", t.warnings);
}

#[test]
#[ignore = "needs SNOWGLOB_TEMPLATE_CACHE=DIR"]
fn restless_machines_are_reported() {
    let Some(d) = Dir::new() else { return };
    let (t, _) = d.build(&format!("{PY}[[step]]\nstart='while :; do sleep 0.1; done'\n"));
    assert!(t.warnings.iter().any(|w| w.contains("wakes up")), "{:?}", t.warnings);
    let (t, _) = d.build(&format!("{PY}[[step]]\nstart='while :; do :; done'\n"));
    assert!(t.warnings.iter().any(|w| w.contains("does not stop computing")), "{:?}", t.warnings);
}

#[test]
#[ignore = "needs SNOWGLOB_TEMPLATE_CACHE=DIR"]
fn postgres_migrations() {
    let Some(d) = Dir::new() else { return };
    d.write("m/1_a.sql", "CREATE TABLE t (a int PRIMARY KEY, b text);\nCOPY t FROM stdin;\n1\tx;y\n2\t\\N\n\\.\nSELECT 1;\n");
    d.write("m/2_b.sql", "INSERT INTO t VALUES (3, 'z');\nVACUUM t;\n");
    let r = "image='postgres:17-alpine'\n[env]\nPOSTGRES_PASSWORD='s'\nPOSTGRES_INITDB_ARGS='--no-sync'\n\
             [[step]]\nstart=[]\nname='pg'\nwait={port=5432, sql='SELECT 1'}\n[[step]]\nmigrate='m'\n";
    let (t, ran) = d.build(r);
    assert_eq!(
        ran[1..],
        ["start the image's command", "m/1_a.sql", "m/2_b.sql"].map(String::from).map(|s| if s.starts_with("start") {
            "pg".into()
        } else {
            s
        })
    );
    let rows = |t: &Template, q: &str| t.sql(&mut t.vm(t.fork([1; 32])), q).unwrap();
    assert_eq!(rows(&t, "SELECT * FROM t ORDER BY a"), "1\tx;y\n2\tNULL\n3\tz");

    // A mistake in a new migration: file, line, and nothing of it in the next build.
    d.write("m/10_c.sql", "CREATE TABLE u (a int);\n\nSELECT a,\n  nope\nFROM t;\n");
    let e = d.error(r);
    for x in [
        "step 4 of 4, m/10_c.sql",
        "m/10_c.sql:4: column \"nope\" does not exist (SQLSTATE 42703)",
        "last output of the service \"pg\"",
        "ERROR:",
    ] {
        assert!(e.contains(x), "no {x:?} in: {e}");
    }
    d.write("m/10_c.sql", "\\connect other\n");
    assert!(d.error(r).contains("m/10_c.sql:1: \"\\\\connect other\" is a psql command"));
    d.write("m/10_c.sql", "CREATE TABLE u AS SELECT now() AS at, gen_random_uuid() AS id;\n");
    let (t, ran) = d.build(r);
    assert_eq!(ran, ["m/10_c.sql"]);
    // Built in three goes, with the server read back from disk each time.
    assert_eq!(rows(&t, "SELECT count(*) FROM t"), "3");
    assert!(rows(&t, "SELECT at FROM u").starts_with("2026-01-01 00:"), "{}", rows(&t, "SELECT at FROM u"));
    assert!(!rows(&t, "SELECT now()").starts_with("2026-01-01 00:"));

    // Forks do not see each other.
    let (mut a, mut b) = (t.vm(t.fork([1; 32])), t.vm(t.fork([2; 32])));
    t.sql(&mut a, "DELETE FROM t").unwrap();
    assert_eq!(
        (t.sql(&mut a, "SELECT count(*) FROM t").unwrap(), t.sql(&mut b, "SELECT count(*) FROM t").unwrap()),
        ("0".into(), "3".into())
    );
    assert!(t.sql(&mut b, "SELECT 1/0").unwrap_err().message.contains("division by zero"));
}

/// The files that ship: they parse, and their steps are as documented.
#[test]
fn shipped_templates_parse() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    for (name, steps) in [("python", 5), ("postgres", 5), ("both", 8)] {
        let r = Recipe::load(&dir.join(name).join("template.toml")).unwrap();
        assert_eq!((&*r.name, r.steps.len()), (name, steps));
    }
    let read = |p: &str| std::fs::read(dir.join(p)).unwrap();
    // Copies, because a recipe cannot reach outside its directory.
    assert_eq!(read("python/files/worker.py"), read("both/files/worker.py"));
    assert_eq!(read("postgres/snowglob.conf"), read("both/snowglob.conf"));
    assert_eq!(read("postgres/snowglob.conf"), read("../../../postgres/snowglob.conf"));
}
