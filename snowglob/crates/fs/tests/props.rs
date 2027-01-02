use snowglob_flake::Frame;
use snowglob_fs::*;
use std::collections::BTreeMap;

fn rng(mut s: u64) -> impl FnMut(u64) -> u64 {
    move |n| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    }
}
fn root() -> Cred {
    Cred::root()
}
fn rest<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: these model filesystems have no guest mappings.
    unsafe { snowglob_flake::at_rest(f) }
}

/// Everything observable about a filesystem, by inode.
fn dump(fs: &Fs) -> Vec<String> {
    let mut out = vec![format!("{:?} {:?}", fs.usage(), fs.limits())];
    let (mut todo, mut seen) = (vec![ROOT], std::collections::BTreeSet::new());
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        let s = *fs.stat(i).unwrap();
        let mut line = format!("{s:?}");
        match s.kind {
            Kind::Dir => {
                for e in fs.readdir(i, 0).unwrap() {
                    line += &format!(" {:?}", (e.cookie, e.name, e.ino, e.kind));
                    todo.push(e.ino);
                }
            }
            Kind::File => {
                fs.pages(i).unwrap().for_each(0..snowglob_flake::MAX_PAGES, |k, f| {
                    line += &format!(" {k}:{:?}", unsafe { f.bytes() }.iter().fold(0u64, |a, b| a.wrapping_mul(31).wrapping_add(*b as u64)))
                });
            }
            Kind::Symlink => line += &format!("{:?}", fs.readlink(i).unwrap()),
            _ => {}
        }
        out.push(line);
    }
    out
}

/// A random but always valid-ish operation, on ids rather than paths.
fn mutate(fs: &mut Fs, r: &mut impl FnMut(u64) -> u64) {
    let c = root();
    let mut dirs = vec![ROOT];
    let mut files = vec![];
    for i in 1..small(800, 100) as u64 {
        match fs.stat(i).map(|s| (s.kind, s.nlink)) {
            Ok((Kind::Dir, n)) if n > 0 => dirs.push(i),
            Ok((Kind::File, _)) => files.push(i),
            _ => {}
        }
    }
    let d = dirs[r(dirs.len() as u64) as usize];
    let d2 = dirs[r(dirs.len() as u64) as usize];
    let f = if files.is_empty() { ROOT } else { files[r(files.len() as u64) as usize] };
    let n = |k: u64| format!("file{k}").into_bytes();
    let (a, b) = (n(r(30)), n(r(30)));
    let t = fs.stat(ROOT).unwrap().ctime + 1;
    fs.set_time(t);
    let _ = match r(15) {
        0..=2 => fs.create(d, &a, 0o644, &c).map(|_| ()),
        3 => fs.mkdir(d, &a, 0o755, &c).map(|_| ()),
        4 => fs.symlink(d, &a, &vec![b'x'; 1 + r(300) as usize], &c).map(|_| ()),
        5 => fs.link(f, d, &a, &c),
        6 => fs.unlink(d, &a, &c),
        7 => fs.rmdir(d, &a, &c),
        8 => fs.rename(d, &a, d2, &b, r(3) as u32, &c),
        9..=10 => fs.write_at(f, r(60_000), &vec![r(3) as u8; r(9000) as usize]).map(|_| ()),
        11 => fs.truncate(f, r(60_000)),
        // SAFETY: a byte of a page of this file system alone, which nobody else reads or writes meanwhile.
        12 => fs.page_ptr(f, r(16)).map(|p| unsafe { *p.add(r(4096) as usize) = 5 }),
        13 => fs.anon_inode(r(2) == 0).map(|i| fs.incref(i)),
        _ => fs.mount_tmpfs(d, &a, 0o1777).map(|_| ()),
    };
}

struct Store(Vec<Frame>);
impl PageSink for Store {
    fn page(&mut self, f: &Frame) -> u64 {
        self.0.push(f.clone());
        self.0.len() as u64 - 1
    }
}
impl PageSource for Store {
    fn page(&mut self, id: u64) -> Option<Frame> {
        self.0.get(id as usize).cloned()
    }
}

/// `n`, or `miri` under Miri (scripts/miri.sh), which is about a hundred times slower.
fn small(n: usize, miri: usize) -> usize {
    if cfg!(miri) {
        miri
    } else {
        n
    }
}

