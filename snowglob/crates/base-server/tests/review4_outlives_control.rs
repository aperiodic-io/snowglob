//! The control of review4_outlives.rs: `SNOWGLOB_PULL_OUTLIVE=1` takes the helper's filter and the end of its group away, in a build
//! with the feature `hostile` only (`snowglob_flake::switch`), and the same helper must leave a process behind. A file of its own, so that
//! its switch is seen by no other test: `cargo test -p snowglob-base-server --features hostile --test review4_outlives_control`.
#[path = "review4/outlives.rs"]
mod outlives;

#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs --features hostile: a control, which opens snowglob_flake::switch")]
fn without_its_walls_a_process_of_the_helper_runs_on() {
    std::env::set_var("SNOWGLOB_PULL_OUTLIVE", "1");
    let (alive, after, later, _) = outlives::left_of_a_helper("control");
    assert!(alive && later > after, "the control: without the walls a process of the helper outlives it ({alive}, {after} -> {later})");
}
