//! `pk crash ROOT`: CPUs crash with pages that they had given up. All of it is free once the machine is, and the thread that saw
//! the crash keeps nothing back. `PK_NOKEEP=1`, the control: it is lost.
use crate::*;
pub fn main(root: &str) {
    if std::env::var_os("PK_CRASH").is_none() {
        // Read once by our kernel.
        std::env::set_var("PK_CRASH", "40");
    }
    native::NCPU.store(4, Relaxed);
    std::panic::set_hook(Box::new(|_| ()));
    let m = image(root);
    let live = || snowglob_flake::arena_stats().0;
    let (mut seen, mut crashed, mut held) = (vec![], 0, 0);
    for _ in 0..12 {
        let (s, t) = smp(unsafe { crate::twin(&m) }, 4);
        s.with(|m, _| {
            m.spawn(spec(
                &["sh", "-c", "for i in 1 2 3; do while :; do dd if=/dev/zero of=/tmp/f$i bs=1M count=8; done & done 2>/dev/null; wait"]
                    .map(String::from),
                0,
            ))
        })
        .unwrap();
        crashed += std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.drive_for(20_000_000_000, |_, _| false))).is_err() as u32;
        // As a server would ask again.
        let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.with(|_, _| ())));
        held += (again.is_ok() || snowglob_flake::in_limbo()) as u32;
        t.into_iter().for_each(|t| _ = t.join());
        drop(s);
        std::thread::sleep(std::time::Duration::from_millis(150));
        // This thread runs nothing, and nobody else does: what it lets go of is free at once.
        let before = live();
        drop(snowglob_flake::Frame::zeroed());
        held += (live() > before) as u32;
        seen.push(live());
    }
    let more = seen[11].saturating_sub(seen[1]);
    let ok = crashed == 12 && held == 0 && more == 0;
    println!(
        "{} crash: {crashed} of 12 machines crashed, {held} times something was kept back, live pages after each {seen:?}",
        if ok { "ok" } else { "WRONG" }
    );
    std::process::exit(!ok as i32);
}
