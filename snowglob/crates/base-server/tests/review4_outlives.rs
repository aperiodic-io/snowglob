//! Review of pull request 101: a helper taken over by a hostile archive runs after its own walls
//! (`sandbox::pull::confine_helper`). DESIGN.md says it is gone when it answers, fails or is killed,
//! and the starter kills it by its number alone. Nothing stops it from starting a process of its
//! own first: no seccomp filter, no PR_SET_PDEATHSIG, no process group, no RLIMIT_NPROC. That
//! process keeps the helper's rights: the page file's directory written (where the next image's
//! page file appears) and any address reached.
//! The test does what the starter does (`pull::end`) and must find nothing alive.
//!
//! Changed in the repair: the child is put in a group of its own, as the starter's `spawn_one` does,
//! and ended by the starter's own `pull::end` rather than by a copy of what it did. A helper that
//! its filter ends at the fork has left nothing either. The control (`SNOWGLOB_PULL_OUTLIVE=1`, in a
//! build with the feature `hostile` only, `review4_outlives_control.rs`) takes the filter and the end
//! of the group away, and must find the process of the helper alive.
#[path = "review4/outlives.rs"]
mod outlives;

#[test]
fn nothing_of_a_killed_helper_runs_on() {
    let (alive, after, later, reached) = outlives::left_of_a_helper("walled");
    assert!(
        !alive && later == after,
        "a process of the killed helper runs on (alive {alive}), writes in the page files' directory ({after} -> {later} files), and reaches 127.0.0.1 ({reached})"
    );
}
