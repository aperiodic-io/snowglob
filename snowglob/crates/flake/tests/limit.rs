//! At the memory limit no more pages of images are read from the disk. Whoever wants one is told so, and sees nothing; the page is still there once there is room. In a file of its own, as the limit holds for the whole process.
#![cfg(feature = "native")]
use snowglob_flake::{cold, Frame, PAGE_SIZE};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::Arc;

struct From(AtomicU32);
impl cold::Source for From {
    fn read(&self, _: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
        self.0.fetch_add(1, SeqCst);
        to.fill(7);
        true
    }
}
/// A disk that gives half a page and then fails.
struct Half;
impl cold::Source for Half {
    fn read(&self, _: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
        to[..2048].fill(7);
        false
    }
}
/// Pages that nobody could read cost the host nothing either: they are not counted, so a limit that is reached would go on being passed.
fn no_memory_for_lost_pages() {
    let held = || {
        // SAFETY: a plain struct that the call fills, and our own file.
        unsafe {
            let mut st: libc::stat = std::mem::zeroed();
            assert_eq!(libc::fstat(snowglob_flake::arena_fd(), &mut st), 0);
            st.st_blocks as usize * 512 / PAGE_SIZE
        }
    };
    // Linux 7.0 keeps 2048 pages of those that a process writes and gives back, whichever way (MADV_REMOVE, MADV_DONTNEED first,
    // fallocate's PUNCH_HOLE), once: they come to the file when the kernel likes, in one part or in several, and their sum is 2048;
    // then none more, and a second memfd of the process keeps none (GitHub's ubuntu-latest, 29 December 2026; 6.18 keeps none). Most
    // are paid here, before anything is counted, and the rest is allowed below once. A page that is lost keeps its memory each time:
    // 5000 of them would still show.
    let first = held();
    cold::set_most(usize::MAX);
    let half: Arc<dyn cold::Source> = Arc::new(Half);
    let warm = Frame::cold(&half, &(0..5000).collect::<Vec<_>>());
    assert!(warm.iter().all(|f| unsafe { f.read() }.is_err()));
    drop(warm);
    cold::set_most(0);
    let mut once = 2048usize.saturating_sub(held().saturating_sub(first));
    let mut judge = |more: usize, what: &str| {
        assert!(
            more < 100 + once,
            "{more} pages of memory for 5000 {what} (of the host's own once, {once} were left), and {} are counted",
            snowglob_flake::resident()
        );
        once = once.saturating_sub(more);
    };
    let from: Arc<dyn cold::Source> = Arc::new(From(AtomicU32::new(0)));
    let v = Frame::cold(&from, &(0..5000).collect::<Vec<_>>());
    let start = held();
    assert!(v.iter().all(|f| unsafe { f.read() }.is_err()));
    judge(held().saturating_sub(start), "that were not read");
    // The same without a limit.
    cold::set_most(usize::MAX);
    let from: Arc<dyn cold::Source> = Arc::new(Half);
    let v = Frame::cold(&from, &(0..5000).collect::<Vec<_>>());
    let start = held();
    assert!(v.iter().all(|f| unsafe { f.read() }.is_err()));
    judge(held().saturating_sub(start), "whose reading failed");
}
/// The control of the test below: with a page that isn't read written all the same (PK_FULLWRITES=1), as point 2 of the second
/// outside review found it, the host's memory grows and the test notices. It only starts the test again: the limit is the process's.
#[test]
#[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
fn writing_what_was_not_read_is_noticed() {
    let run = |fault: bool| {
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        if fault {
            c.env("PK_FULLWRITES", "1");
        }
        let out = c.args(["--exact", "at_the_limit_a_page_is_lost_and_not_forgotten"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status.success() && text.contains("1 passed"), text.contains("that were not read"))
    };
    assert_eq!(run(false), (true, false), "without the fault");
    assert_eq!(run(true), (false, true), "with it");
}
#[test]
fn at_the_limit_a_page_is_lost_and_not_forgotten() {
    let from = Arc::new(From(AtomicU32::new(0)));
    let v = Frame::cold(&(from.clone() as Arc<dyn cold::Source>), &[1, 2]);
    cold::set_most(0);
    for _ in 0..2 {
        assert!(unsafe { v[0].read() }.is_err() && v[0].is_cold().is_some(), "nobody was told");
    }
    assert_eq!(from.0.load(SeqCst), 0, "read though there was no room");
    no_memory_for_lost_pages();
    cold::set_most(usize::MAX);
    assert!(v.iter().all(|f| unsafe { f.bytes() }.iter().all(|&b| b == 7)));
    assert_eq!(from.0.load(SeqCst), 2);
}
