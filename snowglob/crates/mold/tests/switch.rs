//! `SNOWGLOB_OCI_NOCHECK=1` takes away every check of what the image helper answers: it is the control of the tests in `helper_control.rs`.
//! A program that is given to anybody must not listen to it, so it is read through the one door for such switches, `snowglob_flake::switch`,
//! which is shut without the feature `hostile`. Outside a review of pull request 101, C1: the shipped server read it from its environment.
use snowglob_mold::remote::{self, Answer, Bounds, Reply};

#[cfg(not(feature = "hostile"))]
#[test]
fn the_switch_that_takes_the_checks_away_is_shut_in_the_product() {
    std::env::set_var("SNOWGLOB_OCI_NOCHECK", "1");
    let dir = std::env::temp_dir().join(format!("snowglob-mold-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let a = Answer {
        name: "../x".into(),
        reference: "example.com/a:b".into(),
        digest: String::new(),
        ref_digest: String::new(),
        config_digest: String::new(),
        compressed_bytes: 0,
        ignored_xattrs: 0,
        config: Vec::new(),
        pages: Vec::new(),
        meta: Vec::new(),
    };
    let r = remote::adopt(Reply::Image(a), &Bounds::of(&snowglob_mold::PullRequest::new("x"), 0), &dir, "0f1e2d3c4b5a69788796a5b4c3d2e1f0");
    let _ = std::fs::remove_dir_all(&dir);
    let said = r.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(said.contains("named the file"), "the name the helper chose was not checked, so the switch was heard: {said}");
}
