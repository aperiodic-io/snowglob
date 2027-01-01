//! A machine runs on while a copy of it is stored: what is stored is one moment all the same. The server stores checkpoints
//! that way. Nothing but the references to the page frames keeps the guest from writing into them; the control stores by number
//! only and must fail.
#![cfg(feature = "native")]
use snowglob_base_server::image::{ImageFile, Pager};
use snowglob_base_server::vm::PageSink;
use snowglob_crystal::*;
use snowglob_flake::Frame;
use snowglob_flurry::host as native;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

const AT: u64 = 0x100_0000_0000;
const THREADS: u64 = 4;
const EACH: u64 = 2500;
const STORES: usize = 25;

fn machine() -> Machine {
    let exe = std::env::temp_dir().join(format!("snowglob-moment-{}", std::process::id()));
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/moment/guest.c");
    assert!(Command::new("gcc").args(["-O2", "-static", "-w", "-pthread", src, "-o"]).arg(&exe).status().unwrap().success());
    let (mut fs, c) = (snowglob_fs::Fs::new(), snowglob_fs::Cred::root());
    let i = fs.create(snowglob_fs::ROOT, b"g", 0o755, &c).unwrap();
    fs.write_at(i, 0, &std::fs::read(&exe).unwrap()).unwrap();
    std::fs::remove_file(exe).ok();
    let cfg = Config { hostname: "m".into(), mem_limit_frames: 1 << 17, max_procs: 64, seed: [7; 32], wall_ns: 1_750_000_000_000_000_000 };
    let mut m = Machine::new(fs, cfg);
    let (stdin, stdout, stderr) = (Io::Null, Io::Pipe, Io::Pipe);
    let argv = vec![b"/g".to_vec()];
    m.spawn(Spawn { argv, env: vec![], cwd: b"/".to_vec(), uid: 0, gid: 0, groups: vec![], stdin, stdout, stderr, tty: false }).unwrap();
    m
}
/// What each page says.
fn pages(m: &mut Machine) -> Option<Vec<u64>> {
    let word = |m: &mut Machine, id: u32, i: u64| {
        let mut b = [0; 8];
        m.mm_read(id, AT + i * 4096, &mut b).ok().map(|_| u64::from_le_bytes(b))
    };
    let id = (0..64).find(|&id| word(m, id, 0).is_some())?;
    (0..THREADS * EACH).map(|i| word(m, id, i)).collect()
}
/// Is it a moment of the guest? Each thread's first pages have a number, the rest the one before, and no thread is a round ahead.
fn moment(p: &[u64]) -> Result<u64, String> {
    let (lo, hi) = (*p.iter().min().unwrap(), *p.iter().max().unwrap());
    if hi - lo > 1 {
        return Err(format!("numbers from {lo} to {hi}"));
    }
    match p.chunks(EACH as usize).position(|t| !t.is_sorted_by(|a, b| a >= b)) {
        Some(t) => Err(format!("thread {t} has a page that is newer than one before it")),
        None => Ok(hi),
    }
}
/// The control: which frame it was, but not the frame.
#[derive(Default)]
struct Numbers(Vec<u32>);
impl PageSink for Numbers {
    fn page(&mut self, f: &Frame) -> u64 {
        self.0.push(f.index());
        self.0.len() as u64
    }
}

/// Stores while the machine runs: how many were no moment, how many rounds the guest made during them, and an example.
fn stores(hold: bool) -> (usize, u64, String) {
    static NO: AtomicBool = AtomicBool::new(false);
    let mut m = machine();
    let mut cpus = Cpus::new(|| ());
    let warm = Instant::now();
    while warm.elapsed() < Duration::from_millis(500) {
        cpus.run(&mut m, 5_000_000, &NO);
    }
    let path = std::env::temp_dir().join(format!("snowglob-moment-{}-{hold}", std::process::id()));
    let (mut file, mut pager) = (ImageFile::create(&path).unwrap(), Pager::default());
    let (mut bad, mut during, mut example) = (0, 0, String::new());
    for k in 0..STORES {
        let then = pages(&mut m).unwrap();
        let copy = unsafe { snowglob_flake::at_rest(|| m.clone()) };
        let mut meta = vec![];
        let mut back = if hold {
            let recs = pager.encode(false, |o, s| copy.encode(None, o, s));
            // The server keeps the copy until the end. Here the frames have to do alone.
            drop(copy);
            let written = AtomicBool::new(false);
            std::thread::scope(|s| {
                // A slow disk: the guest shall have time.
                let slow = recs.inspect(|_| std::thread::sleep(Duration::from_millis(1)));
                let t = s.spawn(|| {
                    file.append(slow).unwrap();
                    written.store(true, Relaxed);
                });
                while !written.load(Relaxed) {
                    cpus.run(&mut m, 2_000_000, &NO);
                }
                t.join().unwrap();
            });
            let (_, meta, mut pages) = ImageFile::load(&path).unwrap();
            Machine::decode(None, &meta, &mut pages).expect("a stored machine opens")
        } else {
            let mut n = Numbers::default();
            copy.encode(None, &mut meta, &mut n);
            drop(copy);
            let mut found = snowglob_base_server::image::Pages::default();
            for (id, &f) in n.0.iter().enumerate() {
                if id % 256 == 0 {
                    cpus.run(&mut m, 1_000_000, &NO);
                }
                // SAFETY: inside the arena, which stays mapped; that somebody writes there meanwhile is the point.
                let b = unsafe { std::slice::from_raw_parts(native_frame(f), 4096) };
                found.0.insert(id as u64 + 1, Frame::from_slice(b));
            }
            match Machine::decode(None, &meta, &mut found) {
                Some(m) => m,
                None => {
                    bad += 1;
                    continue;
                }
            }
        };
        let now = pages(&mut m).unwrap()[0];
        match pages(&mut back)
            .ok_or("no pages".to_string())
            .and_then(|p| moment(&p).and_then(|n| if p == then { Ok(n) } else { Err(format!("a moment, but another one: {n}")) }))
        {
            Ok(n) => during += now.saturating_sub(n),
            Err(e) => {
                bad += 1;
                example = format!("store {k}: {e}");
            }
        }
    }
    std::fs::remove_file(path).ok();
    (bad, during, example)
}
fn native_frame(i: u32) -> *const u8 {
    snowglob_flake::frame_ptr(i)
}

#[test]
fn a_machine_that_runs_on_is_stored_as_one_moment() {
    native::NCPU.store(4, Relaxed);
    snowglob_base_server::vm::prepare().unwrap();
    let (bad, during, example) = stores(true);
    println!("MOMENT held: {bad} of {STORES} stores are no moment, the guest made {during} rounds meanwhile {example}");
    let (control, _, how) = stores(false);
    println!("MOMENT control: {control} of {STORES} are no moment; {how}");
    assert_eq!(bad, 0, "{example}");
    assert!(during > STORES as u64, "the guest hardly ran during the stores: {during} rounds");
    assert!(control > 0, "the control found nothing, so this test proves nothing");
}