#[test]
fn snapshots_deltas_and_images() {
    for seed in 1..small(12, 3) as u64 {
        let mut r = rng(seed * 7919);
        let mut template = Fs::new();
        (0..small(400, 15)).for_each(|_| mutate(&mut template, &mut r));
        rest(|| template.freeze());
        let frozen = dump(&template);
        let mut img = vec![];
        rest(|| template.encode(&mut img)).unwrap();
        let reloaded = Fs::decode(&mut &img[..]).unwrap();
        assert_eq!(dump(&reloaded), frozen);
        let mut live = vec![(unsafe { snowglob_flake::at_rest(|| template.clone()) }, frozen.clone())];
        for step in 0..small(1500, 5) {
            let i = r(live.len() as u64) as usize;
            mutate(&mut live[i].0, &mut r);
            if r(20) == 0 {
                let d = dump(&live[i].0);
                live[i].1 = d.clone();
                let c = (unsafe { snowglob_flake::at_rest(|| live[i].0.clone()) }, d);
                if live.len() < 6 {
                    live.push(c)
                } else {
                    live[(i + 1) % 6] = c
                }
            }
            if step % 50 == 0 {
                let (a, b) = (&live[i].0, &live[(i + 1) % live.len()].0);
                // changes_since is complete and has no false creations or removals.
                let ch: BTreeMap<_, _> = a.changes_since(b).into_iter().collect();
                for ino in 1..small(500, 100) as u64 {
                    match (a.stat(ino), b.stat(ino)) {
                        (Ok(_), Err(_)) => assert_eq!(ch[&ino], Change::Created),
                        (Err(_), Ok(_)) => assert_eq!(ch[&ino], Change::Removed),
                        (Ok(x), Ok(y)) => {
                            let mut pages = vec![];
                            if let (Some(p), Some(q)) = (a.pages(ino), b.pages(ino)) {
                                pages = (0..32)
                                    .filter(|&k| p.get(k).map(|f| unsafe { f.bytes() }) != q.get(k).map(|f| unsafe { f.bytes() }))
                                    .collect();
                            }
                            match ch.get(&ino) {
                                Some(Change::Modified { pages: got }) => assert!(pages.iter().all(|p| got.contains(p))),
                                None => assert!(pages.is_empty() && x == y),
                                x => panic!("{x:?}"),
                            }
                        }
                        _ => assert!(!ch.contains_key(&ino)),
                    }
                }
                // The template, the template after a restart, any other snapshot, or nothing.
                for (base, dbase) in
                    [(Some(&template), Some(&template)), (Some(&template), Some(&reloaded)), (Some(b), Some(b)), (None, None)]
                {
                    let (mut out, mut store) = (Vec::new(), Store(vec![]));
                    rest(|| a.encode_pages(base, &mut out, &mut store));
                    let back =
                        unsafe { snowglob_flake::at_rest(|| Fs::decode_pages(dbase, &out, &mut store)) }.expect("own output decodes");
                    assert_eq!(dump(&back), dump(a));
                    assert_eq!(back.usage(), a.usage());
                    // And keeps working as a filesystem of its own, with the same inode numbers.
                    let (mut x, mut y, s) = (back, unsafe { snowglob_flake::at_rest(|| a.clone()) }, r(1 << 40) + 1);
                    let (mut r1, mut r2) = (rng(s), rng(s));
                    (0..small(30, 3)).for_each(|_| {
                        mutate(&mut x, &mut r1);
                        mutate(&mut y, &mut r2)
                    });
                    assert_eq!(dump(&x), dump(&y));
                }
                assert!(
                    unsafe {
                        snowglob_flake::at_rest(|| {
                            Fs::decode_pages(
                                Some(&Fs::new()),
                                &{
                                    let mut o = vec![];
                                    rest(|| a.encode_pages(Some(&template), &mut o, &mut Store(vec![])));
                                    o
                                },
                                &mut Store(vec![]),
                            )
                        })
                    }
                    .is_none(),
                    "wrong template"
                );
                let (mut one, mut two) = (vec![], vec![]);
                rest(|| a.encode(&mut one)).unwrap();
                rest(|| Fs::decode(&mut &one[..]).unwrap().encode(&mut two)).unwrap();
                assert_eq!(one, two);
            }
        }
        assert_eq!(dump(&template), frozen);
        // Whoever was not mutated since its last snapshot still matches it; all must be sound.
        for (f, _) in &live {
            let u = f.usage();
            let mut g = unsafe { snowglob_flake::at_rest(|| f.clone()) };
            rest(|| g.freeze());
            assert_eq!(u.inodes, g.usage().inodes);
        }
    }
}

