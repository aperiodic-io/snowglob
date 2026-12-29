//! Small pieces of what a client talks to: hashes, comparisons of secrets, the clock, a lock.
use std::fmt::Write as _;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn unix_ns() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}
pub fn hex(b: &[u8]) -> String {
    b.iter().fold(String::with_capacity(b.len() * 2), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}
/// Constant-time equality for secrets of equal length.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    aws_lc_rs::constant_time::verify_slices_are_equal(a, b).is_ok()
}

/// HMAC-SHA256: only who has the key can make it, and it says nothing about the key.
pub fn hmac(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    use aws_lc_rs::hmac::{sign, Key, HMAC_SHA256};
    sign(&Key::new(HMAC_SHA256, key), data).as_ref().try_into().expect("32 bytes")
}
pub fn sha256(data: &[u8]) -> [u8; 32] {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, data).as_ref().try_into().expect("32 bytes")
}
/// Lock that survives a contained panic elsewhere: the data is only reached again by code that
/// re-validates it, and one crashed thread must not take the server down. The server's own is in its util; this crate needs no other.
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// One thread that panicked with a lock held must not take every later request down with it.
    #[test]
    fn a_lock_outlives_a_panic() {
        let m = std::sync::Arc::new(Mutex::new(1));
        let n = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = n.lock().unwrap();
            panic!("on purpose");
        })
        .join();
        assert!(m.is_poisoned());
        *lock(&m) += 1;
        assert_eq!(*lock(&m), 2);
    }
}
