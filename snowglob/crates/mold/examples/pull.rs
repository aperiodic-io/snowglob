//! `pull IMAGE [--cache DIR] [--out FILE] [--tree] [--manifest] [--platform OS/ARCH] [--max-bytes N]`
//!
//! `--manifest` prints one tab-separated line per path, for comparison with other unpackers.
//! Credentials come from `REGISTRY_USERNAME` and `REGISTRY_PASSWORD`.
use snowglob_fs::{Fs, Ino, Kind, ROOT};
use snowglob_mold::{pull, Auth, Digest, PullRequest};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

fn main() {
    if let Err(e) = run() {
        eprintln!("pull: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (mut image, mut out, mut tree, mut manifest) = (None, None, false, false);
    let mut req = PullRequest::new("");
    while let Some(a) = args.next() {
        let mut val = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--cache" => req.cache_dir = Some(val()?.into()),
            "--out" => out = Some(val()?),
            "--platform" => req.platform = val()?,
            "--max-bytes" => req.max_bytes = val()?.parse()?,
            "--tree" => tree = true,
            "--manifest" => manifest = true,
            _ if a.starts_with('-') => return Err(format!("unknown option {a}").into()),
            _ => image = Some(a),
        }
    }
    req.image = image.ok_or("usage: pull IMAGE [--cache DIR] [--out FILE] [--tree] [--manifest]")?;
    if let (Ok(username), Ok(password)) = (std::env::var("REGISTRY_USERNAME"), std::env::var("REGISTRY_PASSWORD")) {
        req.auth = Auth::Basic { username, password };
    }
    let shown = AtomicU64::new(0);
    req.progress = Some(Arc::new(move |p| {
        let step = p.downloaded * 10 / p.total.max(1);
        if shown.fetch_max(step, Ordering::Relaxed) < step {
            eprintln!("{} / {} KiB, {} of {} layers", p.downloaded >> 10, p.total >> 10, p.layers_unpacked, p.layers);
        }
    }));
    let start = Instant::now();
    let img = pull(&req)?;
    let took = start.elapsed();
    if tree || manifest {
        walk(&img.fs, ROOT, "", manifest);
    }
    let u = img.fs.usage();
    eprintln!("{} {}", img.reference, img.digest);
    eprintln!(
        "{:.2?}: {} KiB compressed, {} KiB in {} inodes, {} xattrs ignored",
        took,
        img.compressed_bytes >> 10,
        u.bytes >> 10,
        u.inodes,
        img.ignored_xattrs
    );
    eprintln!("{:#?}", img.config);
    if let Some(p) = out {
        let t = Instant::now();
        let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&p)?);
        // SAFETY: the freshly unpacked image has no guest mappings.
        unsafe { snowglob_flake::at_rest(|| img.fs.encode(&mut f)) }?;
        std::io::Write::flush(&mut f)?;
        eprintln!("wrote {p}: {} KiB in {:.2?}", std::fs::metadata(&p)?.len() >> 10, t.elapsed());
    }
    Ok(())
}

fn walk(fs: &Fs, dir: Ino, prefix: &str, full: bool) {
    line(fs, dir, if prefix.is_empty() { "/" } else { prefix }, full);
    let mut list: Vec<_> = fs.readdir(dir, 0).expect("directory").filter(|e| e.name != b"." && e.name != b"..").collect();
    list.sort_by_key(|e| e.name);
    for e in list {
        let path = format!("{prefix}/{}", e.name.escape_ascii());
        if e.kind == Kind::Dir {
            walk(fs, e.ino, &path, full);
        } else {
            line(fs, e.ino, &path, full);
        }
    }
}

fn line(fs: &Fs, ino: Ino, path: &str, full: bool) {
    let st = fs.stat(ino).expect("live inode");
    let link = fs.readlink(ino).map(|l| l.escape_ascii().to_string()).unwrap_or_default();
    if !full {
        println!("{:06o} {}:{} {:>10} {path}{}{link}", st.st_mode(), st.uid, st.gid, st.size, if link.is_empty() { "" } else { " -> " });
        return;
    }
    let hash = if st.kind == Kind::File {
        let mut v = vec![0u8; st.size as usize];
        let mut at = 0;
        while at < v.len() {
            match fs.read_at(ino, at as u64, &mut v[at..]) {
                Err(_) | Ok(0) => break,
                Ok(n) => at += n,
            }
        }
        Digest::of(&v).hex
    } else {
        link
    };
    let (size, nlink) = if st.kind == Kind::Dir { (0, 0) } else { (st.size, st.nlink) };
    println!("{path}\t{:06o}\t{}\t{}\t{size}\t{nlink}\t{}\t{}\t{hash}", st.st_mode(), st.uid, st.gid, st.mtime, st.rdev);
}
