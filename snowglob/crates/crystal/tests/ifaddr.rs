//! Addresses that the owner of a network gives it (`ifaddr.rs`): who may, how many, and that a stored machine and a copy keep
//! their own. What they are and do is compared with Linux in `abi.rs`.
mod common;
use common::*;
use snowglob_crystal::*;
use std::sync::atomic::AtomicBool;

/// Run until nothing is runnable, without skipping time; what it printed.
fn go(vm: &mut Vm) -> String {
    let mut out = String::new();
    loop {
        let r = vm.run(1 << 40, &AtomicBool::new(false));
        for e in vm.m.events() {
            if let Event::Output { data, .. } = e {
                out.push_str(&String::from_utf8(data).unwrap());
            }
        }
        if matches!(r, Run::Idle { .. }) {
            return out;
        }
    }
}
/// A copy of `m`, after the guest's next sleep.
fn later(m: &Machine) -> Vm {
    let mut v = Vm::new(unsafe { snowglob_flake::at_rest(|| m.clone()) });
    let t = v.m.now() + 6_000_000_000;
    v.m.advance_to(t);
    v
}

#[test]
fn who_may_give_addresses_and_who_keeps_them() {
    let Some(bin) = build("ifaddr_kept") else { return };
    let mut m = common::machine(&bin);
    let _ = std::fs::remove_file(bin);
    m.spawn(spawn(&["/t"])).unwrap();
    let mut a = Vm::new(m);
    // EPERM is 1.
    assert_eq!(
        go(&mut a),
        "first network 1 1\nanother user namespace 1\nunshare 0\nwithout the right 1\nin a namespace below 1\nadd 0\n\
         conf 0 n=2 last=lo:0 8.7.6.5\n"
    );
    let stored = reload(&a.m);
    let mut b = later(&stored);
    assert_eq!(go(&mut b), "conf 0 n=2 last=lo:0 8.7.6.5\nmove 0\nconf 0 n=2 last=lo:0 9.9.9.9\n");
    // A copy made before has the address as it was.
    let mut c = later(&a.m);
    assert_eq!(go(&mut c), "conf 0 n=2 last=lo:0 8.7.6.5\nmove 0\nconf 0 n=2 last=lo:0 9.9.9.9\n");
    // 64 with 127.0.0.1 and lo:0: ENOBUFS is 105.
    let mut d = later(&b.m);
    assert_eq!(go(&mut d), "added 62 then 105\nconf 0 n=64 last=lo:x61 8.7.5.61\n");
}
