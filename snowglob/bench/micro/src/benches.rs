use snowglob_flake::{Frame, PageMap};
use snowglob_flurry::util::{Map, Table};
use snowglob_fs::{Cred, Fs, ROOT};

use crate::time_reps;

// ---- flake: PageMap ----

fn pagemap_get_sequential() -> Vec<f64> {
    let mut m = PageMap::new();
    for i in 0..4096u64 {
        m.insert(i, Frame::zeroed());
    }
    let frozen = m.freeze();
    time_reps(200, 1000, |i| {
        let idx = (i % 4096) as u64;
        assert!(frozen.get(idx).is_some());
    })
}

fn pagemap_get_random() -> Vec<f64> {
    let mut m = PageMap::new();
    for i in 0..4096u64 {
        m.insert(i * 7919 % 65536, Frame::zeroed());
    }
    let frozen = m.freeze();
    time_reps(200, 1000, |i| {
        let idx = (i as u64 * 7919) % 65536;
        let _ = frozen.get(idx);
    })
}

fn pagemap_get_sparse() -> Vec<f64> {
    let mut m = PageMap::new();
    for i in 0..256u64 {
        m.insert(i * 1_000_000, Frame::zeroed());
    }
    let frozen = m.freeze();
    time_reps(200, 1000, |i| {
        let idx = (i as u64 % 256) * 1_000_000;
        assert!(frozen.get(idx).is_some());
    })
}

fn pagemap_clone() -> Vec<f64> {
    let mut m = PageMap::new();
    for i in 0..4096u64 {
        m.insert(i, Frame::zeroed());
    }
    let frozen = m.freeze();
    time_reps(200, 500, |_| {
        let c = frozen.clone();
        assert!(c.get(0).is_some());
    })
}

fn pagemap_diff() -> Vec<f64> {
    let mut a = PageMap::new();
    for i in 0..4096u64 {
        a.insert(i, Frame::zeroed());
    }
    let base = a.freeze();
    let mut b = base.clone();
    for i in 0..64u64 {
        b.insert(i * 64, Frame::zeroed());
    }
    time_reps(200, 100, |_| {
        let d = base.diff(&b).unwrap();
        assert!(!d.is_empty());
    })
}

fn pagemap_insert_sequential() -> Vec<f64> {
    time_reps(50, 200, |i| {
        let mut m = PageMap::new();
        for j in 0..200u64 {
            m.insert(i as u64 * 200 + j, Frame::zeroed());
        }
        assert!(m.get(i as u64 * 200).is_some());
    })
}

// ---- flake: Frame ----

fn frame_zeroed() -> Vec<f64> {
    time_reps(200, 500, |_| {
        let f = Frame::zeroed();
        drop(f);
    })
}

fn frame_from_slice() -> Vec<f64> {
    let data = [42u8; 4096];
    time_reps(200, 500, |_| {
        let f = Frame::from_slice(&data);
        drop(f);
    })
}

// ---- flurry: Table and Map copy-on-write (POC 5) ----

fn table_get_mut_after_clone() -> Vec<f64> {
    let mut t: Table<u64> = Table::default();
    for i in 0..1000u32 {
        t.insert(i as u64);
    }
    let frozen = unsafe { snowglob_flake::at_rest(|| t.clone()) };
    time_reps(200, 100, |i| {
        let mut t = unsafe { snowglob_flake::at_rest(|| frozen.clone()) };
        if let Some(v) = t.get_mut((i % 1000) as u32) {
            *v += 1;
        }
    })
}

fn map_get_mut_after_clone() -> Vec<f64> {
    let mut m: Map<u64> = Map::default();
    for i in 0..1000u32 {
        m.insert(i, i as u64);
    }
    let frozen = unsafe { snowglob_flake::at_rest(|| m.clone()) };
    time_reps(200, 100, |i| {
        let mut m = unsafe { snowglob_flake::at_rest(|| frozen.clone()) };
        if let Some(v) = m.get_mut((i % 1000) as u32) {
            *v += 1;
        }
    })
}

fn table_get_only() -> Vec<f64> {
    let mut t: Table<u64> = Table::default();
    for i in 0..1000u32 {
        t.insert(i as u64);
    }
    time_reps(200, 1000, |i| {
        assert!(t.get((i % 1000) as u32).is_some());
    })
}

// ---- fs: file operations ----

fn fs_create_files() -> Vec<f64> {
    let cred = Cred::root();
    time_reps(50, 200, |i| {
        let mut fs = Fs::new();
        fs.set_time(0);
        let dir = fs.mkdir(ROOT, b"d", 0o755, &cred).unwrap();
        for j in 0..200u32 {
            let name = format!("f{}_{}", i, j);
            let f = fs.create(dir, name.as_bytes(), 0o644, &cred).unwrap();
            fs.write_at(f, 0, &[1u8; 64]).unwrap();
        }
    })
}