#[test]
fn fs_can_cross_threads() {
    fn check<T: Send + Sync>() {}
    check::<Fs>();
}

#[test]
fn clone_is_a_snapshot() {
    let mut r = rng(99);
    let mut fs = Fs::new();
    let mut snaps = vec![];
    for i in 0..3000 {
        mutate(&mut fs, &mut r);
        if i % 40 == 0 {
            snaps.push((unsafe { snowglob_flake::at_rest(|| fs.clone()) }, dump(&fs)));
        }
        if i == 1500 {
            rest(|| fs.freeze());
        }
    }
    for (f, d) in snaps {
        assert_eq!(dump(&f), d);
    }
}

/// Poke at whatever a corrupt image decoded to: anything but a panic or a hang is fine.
fn exercise(mut fs: Fs, r: &mut impl FnMut(u64) -> u64) {
    let c = root();
    for i in 0..small(60, 20) as u64 {
        let _ = fs.path_of(i);
        let _ = fs.resolve(i, b"../file1/../file2/file3", true, &c);
        if let Ok(d) = fs.readdir(i, 0) {
            let v: Vec<Ino> = d.map(|e| e.ino).collect();
            v.into_iter().for_each(|x| {
                let _ = fs.stat(x);
            });
        }
        fs.decref(i);
    }
    (0..small(100, 5)).for_each(|_| {
        if fs.stat(ROOT).is_ok() {
            mutate(&mut fs, r)
        }
    });
    fs.changes_since(&Fs::new());
    rest(|| fs.freeze());
}

#[test]
fn corrupt_input_is_an_error() {
    let mut r = rng(4242);
    let mut t = Fs::new();
    (0..small(300, 15)).for_each(|_| mutate(&mut t, &mut r));
    rest(|| t.freeze());
    let mut fs = unsafe { snowglob_flake::at_rest(|| t.clone()) };
    (0..small(200, 8)).for_each(|_| mutate(&mut fs, &mut r));
    let mut img = Vec::new();
    rest(|| fs.encode(&mut img)).unwrap();
    // The image is checksummed: any damage at all is noticed.
    for _ in 0..small(3000, 10) {
        let mut b = unsafe { snowglob_flake::at_rest(|| img.clone()) };
        let at = r(b.len() as u64) as usize;
        b[at] ^= 1 << r(8);
        assert!(Fs::decode(&mut &b[..]).is_err(), "flip at {at}");
    }
    for _ in 0..small(300, 20) {
        assert!(Fs::decode(&mut &img[..r(img.len() as u64) as usize]).is_err());
    }
    // The pages form is not, so damage may decode to something else, which must be harmless.
    let (mut full, mut delta, mut s1, mut s2) = (vec![], vec![], Store(vec![]), Store(vec![]));
    rest(|| fs.encode_pages(None, &mut full, &mut s1));
    rest(|| fs.encode_pages(Some(&t), &mut delta, &mut s2));
    let (mut survived, n) = (0, std::env::var("SNOWGLOB_FS_FUZZ").map_or(small(20_000, 20), |v| v.parse().unwrap()));
    for i in 0..n {
        let (src, base, store) = if i % 2 == 0 { (&full, None, &mut s1) } else { (&delta, Some(&t), &mut s2) };
        let mut b = unsafe { snowglob_flake::at_rest(|| src.clone()) };
        for _ in 0..1 + r(3) {
            let at = r(b.len() as u64) as usize;
            match r(6) {
                0 => b[at] = 0xff,
                1 => b[at] = 0,
                2 => b[at] = b[at].wrapping_add(1),
                3 => {
                    b.remove(at);
                }
                4 => {
                    b.insert(at, r(256) as u8);
                }
                _ => b[at] ^= 1 << r(8),
            }
        }
        if let Some(f) = unsafe { snowglob_flake::at_rest(|| Fs::decode_pages(base, &b, store)) } {
            survived += 1;
            exercise(f, &mut r);
        }
    }
    assert!(survived > 0);
    for i in (0..delta.len()).step_by(small(1, delta.len() / 10 + 1)) {
        assert!(unsafe { snowglob_flake::at_rest(|| Fs::decode_pages(Some(&t), &delta[..i], &mut s2)) }.is_none());
    }
    // Garbage from the start.
    for _ in 0..small(5000, 20) {
        let b: Vec<u8> = (0..r(200)).map(|_| r(256) as u8).collect();
        assert!(Fs::decode_pages(None, &b, &mut s1).is_none());
        let _ = decode_page_map(None, &mut &b[..], &mut s1);
        let _ = Fs::decode(&mut &b[..]);
    }
}

