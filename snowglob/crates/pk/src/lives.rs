//! `pk lives ROOT N`: machines made, run and dropped again and again. Frames, slots and descriptors must come back.
use crate::*;
/// Run in base and patched alike, so it uses only what both have.
pub fn main(a: &[String]) {
    let (n, cpus): (usize, usize) = (a[1].parse().unwrap(), 4);
    native::NCPU.store(cpus as u64, Relaxed);
    let mut m = image(&a[0]);
    // SAFETY: the image has not been given to a CPU yet.
    unsafe { snowglob_flake::at_rest(|| m.seal()) };
    // PK_STAY: with a process that is still there when the machine is dropped.
    let stay = if std::env::var_os("PK_STAY").is_some() { "sleep 1000 & " } else { "" };
    let argv = ["/usr/bin/env", "sh", "-c", &format!("{stay}for i in 1 2 3; do echo $i > /tmp/$i; cat /tmp/$i; done")].map(String::from);
    let once = |m: &Machine| {
        let (s, t) = smp(unsafe { crate::twin(m) }, cpus);
        // PK_COLD: go back to the machine as it was before it had CPUs.
        let back = if std::env::var_os("PK_COLD").is_some() {
            unsafe { crate::twin(m) }
        } else {
            s.freeze();
            let copy = s.with(|m, _| m.clone());
            s.thaw();
            copy
        };
        let (st, out, _) = exec(&s, spec(&argv, 0), false);
        assert_eq!((st, &out[..]), (0, &b"1\n2\n3\n"[..]));
        // As the server does when it goes back to a checkpoint: the old machine is dropped outside the lock.
        s.freeze();
        let mut new = back;
        let old = s.with(|m, c| {
            c.adopt(m, &mut new);
            std::mem::replace(m, new)
        });
        drop(old);
        s.thaw();
        drop(s.finish(t));
    };
    let fds = || std::fs::read_dir("/proc/self/fd").unwrap().count();
    (0..20).for_each(|_| once(&m));
    let (f0, d0, t) = (snowglob_flake::arena_stats().0, fds(), Instant::now());
    // Each on a thread of its own, as sessions are.
    for i in 0..n {
        std::thread::scope(|s| s.spawn(|| once(&m)).join().expect("a life"));
        if i % 1000 == 999 {
            eprintln!("{} lives, {} workers started, {} frames", i + 1, STATS.stubs.load(Relaxed), snowglob_flake::arena_stats().0);
        }
    }
    let (f1, d1) = (snowglob_flake::arena_stats().0, fds());
    println!(
        "{n} lives, {:.2} ms each: frames {f0} -> {f1}, descriptors {d0} -> {d1}, {} workers started",
        t.elapsed().as_secs_f64() * 1e3 / n as f64,
        STATS.stubs.load(Relaxed)
    );
    let ok = f1 <= f0 + 64 && d1 <= d0 + 64;
    println!("{}", if ok { "ok" } else { "WRONG" });
    std::process::exit(!ok as i32);
}
