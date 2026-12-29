//! What is on its way back to the host is not in use. Counted as such, some 16 MiB for a moment, it could push a server that is near its
//! limit over it, and a machine that wants a page of its image just then would be lost. In a file of its own: it counts the whole process' frames.
#![cfg(feature = "native")]
use snowglob_flake::{held, resident, trim_all, Frame};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

#[test]
fn what_goes_back_to_the_host_is_not_in_use() {
    // How many there are while a trim runs, 0 between two of them; `END` at the end.
    static NOW: AtomicUsize = AtomicUsize::new(0);
    const END: usize = usize::MAX;
    let watch = std::thread::spawn(|| {
        let (mut more, mut looks) = (0, 0u64);
        loop {
            let now = NOW.load(SeqCst);
            if now == END {
                return (more, looks);
            }
            // Nor does it belong to another tenant: here all is nobody's. A budget would refuse memory for it.
            let is = if looks % 2 == 0 { resident() } else { now.saturating_add(held(5).2) };
            if now != 0 && NOW.load(SeqCst) == now {
                (more, looks) = (more.max(is.saturating_sub(now)), looks + 1);
            }
        }
    });
    for round in 0..60 {
        let all: Vec<_> = (0..20_000).map(|_| Frame::zeroed()).collect();
        // Every other time some stay, all over: whole words go in one round, runs of cells in the next.
        let some: Vec<_> = all.into_iter().enumerate().filter(|(i, _)| i % if round % 2 == 0 { 32 } else { 10_000 } == 0).collect();
        NOW.store(resident(), SeqCst);
        trim_all(0, usize::MAX);
        NOW.store(0, SeqCst);
        drop(some);
    }
    NOW.store(END, SeqCst);
    let (more, looks) = watch.join().unwrap();
    assert!(looks > 100, "looked {looks} times");
    assert_eq!(more, 0, "frames too many");
}
