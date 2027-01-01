//! Differential test: random operations on an `Fs` and on a real tmpfs directory of the host must
//! give the same results, errnos and trees. Needs root (chroot, setuid) and /dev/shm; skipped
//! otherwise. `SNOWGLOB_FS_STEPS` sets the number of operations per seed, `SNOWGLOB_FS_SEED` the first seed.
#[path = "../../not_run.rs"]
mod not_run;
use not_run::not_run;
use snowglob_fs::*;
use std::collections::{BTreeMap, HashMap};
use std::ffi::CString;

fn rest<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: this model filesystem has no guest mappings.
    unsafe { snowglob_flake::at_rest(f) }
}

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.n(v.len() as u64) as usize]
    }
}

fn c(p: &[u8]) -> CString {
    CString::new(p).unwrap()
}
fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap()
}
fn ret(r: libc::c_long) -> Result<i64, i32> {
    if r < 0 {
        Err(errno())
    } else {
        Ok(r)
    }
}
/// Run a host operation under other credentials. Raw syscalls, so only this thread changes.
fn as_cred<T>(cred: &Cred, f: impl FnOnce() -> T) -> T {
    unsafe {
        let g = &cred.groups;
        assert_eq!(libc::syscall(libc::SYS_setgroups, g.len(), g.as_ptr()), 0);
        assert_eq!(libc::syscall(libc::SYS_setresgid, -1, cred.gid, -1), 0);
        assert_eq!(libc::syscall(libc::SYS_setresuid, -1, cred.uid, -1), 0);
        let r = f();
        assert_eq!(libc::syscall(libc::SYS_setresuid, -1, 0, -1), 0);
        assert_eq!(libc::syscall(libc::SYS_setresgid, -1, 0, -1), 0);
        r
    }
}

type Tree = BTreeMap<Vec<u8>, String>;
#[allow(clippy::too_many_arguments)]
fn describe(mode: u32, nlink: u64, uid: u32, gid: u32, first: &[u8], size: u64, pages: u64, data: &[u8]) -> String {
    let data: Vec<u8> = data.chunks(97).map(|c| c.iter().fold(7u8, |a, b| a.wrapping_mul(31).wrapping_add(*b))).collect();
    format!("{mode:o} n{nlink} {uid}:{gid} s{size} p{pages} ={} {data:?}", String::from_utf8_lossy(first))
}
fn host_tree(dir: &[u8], seen: &mut HashMap<u64, Vec<u8>>, out: &mut Tree) {
    let p = std::str::from_utf8(dir).unwrap();
    let mut names: Vec<Vec<u8>> = std::fs::read_dir(p).unwrap().map(|e| e.unwrap().file_name().into_encoded_bytes()).collect();
    names.sort();
    for n in names {
        let path = [dir, &n, b""].concat();
        let mut s: libc::stat = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::lstat(c(&path).as_ptr(), &mut s) }, 0);
        let first = seen.entry(s.st_ino).or_insert(path.clone()).clone();
        let sp = std::str::from_utf8(&path).unwrap();
        let (mut size, mut pages, mut data) = (0, 0, vec![]);
        match s.st_mode & libc::S_IFMT {
            libc::S_IFREG => (size, pages, data) = (s.st_size as u64, s.st_blocks as u64 / 8, std::fs::read(sp).unwrap()),
            libc::S_IFLNK => data = std::fs::read_link(sp).unwrap().into_os_string().into_encoded_bytes(),
            _ => {}
        }
        out.insert(path.clone(), describe(s.st_mode, s.st_nlink as u64, s.st_uid, s.st_gid, &first, size, pages, &data));
        if s.st_mode & libc::S_IFMT == libc::S_IFDIR {
            host_tree(&[&path[..], b"/"].concat(), seen, out);
        }
    }
}
fn read_all(fs: &Fs, ino: Ino) -> Vec<u8> {
    let mut b = vec![0; fs.stat(ino).unwrap().size as usize];
    assert_eq!(fs.read_at(ino, 0, &mut b), Ok(b.len()));
    b
}
fn fs_tree(fs: &Fs, dir: Ino, at: &[u8], seen: &mut HashMap<u64, Vec<u8>>, out: &mut Tree) {
    let mut es: Vec<DirEntry> = fs.readdir(dir, 0).unwrap().skip(2).collect();
    es.sort_by_key(|e| e.name);
    for e in es {
        let path = [at, e.name].concat();
        let s = fs.stat(e.ino).unwrap();
        assert_eq!(e.kind, s.kind);
        let first = seen.entry(e.ino).or_insert(path.clone()).clone();
        let (mut size, mut pages, mut data) = (0, 0, vec![]);
        match e.kind {
            Kind::File => (size, pages, data) = (s.size, s.pages, read_all(fs, e.ino)),
            Kind::Symlink => data = fs.readlink(e.ino).unwrap().to_vec(),
            _ => {}
        }
        out.insert(path.clone(), describe(s.st_mode(), s.nlink as u64, s.uid, s.gid, &first, size, pages, &data));
        if e.kind == Kind::Dir {
            assert_eq!(fs.path_of(e.ino).unwrap(), path);
            fs_tree(fs, e.ino, &[&path[..], b"/"].concat(), seen, out);
        }
    }
}

