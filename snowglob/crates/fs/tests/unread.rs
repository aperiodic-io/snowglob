//! A page of a file whose contents are elsewhere and can't be read. Every call that needs it says `EIO`, leaves the file as it was, and the
//! files remember it, whatever the caller does with the error: a machine whose file is not what it was may not go on.
use snowglob_flake::{cold::Source, Frame, PAGE_SIZE};
use snowglob_fs::*;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;

struct Disk(AtomicBool);
impl Source for Disk {
    fn read(&self, key: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
        to.fill(key as u8 + 1);
        self.0.load(SeqCst)
    }
}
const P: u64 = PAGE_SIZE as u64;
/// Three pages of 1, 2 and 3, the last one half full.
const SIZE: u64 = 2 * P + P / 2;

fn made(works: bool) -> (Fs, Ino, Arc<Disk>) {
    let disk = Arc::new(Disk(AtomicBool::new(works)));
    let mut fs = Fs::new();
    let ino = fs.create(ROOT, b"f", 0o644, &Cred::root()).unwrap();
    let pages = Frame::cold(&(disk.clone() as Arc<dyn Source>), &[0, 1, 2]);
    fs.add_frames(ino, 0, pages, SIZE).unwrap();
    (fs, ino, disk)
}
type Do = fn(&mut Fs, Ino) -> Result<(), Errno>;

#[test]
fn what_needs_a_page_that_cannot_be_read_is_refused_and_changes_nothing() {
    let all: [(&str, Do); 9] = [
        ("read", |fs, i| fs.read_at(i, 10, &mut [0; 100]).map(|_| ())),
        ("read on into it", |fs, i| fs.read_at(i, P - 1, &mut [0; 2]).map(|_| ())),
        ("write a part", |fs, i| fs.write_at(i, 10, b"x").map(|_| ())),
        ("write behind the end", |fs, i| fs.write_at(i, 5 * P, b"x").map(|_| ())),
        ("cut", |fs, i| fs.truncate(i, 100)),
        ("grow", |fs, i| fs.truncate(i, 9 * P)),
        ("punch in one page", |fs, i| fs.punch_hole(i, 10, 10)),
        ("punch over several", |fs, i| fs.punch_hole(i, 10, 2 * P)),
        ("map for writing", |fs, i| fs.page_ptr(i, 1).map(|_| ())),
    ];
    for (what, f) in all {
        let (mut fs, i, disk) = made(false);
        let was = (*fs.stat(i).unwrap(), fs.usage());
        assert_eq!(f(&mut fs, i).err(), Some(Errno::EIO), "{what}");
        assert!(fs.is_unread(), "{what}: the machine would go on");
        let now = (*fs.stat(i).unwrap(), fs.usage());
        assert_eq!(((now.0.size, now.0.pages), format!("{:?}", now.1)), ((was.0.size, was.0.pages), format!("{:?}", was.1)), "{what}");
        // A copy finds out by itself, and the pages are still there.
        disk.0.store(true, SeqCst);
        let copy = unsafe { snowglob_flake::at_rest(|| fs.clone()) };
        let mut b = vec![0; 3 * PAGE_SIZE];
        assert_eq!(copy.read_at(i, 0, &mut b), Ok(SIZE as usize), "{what}");
        assert!(b[..SIZE as usize].iter().enumerate().all(|(at, &b)| b as usize == at / PAGE_SIZE + 1), "{what}: the file has changed");
        assert!(!copy.is_unread() && fs.is_unread(), "{what}");
        // With a disk that works the same call does something.
        let (mut fs, i, _) = made(true);
        assert_eq!((f(&mut fs, i), fs.is_unread()), (Ok(()), false), "{what}");
    }
}
/// What is replaced as a whole need not be read, so nothing is lost with it.
#[test]
fn a_page_that_is_written_whole_is_not_read() {
    let (mut fs, i, _) = made(false);
    fs.write_at(i, P, &[9; PAGE_SIZE]).unwrap();
    fs.truncate(i, 0).unwrap();
    assert!(!fs.is_unread());
}
