//! How long a small delta takes to read back on a template of 100,000 inodes: it should cost what changed, not the
//! template. Prints p50 and p99 of 30 rounds (`cargo test --release -p snowglob-fs --test delta_speed -- --nocapture`)
//! and checks that each read-back is right; it asserts no time, which would depend on the machine.
use snowglob_flake::{at_rest, Frame};
use snowglob_fs::*;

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

#[test]
fn a_small_delta_reads_back_in_the_time_of_its_change() {
    let c = Cred::root();
    let mut t = Fs::new();
    t.set_limits(Limits { bytes: u64::MAX, inodes: u64::MAX });
    for d in 0..1000 {
        let dir = t.mkdir(ROOT, format!("d{d}").as_bytes(), 0o755, &c).unwrap();
        for f in 0..100 {
            t.create(dir, format!("f{f}").as_bytes(), 0o644, &c).unwrap();
        }
    }
    // SAFETY: a file system of this test alone, which no guest maps.
    unsafe { at_rest(|| t.freeze()) };
    let mut m = unsafe { at_rest(|| t.clone()) };
    let new = m.create(ROOT, b"new", 0o644, &c).unwrap();
    let (mut out, mut store) = (Vec::new(), Store(vec![]));
    m.encode_pages(Some(&t), &mut out, &mut store);
    let mut us = Vec::new();
    for _ in 0..30 {
        let start = std::time::Instant::now();
        let back = unsafe { at_rest(|| Fs::decode_pages(Some(&t), &out, &mut store)) }.expect("own output decodes");
        us.push(start.elapsed().as_micros());
        assert_eq!(back.lookup(ROOT, b"new", &c), Ok(new));
        assert_eq!(back.usage(), m.usage());
    }
    us.sort();
    eprintln!("a delta of one inode on 100,000, read back: p50 {} us, p99 {} us", us[15], us[29]);
}
