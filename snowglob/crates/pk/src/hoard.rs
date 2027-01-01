//! `pk hoard ROOT CPUS SECS KIND...`: what a guest can take of the host that no limit counts. Each kind of guest/hoard.c runs in a machine of
//! its own, with 256 MB of memory and PROCS processes (300), until it is refused or SECS are over. Counted are the heap of our kernel, frames in use, page tables of
//! the confined processes, and the memory of the host's kernel.
use crate::*;

fn status(pid: &str, key: &str) -> u64 {
    let s = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok()).unwrap_or(0)
}
/// MB: heap, frames, tables, and what the host's kernel keeps (of all programs, so nothing else may run).
fn taken() -> [u64; 4] {
    let me = std::process::id() as u64;
    let all: Vec<String> = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.parse::<u32>().is_ok())
        .collect();
    let parent = all.iter().find(|p| status(p, "PPid:") == me).and_then(|p| p.parse().ok()).unwrap_or(0);
    let tables: u64 =
        all.iter().filter(|p| parent != 0 && status(p, "PPid:") == parent).map(|p| status(p, "VmPTE:") + status(p, "RssAnon:")).sum();
    let slab = std::fs::read_to_string("/proc/meminfo")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("SUnreclaim:")?.split_whitespace().next()?.parse::<u64>().ok())
        .unwrap();
    [status("self", "RssAnon:") >> 10, snowglob_flake::arena_stats().0 as u64 >> 8, tables >> 10, slab >> 10]
}
pub fn main(root: &str, n: usize, secs: u64, kinds: &[String]) {
    const LIMIT: u64 = 256;
    let procs = std::env::var("PROCS").ok().and_then(|n| n.parse().ok()).unwrap_or(300);
    native::NCPU.store(n as u64, Relaxed);
    native::prepare(1);
    let base = image_of(root, (LIMIT << 8) as usize, procs);
    let mut bad = 0;
    for k in kinds {
        let (s, t) = smp(unsafe { crate::twin(&base) }, n);
        // The host's kernel gives back what the last run took with a delay.
        let mut before = taken();
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let now = taken();
            let still = now[3] + 1 >= before[3];
            before = now;
            if still {
                break;
            }
        }
        s.with(|m, _| m.spawn(spec(&["hoard".to_string(), k.clone()], 0))).unwrap();
        let (mut said, mut row) = (String::new(), vec![]);
        for i in 0..secs * 2 {
            s.drive_for(500_000_000, |_, e| {
                if let Event::Output { data, .. } = e {
                    said += &String::from_utf8_lossy(data);
                }
                false
            });
            let now = taken();
            row.push([0, 1, 2, 3].map(|j| now[j].saturating_sub(before[j])));
            let sum = |r: &[u64; 4]| r.iter().sum::<u64>();
            // Refused, and it stays as it is; or so much that the answer is clear.
            if i > 3 && said.contains("refused") && sum(&row[row.len() - 1]) <= sum(&row[row.len() - 3]) + 2
                || sum(&row[row.len() - 1]) > 8 * LIMIT
            {
                break;
            }
        }
        let u = s.with(|m, _| m.usage());
        let (r, half) = (row[row.len() - 1], row[row.len() / 2]);
        let all: u64 = r.iter().sum();
        let grows = all.saturating_sub(half.iter().sum()) as f64 / ((row.len() - row.len() / 2) as f64 / 2.0);
        let refused = said.lines().rfind(|l| l.starts_with("refused")).unwrap_or("not refused");
        // Twice the limit is tables and lists for what is counted. More, or no end in sight, is a fault. What lies in pipes has a limit of
        // its own, 64 MB in large ones as on Linux and 28 in small ones; the processes themselves cost about 95 here.
        let most = if k == "pipes" { LIMIT } else { 2 * LIMIT };
        let ok = all <= most && (said.contains("refused") || grows < 1.0);
        bad += !ok as u32;
        println!("{} {k:<9} {all:>5} MB of the host (heap {}, frames {}, processes {}, host's kernel {}), {grows:>5.1} MB/s; the limits know of {} MB; {:.1} s, {refused}", if ok { "right" } else { "WRONG" }, r[0], r[1], r[2], r[3], u.mem_frames >> 8, row.len() as f64 / 2.0);
        s.finish(t);
    }
    println!("{} hoard: {bad} of {} kinds take more than they may or have no end", if bad == 0 { "ok" } else { "WRONG" }, kinds.len());
    std::process::exit((bad != 0) as i32);
}
