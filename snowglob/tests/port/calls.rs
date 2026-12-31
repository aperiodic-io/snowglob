//! Compile with rustc --test. Only the call boundary, no worker or signal handling.
mod arch;
use arch::{Amd64, Arm64, Call, Registers};

fn exercise<R: Registers>(mut regs: R, nr: u64, args: [u64; 6]) {
    let entered = regs.call();
    assert_eq!(entered, Call { nr, args });
    let mut sibling = regs.clone();
    regs.finish((-4i64) as u64);
    assert_eq!(regs.result(), (-4i64) as u64);
    assert_eq!(sibling.call(), entered);
    sibling.finish(123);
    assert_eq!(sibling.result(), 123);
    assert_eq!(regs.result(), (-4i64) as u64);
    regs.restore(entered);
    assert_eq!(regs.call(), entered);
}

#[test]
fn the_first_argument_must_survive_an_interrupted_call() {
    for first in [0, u64::MAX, (-512i64) as u64, 1 << 60] {
        let args = [first, 11, 12, 13, 14, 15];
        let mut amd = Amd64::default();
        amd.0[17] = 9; // mmap
        amd.0[10..16].copy_from_slice(&args);
        exercise(amd, 9, args);
        let mut arm = Arm64::default();
        arm.0[8] = 222;
        arm.0[..6].copy_from_slice(&args);
        exercise(arm, 222, args);
    }
}

#[test]
fn completing_a_call_only_changes_the_result_slot() {
    let mut amd = Amd64(std::array::from_fn(|i| i as u64));
    let mut arm = Arm64(std::array::from_fn(|i| i as u64));
    amd.finish(42);
    arm.finish(42);
    assert_eq!(amd.0, std::array::from_fn(|i| if i == 17 { 42 } else { i as u64 }));
    assert_eq!(arm.0, std::array::from_fn(|i| if i == 0 { 42 } else { i as u64 }));
}