fn tree(fs: &Fs) -> Tree {
    let mut t = Tree::new();
    fs_tree(fs, ROOT, b"/", &mut HashMap::new(), &mut t);
    t
}

fn path(r: &mut Rng) -> Vec<u8> {
    let mut p = Vec::new();
    if r.n(3) == 0 {
        p.extend(b"/");
    }
    for i in 0..*r.pick(&[1, 1, 2, 2, 2, 3, 4]) {
        if i > 0 {
            p.extend(*r.pick(&[&b"/"[..], b"/", b"/", b"//"]));
        }
        p.extend(match r.n(60) {
            0 => b"..".to_vec(),
            1 => b".".to_vec(),
            2 => vec![b'n'; 255],
            3 => vec![b'n'; 256],
            _ => vec![*r.pick(b"abcde")],
        });
    }
    if r.n(12) == 0 {
        p.extend(b"/");
    }
    if r.n(200) == 0 {
        p = b"/".to_vec();
    }
    p
}

/// What a kernel's `open` does on top of the `Fs` API.
fn open(fs: &mut Fs, cwd: Ino, p: &[u8], flags: i32, mode: u32, cred: &Cred) -> Result<Ino, Errno> {
    let (ino, new) = if flags & libc::O_CREAT == 0 {
        (fs.resolve(cwd, p, true, cred)?, false)
    } else if flags & libc::O_EXCL != 0 {
        let (d, n) = fs.resolve_parent(cwd, p, cred)?;
        (fs.create(d, &n, mode, cred)?, true)
    } else {
        let t = fs.resolve_create(cwd, p, cred)?;
        match t.ino {
            Some(i) if fs.stat(i)?.kind == Kind::Dir => return Err(Errno::EISDIR),
            Some(i) => {
                // Linux may_create_in_sticky(), with fs.protected_{fifos,regular} = 0.
                let (s, d) = (fs.stat(i)?, fs.stat(t.dir)?);
                if !matches!(s.kind, Kind::File | Kind::Fifo) && d.mode & 0o1002 == 0o1002 && s.uid != d.uid && s.uid != cred.uid {
                    return Err(Errno::EACCES);
                }
                (i, false)
            }
            None => (fs.create(t.dir, &t.name, mode, cred)?, true),
        }
    };
    let write = flags & 3 == libc::O_RDWR;
    if !new {
        if write && fs.stat(ino)?.kind == Kind::Dir {
            return Err(Errno::EISDIR);
        }
        fs.access(ino, if write { R_OK | W_OK } else { R_OK }, cred)?;
    }
    if fs.stat(ino)?.kind == Kind::Sock {
        return Err(Errno::ENXIO);
    }
    if flags & libc::O_TRUNC != 0 && !new && fs.stat(ino)?.kind == Kind::File {
        fs.drop_suid(ino, cred);
        fs.truncate(ino, 0)?;
    }
    fs.incref(ino);
    Ok(ino)
}

