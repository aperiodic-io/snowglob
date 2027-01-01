//! Build, check and use templates.
//!
//! ```text
//! template build  FILE            build it, or load it from the cache
//! template plan   FILE            list the steps
//! template run    FILE CMD...     run a command in a fork     (template sql FILE SQL)
//! template bench  FILE            build from nothing, load, fork and first answer
//! template prune  DAYS            delete steps and image layers unused for so long
//!   --cache DIR   default: $SNOWGLOB_TEMPLATE_CACHE or ~/.cache/snowglob-templates
//!   --no-cache    neither read nor write steps     --pull      ask what image tags mean now
//!   -v            output of every step
//! ```
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use snowglob_scene::{Builder, Error, Pg, Recipe, Report, Result, Template, Vm};

fn main() {
    if let Err(e) = real_main() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn seed() -> [u8; 32] {
    let mut b = [0; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("no /dev/urandom");
    b
}
fn show(r: &Report, verbose: bool) {
    let how = if r.cached { "cached".to_string() } else { format!("{:.2} s", r.host.as_secs_f64()) };
    let more = if r.cached { String::new() } else { format!("  {} new pages", r.pages) };
    eprintln!("[{}/{}] {:<44} {how:>8}{more}", r.index, r.total - 1, r.title);
    if verbose {
        r.output.lines().for_each(|l| eprintln!("      | {l}"));
    }
}
fn summary(t: &Template, took: Duration) {
    let u = t.machine().usage();
    eprintln!("{}: ready after {:.2} s; {} processes, {} MiB of files", t.name, took.as_secs_f64(), u.procs, u.fs_bytes >> 20);
    t.warnings.iter().for_each(|w| eprintln!("warning: {w}"));
}

fn build(builder: &Builder, recipe: &Recipe) -> Result<Template> {
    // SAFETY: these builders use freshly pulled images and their own cache, shared with no running machine outside the build.
    unsafe { builder.build(recipe) }
}

fn real_main() -> Result<()> {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    // Options end where the command to run begins.
    let opts = if a.first().is_some_and(|c| c == "run" || c == "sql") { 2.min(a.len()) } else { a.len() };
    let mut rest = a.split_off(opts);
    let mut take = |f: &str, value: bool| {
        let list = if a.contains(&f.to_string()) { &mut a } else { &mut rest };
        let i = list.iter().position(|x| x == f)?;
        list.remove(i);
        Some(if value && i < list.len() { list.remove(i) } else { String::new() })
    };
    let home = || PathBuf::from(std::env::var("HOME").unwrap_or("/tmp".into())).join(".cache/snowglob-templates");
    let dir = take("--cache", true).or(std::env::var("SNOWGLOB_TEMPLATE_CACHE").ok()).map_or_else(home, PathBuf::from);
    let mut b = Builder::new(dir.clone())?;
    b.cache = take("--no-cache", false).is_none();
    b.pull = take("--pull", false).is_some();
    let verbose = take("-v", false).is_some();
    b.progress = Some(Arc::new(move |r| show(r, verbose)));
    a.extend(rest);
    let usage = || Error::new("usage: template build|plan|run|sql|bench FILE, or template prune DAYS");
    let [cmd, arg, more @ ..] = &a[..] else { return Err(usage()) };
    if cmd == "prune" {
        let days: u64 = arg.parse().map_err(|_| usage())?;
        println!("freed {} MiB", b.prune(Duration::from_secs(days * 86400))? >> 20);
        return Ok(());
    }
    let load = || Recipe::load(arg.as_ref());
    let r = load()?;
    let t0 = Instant::now();
    match cmd.as_str() {
        "build" => summary(&build(&b, &r)?, t0.elapsed()),
        "plan" => {
            println!("image {}", r.image);
            r.steps.iter().enumerate().for_each(|(i, s)| println!("{:>3}  line {:<4} {}", i + 1, s.line, s.title));
        }
        "run" | "sql" => {
            let t = build(&b, &r)?;
            let t0 = Instant::now();
            let mut vm = t.vm(t.fork(seed()));
            let argv: Vec<&str> = more.iter().map(String::as_str).collect();
            let out = if cmd == "sql" { t.sql(&mut vm, &argv.join(" "))? + "\n" } else { t.run(&mut vm, &argv)? };
            print!("{out}");
            eprintln!("fork and command: {:.3} ms", t0.elapsed().as_secs_f64() * 1e3);
        }
        "bench" => bench(&dir, &r)?,
        _ => return Err(usage()),
    }
    Ok(())
}

fn select(t: &Template, vm: &mut Vm) -> Result<()> {
    let db = t.db.as_ref().expect("the caller has looked");
    let r = Pg::connect(vm, db).and_then(|mut c| c.query(vm, "SELECT 1", None));
    r.map(drop).map_err(|e| Error::new(e.to_string()))
}

fn bench(dir: &std::path::Path, r: &Recipe) -> Result<()> {
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    let builder = |cache: bool| -> Result<Builder> {
        let mut b = Builder::new(dir.into())?;
        b.cache = cache;
        Ok(b)
    };
    let t0 = Instant::now();
    build(&builder(false)?, r)?;
    println!("build from nothing            {:>10.0} ms", ms(t0.elapsed()));
    build(&builder(true)?, r)?;
    let t0 = Instant::now();
    let t = build(&builder(true)?, r)?;
    println!("load from the cache           {:>10.0} ms", ms(t0.elapsed()));
    let cold = |t: &Template| -> Result<f64> {
        let t0 = Instant::now();
        let mut vm = t.vm(t.fork([9; 32]));
        match t.db {
            Some(_) => select(t, &mut vm).map(|_| String::new())?,
            None => t.run(&mut vm, &["/bin/sh", "-c", "echo hi"])?,
        };
        Ok(ms(t0.elapsed()))
    };
    println!("first answer                  {:>10.1} ms", cold(&t)?);
    let line = |name: &str, mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        println!(
            "{name:<30}min {:>8.1} us  p50 {:>8.1} us  p99 {:>8.1} us  ({} times)",
            v[0],
            v[v.len() / 2],
            v[v.len() * 99 / 100],
            v.len()
        );
    };
    let mut keep = Vec::with_capacity(1000);
    let mut v = Vec::new();
    for i in 0..1000u32 {
        let mut s = [0; 32];
        s[..4].copy_from_slice(&i.to_le_bytes());
        let t0 = Instant::now();
        keep.push(t.fork(s));
        v.push(ms(t0.elapsed()) * 1e3);
    }
    line("fork", v);
    drop(keep);
    let mut vm = t.vm(t.fork([0; 32]));
    let mut first = |name: &str, f: &dyn Fn(&mut Vm) -> Result<String>| -> Result<()> {
        let mut v = Vec::new();
        for i in 0..50 {
            let m = t.fork([i; 32]);
            // SAFETY: the fresh fork and sealed template are not running; the previous turn has parked its CPUs.
            drop(vm.swap(unsafe { snowglob_flake::at_rest(|| m.clone()) }));
            drop(vm.swap(unsafe { snowglob_flake::at_rest(|| t.machine().clone()) }));
            let t0 = Instant::now();
            vm.swap(t.fork([i + 100; 32]));
            f(&mut vm)?;
            v.push(ms(t0.elapsed()) * 1e3);
        }
        line(name, v);
        Ok(())
    };
    if t.db.is_some() {
        first("fork, connect, SELECT 1", &|vm| select(&t, vm).map(|_| String::new()))?;
        first("the same, and disconnect", &|vm| t.sql(vm, "SELECT 1"))?;
    }
    if t.services.iter().any(|s| s.name == "python") {
        first("fork, python answers", &|vm| t.send(vm, "python", b"{\"code\": \"print(6*7)\"}\n", "\0"))?;
    }
    first("fork, sh -c 'echo hi'", &|vm| t.run(vm, &["/bin/sh", "-c", "echo hi"]))
}
