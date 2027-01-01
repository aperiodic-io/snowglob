//! `pk snap ROOT CPUS THREADS`: stop a running guest again and again, copy it, go on; then run the copies, and go back.
use crate::*;

struct Sum(u64, u64);
impl snowglob_fs::PageSink for Sum {
    fn page(&mut self, f: &snowglob_flake::Frame) -> u64 {
        let mut p = [0; snowglob_flake::PAGE_SIZE];
        assert!(f.peek(&mut p), "a page of an image could not be read");
        self.0 = p
            .chunks(8)
            .fold(self.0, |h, w| (h ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29));
        self.1 += 1;
        self.0
    }
}
/// Of all memory, files and state.
pub fn sum(m: &Machine) -> (u64, u64) {
    let (mut s, mut v) = (Sum(1, 0), vec![]);
    m.encode(None, &mut v, &mut s);
    let h = v.iter().fold(s.0, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    (h, s.1)
}
fn q(v: &mut [f64], what: &str) {
    v.sort_by(f64::total_cmp);
    println!(
        "{what:<34} median {:>8.1} us  p99 {:>8.1}  max {:>8.1}  n {}",
        v[v.len() / 2],
        v[v.len() * 99 / 100],
        v[v.len() - 1],
        v.len()
    );
}
pub fn end(s: &Smp, pid: u32) -> String {
    let (mut out, mut st) = (vec![], None);
    s.drive(|_, e| match e {
        Event::Output { data, .. } => {
            out.extend_from_slice(data);
            false
        }
        Event::Exit { pid: p, status, .. } if *p == pid => {
            st = Some(*status);
            true
        }
        _ => false,
    });
    format!("exit {st:?}: {}", String::from_utf8_lossy(&out).trim())
}
/// How each of these ended, and what it said.
pub fn ends(s: &Smp, pids: &[u32]) -> Vec<(Option<i32>, Vec<u8>)> {
    let (mut v, mut left) = (vec![(None, vec![]); pids.len()], pids.len());
    let at = |p: &u32| pids.iter().position(|x| x == p);
    s.drive_for(100_000_000_000, |_, e| {
        match e {
            Event::Output { pid, data, .. } => at(pid).into_iter().for_each(|i| v[i].1.extend_from_slice(data)),
            Event::Exit { pid, status, .. } => at(pid).into_iter().for_each(|i| {
                v[i].0 = Some(*status);
                left -= 1
            }),
            _ => {}
        }
        left == 0
    });
    v
}
pub fn main(a: &[String]) {
    let (n, threads): (usize, usize) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let rounds: usize = a.get(3).map_or(300, |r| r.parse().unwrap());
    native::NCPU.store(n as u64, Relaxed);
    snowglob_flake::prefault(20000);
    let mut m = image(&a[0]);
    // SAFETY: the image has not been given to a CPU yet.
    unsafe { snowglob_flake::at_rest(|| m.seal()) };
    let (s, t) = smp(m, n);
    // PK_SECS: for a guest that takes longer. A hang is what this is for.
    let secs = std::env::var("PK_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(20);
    watch(&s, secs);
    let argv = ["/usr/bin/env", "mt", "snap", &threads.to_string(), &(1600 + rounds * 5).to_string()].map(String::from).to_vec();
    // PK_GUEST: another program to take copies of.
    let argv = std::env::var("PK_GUEST").map_or(argv, |g| g.split(' ').map(String::from).collect());
    let pid = s.with(|m, _| m.spawn(spec(&argv, 0))).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(400));
    let us = |t: Instant| t.elapsed().as_secs_f64() * 1e6;
    // The control: copies made without stopping must be found bad.
    let torn = std::env::var("PK_TORN").is_ok();
    let (mut f, mut c, mut w, mut all) = (vec![], vec![], vec![], vec![]);
    let mut keep = vec![];
    let (drop_first, before) = (std::env::var("PK_DROP").is_ok(), STATS.faults.load(Relaxed));
    for i in 0..rounds {
        let t0 = Instant::now();
        if !torn {
            f.push(s.freeze() as f64 / 1e3);
        }
        let t = Instant::now();
        let copy = s.with(|m, _| m.clone());
        c.push(us(t));
        // PK_DROP: most copies are gone before the guest writes again; then nothing needs copying.
        let mut copy = Some(copy);
        if drop_first && i % (rounds / 3) != 1 {
            copy = None;
        }
        let t = Instant::now();
        if !torn {
            s.thaw();
        }
        w.push(us(t));
        all.push(us(t0));
        if i % (rounds / 3) == 1 {
            let copy = copy.take().unwrap();
            let h = sum(&copy);
            keep.push((copy, h));
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    println!("{threads} guest threads on {n} CPUs; {} faults meanwhile", STATS.faults.load(Relaxed) - before);
    if !torn {
        q(&mut f, "stop all");
    }
    q(&mut c, "copy the machine");
    q(&mut w, "go on");
    q(&mut all, "together");
    for (m, h) in &keep {
        println!("copy unchanged while the original ran on: {} ({} pages)", sum(m) == *h, h.1);
    }
    for v in keep.windows(2) {
        let t = Instant::now();
        let c = v[1].0.changed_since(&v[0].0).expect("same lineage");
        let us = us(t);
        println!(
            "changed pages between copies: {} in {us:.0} us; old copy with them is the new one: {:?}",
            c.pages(),
            v[1].0.check_changes(&v[0].0, &c)
        );
    }
    // Back to the first copy, in the same worker processes.
    s.freeze();
    let t1 = Instant::now();
    let mut new = unsafe { crate::twin(&keep[0].0) };
    let old = s.with(|m, c| {
        c.adopt(m, &mut new);
        std::mem::replace(m, new)
    });
    println!("back in place                      {:.1} us", us(t1));
    s.thaw();
    println!("original, gone back once   {}", end(&s, pid));
    println!("copy unchanged after that: {}", sum(&keep[0].0) == keep[0].1);
    drop(old);
    s.finish(t);
    for (m, _) in keep {
        let (s, t) = smp(m, n);
        watch(&s, secs);
        println!("copy run to its end        {}", end(&s, pid));
        s.finish(t);
    }
}
