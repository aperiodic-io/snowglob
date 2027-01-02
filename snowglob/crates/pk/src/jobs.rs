//! `pk jobs ROOT N SCRIPT`: N copies of one prepared machine run SCRIPT at once. Every 10 s: where the memory is. MiB.
//! "still": the contents are the same as so long ago. Reads are not seen, so it is an upper bound for what nobody needs.
use crate::*;
use snowglob_flurry::host::Layout;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
fn hash(p: *const u8) -> u64 {
    // SAFETY: a live page of the arena; the guest may be writing it, and then the sum is that of neither state.
    (0..512).fold(1u64, |h, i| (h ^ unsafe { p.cast::<u64>().add(i).read_volatile() }).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29))
}
fn kids() -> (u64, u64, u64) {
    let me = std::process::id();
    let (mut n, mut anon, mut pte) = (0, 0, 0);
    let get = |t: &str, k: &str| {
        t.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0)
    };
    let all: HashMap<u32, String> = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|p| Some((p, std::fs::read_to_string(format!("/proc/{p}/status")).ok()?)))
        .collect();
    for (&p, t) in &all {
        let mut q = p;
        while q != me && q > 1 {
            q = all.get(&q).map_or(0, |t| get(t, "PPid:") as u32);
        }
        if q == me {
            n += (p != me) as u64;
            anon += get(t, "RssAnon:");
            pte += get(t, "VmPTE:");
        }
    }
    (n, anon >> 10, pte >> 10)
}
fn info(k: &str) -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix(k))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap()
        >> 10
}
fn held() -> u64 {
    // SAFETY: plain system call on our own descriptor.
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        libc::fstat(snowglob_flake::arena_fd(), &mut st);
        st.st_blocks as u64 >> 11
    }
}
pub fn main(root: &str, n: usize, script: &str) {
    native::NCPU.store(4, Relaxed);
    let free0 = info("MemAvailable:");
    let m = image(root);
    let mut p = HashSet::new();
    m.each_frame(|_, f| _ = p.insert(f.index()));
    println!("prepared: {} MiB of files, nothing running", p.len() >> 8);
    let t0 = Instant::now();
    let runs: Vec<_> = (0..n).map(|_| smp(unsafe { crate::twin(&m) }, 4)).collect();
    let done = Arc::new(Mutex::new(vec![None; n]));
    let hs: Vec<_> = runs
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (s, d, c) = (r.0.clone(), done.clone(), script.to_string());
            std::thread::spawn(move || {
                let (st, out, _) = exec(&s, spec(&["sh".into(), "-c".into(), c], 0), false);
                if st != 0 {
                    eprintln!("job {i}: {st} {}", String::from_utf8_lossy(&out[out.len().saturating_sub(600)..]));
                }
                d.lock().unwrap()[i] = Some((st, t0.elapsed().as_secs_f64()));
            })
        })
        .collect();
    let mut seen: HashMap<u32, (u64, f64)> = HashMap::new();
    let mut peaks = vec![0usize; n];
    println!(
        "{:>4} {:>4} | {:>6} {:>6} {:>6} | {:>6} {:>6} | {:>6} {:>6} {:>6} | {:>5} {:>6} {:>5} | {:>6}",
        "s", "jobs", "anon", "shm", "files", "zero", "equal", "still10", "30", "60", "procs", "rss", "pte", "free+ host-"
    );
    let mut next = 2.0;
    loop {
        let left = done.lock().unwrap().iter().filter(|d| d.is_none()).count();
        if left == 0 {
            break;
        }
        if t0.elapsed().as_secs_f64() < next {
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        }
        next += if n == 1 { 2.0 } else { 5.0 };
        let now = t0.elapsed().as_secs_f64();
        // Kind of each page that is not of the prepared machine.
        let mut all: HashMap<u32, usize> = HashMap::new();
        for (i, r) in runs.iter().enumerate() {
            let mut mine = HashSet::new();
            r.0.with(|m, _| {
                m.each_frame(|k, f| {
                    if !p.contains(&f.index()) && mine.insert(f.index()) {
                        _ = all.entry(f.index()).or_insert(k);
                    }
                })
            });
            peaks[i] = peaks[i].max(mine.len());
        }
        let mut kind = [0usize; 4];
        let (mut zero, mut twice, mut still, mut sums) = (0usize, 0usize, [0usize; 3], HashSet::new());
        let blank = hash([0u64; 512].as_ptr().cast());
        let mut new = HashMap::with_capacity(all.len());
        for (&i, &k) in &all {
            kind[k] += 1;
            if k == 1 {
                continue;
            }
            let h = hash(snowglob_flake::frame_ptr(i));
            zero += (h == blank) as usize;
            twice += (h != blank && !sums.insert(h)) as usize;
            let since = seen.get(&i).filter(|s| s.0 == h).map_or(now, |s| s.1);
            for (s, a) in still.iter_mut().zip([10.0, 30.0, 60.0]) {
                *s += (now - since >= a - 0.5) as usize;
            }
            new.insert(i, (h, since));
        }
        seen = new;
        let (procs, rss, pte) = kids();
        let live = snowglob_flake::arena_stats().0;
        println!(
            "{now:4.0} {left:4} | {:6} {:6} {:6} | {:6} {:6} | {:6} {:6} {:6} | {procs:5} {rss:6} {pte:5} | {:6} {:6}",
            kind[0] >> 8,
            kind[2] >> 8,
            kind[3] >> 8,
            zero >> 8,
            twice >> 8,
            still[0] >> 8,
            still[1] >> 8,
            still[2] >> 8,
            held() as i64 - (live as i64 >> 8),
            free0 as i64 - info("MemAvailable:") as i64
        );
        println!("   of what is free and still held, between others in use: {}", snowglob_flake::torn() >> 8);
    }
    hs.into_iter().for_each(|h| h.join().unwrap());
    let d: Vec<_> = done.lock().unwrap().iter().map(|d| d.unwrap()).collect();
    println!(
        "ended with {:?}; s {:?}; own pages of each job at its peak, MiB {:?}",
        d.iter().map(|d| d.0).collect::<Vec<_>>(),
        d.iter().map(|d| d.1 as u32).collect::<Vec<_>>(),
        peaks.iter().map(|p| p >> 8).collect::<Vec<_>>()
    );
    std::process::exit(0);
}
