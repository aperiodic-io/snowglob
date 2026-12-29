//! Review of pull request 101: `pull::one` gives the link to the helper a read timeout of the time
//! that is left, but that bounds each `read`, not the answer. A helper that sends a byte now and
//! then holds the pull, and the one lock on the starter that every pull of the server waits for,
//! for as long as it likes. The deadline of the pull (here 2 s) must end it.
use snowglob_base_server::pull;
use snowglob_mold::remote::{Bounds, Job};
use std::path::Path;
use std::time::{Duration, Instant};

#[test]
fn a_helper_that_answers_a_byte_at_a_time_is_ended_at_the_deadline() {
    let dir = std::env::temp_dir().join(format!("snowglob-review4-trickle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("unpack")).unwrap();
    let prog = dir.join("trickle");
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/review4/trickle.c");
    let ok = std::process::Command::new("cc").args(["-static", "-O1", "-o"]).arg(&prog).arg(&src).status().unwrap();
    assert!(ok.success(), "cc -static");
    pull::start_with(&prog, &dir, false).expect("a starter");
    let mut req = snowglob_mold::PullRequest::new("example.com/a/b:t");
    req.timeout = Some(Duration::from_secs(2));
    let b = Bounds::of(&req, 1 << 30);
    let job = Job::new(req, dir.join("unpack"), "0123456789abcdef0123456789abcdef".into());
    let t0 = Instant::now();
    let r = pull::fetch(job.clone(), &b, Some(Duration::from_secs(2)));
    let took = t0.elapsed();
    assert!(r.is_err());
    assert!(took < Duration::from_secs(10), "a pull with a deadline of 2 s took {took:?}: {:?}", r.err().map(|e| e.to_string()));
    // Nobody waits behind such a helper longer than their own deadline: one pull holds the starter for 5 s, the next may wait 1 s.
    let (j, bb) = (job.clone(), b.clone());
    let first = std::thread::spawn(move || pull::fetch(j, &bb, Some(Duration::from_secs(5))));
    std::thread::sleep(Duration::from_millis(300));
    let t1 = Instant::now();
    let second = pull::fetch(job, &b, Some(Duration::from_secs(1)));
    let waited = t1.elapsed();
    let _ = first.join();
    let _ = std::fs::remove_dir_all(&dir);
    let said = second.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(waited < Duration::from_secs(3), "a pull of 1 s waited {waited:?} behind a slow one: {said}");
    assert!(said.contains("the time for the pull is over"), "{said}");
}
