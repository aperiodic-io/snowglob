//! pk output ROOT CPUS: small writes to a command's output: nothing lost, nothing in another order, soon there, and what one costs.
use crate::*;

/// What a command wrote, in order of arrival: descriptor and bytes; and its status.
fn all(s: &Smp, argv: &[&str]) -> (Vec<(u32, Vec<u8>)>, i32, f64) {
    let lose = std::env::var("PK_LOSE").is_ok();
    let t = Instant::now();
    let pid = s.with(|m, _| m.spawn(spec(&argv.iter().map(|a| a.to_string()).collect::<Vec<_>>(), 0))).expect("spawn");
    let (mut out, mut st, mut n) = (vec![], -1, 0);
    s.drive(|_, e| match e {
        Event::Output { pid: p, fd, data } if *p == pid => {
            n += 1;
            if !(lose && n == 2) {
                out.push((*fd, data.clone()));
            }
            false
        }
        Event::Exit { pid: p, status, .. } if *p == pid => {
            st = *status;
            true
        }
        _ => false,
    });
    (out, st, t.elapsed().as_secs_f64() * 1e3)
}
fn letters(from: usize, b: &[u8]) -> bool {
    b.iter().enumerate().all(|(i, &c)| c == b'a' + ((from + i) % 26) as u8)
}

/// How long this host lets a thread wait for the answer of another one that works for 100 us, beside `spin` that never sleep: 95 of 100 times
/// within so many ms. No code of ours is in the way, so a fault of ours can't raise the limit.
fn host_late(spin: usize) -> f64 {
    let halt = std::sync::atomic::AtomicBool::new(false);
    let ((ask, asked), (tell, told)) = (std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel());
    std::thread::scope(|s| {
        for _ in 0..spin {
            s.spawn(|| {
                while !halt.load(Relaxed) {
                    std::hint::spin_loop()
                }
            });
        }
        s.spawn(move || {
            for () in asked {
                let t = Instant::now();
                while t.elapsed() < Duration::from_micros(100) {}
                tell.send(()).unwrap();
            }
        });
        let mut ms: Vec<f64> = (0..200)
            .map(|i| {
                std::thread::sleep(Duration::from_micros(i % 7 * 300));
                let t = Instant::now();
                ask.send(()).unwrap();
                told.recv().unwrap();
                t.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        drop(ask);
        halt.store(true, Relaxed);
        ms.sort_by(f64::total_cmp);
        ms[190]
    })
}
pub fn output(root: &str, n: usize) {
    native::NCPU.store(n as u64, Relaxed);
    let (s, t) = smp(image(root), n);
    watch(&s, 60);
    let mut bad = 0;
    let mut say = |ok: bool, what: String| {
        println!("{} {what}", if ok { "ok" } else { "WRONG" });
        bad += !ok as i32;
    };
    // Both descriptors together are one row of letters.
    const N: usize = 200_000;
    let mut took = vec![];
    let mut right = true;
    let mut parts = 0;
    for _ in 0..3 {
        let (out, st, ms) = all(&s, &["bytes", "many", &N.to_string()]);
        let mut at = 0;
        for (fd, b) in &out {
            right &= letters(at, b) && (at..at + b.len()).all(|i| (i % 1000 == 999) == (*fd == 2));
            at += b.len();
        }
        right &= st == 0 && at == N;
        parts = out.len();
        took.push(ms * 1e3 / N as f64);
    }
    took.sort_by(f64::total_cmp);
    say(
        right,
        format!("many: {N} writes of one byte to two descriptors arrive once and in order, in {parts} parts; {:.1} us each", took[1]),
    );
    // Killed in the middle: all that was written before arrives, before the end is told.
    let (mut lost, mut sum) = (0, 0);
    for i in 0..40 {
        let (out, st, _) = all(&s, &["bytes", "die", &i.to_string()]);
        let one: Vec<u8> = out.iter().filter(|o| o.0 == 1).flat_map(|o| o.1.clone()).collect();
        let two: Vec<u8> = out.iter().filter(|o| o.0 == 2).flat_map(|o| o.1.clone()).collect();
        let want = String::from_utf8_lossy(&two).parse::<usize>().unwrap_or(usize::MAX - 1);
        // It may die between the write and the count.
        lost += !(st == 0 && letters(0, &one) && (one.len() == want || one.len() == want + 1)) as i32;
        sum += one.len();
    }
    say(lost == 0, format!("die: 40 writers killed after {sum} bytes, {lost} with output lost or out of order"));
    // A prompt without a newline, 100 us behind other output, alone and beside programs that never sleep.
    let args = |a: &str| spec(&["bytes", a].map(String::from), 0);
    for spin in [0, n.max(2) - 1] {
        let late = host_late(spin);
        let others: Vec<_> = (0..spin).map(|_| s.with(|m, _| m.spawn(args("spin"))).unwrap()).collect();
        let pid = s.with(|m, _| m.spawn(Spawn { stdin: Io::Pipe, ..args("ask") })).unwrap();
        let mut ms = vec![];
        for i in 0..200 {
            // Not always at the same distance from the last look.
            s.drive_for(i % 7 * 300_000, |_, _| false);
            let t = Instant::now();
            s.with(|m, _| m.write_stdin(pid, b"x"));
            let mut got = vec![];
            s.drive_for(2_000_000_000, |_, e| {
                if let Event::Output { pid: p, data, .. } = e {
                    if *p == pid {
                        got.extend_from_slice(data);
                    }
                }
                got.len() >= 2
            });
            ms.push(if got == b"ab" { t.elapsed().as_secs_f64() * 1e3 } else { 9999.0 });
        }
        ms.sort_by(f64::total_cmp);
        // Whether output is held back is judged against what this host needs for the same without us: other programs, ours or the host's, take
        // their turns there, too. Never as much as the 100 ms of the control. PK_STRICT: whether it is fast, on a host that has the CPUs.
        let strict = std::env::var("PK_STRICT").is_ok() && n > 1 && std::thread::available_parallelism().is_ok_and(|c| c.get() >= n);
        let limit = if strict { 5.0 } else { (50.0 + 10.0 * late).min(90.0) };
        say(
            ms[190] < limit,
            format!(
                "ask: a prompt beside {spin} busy programs after {:.2} ms, 95 of 100 within {:.2}, longest {:.2} (limit {limit:.1})",
                ms[100], ms[190], ms[199]
            ),
        );
        for p in others.into_iter().chain([pid]) {
            s.with(|m, _| m.kill(p as i32, 9)).ok();
        }
        s.drive_for(20_000_000, |_, _| false);
    }
    s.finish(t);
    std::process::exit((bad != 0) as i32);
}
