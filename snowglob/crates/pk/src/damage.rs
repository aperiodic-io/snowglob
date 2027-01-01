//! `pk damage ROOT ROUNDS [SEED [FIRST]]`: a stored machine that is damaged is refused, or it is a machine: it runs, is copied, stored
//! again and ends, and our kernel neither panics nor hangs. What damage does to the guest itself doesn't matter.
//!
//! The machine is that of `holds.c`: one of everything our kernel keeps. The rounds run in processes of their own, since a panic under
//! the lock ends the process (`pk panics`); the next one goes on behind the round that ended the last. The record is another
//! one each time; `PK_RECORD=FOLDER` keeps it there and takes it from there, and then SEED and FIRST give the same damage again. The
//! machine runs on two CPUs, so what comes after decoding can still go another way.
//! Control: `PK_CREDULOUS=1` leaves out `sane`, the check of what refers to what.
use crate::*;
use snowglob_flake::{Frame, PAGE_SIZE};
use snowglob_fs::{PageSink, PageSource};
use std::path::Path;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);

fn page_bytes(f: &Frame) -> [u8; PAGE_SIZE] {
    let mut p = [0; PAGE_SIZE];
    assert!(f.peek(&mut p), "a page of an image could not be read");
    p
}
#[derive(Default)]
struct Pages(Vec<Frame>);
impl PageSink for Pages {
    fn page(&mut self, f: &Frame) -> u64 {
        self.0.push(Frame::from_slice(&page_bytes(f)));
        self.0.len() as u64 - 1
    }
}
impl PageSource for Pages {
    fn page(&mut self, id: u64) -> Option<Frame> {
        self.0.get(usize::try_from(id).ok()?).cloned()
    }
}
struct Rnd(u64);
impl Rnd {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}
/// Where the files end in a record: they are most of it, and `snowglob-fs` has a test of its own for them.
fn after_files(v: &[u8]) -> usize {
    let mut at = 0;
    let mut next = || {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            n |= (v[at] as u64 & 127) << shift;
            at += 1;
            if v[at - 1] < 128 {
                break;
            }
        }
        n as usize
    };
    let (_magic, _base, len) = (next(), next(), next());
    at + len
}
fn number(mut v: u64) -> Vec<u8> {
    let mut b = vec![];
    while v >= 128 {
        b.push(v as u8 | 128);
        v >>= 7;
    }
    b.push(v as u8);
    b
}
/// Instructions of the filter in `holds.c` and what they are turned into: `code | k << 32`. Chance seldom gets there, and a filter
/// runs without checks since `valid` has looked at it.
const FILTER: [(&str, u64, u64); 4] = [
    ("reads behind the call", 0x54 | 0xfff << 32, 0x20 | 4000 << 32),
    ("writes behind its memory", 0x02 | 3 << 32, 0x02 | 99 << 32),
    ("reads behind its memory", 0x60 | 3 << 32, 0x60 | 99 << 32),
    ("jumps out of itself", 0x05 | 1 << 32, 0x05 | 0xffff_ffff << 32),
];
fn swap(v: &[u8], from: u64, to: u64) -> Vec<u8> {
    let from = number(from);
    let at = v.windows(from.len()).position(|w| w == from).expect("holds has this instruction in its filter");
    [&v[..at], &number(to), &v[at + from.len()..]].concat()
}
fn damage(v: &[u8], files: usize, r: &mut Rnd) -> Vec<u8> {
    let mut w = v.to_vec();
    for _ in 0..1 + r.below(3) {
        let i = if r.below(16) == 0 { r.below(w.len()) } else { files + r.below(w.len() - files) };
        match r.below(6) {
            0 => w[i] ^= 1 << r.below(8),
            1 => w[i] = [0, 1, 0x7f, 0x80, 0xff][r.below(5)],
            // Another number from the same record: a plausible but wrong reference.
            2 | 3 => {
                let j = files + r.below(w.len() - files);
                let n = (1 + r.below(4)).min(w.len() - i).min(w.len() - j);
                w.copy_within(j..j + n, i);
            }
            4 => w[i] = w[i].wrapping_add([1, 0xff][r.below(2)]),
            // The greatest numbers there are.
            _ => drop(w.splice(i..i + 1, [vec![0xff; 9], vec![1]].concat())),
        }
    }
    w
}
/// The machine as `holds` left it, in two files.
fn make(root: &str, dir: &Path) {
    let (s, t) = smp(image(root), 4);
    s.with(|m, _| m.spawn(spec(&["holds".into()], 0))).unwrap();
    assert!(s.drive_for(10_000_000_000, |_, e| matches!(e, Event::Output { data, .. } if data.ends_with(b"ready\n"))), "holds isn't ready");
    s.drive_for(20_000_000, |_, _| false);
    let m = s.finish(t);
    let (mut rec, mut pages) = (vec![], Pages::default());
    m.encode(None, &mut rec, &mut pages);
    std::fs::write(dir.join("rec"), rec).unwrap();
    std::fs::write(dir.join("pages"), pages.0.iter().flat_map(page_bytes).collect::<Vec<u8>>()).unwrap();
}
/// The rounds from `first` on; says each number before it begins, and `+` once the machine was taken.
fn rounds(dir: &Path, all: usize, seed: u64, first: usize) {
    let rec = std::fs::read(dir.join("rec")).unwrap();
    let mut pages = Pages(std::fs::read(dir.join("pages")).unwrap().chunks(PAGE_SIZE).map(Frame::from_slice).collect());
    let files = after_files(&rec);
    let whole = pages.0.len();
    if first == 0 {
        assert!(Machine::decode(None, &rec, &mut pages).is_some(), "the whole record was refused");
        for n in (0..rec.len()).step_by(1 + rec.len() / 300) {
            assert!(Machine::decode(None, &rec[..n], &mut pages).is_none(), "cut off at {n}");
        }
    }
    let mut out = std::io::stdout();
    for i in first..all {
        writeln!(out, "{i}").unwrap();
        let mut r = Rnd((seed ^ (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)) | 1);
        let aimed = FILTER.get(i);
        let bytes = aimed.map_or_else(|| damage(&rec, files, &mut r), |f| swap(&rec, f.1, f.2));
        let Some(m) = Machine::decode(None, &bytes, &mut pages) else { continue };
        assert!(aimed.is_none(), "taken: a filter that {}", aimed.unwrap().0);
        writeln!(out, "+").unwrap();
        let (s, t) = smp(m, 2);
        s.drive_for(3_000_000, |_, _| false);
        s.freeze();
        let mut copy = s.with(|m, _| m.clone());
        s.thaw();
        // SAFETY: this copy has no CPUs; only the independent original was thawed.
        unsafe { snowglob_flake::at_rest(|| copy.seal()) };
        let (s2, t2) = smp(unsafe { snowglob_flake::at_rest(|| copy.instantiate([1; 32])) }, 2);
        s2.drive_for(1_000_000, |_, _| false);
        let ran = s2.finish(t2);
        ran.usage();
        // What was taken must also be taken when it is stored again.
        let mut again = vec![];
        ran.encode(None, &mut again, &mut pages);
        assert!(Machine::decode(None, &again, &mut pages).is_some(), "our own record was refused");
        pages.0.truncate(whole);
        s.with(|m, _| m.processes().iter().for_each(|p| _ = m.kill(p.0 as i32, 9)));
        s.drive_for(1_000_000, |_, _| false);
        s.finish(t);
    }
    writeln!(out, "end").unwrap();
}
pub fn main(a: &[String]) {
    native::NCPU.store(4, Relaxed);
    let number = |i: usize, d: u64| a.get(i).map_or(d, |s| s.parse().unwrap());
    let (all, seed, mut first) = (number(1, 300) as usize, number(2, 1), number(3, 0) as usize);
    if let Some(dir) = std::env::var_os("PK_DAMAGED") {
        return rounds(Path::new(&dir), all, seed, first);
    }
    let kept = std::env::var_os("PK_RECORD").map(std::path::PathBuf::from);
    let dir = kept.clone().unwrap_or_else(|| std::env::temp_dir().join(format!("pk-damage-{}", std::process::id())));
    if !dir.join("rec").exists() {
        std::fs::create_dir(&dir).unwrap();
        make(&a[0], &dir);
    }
    let begin = first;
    let (mut taken, mut bad, mut hung) = (0, 0, 0);
    while first < all && bad < 20 {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["damage", &a[0], &all.to_string(), &seed.to_string(), &first.to_string()])
            .env("PK_DAMAGED", &dir)
            .stdout(std::fs::File::create(dir.join("out")).unwrap())
            .stderr(std::fs::File::create(dir.join("err")).unwrap())
            .spawn()
            .unwrap();
        let (mut seen, mut since) = (0, Instant::now());
        let end = loop {
            if let Some(st) = c.try_wait().unwrap() {
                break Some(st);
            }
            let n = std::fs::metadata(dir.join("out")).unwrap().len();
            if n != seen {
                (seen, since) = (n, Instant::now());
            } else if since.elapsed() > PATIENCE {
                c.kill().unwrap();
                c.wait().unwrap();
                break None;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let out = std::fs::read_to_string(dir.join("out")).unwrap();
        taken += out.lines().filter(|l| *l == "+").count();
        if out.ends_with("end\n") && end.is_some_and(|e| e.success()) {
            break;
        }
        let at = out.lines().rev().find_map(|l| l.parse::<usize>().ok());
        let err = std::fs::read_to_string(dir.join("err")).unwrap();
        println!(
            "  seed {seed}, round {at:?}: {}: {}",
            end.map_or("hung".into(), |e| format!("{e:?}")),
            err.lines().take(3).collect::<Vec<_>>().join(" ")
        );
        bad += 1;
        hung += end.is_none() as usize;
        let Some(at) = at else { break };
        first = at + 1;
    }
    if kept.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    // A machine that is always refused shows nothing.
    let some = taken * 20 >= all - begin;
    println!(
        "{} damage: {bad} of {} damaged records ended our kernel, {hung} of them by hanging; {taken} were taken and ran",
        if bad == 0 && some { "ok" } else { "WRONG" },
        all - begin
    );
    std::process::exit((bad != 0 || !some) as i32);
}
