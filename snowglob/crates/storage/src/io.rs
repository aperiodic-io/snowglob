//! What direct I/O needs.

/// Growable bytes at a 4096-byte aligned address, as direct I/O needs.
pub struct Buf {
    p: *mut u8,
    len: usize,
    cap: usize,
}
// SAFETY: owns its allocation.
unsafe impl Send for Buf {}
unsafe impl Sync for Buf {}
impl Buf {
    fn layout(cap: usize) -> std::alloc::Layout {
        std::alloc::Layout::from_size_align(cap, 4096).unwrap()
    }
    /// Panics if `n` bytes can't be had at all, as `Vec` does: none of it may wrap around.
    pub fn with_capacity(n: usize) -> Buf {
        let cap = n.max(4096).checked_next_multiple_of(4096).expect("capacity overflow");
        // SAFETY: non-zero size.
        let p = unsafe { std::alloc::alloc(Buf::layout(cap)) };
        if p.is_null() {
            std::alloc::handle_alloc_error(Buf::layout(cap));
        }
        Buf { p, len: 0, cap }
    }
    pub fn capacity(&self) -> usize {
        self.cap
    }
    pub fn clear(&mut self) {
        self.len = 0;
    }
    fn reserve(&mut self, n: usize) {
        let want = self.len.checked_add(n).expect("capacity overflow");
        if want > self.cap {
            let mut b = Buf::with_capacity(want.max(self.cap.saturating_mul(2)));
            b.extend(self);
            *self = b;
        }
    }
    pub fn extend(&mut self, d: &[u8]) {
        self.reserve(d.len());
        // SAFETY: just reserved; the regions belong to different objects.
        unsafe { std::ptr::copy_nonoverlapping(d.as_ptr(), self.p.add(self.len), d.len()) };
        self.len += d.len();
    }
    pub fn zeroes(&mut self, n: usize) {
        self.reserve(n);
        // SAFETY: just reserved.
        unsafe { std::ptr::write_bytes(self.p.add(self.len), 0, n) };
        self.len += n;
    }
    pub fn pad(&mut self, to: usize) {
        self.zeroes(self.len.next_multiple_of(to) - self.len);
    }
}
impl std::ops::Deref for Buf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: the first `len` bytes are initialised.
        unsafe { std::slice::from_raw_parts(self.p, self.len) }
    }
}
impl std::ops::DerefMut for Buf {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and unique.
        unsafe { std::slice::from_raw_parts_mut(self.p, self.len) }
    }
}
impl Drop for Buf {
    fn drop(&mut self) {
        // SAFETY: allocated with this layout.
        unsafe { std::alloc::dealloc(self.p, Buf::layout(self.cap)) }
    }
}

#[cfg(test)]
mod tests {
    use super::Buf;
    /// A size that can't be had is refused with a panic, as `Vec` does. Before, `len + n` wrapped around, nothing was reserved, and
    /// `zeroes` wrote past the end of the allocation (the process died with SIGSEGV).
    #[test]
    #[should_panic(expected = "capacity overflow")]
    fn a_size_that_wraps_around_is_refused() {
        let mut b = Buf::with_capacity(4096);
        b.extend(&[1]);
        b.zeroes(usize::MAX);
    }
    #[test]
    #[should_panic(expected = "capacity overflow")]
    fn a_capacity_that_wraps_around_is_refused() {
        Buf::with_capacity(usize::MAX - 10);
    }
    #[test]
    fn it_grows_and_keeps_what_it_has() {
        let mut b = Buf::with_capacity(1);
        b.extend(&[7; 5000]);
        b.zeroes(3);
        b.pad(4096);
        assert_eq!((b.len(), b[4999], b[5000], b.as_ptr() as usize % 4096), (8192, 7, 0, 0));
    }
}
