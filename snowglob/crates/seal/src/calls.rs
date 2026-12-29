//! What a worker says about a batch of commands it refused: how many were left undone, of which the first is the one refused.

/// Which of `all` commands the host refused, when `left` of them, a word of the other side, were not done.
pub fn failed(left: u64, all: usize) -> usize {
    all - (left as usize).min(all)
}
/// Proofs with Kani, for all values: see verify/edges/README.md.
#[cfg(kani)]
mod proofs {
    use super::*;
    #[kani::proof]
    fn a_refused_command_is_one_of_ours() {
        let (left, all): (u64, usize) = (kani::any(), kani::any());
        // `left` were not done, so the first that was not is the one after those that were.
        let done = failed(left, all);
        assert!(done <= all && if left <= all as u64 { done as u64 + left == all as u64 } else { done == 0 });
        kani::cover!(left > all as u64);
    }
}