fn run(seed: u64, steps: u64, sticky_policy: bool, links_open: bool) {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let creds = [Cred::root(), Cred::root(), Cred::root(), Cred::root(), Cred::new(1000, 1000, &[]), Cred::new(1001, 1001, &[1000])];
    let mut fs = Fs::new();
    // SAFETY: plain libc call that fills in all of it; the names end with a zero. We are in a chroot without /proc.
    let release = unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        assert_eq!(libc::uname(&mut u), 0);
        std::ffi::CStr::from_ptr(u.release.as_ptr()).to_str().unwrap().to_owned()
    };
    let newer = release.split('.').next().unwrap().parse::<u32>().unwrap() > 6;
    let mut cwd = ROOT;
    // (host fd, inode, writable)
    let mut open_files: Vec<(i32, Ino, bool)> = Vec::new();
    let mut log: Vec<String> = Vec::new();
    let mut stats: BTreeMap<(&str, i32), u32> = BTreeMap::new();
    let mut snaps: Vec<(Fs, Tree)> = Vec::new();
    for step in 0..steps {
        let cred = r.pick(&creds).clone();
        let (p, q) = (path(&mut r), path(&mut r));
        let (cp, cq) = (c(&p), c(&q));
        let mode = *r.pick(&[0o777u32, 0o777, 0o777, 0o755, 0o700, 0o1777, 0o2777, 0o2775, 0o6755, 0o640, 0]);
        let mode = if sticky_policy { mode & !0o1000 } else { mode };
        let show = |b: &[u8]| String::from_utf8_lossy(b).replace(&"n".repeat(255), "<n255>");
        let what;
        let (op, host, mine): (&str, Result<i64, i32>, Result<i64, Errno>) = match r.n(22) {
            0..=2 => {
                what = format!("mkdir {} {mode:o}", show(&p));
                (
                    "mkdir",
                    as_cred(&cred, || ret(unsafe { libc::mkdir(cp.as_ptr(), mode) } as _)),
                    fs.resolve_parent(cwd, &p, &cred).and_then(|(d, n)| fs.mkdir(d, &n, mode, &cred)).map(|_| 0),
                )
            }
            3..=6 => {
                let fl = *r.pick(&[libc::O_CREAT, libc::O_CREAT, libc::O_CREAT | libc::O_EXCL, 0, libc::O_CREAT | libc::O_TRUNC]);
                let w = r.n(4) > 0;
                let fl = fl | if w || fl != 0 { libc::O_RDWR } else { libc::O_RDONLY };
                what = format!("open {} {fl:o} {mode:o}", show(&p));
                let h = as_cred(&cred, || ret(unsafe { libc::open(cp.as_ptr(), fl | libc::O_NONBLOCK, mode) } as _));
                let m = open(&mut fs, cwd, &p, fl, mode, &cred);
                if let (Ok(h), Ok(m)) = (h, m) {
                    if fs.stat(m).unwrap().kind == Kind::File {
                        open_files.push((h as i32, m, fl & 3 == libc::O_RDWR));
                    } else {
                        unsafe { libc::close(h as i32) };
                        fs.decref(m);
                    }
                }
                ("open", h.map(|_| 0), m.map(|_| 0))
            }
            7 => {
                what = format!("rmdir {}", show(&p));
                (
                    "rmdir",
                    as_cred(&cred, || ret(unsafe { libc::rmdir(cp.as_ptr()) } as _)),
                    fs.resolve_parent(cwd, &p, &cred).and_then(|(d, n)| fs.rmdir(d, &n, &cred)).map(|_| 0),
                )
            }
            8 => {
                what = format!("unlink {}", show(&p));
                (
                    "unlink",
                    as_cred(&cred, || ret(unsafe { libc::unlink(cp.as_ptr()) } as _)),
                    fs.resolve_parent(cwd, &p, &cred).and_then(|(d, n)| fs.unlink(d, &n, &cred)).map(|_| 0),
                )
            }
            9 => {
                what = format!("symlink {} -> {}", show(&q), show(&p));
                (
                    "symlink",
                    as_cred(&cred, || ret(unsafe { libc::symlink(cp.as_ptr(), cq.as_ptr()) } as _)),
                    fs.resolve_parent(cwd, &q, &cred).and_then(|(d, n)| fs.symlink(d, &n, &p, &cred)).map(|_| 0),
                )
            }
            10 => {
                let cred = if links_open { Cred::root() } else { cred.clone() };
                what = format!("link {} {}", show(&p), show(&q));
                (
                    "link",
                    as_cred(&cred, || ret(unsafe { libc::link(cp.as_ptr(), cq.as_ptr()) } as _)),
                    fs.resolve(cwd, &p, false, &cred).and_then(|i| {
                        let (d, n) = fs.resolve_parent(cwd, &q, &cred)?;
                        fs.link(i, d, &n, &cred).map(|_| 0)
                    }),
                )
            }
            11..=13 => {
                let fl = *r.pick(&[0u32, 0, 0, 1, 2, 2, 3]);
                what = format!("rename {} {} {fl}", show(&p), show(&q));
                (
                    "rename",
                    as_cred(&cred, || {
                        ret(unsafe { libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, cp.as_ptr(), libc::AT_FDCWD, cq.as_ptr(), fl) })
                    }),
                    (|| {
                        if fl == 3 {
                            return Err(Errno::EINVAL);
                        }
                        let (od, on) = fs.resolve_parent(cwd, &p, &cred)?;
                        let (nd, nn) = fs.resolve_parent(cwd, &q, &cred)?;
                        fs.rename(od, &on, nd, &nn, fl, &cred).map(|_| 0)
                    })(),
                )
            }
            14 => {
                what = format!("chmod {} {mode:o}", show(&p));
                (
                    "chmod",
                    as_cred(&cred, || ret(unsafe { libc::chmod(cp.as_ptr(), mode) } as _)),
                    fs.resolve(cwd, &p, true, &cred).and_then(|i| fs.chmod(i, mode, &cred)).map(|_| 0),
                )
            }
            15 => {
                let ids = [None, Some(0), Some(1000), Some(1001)];
                let (u, g, follow) = (*r.pick(&ids), *r.pick(&ids), r.n(2) == 0);
                what = format!("chown {} {u:?} {g:?} {follow}", show(&p));
                let fl = if follow { 0 } else { libc::AT_SYMLINK_NOFOLLOW };
                (
                    "chown",
                    as_cred(&cred, || {
                        ret(unsafe { libc::fchownat(libc::AT_FDCWD, cp.as_ptr(), u.unwrap_or(!0), g.unwrap_or(!0), fl) } as _)
                    }),
                    fs.resolve(cwd, &p, follow, &cred).and_then(|i| fs.chown(i, u, g, &cred)).map(|_| 0),
                )
            }
            16 => {
                let size = r.n(30_000);
                what = format!("truncate {} {size}", show(&p));
                (
                    "truncate",
                    as_cred(&cred, || ret(unsafe { libc::truncate(cp.as_ptr(), size as i64) } as _)),
                    (|| {
                        let i = fs.resolve(cwd, &p, true, &cred)?;
                        match fs.stat(i)?.kind {
                            Kind::Dir => return Err(Errno::EISDIR),
                            Kind::File => {}
                            _ => return Err(Errno::EINVAL),
                        }
                        fs.access(i, W_OK, &cred)?;
                        fs.drop_suid(i, &cred);
                        fs.truncate(i, size).map(|_| 0)
                    })(),
                )
            }
            17 => {
                what = format!("chdir {}", show(&p));
                let h = as_cred(&cred, || ret(unsafe { libc::chdir(cp.as_ptr()) } as _));
                let m = fs.resolve(cwd, &p, true, &cred).and_then(|i| {
                    if fs.stat(i)?.kind != Kind::Dir {
                        return Err(Errno::ENOTDIR);
                    }
                    fs.access(i, X_OK, &cred)?;
                    fs.incref(i);
                    fs.decref(cwd);
                    cwd = i;
                    Ok(0)
                });
                ("chdir", h, m)
            }
            18 => {
                what = format!("readlink {}", show(&p));
                let mut b = [0u8; 4096];
                let h = as_cred(&cred, || ret(unsafe { libc::readlink(cp.as_ptr(), b.as_mut_ptr().cast(), 4096) } as _));
                let m = fs.resolve(cwd, &p, false, &cred).and_then(|i| fs.readlink(i).map(|t| t.to_vec()));
                if let (Ok(n), Ok(t)) = (h, &m) {
                    assert_eq!(&b[..n as usize], &t[..]);
                }
                ("readlink", h, m.map(|t| t.len() as i64))
            }
            19 => {
                let (k, sk) = *r.pick(&[
                    (Kind::Fifo, libc::S_IFIFO),
                    (Kind::Char, libc::S_IFCHR),
                    (Kind::File, libc::S_IFREG),
                    (Kind::Sock, libc::S_IFSOCK),
                ]);
                what = format!("mknod {} {k:?} {mode:o}", show(&p));
                (
                    "mknod",
                    as_cred(&cred, || ret(unsafe { libc::mknod(cp.as_ptr(), sk | mode, libc::makedev(1, 3)) } as _)),
                    fs.resolve_parent(cwd, &p, &cred).and_then(|(d, n)| fs.mknod(d, &n, k, mode, 0x103, &cred)).map(|_| 0),
                )
            }
            20 => {
                let (a, b) = (r.n(3), r.n(3));
                what = format!("utimens {} {a} {b}", show(&p));
                let ts = |k: u64| libc::timespec { tv_sec: 5, tv_nsec: [libc::UTIME_OMIT, libc::UTIME_NOW, 7][k as usize] };
                let st = |k: u64| [SetTime::Omit, SetTime::Now, SetTime::At(5_000_000_007)][k as usize];
                let t = [ts(a), ts(b)];
                // With both omitted Linux returns early, before looking at the path.
                let m = if a + b == 0 {
                    Ok(0)
                } else {
                    fs.resolve(cwd, &p, true, &cred).and_then(|i| fs.utimens(i, st(a), st(b), &cred)).map(|_| 0)
                };
                ("utimens", as_cred(&cred, || ret(unsafe { libc::utimensat(libc::AT_FDCWD, cp.as_ptr(), t.as_ptr(), 0) } as _)), m)
            }
            _ if open_files.is_empty() => continue,
            _ => {
                let k = r.n(open_files.len() as u64) as usize;
                let (fd, ino, w) = open_files[k];
                let off = r.n(40_000);
                match r.n(6) {
                    _ if !w => {
                        what = "close".to_string();
                        unsafe { libc::close(fd) };
                        fs.decref(ino);
                        open_files.swap_remove(k);
                        ("close", Ok(0), Ok(0))
                    }
                    0..=2 => {
                        let len = *r.pick(&[0usize, 1, 100, 4096, 8192, 10_000]);
                        let off = if r.n(3) == 0 { off & !4095 } else { off };
                        let d = vec![step as u8 | 1; len];
                        what = format!("pwrite ino {ino} {off}+{len}");
                        let h = as_cred(&cred, || ret(unsafe { libc::pwrite(fd, d.as_ptr().cast(), len, off as i64) } as _));
                        if len > 0 {
                            fs.drop_suid(ino, &cred);
                        }
                        ("pwrite", h, fs.write_at(ino, off, &d).map(|n| n as i64))
                    }
                    3 => {
                        let mut b = vec![9u8; r.n(20_000) as usize];
                        let mut b2 = b.clone();
                        what = format!("pread ino {ino} {off}+{}", b.len());
                        let h = ret(unsafe { libc::pread(fd, b.as_mut_ptr().cast(), b.len(), off as i64) } as _);
                        let m = fs.read_at(ino, off, &mut b2).unwrap();
                        assert_eq!(b, b2);
                        ("pread", h, Ok(m as i64))
                    }
                    4 => {
                        let len = 1 + r.n(20_000);
                        what = format!("punch ino {ino} {off}+{len}");
                        let h = ret(unsafe {
                            libc::fallocate(fd, libc::FALLOC_FL_PUNCH_HOLE | libc::FALLOC_FL_KEEP_SIZE, off as i64, len as i64)
                        } as _);
                        ("punch", h, fs.punch_hole(ino, off, len).map(|_| 0))
                    }
                    _ => {
                        what = format!("ftruncate ino {ino} {off}");
                        let h = as_cred(&cred, || ret(unsafe { libc::ftruncate(fd, off as i64) } as _));
                        fs.drop_suid(ino, &cred);
                        ("ftruncate", h, fs.truncate(ino, off).map(|_| 0))
                    }
                }
            }
        };
        log.push(format!("{step} uid{} {what} = {mine:?}", cred.uid));
        let tail = || log[log.len().saturating_sub(12)..].join("\n");
        // A rename with several mistakes at once: kernels after 6 look for them in another order. We name the one that 6.18 names, and there
        // it is compared. That it fails is compared everywhere.
        let other_order = newer && op == "rename" && host.is_err() && mine.is_err();
        let host = if other_order { mine.map_err(|e| e.0) } else { host };
        assert_eq!(host, mine.map_err(|e| e.0), "seed {seed}\n{}", tail());
        *stats.entry((op, host.err().unwrap_or(0))).or_default() += 1;
        while open_files.len() > 20 {
            let (fd, ino, _) = open_files.remove(0);
            unsafe { libc::close(fd) };
            fs.decref(ino);
        }
        if step % 50 == 0 || step + 1 == steps {
            let (mut a, mut b) = (Tree::new(), Tree::new());
            host_tree(b"/", &mut HashMap::new(), &mut a);
            fs_tree(&fs, ROOT, b"/", &mut HashMap::new(), &mut b);
            if seed % 2 == 1 {
                for v in a.values_mut().chain(b.values_mut()) {
                    let (x, y) = v.split_once(" p").unwrap();
                    *v = format!("{x}{}", y.split_once(' ').unwrap().1);
                }
            }
            if a != b {
                for k in a.keys().chain(b.keys()) {
                    assert_eq!(a.get(k), b.get(k), "seed {seed} at {}\n{}", String::from_utf8_lossy(k), tail());
                }
            }
            // An image of the live state round-trips, references included, and old snapshots hold.
            if step % 500 == 0 {
                let mut img = Vec::new();
                rest(|| fs.encode(&mut img)).unwrap();
                let back = Fs::decode(&mut &img[..]).unwrap();
                assert_eq!(back.usage(), fs.usage());
                assert!(
                    fs.changes_since(&back).is_empty() || fs.changes_since(&back).iter().all(|c| matches!(c.1, Change::Modified { .. }))
                );
                let t = tree(&back);
                assert_eq!(t, tree(&fs));
                match r.n(3) {
                    0 => fs = back,
                    // Freezing turns zero pages into holes, so page counts are compared in even seeds only.
                    1 if seed % 2 == 1 => {
                        rest(|| fs.freeze());
                    }
                    _ => {}
                }
                snaps.push((unsafe { snowglob_flake::at_rest(|| fs.clone()) }, tree(&fs)));
            }
        }
    }
    for (f, t) in snaps {
        assert_eq!(tree(&f), t);
    }
    if std::env::var_os("SNOWGLOB_FS_STATS").is_some() {
        println!("{stats:?}");
    }
    for (fd, _, _) in open_files {
        unsafe { libc::close(fd) };
    }
}