#[test]
fn hostile_arguments() {
    let c = root();
    let u = Cred::new(5, 5, &[]);
    let mut fs = Fs::new();
    let f = fs.create(ROOT, b"f", 0o644, &c).unwrap();
    let d = fs.mkdir(ROOT, b"d", 0o755, &c).unwrap();
    let long = vec![b'a'; 100_000];
    let names: Vec<&[u8]> = vec![
        b"",
        b"/",
        b"//",
        b".",
        b"..",
        b"./",
        b"a/b",
        b"\0",
        b"a\0b",
        &long,
        &long[..255],
        &long[..256],
        b"f",
        b"d",
        b"f/",
        b"d/",
        b"\xff\xfe",
    ];
    let inos = [0, ROOT, f, d, 77, u64::MAX, 1 << 63];
    let offs = [0, 1, 4095, 4096, MAX_SIZE - 1, MAX_SIZE, MAX_SIZE + 1, u64::MAX - 1, u64::MAX, 1 << 63];
    for c in [&c, &u] {
        for &i in &inos {
            for &n in &names {
                for j in inos {
                    for m in &names {
                        for fl in [0, 1, 2, 3, u32::MAX] {
                            let _ = unsafe { snowglob_flake::at_rest(|| fs.clone()) }.rename(i, n, j, m, fl, c);
                        }
                    }
                    let _ = unsafe { snowglob_flake::at_rest(|| fs.clone()) }.link(j, i, n, c);
                }
                let mut g = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
                let _ = (g.create(i, n, u32::MAX, c), g.mkdir(i, n, u32::MAX, c), g.symlink(i, n, n, c));
                let _ = (g.unlink(i, n, c), g.rmdir(i, n, c), g.lookup(i, n, c));
                let _ = (g.resolve(i, n, true, c), g.resolve_parent(i, n, c), g.resolve_create(i, n, c));
                for k in [Kind::Fifo, Kind::Char, Kind::Dir, Kind::Symlink, Kind::File] {
                    let _ = g.mknod(i, n, k, u32::MAX, u64::MAX, c);
                }
            }
            for a in offs {
                let mut g = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
                let mut b = [0; 9000];
                g.read_at(i, a, &mut b).unwrap();
                let _ = (g.write_at(i, a, &b), g.truncate(i, a), g.page_ptr(i, a).is_ok(), g.readdir(i, a).map(|d| d.count()));
                g.read_at(i, a, &mut b).unwrap();
                for l in offs {
                    let _ = g.punch_hole(i, a, l);
                }
                let _ = g.write_at(i, 1, &b);
                rest(|| g.freeze());
            }
            let mut g = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
            let _ = (g.chmod(i, u32::MAX, c), g.chown(i, Some(u32::MAX), Some(u32::MAX), c));
            let _ = (g.utimens(i, SetTime::At(i64::MIN), SetTime::At(i64::MAX), c), g.path_of(i), g.readlink(i).is_ok());
            rest(|| g.encode(&mut Vec::new())).unwrap();
            g.decref(i);
            g.decref(i);
            g.incref(i);
        }
    }
    assert_eq!(fs.write_at(f, MAX_SIZE - 2, b"abcd"), Ok(2));
    assert_eq!(fs.write_at(f, MAX_SIZE, b"a"), Err(Errno::EFBIG));
}

