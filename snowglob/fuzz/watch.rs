//! The deadline per input. A decoder that loops doesn't come back to say so, so another thread watches: where no
//! input was finished for `DEADLINE`, it names the last one and ends the process. The seeds are fixed, so the same
//! input comes again.
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

/// Far above what any input takes on a loaded machine.
const DEADLINE: Duration = Duration::from_secs(20);

pub struct Watch(Arc<AtomicU64>);

impl Watch {
    pub fn new(what: &'static str) -> Self {
        let done = Arc::new(AtomicU64::new(0));
        let seen = Arc::downgrade(&done);
        std::thread::spawn(move || {
            let step = Duration::from_millis(500);
            let (mut last, mut still) = (0, Duration::ZERO);
            // Ends with the target: its `Watch` is dropped.
            while let Some(now) = seen.upgrade().map(|n| n.load(Relaxed)) {
                still = if now == last { still + step } else { Duration::ZERO };
                last = now;
                if still >= DEADLINE {
                    // Not `eprintln!`, which the test harness keeps to itself.
                    let _ = writeln!(std::io::stderr(), "{what}: input {} took more than {DEADLINE:?}", last + 1);
                    std::process::exit(101);
                }
                std::thread::sleep(step);
            }
        });
        Watch(done)
    }

    /// One input is finished.
    pub fn done(&self) {
        self.0.fetch_add(1, Relaxed);
    }
}