#[test]
fn matches_host_tmpfs() {
    let shm = std::path::Path::new("/dev/shm");
    if unsafe { libc::geteuid() } != 0 || !shm.is_dir() {
        not_run("needs root and /dev/shm");
        return;
    }
    let get = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (steps, first) = (get("SNOWGLOB_FS_STEPS", 5_000), get("SNOWGLOB_FS_SEED", 1));
    // The host's policy may differ from ours, which is protected_hardlinks=1 and the others 0. systemd
    // sets them all, and some kernels none. Leave out what the two would then disagree about: sticky
    // directories, and links by others than root.
    let policy = |k: &str| std::fs::read_to_string(format!("/proc/sys/fs/protected_{k}")).is_ok_and(|v| v.trim() != "0");
    let (sticky_policy, links_open) = (["symlinks", "fifos", "regular"].iter().any(|k| policy(k)), !policy("hardlinks"));
    // Ours is a tmpfs on which devices open. A /dev/shm mounted nodev, as on GitHub's ubuntu-latest, refuses that with EACCES:
    // then a tmpfs of its own, unmounted when the test ends however it ends.
    struct Own(std::path::PathBuf);
    impl Drop for Own {
        fn drop(&mut self) {
            let p = c(self.0.as_os_str().as_encoded_bytes());
            // SAFETY: plain libc call; the path ends with a zero.
            unsafe { libc::umount2(p.as_ptr(), libc::MNT_DETACH) };
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    // SAFETY: plain libc call that fills in all of it; the path ends with a zero.
    let nodev = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        libc::statvfs(c"/dev/shm".as_ptr(), &mut s) == 0 && s.f_flag & libc::ST_NODEV != 0
    };
    let own = nodev.then(|| {
        let at = std::env::temp_dir().join(format!("snowglob-fs-tmpfs-{}", std::process::id()));
        std::fs::create_dir(&at).unwrap();
        let p = c(at.as_os_str().as_encoded_bytes());
        // SAFETY: plain libc call; the strings end with a zero.
        let r = unsafe { libc::mount(c"none".as_ptr(), p.as_ptr(), c"tmpfs".as_ptr(), 0, c"mode=755".as_ptr().cast()) };
        assert_eq!(r, 0, "a tmpfs of its own at {at:?}: {}", std::io::Error::last_os_error());
        Own(at)
    });
    let shm = own.as_ref().map_or(shm, |o| o.0.as_path());
    for seed in first..first + get("SNOWGLOB_FS_SEEDS", 8) {
        let dir = shm.join(format!("snowglob-fs-{}-{seed}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let d = c(dir.as_os_str().as_encoded_bytes());
        // Its own thread, because cwd, root, umask and credentials are changed for it alone.
        let r = std::thread::spawn(move || {
            unsafe {
                assert_eq!(libc::unshare(libc::CLONE_FS), 0);
                libc::umask(0);
                assert_eq!(libc::chmod(d.as_ptr(), 0o755), 0);
                assert_eq!(libc::chroot(d.as_ptr()), 0);
                assert_eq!(libc::chdir(c"/".as_ptr()), 0);
            }
            run(seed, steps, sticky_policy, links_open)
        })
        .join();
        std::fs::remove_dir_all(&dir).unwrap();
        if let Err(e) = r {
            std::panic::resume_unwind(e);
        }
    }
}