#[test]
fn deep_trees_and_symlink_loops() {
    let c = root();
    let mut fs = Fs::new();
    let mut at = ROOT;
    let mut dirs = vec![];
    for _ in 0..200_000 {
        at = fs.mkdir(at, b"d", 0o755, &c).unwrap();
        dirs.push(at);
    }
    assert_eq!(fs.path_of(at), Err(Errno::ENAMETOOLONG));
    assert_eq!(fs.rename(ROOT, b"d", at, b"x", 0, &c), Err(Errno::EINVAL));
    let mut img = vec![];
    rest(|| fs.encode(&mut img)).unwrap();
    assert_eq!(Fs::decode(&mut &img[..]).unwrap().usage(), fs.usage());
    drop(fs);

    let mut fs = Fs::new();
    fs.symlink(ROOT, b"a", b"b", &c).unwrap();
    fs.symlink(ROOT, b"b", b"/a", &c).unwrap();
    assert_eq!(fs.resolve(ROOT, b"a", true, &c), Err(Errno::ELOOP));
    // Expansion doubles the path at every hop but the hop limit keeps it small.
    fs.symlink(ROOT, b"l", &b"l/".repeat(2000), &c).unwrap();
    assert_eq!(fs.resolve(ROOT, b"l", true, &c), Err(Errno::ELOOP));
}

#[test]
fn limits_and_accounting() {
    let c = root();
    let mut fs = Fs::new();
    fs.set_limits(Limits { bytes: 10 * 4096, inodes: 5 });
    let f = fs.create(ROOT, b"f", 0o644, &c).unwrap();
    assert_eq!(fs.write_at(f, 0, &[1; 12 * 4096]), Ok(10 * 4096));
    assert_eq!(fs.write_at(f, 10 * 4096, &[1]), Err(Errno::ENOSPC));
    assert_eq!(fs.write_at(f, 5, &[2]), Ok(1));
    fs.truncate(f, 1 << 30).unwrap();
    assert_eq!(fs.page_ptr(f, 100).err(), Some(Errno::ENOSPC));
    fs.punch_hole(f, 0, 4096).unwrap();
    // SAFETY: a byte of a page of this file system alone, which nobody else reads or writes meanwhile.
    unsafe { *fs.page_ptr(f, 100).unwrap() = 1 };
    assert_eq!(fs.usage().bytes, 10 * 4096);
    fs.link(f, ROOT, b"g", &c).unwrap();
    fs.link(f, ROOT, b"h", &c).unwrap();
    fs.anon_inode(false).unwrap();
    assert_eq!(fs.usage().inodes, 5);
    assert_eq!(fs.mkdir(ROOT, b"d", 0o755, &c), Err(Errno::ENOSPC));
    assert_eq!(fs.link(f, ROOT, b"i", &c), Err(Errno::ENOSPC));
    fs.incref(f);
    for n in [b"f", b"g", b"h"] {
        fs.unlink(ROOT, n, &c).unwrap();
    }
    assert_eq!(fs.usage(), Usage { bytes: 10 * 4096, inodes: 3, memory: 0 });
    assert_eq!(fs.stat(f).unwrap().nlink, 0);
    fs.decref(f);
    assert!(fs.stat(f).is_err());
    assert_eq!(fs.usage(), Usage { bytes: 0, inodes: 2, memory: 0 });
}

#[test]
fn times() {
    let c = root();
    let mut fs = Fs::new();
    fs.set_time(10);
    let d = fs.mkdir(ROOT, b"d", 0o755, &c).unwrap();
    let f = fs.create(d, b"f", 0o644, &c).unwrap();
    let t = |fs: &Fs, i| {
        let s = fs.stat(i).unwrap();
        (s.atime, s.mtime, s.ctime)
    };
    assert_eq!((t(&fs, ROOT), t(&fs, f)), ((0, 10, 10), (10, 10, 10)));
    fs.set_time(20);
    fs.write_at(f, 0, b"x").unwrap();
    assert_eq!((t(&fs, f), t(&fs, d)), ((10, 20, 20), (10, 10, 10)));
    fs.set_time(30);
    fs.chmod(f, 0o600, &c).unwrap();
    assert_eq!(t(&fs, f), (10, 20, 30));
    fs.set_time(40);
    fs.rename(d, b"f", ROOT, b"g", 0, &c).unwrap();
    assert_eq!((t(&fs, f), t(&fs, d), t(&fs, ROOT)), ((10, 20, 40), (10, 40, 40), (0, 40, 40)));
    fs.utimens(f, SetTime::At(-5), SetTime::Now, &c).unwrap();
    assert_eq!(t(&fs, f), (-5, 40, 40));
}

