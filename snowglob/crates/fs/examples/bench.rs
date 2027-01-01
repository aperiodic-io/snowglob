//! `cargo run --release -p snowglob-fs --example bench [host dir to load, default /usr]`
use snowglob_fs::*;
use std::hint::black_box as bb;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::time::Instant;

fn per(name: &str, n: usize, mut f: impl FnMut(usize)) {
    // Best of many short batches, so that other load on the machine matters little.
    let batch = n.min(200);
    let best = (0..5 * n / batch).map(|k| {
        let t = Instant::now();
        (0..batch).for_each(|i| f((k * batch + i) % n));
        t.elapsed().as_nanos() as f64 / batch as f64
    });
    let best = best.fold(f64::MAX, f64::min);
    println!("| {name} | {best:.0} ns |");
}
fn once<T>(name: &str, mut f: impl FnMut() -> T) -> T {
    let mut best = f64::MAX;
    let mut r = None;
    for _ in 0..3 {
        drop(r.take());
        let t = Instant::now();
        r = Some(f());
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
    }
    println!("| {name} | {best:.2} ms |");
    r.unwrap()
}
fn load(fs: &mut Fs, dir: Ino, p: &std::path::Path, left: &mut u64) {
    let Ok(rd) = std::fs::read_dir(p) else { return };
    let c = Cred::root();
    let mut v: Vec<_> = rd.flatten().collect();
    v.sort_by_key(|e| e.file_name());
    for e in v {
        let (n, Ok(m)) = (e.file_name().into_encoded_bytes(), e.metadata()) else { continue };
        if m.is_dir() {
            let d = fs.mkdir(dir, &n, m.permissions().mode(), &c).unwrap();
            load(fs, d, &e.path(), left);
        } else if m.is_symlink() {
            fs.symlink(dir, &n, &std::fs::read_link(e.path()).unwrap().into_os_string().into_encoded_bytes(), &c).unwrap();
        } else if m.is_file() && m.size() <= *left {
            let Ok(data) = std::fs::read(e.path()) else { continue };
            *left -= data.len() as u64;
            let f = fs.create(dir, &n, m.permissions().mode(), &c).unwrap();
            fs.write_at(f, 0, &data).unwrap();
        }
    }
}
struct Count(u64);
impl PageSink for Count {
    fn page(&mut self, _: &snowglob_flake::Frame) -> u64 {
        self.0 += 1;
        self.0
    }
}
fn main() {
    let src = std::env::args().nth(1).unwrap_or("/usr".into());
    let c = Cred::root();
    let mut fs = Fs::new();
    let usr = fs.mkdir(ROOT, b"usr", 0o755, &c).unwrap();
    load(&mut fs, usr, src.as_ref(), &mut (200 << 20));
    let pg = fs.mkdir(ROOT, b"pgdata", 0o700, &c).unwrap();
    for i in 0..1000 {
        let f = fs.create(pg, format!("{}", 16384 + i).as_bytes(), 0o600, &c).unwrap();
        fs.write_at(f, 0, &vec![i as u8; 16384]).unwrap();
    }
    println!("loaded {:?}\n\n| operation | time |\n|---|---|", fs.usage());
    let raw = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
    let t = once("freeze", || {
        let mut f = unsafe { snowglob_flake::at_rest(|| raw.clone()) };
        // SAFETY: this benchmark has no guest mappings.
        unsafe { snowglob_flake::at_rest(|| f.freeze()) };
        f
    });
    println!("| usage after freeze | {:?}, {} frames live |", t.usage(), {
        drop(raw);
        drop(fs);
        snowglob_flake::arena_stats().0
    });
    let img = once("encode to Vec", || {
        let mut v = Vec::with_capacity(400 << 20);
        // SAFETY: this benchmark has no guest mappings.
        unsafe { snowglob_flake::at_rest(|| t.encode(&mut v)) }.unwrap();
        v
    });
    println!("| image size | {:.1} MB |", img.len() as f64 / 1e6);
    let mut keep = vec![];
    let mut i = 0;
    let fs = once("decode", || {
        i += 1;
        let f = Fs::decode(&mut &img[..]).unwrap();
        keep.push(unsafe { snowglob_flake::at_rest(|| f.clone()) });
        f
    });
    drop(keep);
    std::fs::write("/dev/shm/snowglob-fs-bench.img", &img).unwrap();
    once("decode from file", || Fs::decode(&mut std::fs::File::open("/dev/shm/snowglob-fs-bench.img").unwrap()).unwrap());
    std::fs::remove_file("/dev/shm/snowglob-fs-bench.img").unwrap();

    per("clone + drop", 100_000, |_| {
        bb(unsafe { snowglob_flake::at_rest(|| fs.clone()) });
    });
    let path = b"/pgdata/16999";
    let f = fs.resolve(ROOT, path, true, &c).unwrap();
    per("resolve /pgdata/16999", 100_000, |_| {
        bb(fs.resolve(ROOT, path, true, &c)).unwrap();
    });
    per("resolve ENOENT in /pgdata", 100_000, |_| {
        bb(fs.resolve(ROOT, b"/pgdata/nope", true, &c)).unwrap_err();
    });
    per("stat (template)", 1_000_000, |_| {
        bb(fs.stat(f)).unwrap();
    });
    per("readdir, per entry", 1000, {
        let mut it = fs.readdir(pg, 0).unwrap();
        move |_| {
            bb(it.next());
        }
    });
    let mut b = vec![0; 8192];
    per("read_at 8K (template)", 100_000, |_| {
        bb(fs.read_at(f, 0, &mut b).unwrap());
    });
    let mut m = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
    per("open + close (incref + decref)", 100_000, |_| {
        m.incref(f);
        m.decref(f);
    });
    m.write_at(f, 0, &b).unwrap();
    per("read_at 8K (delta)", 100_000, |_| {
        bb(m.read_at(f, 0, &mut b).unwrap());
    });
    per("write_at 8K, owned page", 100_000, |_| {
        m.write_at(f, 0, &b).unwrap();
    });
    per("write_at 100B, owned page", 100_000, |_| {
        m.write_at(f, 50, &b[..100]).unwrap();
    });
    per("clone, then write_at 8K", 10_000, |_| {
        let s = unsafe { snowglob_flake::at_rest(|| m.clone()) };
        m.write_at(f, 0, &b).unwrap();
        bb(s);
    });
    per("page_mut, owned page", 100_000, |_| {
        bb(unsafe { m.page_mut(f, 0) }).unwrap();
    });
    per("create + unlink in /pgdata", 20_000, |_| {
        m.create(pg, b"t", 0o600, &c).unwrap();
        m.unlink(pg, b"t", &c).unwrap();
    });
    per("append 8K to a growing file", 1, |_| {
        let g = m.create(pg, b"wal", 0o600, &c).unwrap();
        for i in 0..2048 {
            m.write_at(g, i * 8192, &b).unwrap();
        }
        m.unlink(pg, b"wal", &c).unwrap();
    });
    println!("|   (previous line is for 2048 appends) | |");
    per("session: clone, create, write 1K, drop", 10_000, |_| {
        let mut s = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
        let g = s.create(pg, b"t", 0o600, &c).unwrap();
        s.write_at(g, 0, &b[..1024]).unwrap();
    });
    let mut s = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
    for i in 0..50 {
        let g = s.resolve(ROOT, format!("/pgdata/{}", 16400 + i).as_bytes(), true, &c).unwrap();
        s.write_at(g, 0, &b).unwrap();
    }
    s.create(pg, b"new", 0o600, &c).unwrap();
    per("changes_since, 52 inodes changed", 1000, |_| {
        assert_eq!(s.changes_since(&fs).len(), 52);
    });
    let (mut out, mut n) = (vec![], Count(0));
    s.encode_pages(Some(&fs), &mut out, &mut n);
    println!("| encode_pages delta | {} bytes, {} pages |", out.len(), n.0);
    per("encode_pages delta", 1000, |_| {
        let mut o = vec![];
        s.encode_pages(Some(&fs), &mut o, &mut Count(0));
        bb(o);
    });
    let mut names: Vec<Vec<u8>> = vec![];
    fn paths(fs: &Fs, d: Ino, at: &[u8], out: &mut Vec<Vec<u8>>) {
        for e in fs.readdir(d, 0).unwrap().skip(2) {
            let p = [at, b"/", e.name].concat();
            if e.kind == Kind::Dir {
                paths(fs, e.ino, &p, out)
            } else {
                out.push(p)
            }
        }
    }
    paths(&fs, ROOT, b"", &mut names);
    names.sort_by_key(|n| n.iter().map(|b| *b as u64).sum::<u64>() * 7919 % 10007);
    per("resolve + stat, every path in random order", names.len(), |i| {
        let _ = bb(fs.resolve(ROOT, &names[i], false, &c).and_then(|i| fs.stat(i).map(|s| s.size)));
    });
    println!("| ({} paths, average length {}) | |", names.len(), names.iter().map(Vec::len).sum::<usize>() / names.len());
}
