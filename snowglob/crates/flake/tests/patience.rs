//! A thread that runs a guest waits at the memory limit for room, as long as it was given, before a page of an image counts as unreadable;
//! no other thread waits. In a file of its own, as the limit holds for the whole process.
#![cfg(feature = "native")]
use snowglob_flake::{cold, Frame, PAGE_SIZE};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct From;
impl cold::Source for From {
    fn read(&self, key: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
        to.fill(key as u8 | 1);
        true
    }
}
/// The limit is for the whole process: one test at a time.
static ALONE: Mutex<()> = Mutex::new(());
fn cold_pages(n: u64) -> Vec<Frame> {
    Frame::cold(&(Arc::new(From) as Arc<dyn cold::Source>), &(0..n).collect::<Vec<_>>())
}

/// Behind a front the limit grows in steps of 64 MiB as a tenant holds more: a burst of reads larger than a step got "a page of the image
/// could not be read" and the template was never made (30 December 2026). Now it waits, and once there is room the pages are read.
#[test]
fn a_burst_past_the_limit_waits_for_room() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    cold::set_patience(3000);
    let v = cold_pages(64);
    cold::set_most(snowglob_flake::resident());
    let t = Instant::now();
    let raise = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(300));
        cold::set_most(usize::MAX);
    });
    let read = {
        let _guest = cold::Guest::enter();
        v.iter().all(|f| unsafe { f.read() }.is_ok_and(|b| b[0] & 1 == 1))
    };
    raise.join().unwrap();
    let waited = t.elapsed();
    cold::set_patience(0);
    assert!(read, "pages past the limit were given up after {waited:?}, with room after 300 ms and 3 s of patience");
    assert!(waited >= Duration::from_millis(250), "the control: they waited, {waited:?}");
    assert!(!cold::take_full());
}
/// Patience ends: then the page is unreadable as before, and the thread knows that it was for memory.
#[test]
fn without_room_the_guest_gives_up_and_knows_why() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    cold::set_patience(200);
    let v = cold_pages(1);
    cold::set_most(0);
    let t = Instant::now();
    let r = {
        let _guest = cold::Guest::enter();
        unsafe { v[0].read() }.is_err()
    };
    let (waited, full) = (t.elapsed(), cold::take_full());
    cold::set_most(usize::MAX);
    cold::set_patience(0);
    assert!(r && full, "given up {r}, for memory {full}");
    assert!(waited >= Duration::from_millis(150) && waited < Duration::from_secs(2), "waited {waited:?} with 200 ms of patience");
    assert!(!cold::take_full(), "said once");
}
/// Others never wait: they may hold locks of more than one machine.
#[test]
fn only_a_guest_waits() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    cold::set_patience(3000);
    let v = cold_pages(1);
    cold::set_most(0);
    let t = Instant::now();
    let r = unsafe { v[0].read() }.is_err();
    let waited = t.elapsed();
    cold::set_most(usize::MAX);
    cold::set_patience(0);
    assert!(r && waited < Duration::from_millis(100), "a thread that runs no guest waited {waited:?}");
}
/// The control of the first test: without the wait (PK_NOREADWAIT=1), as before, it notices.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn giving_up_at_once_is_noticed() {
    let run = |fault: bool| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if fault {
            c.env("PK_NOREADWAIT", "1");
        }
        let out = c.args(["--exact", "a_burst_past_the_limit_waits_for_room"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status.success() && text.contains("1 passed"), text.contains("pages past the limit were given up"))
    };
    assert_eq!(run(false), (true, false), "without the fault");
    assert_eq!(run(true), (false, true), "with it");
}
/// Nor does another that wants the same page while a guest waits for room for it: it may hold locks of more than one machine, and
/// pages of an image are those of every machine of its template (review 3).
#[test]
fn review3_who_wants_the_page_a_guest_waits_for_does_not_wait() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    cold::set_patience(3000);
    let v = Arc::new(cold_pages(1));
    cold::set_most(0);
    let g = {
        let v = v.clone();
        std::thread::spawn(move || {
            let _guest = cold::Guest::enter();
            unsafe { v[0].read() }.is_err()
        })
    };
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    let r = unsafe { v[0].read() }.is_err();
    let waited = t.elapsed();
    let gave_up = g.join().unwrap();
    cold::set_most(usize::MAX);
    cold::set_patience(0);
    assert!(r && gave_up);
    assert!(waited < Duration::from_millis(500), "a thread that runs no guest waited {waited:?} for the page a guest waited for");
}
/// What a thread gave up before it runs a guest is not that guest's: a hub thread that read a page outside a machine, then is CPU 0
/// of one, told a later loss of that machine as one for memory (review 3).
#[test]
fn a_page_given_up_before_a_guest_runs_is_not_told_to_it() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let v = cold_pages(1);
    cold::set_most(0);
    let refused = unsafe { v[0].read() }.is_err();
    cold::set_most(usize::MAX);
    let told = {
        let _guest = cold::Guest::enter();
        cold::take_full()
    };
    assert!(refused, "at the limit, a page of an image is not read");
    assert!(!told, "a guest was told of a page given up before it ran");
}
