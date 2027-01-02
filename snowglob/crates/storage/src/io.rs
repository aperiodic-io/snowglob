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
        // The controls of scripts/miri.sh: PK_BUFEMPTY and PK_BUFHALF (`planted`).
        let cap = n.max(if planted::empty() { 0 } else { 4096 }).checked_next_multiple_of(4096).expect("capacity overflow");
        // SAFETY: non-zero size.
        let p = unsafe { std::alloc::alloc(Buf::layout(cap)) };
        if p.is_null() {
            std::alloc::handle_alloc_error(Buf::layout(cap));
        }
        Buf { p, len: 0, cap: if planted::half() { cap / 2 } else { cap } }
    }
    pub fn capacity(&self) -> usize {
        self.cap
    }
    pub fn clear(&mut self) {
        self.len = 0;
    }
    fn reserve(&mut self, n: usize) {
        let want = self.len.checked_add(n).expect("capacity overflow");
        // The control PK_BUFSHORT (`planted`).
        if want > self.cap && !planted::short() {
            let mut b = Buf::with_capacity(want.max(self.cap.saturating_mul(2)));
            b.extend(self);
            // The control PK_BUFTWICE (`planted`): for a moment a second buffer owns the new allocation, and gives it back.
            if planted::twice() {
                drop(Buf { p: b.p, len: 0, cap: b.cap });
            }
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
        // The control PK_BUFUNWRITTEN (`planted`).
        self.len += n + (planted::unwritten() && self.len + n < self.cap) as usize;
    }
    pub fn pad(&mut self, to: usize) {
        self.zeroes(self.len.next_multiple_of(to) - self.len);
    }
}
/// The faults planted for the controls of scripts/miri.sh, which Miri must find as undefined behaviour here (`shared::fault`).
mod planted {
    use crate::shared::fault;
    use std::sync::OnceLock;
    /// PK_BUFEMPTY: no bytes at all are asked for an empty buffer.
    pub fn empty() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        fault("PK_BUFEMPTY", &ON)
    }
    /// PK_BUFHALF: half of what was allocated is remembered, so that the layout given back is not the one allocated.
    pub fn half() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        fault("PK_BUFHALF", &ON)
    }
    /// PK_BUFSHORT: it never grows.
    pub fn short() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        fault("PK_BUFSHORT", &ON)
    }
    /// PK_BUFTWICE: two buffers own one allocation.
    pub fn twice() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        fault("PK_BUFTWICE", &ON)
    }
    /// PK_BUFRACY: a read through `&self` writes, too.
    pub fn racy() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        fault("PK_BUFRACY", &ON)
    }
    /// PK_BUFUNWRITTEN: one byte more is shown than was written, where there is room.
    pub fn unwritten() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        fault("PK_BUFUNWRITTEN", &ON)
    }
}
impl std::ops::Deref for Buf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // Planted for the control PK_BUFRACY (`planted`): a write through `&self`, which `Sync` says never happens. Undefined
        // behaviour on purpose when two threads read at once; only in builds with the feature hostile, and only with the switch.
        if planted::racy() && self.len > 0 {
            // SAFETY: none; this is the fault.
            unsafe { self.p.write_volatile(self.p.read_volatile()) };
        }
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
    /// A buffer asked for no bytes still has its page: an allocation of none is undefined behaviour (the control PK_BUFEMPTY).
    #[test]
    fn an_empty_buffer_has_a_page() {
        let mut b = Buf::with_capacity(0);
        b.extend(&[3]);
        assert_eq!((b.capacity(), &b[..]), (4096, &[3][..]));
    }
    /// Zeroes past what it has make it grow, as `extend` does (the control PK_BUFSHORT: they are written past the end).
    #[test]
    fn zeroes_make_it_grow() {
        let mut b = Buf::with_capacity(1);
        b.zeroes(5000);
        assert!(b.capacity() >= 5000 && b.len() == 5000);
    }
    /// Every byte it shows was written, read through `deref` (the control PK_BUFUNWRITTEN: one that was not is read).
    #[test]
    fn what_it_shows_was_written() {
        let mut b = Buf::with_capacity(1);
        b.extend(&[1, 2, 3]);
        b.zeroes(2);
        assert_eq!(b.iter().map(|&x| x as u32).sum::<u32>() + b.len() as u32, 11);
    }
    /// The same through `deref_mut`.
    #[test]
    fn what_it_shows_can_be_changed() {
        let mut b = Buf::with_capacity(1);
        b.extend(&[1, 2, 3]);
        b.zeroes(2);
        b.iter_mut().for_each(|x| *x = x.wrapping_add(1));
        b.extend(&[9]);
        assert_eq!(&b[..], &[2, 3, 4, 1, 1, 9]);
    }
    /// A buffer made here goes to another thread (`Send`), is read there by two threads at once (`Sync`), and is given back there.
    /// Under Miri (scripts/miri.sh), whose controls PK_BUFTWICE (two buffers own one allocation) and PK_BUFRACY (a read through `&self`
    /// writes) must be found.
    #[test]
    fn it_goes_to_another_thread_and_is_read_by_two() {
        let mut b = Buf::with_capacity(1);
        b.extend(&[5; 5000]);
        let sum = std::thread::spawn(move || {
            let b = std::sync::Arc::new(b);
            let read = |b: std::sync::Arc<Buf>| move || b.iter().map(|&x| x as u64).sum::<u64>();
            let (one, two) = (std::thread::spawn(read(b.clone())), std::thread::spawn(read(b.clone())));
            one.join().unwrap() + two.join().unwrap()
        });
        assert_eq!(sum.join().unwrap(), 50_000);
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
