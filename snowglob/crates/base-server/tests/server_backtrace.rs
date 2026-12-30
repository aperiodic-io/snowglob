//! End-to-end tests against a real server process running the scripted guest, on one subject:
//! a panic in the confined server prints named frames of its own code in the log.
//! What all of them share is in serving/mod.rs. Until December 2026 they were one file, tests/server.rs.
#[allow(dead_code, unused_imports)]
mod serving;
use serving::*;

/// Start the confined server with `RUST_BACKTRACE=1` and the switch that makes it panic on an
/// exec request, ask for one, and say whether the log holds a named frame of the server's own code.
/// `no_prime` sets the control switch that takes the fix away: the symbols are not resolved
/// before the walls go up, and the same panic must print no frames.
fn panic_log_has_server_frames(name: &str, no_prime: bool) -> bool {
    let s = Server::new_with(name, "delta", |c| {
        c.env("RUST_BACKTRACE", "1").env("SNOWGLOB_PANIC_SERVER", "1");
        if no_prime {
            c.env("SNOWGLOB_NO_PRIME", "1");
        }
    });
    // The server is confined by now. An exec request panics it; the connection breaks.
    let _ = exec(&mut s.client(), "a", "echo x");
    // Until the panic and its backtrace are in the log: the frames, or the note that ends a backtrace without them. Without
    // the panic in the log, a control that finds no frame would prove nothing.
    let done = |log: &str| log.contains("snowglob_base_server") || log.contains("RUST_BACKTRACE=full");
    let t = Instant::now();
    let mut log = log_of(&s.dir);
    while !(log.contains("panicked at") && done(&log)) {
        assert!(t.elapsed() < Duration::from_secs(20), "{name}: no panic with a backtrace in the log after 20 s:\n{log}");
        std::thread::sleep(Duration::from_millis(50));
        log = log_of(&s.dir);
    }
    // A named frame of the server's own code: the crate's name in a backtrace line.
    log.contains("snowglob_base_server")
}

/// A panic in the confined server prints named frames of its own code when `RUST_BACKTRACE` is
/// set: the symbols were resolved before the walls went up, by `glint::prime_backtrace`.
/// The control, with the fix switched off (SNOWGLOB_NO_PRIME=1), finds none: the symbols are
/// not resolved before confinement, the open of /proc/self/exe is refused, and the same panic
/// prints only the note about `RUST_BACKTRACE=full`. A control that found a frame would prove
/// nothing.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "needs the feature hostile: check.sh, step controls")]
fn a_panic_behind_the_walls_prints_named_frames() {
    assert!(panic_log_has_server_frames("bt-fix", false), "with the fix: no named frame of the server in the log");
    assert!(!panic_log_has_server_frames("bt-control", true), "the control found a named frame: the test proves nothing");
}