#[test]
fn readdir_is_stable_under_mutation() {
    let c = root();
    let mut r = rng(5);
    let mut fs = Fs::new();
    for i in 0..2000 {
        fs.create(ROOT, format!("keep{i}").as_bytes(), 0o644, &c).unwrap();
    }
    let (mut got, mut cookie, mut k) = (vec![], 0, 0);
    while let Some(e) = fs.readdir(ROOT, cookie).unwrap().next() {
        cookie = e.cookie;
        got.push(e.name.to_vec());
        for _ in 0..3 {
            k += 1;
            let _ = fs.create(ROOT, format!("tmp{}", r(500)).as_bytes(), 0o644, &c);
            let _ = fs.unlink(ROOT, format!("tmp{}", r(500)).as_bytes(), &c);
        }
    }
    assert!(k > 6000);
    let mut keep: Vec<_> = got.iter().filter(|n| n.starts_with(b"keep")).collect();
    keep.sort();
    keep.dedup();
    assert_eq!(keep.len(), 2000);
    assert_eq!(got.iter().filter(|n| n.starts_with(b"keep")).count(), 2000);
    assert_eq!(got.iter().filter(|n| n.starts_with(b".")).count(), 2);
}

#[test]
fn freeze_shares_identical_pages_and_elides_zeroes() {
    let c = root();
    let mut fs = Fs::new();
    let a = fs.create(ROOT, b"a", 0o644, &c).unwrap();
    let b = fs.create(ROOT, b"b", 0o644, &c).unwrap();
    let data = [vec![7u8; 4096], vec![0; 8192], vec![8; 100]].concat();
    fs.write_at(a, 0, &data).unwrap();
    fs.write_at(b, 0, &data).unwrap();
    rest(|| fs.freeze());
    let idx = |i, k| fs.pages(i).unwrap().get(k).map(Frame::index);
    assert_eq!((idx(a, 0), idx(a, 1), idx(a, 3)), (idx(b, 0), None, idx(b, 3)));
    assert_eq!(fs.usage().bytes, 4 * 4096);
    let mut img = vec![];
    rest(|| fs.encode(&mut img)).unwrap();
    assert!(img.len() < 5000);
    let mut back = Fs::decode(&mut &img[..]).unwrap();
    back.write_at(a, 0, b"!").unwrap();
    let mut buf = vec![0; data.len() + 1];
    assert_eq!(back.read_at(b, 0, &mut buf), Ok(data.len()));
    assert_eq!(&buf[..data.len()], &data[..]);
}
/// Mapped pages: `epoch` must move whenever a page that could be mapped is replaced.
#[test]
fn epoch_tracks_moved_pages() {
    let mut r = rng(31337);
    let mut fs = Fs::new();
    let f = fs.create(ROOT, b"f", 0o644, &root()).unwrap();
    let mut snaps = vec![];
    for _ in 0..5000 {
        let size = fs.stat(f).unwrap().size;
        let view = |fs: &Fs| (0..size.div_ceil(4096)).map(|k| fs.pages(f).unwrap().get(k).map(Frame::index)).collect::<Vec<_>>();
        let (e, v) = (fs.epoch(), view(&fs));
        match r(6) {
            0..=1 => drop(fs.write_at(f, r(40_000), &vec![1; r(10_000) as usize]).unwrap()),
            2 => fs.truncate(f, r(50_000)).unwrap(),
            3 => fs.punch_hole(f, r(50_000), r(10_000)).unwrap(),
            // SAFETY: a byte of a page of this file system alone, which nobody else reads or writes meanwhile.
            4 => drop(fs.page_ptr(f, r(12)).map(|p| unsafe { *p.add(1) = 1 })),
            _ => {
                snaps.push(unsafe { snowglob_flake::at_rest(|| fs.clone()) });
                if snaps.len() > 3 {
                    snaps.remove(0);
                }
            }
        }
        if view(&fs) != v {
            assert_ne!(fs.epoch(), e);
        }
    }
}

