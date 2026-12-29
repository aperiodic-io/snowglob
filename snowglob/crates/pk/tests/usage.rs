//! What a person meets who starts pk without knowing it: words, no panic, and a status that a script can tell from a failed guest.
use std::process::Command;

fn pk(args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_pk")).args(args).output().unwrap();
    (o.status.code(), String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned())
}
#[test]
fn help_is_told() {
    for ask in ["--help", "-h", "help"] {
        let (st, said) = pk(&[ask]);
        assert!(st == Some(0) && said.contains("pk run ROOT CPUS -- "), "{ask}: {st:?} {said}");
    }
}
#[test]
fn what_makes_no_sense_is_refused() {
    let wrong: [&[&str]; 8] = [
        &[],
        &["no-such-thing"],
        &["run"],
        &["run", "/nowhere"],
        &["run", "/nowhere", "1"],
        &["run", "/nowhere", "1", "--"],
        &["run", "/nowhere", "many", "--", "true"],
        &["run", "--", "1", "true"],
    ];
    for args in wrong {
        let (st, said) = pk(args);
        assert!(st == Some(2) && said.contains("pk run ROOT CPUS -- "), "{args:?}: {st:?} {said}");
    }
}