fn fs_lookup_only() -> Vec<f64> {
    let cred = Cred::root();
    let mut fs = Fs::new();
    fs.set_time(0);
    let dir = fs.mkdir(ROOT, b"d", 0o755, &cred).unwrap();
    for j in 0..500u32 {
        let name = format!("f{}", j);
        fs.create(dir, name.as_bytes(), 0o644, &cred).unwrap();
    }
    time_reps(200, 500, |i| {
        let name = format!("f{}", i % 500);
        let ino = fs.lookup(dir, name.as_bytes(), &cred).unwrap();
        assert!(fs.stat(ino).is_ok());
    })
}

fn fs_resolve_short() -> Vec<f64> {
    let cred = Cred::root();
    let mut fs = Fs::new();
    fs.set_time(0);
    let a = fs.mkdir(ROOT, b"a", 0o755, &cred).unwrap();
    let b = fs.mkdir(a, b"b", 0o755, &cred).unwrap();
    fs.create(b, b"f", 0o644, &cred).unwrap();
    time_reps(200, 500, |_| {
        let ino = fs.resolve(ROOT, b"/a/b/f", true, &cred).unwrap();
        assert!(fs.stat(ino).is_ok());
    })
}

fn fs_write_read() -> Vec<f64> {
    let cred = Cred::root();
    let mut fs = Fs::new();
    fs.set_time(0);
    let f = fs.create(ROOT, b"f", 0o644, &cred).unwrap();
    let data = [7u8; 4096];
    let mut buf = [0u8; 4096];
    time_reps(200, 200, |i| {
        let off = ((i % 16) * 4096) as u64;
        fs.write_at(f, off, &data).unwrap();
        fs.read_at(f, off, &mut buf).unwrap();
        assert_eq!(buf[0], 7);
    })
}

fn fs_stat() -> Vec<f64> {
    let cred = Cred::root();
    let mut fs = Fs::new();
    fs.set_time(0);
    let f = fs.create(ROOT, b"f", 0o644, &cred).unwrap();
    time_reps(200, 1000, |_| {
        assert!(fs.stat(f).is_ok());
    })
}

fn fs_clone() -> Vec<f64> {
    let cred = Cred::root();
    let mut fs = Fs::new();
    fs.set_time(0);
    for j in 0..200u32 {
        let name = format!("f{}", j);
        let ino = fs.create(ROOT, name.as_bytes(), 0o644, &cred).unwrap();
        fs.write_at(ino, 0, &[1u8; 64]).unwrap();
    }
    time_reps(200, 200, |_| {
        let c = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
        drop(c);
    })
}

// ---- crystal: Machine ----

fn crystal_machine_new() -> Vec<f64> {
    time_reps(100, 50, |_| {
        let fs = Fs::new();
        let cfg = snowglob_crystal::Config {
            hostname: "bench".into(),
            mem_limit_frames: 4096,
            max_procs: 64,
            seed: [7; 32],
            wall_ns: 0,
        };
        let m = snowglob_crystal::Machine::new(fs, cfg);
        drop(m);
    })
}

fn crystal_machine_clone() -> Vec<f64> {
    let fs = Fs::new();
    let cfg = snowglob_crystal::Config {
        hostname: "bench".into(),
        mem_limit_frames: 4096,
        max_procs: 64,
        seed: [7; 32],
        wall_ns: 0,
    };
    let m = snowglob_crystal::Machine::new(fs, cfg);
    time_reps(200, 200, |_| {
        let c = unsafe { snowglob_flake::at_rest(|| m.clone()) };
        drop(c);
    })
}

pub fn all() -> Vec<(&'static str, fn() -> Vec<f64>)> {
    vec![
        ("pagemap_get_sequential", pagemap_get_sequential),
        ("pagemap_get_random", pagemap_get_random),
        ("pagemap_get_sparse", pagemap_get_sparse),
        ("pagemap_clone", pagemap_clone),
        ("pagemap_diff", pagemap_diff),
        ("pagemap_insert_sequential", pagemap_insert_sequential),
        ("frame_zeroed", frame_zeroed),
        ("frame_from_slice", frame_from_slice),
        ("table_get_mut_after_clone", table_get_mut_after_clone),
        ("map_get_mut_after_clone", map_get_mut_after_clone),
        ("table_get_only", table_get_only),
        ("fs_create_files", fs_create_files),
        ("fs_lookup_only", fs_lookup_only),
        ("fs_resolve_short", fs_resolve_short),
        ("fs_write_read", fs_write_read),
        ("fs_stat", fs_stat),
        ("fs_clone", fs_clone),
        ("crystal_machine_new", crystal_machine_new),
        ("crystal_machine_clone", crystal_machine_clone),
    ]
}