/// A hole below the end may be mapped, as the page of zeroes. A page that `reserve` puts there is a move that whoever
/// follows the pages has to hear of, or the mapping goes on showing zeroes. Past the end nothing is mapped.
#[test]
fn reserving_a_mapped_hole_is_told() {
    let mut fs = Fs::new();
    let f = fs.create(ROOT, b"f", 0o644, &root()).unwrap();
    fs.truncate(f, 3 * 4096).unwrap();
    let (epoch, at) = (fs.epoch(), fs.moved_len());
    fs.reserve(f, 4096, 4 * 4096).unwrap();
    assert_ne!(fs.epoch(), epoch);
    let moved: Vec<_> = fs.moved_since(at).unwrap().map(|(i, e)| (i, moved_pages(e))).collect();
    let pages: Vec<u64> = moved.into_iter().flat_map(|(i, r)| r.filter(|_| i == f).unwrap()).collect();
    assert_eq!(pages, [1, 2]);
    let (epoch, at) = (fs.epoch(), fs.moved_len());
    fs.reserve(f, 0, 0x1000).unwrap();
    fs.reserve(f, 4096, 4 * 4096).unwrap();
    assert_eq!((fs.epoch(), fs.moved_len()), (epoch + 1, at + 1), "only what was a hole");
}

/// A fork point is sealed whole when many files changed (issue #174): it is stored as what differs from its template, then frozen, and its
/// copies are stored as what differs from it. After a restart the fork point is read back from what was stored and frozen again; the copies
/// must still be read against it, so the second freeze has to give the same filesystem as the first, holes and all. The files the copy did
/// not touch, zero pages of the template included, stay as the template has them; zero pages written since become holes, and a page
/// written twice is kept once.
#[test]
fn a_fork_point_frozen_again_after_a_restart_still_reads_its_copies() {
    let c = root();
    let mut template = Fs::new();
    let mut files = vec![];
    for i in 0..200 {
        let ino = template.create(ROOT, format!("file{i}").as_bytes(), 0o644, &c).unwrap();
        template.write_at(ino, 0, &[vec![i as u8 + 1; 4096], vec![0; 4096], vec![9; 4096]].concat()).unwrap();
        files.push(ino);
    }
    rest(|| template.freeze());
    let mut session = rest(|| template.clone());
    session.write_at(files[0], 4096, b"changed").unwrap();
    let fresh = session.create(ROOT, b"fresh", 0o644, &c).unwrap();
    session.write_at(fresh, 0, &[vec![0; 4096], vec![5; 4096], vec![5; 4096]].concat()).unwrap();
    // Stored before it is sealed, as `Hub::fork_point` does.
    let (mut stored, mut s0) = (vec![], Store(vec![]));
    session.encode_pages(Some(&template), &mut stored, &mut s0);
    let mut fork_point = session;
    rest(|| fork_point.freeze());
    let frame = |fs: &Fs, ino, k| fs.pages(ino).unwrap().get(k).map(Frame::index);
    assert_eq!((frame(&fork_point, fresh, 0), frame(&fork_point, fresh, 1)), (None, frame(&fork_point, fresh, 2)));
    assert_eq!(frame(&fork_point, files[7], 0), frame(&template, files[7], 0), "a file of the template is not touched");
    let mut copy = rest(|| fork_point.clone());
    copy.write_at(files[3], 0, b"the copy's").unwrap();
    let (mut ck, mut s1) = (vec![], Store(vec![]));
    copy.encode_pages(Some(&fork_point), &mut ck, &mut s1);
    // The restart.
    let mut again = rest(|| Fs::decode_pages(Some(&template), &stored, &mut s0)).expect("the fork point decodes");
    rest(|| again.freeze());
    assert_eq!(dump(&again), dump(&fork_point));
    let back = rest(|| Fs::decode_pages(Some(&again), &ck, &mut s1)).expect("the copy decodes against it");
    assert_eq!(dump(&back), dump(&copy));
    assert_eq!(back.usage(), copy.usage());
}
