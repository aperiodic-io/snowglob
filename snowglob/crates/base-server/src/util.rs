//! Small pieces: JSON values, CRC-32C, hashes, clocks, randomness and a fast reply channel.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::*};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

pub fn since_ns(t: Instant) -> u64 {
    t.elapsed().as_nanos() as u64
}
pub use snowglob_storage::shared::{crc32c, lock, page_sum, random, spin_budget};

// ---- JSON: crates/base-edge ----

pub use snowglob_base_edge::json::J;
pub use snowglob_base_edge::util::{ct_eq, hex, hmac, sha256, unix_ns};

// ---- reply channel ----

/// Single-consumer queue whose receiver spins briefly before sleeping, because most replies from a
/// machine arrive within a few tens of microseconds.
pub struct Chan<T> {
    q: Mutex<VecDeque<T>>,
    cv: Condvar,
    n: AtomicU32,
}
impl<T> Default for Chan<T> {
    fn default() -> Self {
        Chan { q: Mutex::default(), cv: Condvar::new(), n: AtomicU32::new(0) }
    }
}
impl<T> Chan<T> {
    pub fn send(&self, v: T) {
        let mut q = lock(&self.q);
        q.push_back(v);
        // Under the lock: `recv` counts it off under the lock too, and so never before it was counted on.
        self.n.fetch_add(1, Release);
        drop(q);
        self.cv.notify_one();
    }
    pub fn recv(&self, timeout: Duration) -> Option<T> {
        let t0 = Instant::now();
        while self.n.load(Acquire) == 0 && t0.elapsed() < spin_budget() {
            std::hint::spin_loop();
        }
        let mut g = lock(&self.q);
        loop {
            if let Some(v) = g.pop_front() {
                self.n.fetch_sub(1, Relaxed);
                return Some(v);
            }
            let left = timeout.checked_sub(t0.elapsed())?;
            g = self.cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// Do `f` on up to `n` threads with this name and wait for them: the host may have fewer to give. An error if it has none; the caller cannot
/// do it instead, as `f` may confine its thread for good.
pub fn crew(name: &str, n: usize, f: impl Fn(usize) + Sync) -> std::io::Result<()> {
    let f = &f;
    std::thread::scope(|s| {
        let mut r = Ok(());
        let started = (0..n).filter(|&i| {
            let t = std::thread::Builder::new().name(name.into()).spawn_scoped(s, move || f(i));
            t.map_err(|e| r = Err(e)).is_ok()
        });
        if started.count() > 0 {
            Ok(())
        } else {
            r
        }
    })
}

/// Return what the C library holds of freed memory to the host. By itself it returns only the end of a heap: output that waited
/// for a slow client in many small pieces, once freed, would stay ours for good, up to hundreds of MiB.
/// The nodes of page maps go as well: a machine with 60,000 files leaves 15 MiB of them.
pub fn give_back() {
    snowglob_flake::give_back_nodes();
    // SAFETY: a call that only looks at the allocator's own lists.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The count of a channel says how many wait; one that is taken is counted off after it was counted on, never before, or the count
    /// is for a moment four thousand million and whoever looks at it thinks there is something.
    #[test]
    fn a_channel_never_counts_below_nothing() {
        let c = Chan::<u32>::default();
        let (below, stop) = (AtomicU32::new(0), std::sync::atomic::AtomicBool::new(false));
        std::thread::scope(|s| {
            let ends: Vec<_> = (0..3)
                .flat_map(|_| {
                    [
                        s.spawn(|| (0..100_000).for_each(|i| c.send(i))),
                        s.spawn(|| (0..100_000).for_each(|_| _ = c.recv(Duration::from_secs(5)).unwrap())),
                    ]
                })
                .collect();
            s.spawn(|| {
                while !stop.load(Relaxed) {
                    below.fetch_add((c.n.load(Relaxed) > 1 << 31) as u32, Relaxed);
                }
            });
            ends.into_iter().for_each(|e| e.join().unwrap());
            stop.store(true, Relaxed);
        });
        assert_eq!((below.load(Relaxed), c.n.load(Relaxed)), (0, 0), "seen below nothing, and the count at the end");
    }
    #[test]
    fn hashes() {
        assert_eq!(hex(&sha256(b"abc"))[..16], *"ba7816bf8f01cfea");
        for n in [0, 55, 56, 63, 64, 65, 119, 120] {
            assert_ne!(sha256(&vec![1; n]), sha256(&vec![1; n + 1]));
        }
        assert_eq!(hex(&sha256(&[b'a'; 64]))[..16], *"ffe054fe7ae0cb6d");
        assert_eq!(hex(&sha256(&[b'a'; 56]))[..16], *"b35439a4ac6f0948");
        // RFC 4231, case 1: a key that is shorter than a block ends in zeros.
        let mut k = [0; 32];
        k[..20].fill(0x0b);
        assert_eq!(hex(&hmac(&k, b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    }
    /// Output for a client that does not read waits in small pieces. Freed, they must not stay ours: a server that runs for
    /// days would hold the most it ever needed.
    #[test]
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    fn freed_memory_goes_back_to_the_host() {
        // A process of its own: other tests allocate meanwhile.
        const MARK: &str = "SNOWGLOB_TEST_GIVE_BACK";
        if std::env::var_os(MARK).is_none() {
            let me = std::thread::current().name().unwrap().to_string();
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            let o = c.args(["--exact", &me, "--nocapture"]).env(MARK, "1").output().unwrap();
            assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            // What it says it could not show, where check.sh reads it.
            let _ = std::io::Write::write_all(&mut std::io::stderr(), &o.stderr);
            return;
        }
        let anon = || {
            let s = std::fs::read_to_string("/proc/self/status").unwrap();
            let l = s.lines().find(|l| l.starts_with("RssAnon")).unwrap();
            l.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
        };
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (done, freed) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let small: Vec<Vec<u8>> = (0..50_000).map(|_| vec![1; 4096]).collect();
            // Something in use above them, as there always is.
            let last = vec![1u8; 4096];
            drop(small);
            done.send(()).unwrap();
            let _ = rx.recv();
            drop(last);
        });
        freed.recv().unwrap();
        let held = anon();
        // glibc 2.43 (Ubuntu 26.04) gives these back by itself when they are freed in a thread's heap; 2.39 keeps them. Then
        // what the call adds can't be seen here, but that the memory goes back still can.
        if held <= 150 {
            crate::not_run::does_not_apply(&format!("the control: this C library gave back all but {held} MiB by itself"));
        }
        let t0 = std::time::Instant::now();
        give_back();
        let (now, took) = (anon(), t0.elapsed());
        println!("{held} MiB, then {now}, in {took:?}");
        assert!(now < 30, "{now} of {held} MiB are still there");
        drop(tx);
        t.join().unwrap();
    }
}
