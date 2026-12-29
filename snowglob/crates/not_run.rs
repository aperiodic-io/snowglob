//! For tests that find out only while they run that something is missing. The test harness can't take back a test, so it counts them
//! as passed: `scripts/check.sh full` therefore looks for these lines and fails. Where it is known before (a variable that has to be
//! set), use `#[ignore = "needs VARIABLE=... "]` instead, and add the variable to the step `images`.
//!
//! In a test: `#[path = "../../not_run.rs"] mod not_run;`
#![allow(dead_code)]

/// Nothing, or not all, was tested, because `why`: a tool, a right, a file is missing here.
#[track_caller]
pub fn not_run(why: &str) {
    say("NOT RUN", why, std::panic::Location::caller().file())
}

/// There is nothing to test here, on purpose: `why`.
#[track_caller]
pub fn does_not_apply(why: &str) {
    say("does not apply", why, std::panic::Location::caller().file())
}

/// Straight to the terminal: the harness hides what tests print that pass. One write, so that lines stay whole.
fn say(what: &str, why: &str, file: &str) {
    let t = std::thread::current();
    let line = format!("\n{what}: {file}: {}: {why}\n", t.name().unwrap_or("?"));
    let _ = std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes());
}
