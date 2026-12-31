//! What the second record of mappings notices. A program of its own: other tests would take the frames that are free here.
#![cfg(feature = "hostile")]
use snowglob_flake::{book::*, frame_of, Frame};

type Op = [u64; 8];
fn map(page: u64, f: &Frame, write: bool) -> Op {
    [9, page << 12, 4096, 1 | (write as u64) << 1, 0x11, 3, (frame_of(f.ptr()) as u64) << 12, 0]
}
fn run(p: i32, ops: &[Op]) {
    begin(p, ops);
    end(p);
}
fn stops(f: impl FnOnce()) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err()
}
#[test]
fn what_the_book_notices() {
    std::env::set_var("PK_BOOK", "1");
    assert!(on());
    // Given back while a program can reach it, and while the command that takes it away isn't done.
    let f = Frame::zeroed();
    run(1, &[map(5, &f, false)]);
    enter(1, 7);
    begin(1, &[[11, 5 << 12, 4096, 0, 0, 0, 0, 0]]);
    assert!(stops(|| drop(f)), "(a) while the unmap is under way");
    end(1);
    let f = Frame::zeroed();
    run(1, &[map(5, &f, false), [11, 5 << 12, 4096, 0, 0, 0, 0, 0]]);
    drop(f);
    // Given back while nobody ran, and then somebody does: for good, or taken by somebody else since.
    leave(1);
    for again in [false, true] {
        let f = Frame::zeroed();
        run(1, &[map(5, &f, false)]);
        drop(f);
        let g = Frame::zeroed();
        if !again {
            drop(g);
        }
        assert!(stops(|| enter(1, 7)), "(a) at the entry, taken again: {again}");
        leave(1);
        run(1, &[[11, 5 << 12, 4096, 0, 0, 0, 0, 0]]);
    }
    // The same frame came again to the same place while nobody ran, and our kernel compared it by number and kept the page (`kept`), as
    // `catch_up` does for a page of a file that moved and came back: right, it is the program's page. Without `kept` it is the case above.
    let f = Frame::zeroed();
    let at = f.index();
    run(1, &[map(5, &f, false)]);
    drop(f);
    let g = Frame::zeroed();
    assert_eq!(g.index(), at, "the same place, or this shows nothing");
    kept(1, 5, at);
    assert!(!stops(|| enter(1, 7)), "(a) after our kernel kept the page");
    leave(1);
    // Kept, but given back again since: (a) once more.
    drop(g);
    let h = Frame::zeroed();
    assert!(stops(|| enter(1, 7)), "(a) given back after it was kept");
    leave(1);
    run(1, &[[11, 5 << 12, 4096, 0, 0, 0, 0, 0]]);
    drop(h);
    // The frame mapped there was given back and taken by somebody else, and our kernel believes the page is at another frame: that one it
    // kept, not this, and (a) holds. As if `catch_up` kept a page wrongly.
    let f = Frame::zeroed();
    let at = f.index();
    run(1, &[map(5, &f, false)]);
    drop(f);
    let g = Frame::zeroed();
    assert_eq!(g.index(), at, "the same place, or this shows nothing");
    kept(1, 5, at + 1);
    assert!(stops(|| enter(1, 7)), "(a) kept at another frame");
    leave(1);
    run(1, &[[11, 5 << 12, 4096, 0, 0, 0, 0, 0]]);
    drop(g);
    gone(1);
    // The same for a process that never ran.
    let f = Frame::zeroed();
    run(1, &[map(5, &f, false)]);
    drop(f);
    assert!(stops(|| enter(1, 7)), "(a) at the entry");
    gone(1);
    // 4 has a page of a file and doesn't run. Its frame is given back, 5 of another machine is given it to write, runs, and stops; the
    // frame is given back again and comes to the page of 4 once more, which our kernel keeps (`kept`). 4 then runs: right, it never ran
    // while 5 had the frame, and finds its page. 5 has kept a frame given back since, and may not run.
    let f = Frame::zeroed();
    let at = f.index();
    run(4, &[map(5, &f, false)]);
    enter(4, 7);
    leave(4);
    drop(f);
    let g = Frame::zeroed();
    assert_eq!(g.index(), at, "the same place, or this shows nothing");
    run(5, &[map(9, &g, true)]);
    enter(5, 8);
    leave(5);
    drop(g);
    let h = Frame::zeroed();
    assert_eq!(h.index(), at, "the same place, or this shows nothing");
    kept(4, 5, at);
    assert!(!stops(|| enter(4, 7)), "(b) for a page kept after another machine wrote the frame while this one didn't run");
    leave(4);
    assert!(stops(|| enter(5, 8)), "(a) for the one whose frame was given back");
    leave(5);
    gone(4);
    gone(5);
    drop(h);
    // Planted: our kernel keeps a page of 4 (`kept`) at a frame that 5 of another machine now holds to write, has written, and still maps:
    // the frame was given back from 4 and given to 5, and 5 never gave it back. 4 then runs and reads what 5 wrote. The book names it at
    // 4's entry, whether or not 5 ever runs again.
    let f = Frame::zeroed();
    let at = f.index();
    run(4, &[map(5, &f, false)]);
    enter(4, 7);
    leave(4);
    drop(f);
    let g = Frame::zeroed();
    assert_eq!(g.index(), at, "the same place, or this shows nothing");
    run(5, &[map(9, &g, true)]);
    enter(5, 8);
    leave(5);
    kept(4, 5, at);
    assert!(stops(|| enter(4, 7)), "(b) for a page kept at a frame that another machine still maps to write and wrote");
    leave(4);
    gone(4);
    gone(5);
    drop(g);
    // Mapped before the contents have come, and after.
    struct Disk;
    impl snowglob_flake::cold::Source for Disk {
        fn read(&self, _: u64, to: &mut [u8; 4096]) -> bool {
            to.fill(1);
            true
        }
    }
    let from: std::sync::Arc<dyn snowglob_flake::cold::Source> = std::sync::Arc::new(Disk);
    let f = Frame::cold(&from, &[0]).remove(0);
    let op = [9, 5 << 12, 4096, 1, 0x11, 3, (f.index() as u64) << 12, 0];
    run(1, &[op]);
    assert!(stops(|| enter(1, 7)), "(d)");
    gone(1);
    f.ptr();
    run(1, &[op]);
    enter(1, 7);
    leave(1);
    gone(1);
    drop(f);
    // Two who run, one of whom may write; which machines, and meant or not.
    for (machine, meant, write, ok) in
        [(8, true, false, true), (8, true, true, false), (7, true, true, true), (7, false, true, false), (7, false, false, true)]
    {
        let f = Frame::zeroed();
        if meant {
            shared(f.ptr());
        }
        run(2, &[map(1, &f, false)]);
        run(3, &[map(9, &f, true), [10, 9 << 12, 4096, 1 | (write as u64) << 1, 0, 0, 0, 0]]);
        enter(2, 7);
        assert_eq!(!stops(|| enter(3, machine)), ok, "machine {machine}, meant {meant}, writes {write}");
        gone(2);
        gone(3);
    }
    // One after the other on one CPU: 2 writes while 3 waits, and nobody takes the page from 3 before it goes on.
    for taken in [true, false] {
        let f = Frame::zeroed();
        run(2, &[map(1, &f, true)]);
        run(3, &[map(9, &f, false)]);
        enter(2, 7);
        leave(2);
        if taken {
            run(3, &[[11, 9 << 12, 4096, 0, 0, 0, 0, 0]]);
        }
        assert_eq!(stops(|| enter(3, 7)), !taken, "taken away: {taken}");
        gone(2);
        gone(3);
    }
    // 3 was prepared with the frame of 2, which holds no count. 2 wrote to it and stopped, and its child takes 3: right, as after any fork. The
    // same if the frame was given back and came again. But who writes after 3 was taken does it to a page of the child.
    for (again, late, wrong) in [(false, false, false), (true, false, false), (false, true, true)] {
        let mut f = Frame::zeroed();
        let at = f.index();
        run(3, &[map(9, &f, false)]);
        if again {
            drop(f);
            f = Frame::zeroed();
            assert_eq!(f.index(), at, "the same place, or this shows nothing");
        }
        run(2, &[map(9, &f, true)]);
        if late {
            taken(3);
        }
        enter(2, 7);
        leave(2);
        if !late {
            taken(3);
        }
        assert_eq!(stops(|| enter(3, 7)), wrong, "given back: {again}, written after 3 was taken: {late}");
        leave(3);
        assert!(stops(|| enter(2, 7)), "(b) the parent goes on writing");
        [2, 3].map(gone);
    }
    // Given back after it was taken.
    let f = Frame::zeroed();
    run(3, &[map(9, &f, false)]);
    taken(3);
    drop(f);
    let f = Frame::zeroed();
    assert!(stops(|| enter(3, 7)), "(a) after it was taken");
    gone(3);
    drop(f);
    // A copy of the machine has the page, but has not mapped it.
    for lost in [true, false] {
        let f = Frame::zeroed();
        run(2, &[map(1, &f, true)]);
        enter(2, 7);
        leave(2);
        copied(8);
        enter(2, 7);
        assert!(stops(|| copied(7)), "copied while it runs");
        leave(2);
        copied(7);
        if lost {
            run(2, &[[10, 1 << 12, 4096, 1, 0, 0, 0, 0]]);
        }
        assert_eq!(stops(|| enter(2, 7)), !lost, "right taken away: {lost}");
        gone(2);
    }
    // A fork: the child holds the frames of 2 from now on, though it maps none of them yet. 2 runs next, as a parent does: with the right to
    // write that it had before the fork (PK_NOCOW, docs/KNOWN_ISSUES.md), or without it as our kernel takes it (protected), or with one
    // given after the fork (a page our kernel copied, or that the child no longer has); on a frame the child doesn't hold; on a shared one.
    for (protected, again, held, meant, wrong) in [
        (false, false, true, false, true),
        (true, false, true, false, false),
        (true, true, true, false, false),
        (false, false, false, false, false),
        (false, false, true, true, false),
    ] {
        let f = Frame::zeroed();
        if meant {
            shared(f.ptr());
        }
        run(2, &[map(1, &f, true)]);
        enter(2, 7);
        leave(2);
        let other = Frame::zeroed();
        forked(2, [if held { f.index() } else { other.index() }]);
        if protected {
            run(2, &[[10, 1 << 12, 4096, 1, 0, 0, 0, 0]]);
        }
        if again {
            run(2, &[[10, 1 << 12, 4096, 3, 0, 0, 0, 0]]);
        }
        let what = format!("protected {protected}, written again {again}, held {held}, shared {meant}");
        assert_eq!(stops(|| enter(2, 7)), wrong, "{what}");
        leave(2);
        // Judged once, at the first entry after the fork.
        assert!(!stops(|| enter(2, 7)), "{what}, the second time");
        leave(2);
        gone(2);
        drop(other);
    }
    assert!(is_empty());
}
