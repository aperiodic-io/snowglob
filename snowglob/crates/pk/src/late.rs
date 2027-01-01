//! `pk late ROOT CPUS ROUNDS CMD...`: every page of a machine is on the "disk" and arrives 0 to 0.4 ms after somebody first wants it,
//! while its threads run, copies of it that share the frames run beside it, and it goes back to a state of which nothing is there yet.
//! CMD checks its memory itself (`reads`). A page arrives in the frame that stood for it, so no place changes: what must hold is that
//! nobody has the frame mapped before, or the zeros in it are taken for the page.
//! Control: PK_COLDMAP=1, our kernel maps such frames ahead without asking whether their contents are there.
use crate::*;
use snowglob_flake::{cold::Source, Frame, PAGE_SIZE};
use snowglob_flurry::host::Layout;
use std::{collections::HashMap, sync::atomic::AtomicU64};

/// What it holds is shared with whoever has it, and so never written again.
struct Disk {
    pages: Vec<Frame>,
    reads: AtomicU64,
}
impl Source for Disk {
    fn read(&self, key: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
        let n = self.reads.fetch_add(1, Relaxed);
        std::thread::sleep(std::time::Duration::from_micros((n ^ key).wrapping_mul(0x9e37_79b9) % 5 * 100));
        self.pages[key as usize].peek(to)
    }
}
/// The pages, and for those that had not come yet from where they would have.
struct Sink<'a>(Vec<Frame>, &'a HashMap<u32, Frame>);
impl snowglob_fs::PageSink for Sink<'_> {
    fn page(&mut self, f: &Frame) -> u64 {
        self.0.push(if f.seems_cold() { self.1[&f.index()].clone() } else { f.clone() });
        self.0.len() as u64 - 1
    }
}
struct Cold(Vec<Frame>);
impl snowglob_fs::PageSource for Cold {
    fn page(&mut self, id: u64) -> Option<Frame> {
        self.0.get(id as usize).cloned()
    }
}
/// The same machine, with nothing of it in memory.
fn stored(m: &Machine, last: &mut HashMap<u32, Frame>) -> (Machine, Arc<Disk>) {
    let (mut sink, mut rec) = (Sink(vec![], last), vec![]);
    m.encode(None, &mut rec, &mut sink);
    let disk = Arc::new(Disk { pages: sink.0, reads: AtomicU64::new(0) });
    let from: Arc<dyn Source> = disk.clone();
    let all = Frame::cold(&from, &(0..disk.pages.len() as u64).collect::<Vec<_>>());
    *last = all.iter().map(Frame::index).zip(disk.pages.iter().cloned()).collect();
    (Machine::decode(None, &rec, &mut Cold(all)).unwrap(), disk)
}
pub fn main(a: &[String]) {
    let (n, rounds): (usize, u64) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(&a[0]), n);
    watch(&s, 60);
    let pid = s.with(|m, _| m.spawn(spec(&a[3..], 0))).unwrap();
    s.drive_for(50_000_000, |_, _| false);
    let (mut last, mut ended) = (HashMap::new(), None);
    let (mut late, mut most, mut beside, mut bad, mut done) = (0, 0, vec![], 0, 0);
    let mut judge = |who: &str, r: String| {
        if !r.contains("exit Some(0): ") {
            bad += 1;
            println!("  {who}: {}", r.chars().take(300).collect::<String>());
        }
    };
    for i in 0..rounds {
        s.freeze();
        let now = s.with(|m, _| m.clone());
        s.thaw();
        if now.processes().is_empty() {
            break;
        }
        let (mut good, disk) = stored(&now, &mut last);
        drop(now);
        if i % 2 == 1 {
            unsafe { snowglob_flake::at_rest(|| good.expect_return()) };
        }
        if i % 6 == 2 {
            // It wants the same pages at the same time.
            beside.push(smp(unsafe { crate::twin(&good) }, n));
        }
        s.drive_for((1 + i * 7 % 13) * 1_000_000, |_, _| false);
        s.freeze();
        let old = s.with(|m, c| {
            c.adopt(m, &mut good);
            std::mem::replace(m, good)
        });
        s.thaw();
        drop(old);
        // It may end here.
        let (mut said, mut end) = (vec![], None);
        s.drive_for((5 + i * 5 % 11) * 1_000_000, |_, e| match e {
            Event::Output { pid: p, data, .. } if *p == pid => {
                said.extend_from_slice(data);
                false
            }
            Event::Exit { pid: p, status, .. } if *p == pid => {
                end = Some(*status);
                true
            }
            _ => false,
        });
        let r = disk.reads.load(Relaxed);
        (late, most, done) = (late + r, most + disk.pages.len(), done + 1);
        if end.is_some() {
            ended = Some(format!("exit {end:?}: {}", String::from_utf8_lossy(&said).trim()));
            break;
        }
    }
    judge("the machine", ended.unwrap_or_else(|| snap::end(&s, pid)));
    s.finish(t);
    for (s, t) in beside {
        judge("a copy", snap::end(&s, pid));
        s.finish(t);
    }
    // Pages that never came show nothing. With the book (PK_BOOK) a return takes three times as long, and the program ends before the last round;
    // the control has wrong data within 3 rounds.
    let ok = bad == 0 && done >= rounds.min(8) && late > done * 50;
    let word = if bad > 0 {
        "WRONG"
    } else if ok {
        "ok"
    } else {
        "not enough samples:"
    };
    println!("{word} late: {done} returns to a machine on the disk, {late} pages of {most} came while it ran, {bad} ended badly");
    std::process::exit(!ok as i32);
}
