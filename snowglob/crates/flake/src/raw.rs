//! Copies of memory that a guest may write at the same moment. A `&[u8]` over it, or `copy_nonoverlapping`, would promise the
//! compiler that nobody does: it could read twice and act on two different answers. One instruction that the compiler can't look
//! into makes no such promise. As fast as `memcpy` for a page, and for a few bytes.

/// Each byte is read once and written once. What others write meanwhile is in the copy or not, byte by byte.
///
/// # Safety
/// `n` bytes at `src` can be read and `n` bytes at `dst` written. Where they overlap, it is not said what is there afterwards.
#[inline]
pub unsafe fn copy(src: *const u8, dst: *mut u8, n: usize) {
    #[cfg(all(target_arch = "x86_64", not(any(miri, kani))))]
    std::arch::asm!("rep movsb", inout("rcx") n => _, inout("rsi") src => _, inout("rdi") dst => _, options(nostack, preserves_flags));
    // For Miri, atomic accesses through the raw pointers themselves: an `&AtomicU8` made from `src` would ask for the right to write,
    // which a pointer made from a `&[u8]` does not have (Stacked Borrows refuses it), though the instruction above only reads there.
    #[cfg(miri)]
    for i in 0..n {
        use std::intrinsics::{atomic_load, atomic_store, AtomicOrdering::Relaxed};
        atomic_store::<u8, { Relaxed }, false>(dst.add(i), atomic_load::<u8, { Relaxed }, false>(src.add(i)));
    }
    #[cfg(all(not(miri), any(kani, not(target_arch = "x86_64"))))]
    for i in 0..n {
        use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
        (*dst.add(i).cast::<AtomicU8>()).store((*src.add(i).cast_mut().cast::<AtomicU8>()).load(Relaxed), Relaxed);
    }
}
/// `n` zeroes at `dst`, likewise.
///
/// # Safety
/// `n` bytes at `dst` can be written.
#[inline]
pub unsafe fn clear(dst: *mut u8, n: usize) {
    #[cfg(all(target_arch = "x86_64", not(any(miri, kani))))]
    std::arch::asm!("rep stosb", inout("rcx") n => _, inout("rdi") dst => _, in("al") 0u8, options(nostack, preserves_flags));
    #[cfg(not(all(target_arch = "x86_64", not(any(miri, kani)))))]
    for i in 0..n {
        (*dst.add(i).cast::<std::sync::atomic::AtomicU8>()).store(0, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use crate::{Frame, PageMap};
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    /// A guest, as far as the compiler knows.
    struct Page(*mut u8);
    // SAFETY: only used for atomic stores.
    unsafe impl Send for Page {}
    fn beside(p: *mut u8, f: impl FnOnce()) {
        let (p, stop) = (Page(p), AtomicU8::new(0));
        std::thread::scope(|t| {
            let stop = &stop;
            t.spawn(move || {
                let p = p;
                let mut k = 0u8;
                while stop.load(Relaxed) == 0 {
                    k = k.wrapping_add(1);
                    // SAFETY: the frame lives longer than this thread.
                    (0..8).for_each(|i| unsafe { (*p.0.add(i * 500).cast::<AtomicU8>()).store(k, Relaxed) });
                    std::thread::yield_now();
                }
            });
            f();
            stop.store(1, Relaxed);
        });
    }
    /// All that our kernel does with a page while the guest writes it. For Miri, which sees a race where `bytes` or `make_mut` is used instead.
    #[test]
    fn a_page_that_a_guest_writes() {
        let mut m = PageMap::new();
        let p = m.own_ptr(7).unwrap();
        beside(p, || {
            let shared = m.clone();
            let mut b = [0u8; 100];
            // SAFETY: live pages, and memory of our own.
            unsafe {
                super::copy(m.get(7).unwrap().ptr(), b.as_mut_ptr(), 100);
                super::copy(b.as_ptr(), p.add(100), 100);
                super::clear(p.add(2100), 100);
            }
            let f: Frame = shared.get(7).unwrap().copy().unwrap();
            assert_eq!(unsafe { f.bytes() }[499], 0);
            // Shared with a copy: writing moves the page, and the guest still writes the old one.
            assert_ne!(m.own_ptr(7).unwrap(), p);
            assert_eq!(shared.get(7).unwrap().ptr(), p);
        });
    }
}
