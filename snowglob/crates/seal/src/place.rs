//! Where in the pages that a confined process shares with us a word or some bytes may lie. The other side writes the numbers that
//! come here; the pages themselves are the engine's (`place.rs`, `Pages`), which asks before it touches anything.

/// Whether a whole, aligned word at `at` lies in pages of `len` bytes: one test for both ends and the alignment, as every stop comes
/// here some 40 times. `len` is a power of two of at least 8; a smaller one stops at the overflow check, never lets a word through.
#[inline]
pub fn has_word(at: usize, len: usize) -> bool {
    at & !(len - 8) == 0
}
/// Whether `n` bytes from `at` lie in pages of `len` bytes.
#[inline]
pub fn inside(at: usize, n: usize, len: usize) -> bool {
    at <= len && n <= len - at
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Of every size the engine uses and some larger: exactly the whole, aligned words below the end, and all byte ranges in it.
    #[test]
    fn words_and_bytes_are_where_they_are_said_to_be() {
        for shift in 3..=16 {
            let len = 1usize << shift;
            for at in (0..2 * len + 16).chain([usize::MAX, usize::MAX - 7, len.wrapping_neg()]) {
                assert_eq!(has_word(at, len), at % 8 == 0 && at as u128 + 8 <= len as u128, "{at} of {len}");
            }
        }
        for len in 0..40 {
            for at in (0..45).chain([usize::MAX]) {
                for n in (0..45).chain([usize::MAX]) {
                    assert_eq!(inside(at, n, len), at as u128 + n as u128 <= len as u128, "{n} at {at} of {len}");
                }
            }
        }
        assert!(std::panic::catch_unwind(|| has_word(0, 4)).is_err(), "pages smaller than a word let one through");
    }
}

/// Proofs with Kani, for all numbers: see verify/edges/README.md.
#[cfg(kani)]
mod proofs {
    use super::*;
    #[kani::proof]
    fn a_word_is_whole_and_inside() {
        let (at, shift): (usize, u32) = (kani::any(), kani::any());
        kani::assume((3..usize::BITS).contains(&shift));
        let len = 1usize << shift;
        assert!(has_word(at, len) == (at % 8 == 0 && at as u128 + 8 <= len as u128));
        kani::cover!(has_word(at, len) && at == len - 8);
    }
    #[kani::proof]
    fn bytes_are_inside() {
        let (at, n, len): (usize, usize, usize) = (kani::any(), kani::any(), kani::any());
        assert!(inside(at, n, len) == (at as u128 + n as u128 <= len as u128));
        kani::cover!(inside(at, n, len) && n > 0 && at + n == len);
    }
}
