//! The pages of a machine that stands still, in a file: the machine keeps everything but their contents.
use snowglob_flake::cold::{self, Source};
use snowglob_flake::PAGE_SIZE;
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

/// Pages for one call to the disk: 2 MiB.
const STEP: usize = 512;
/// A file without a name: nobody else can open it, and it goes with us, however we end.
struct Store {
    file: Arc<File>,
    /// Of each page. In memory, as whoever can change the file could change them there too.
    sums: Vec<AtomicU64>,
    /// On whom they count when they are back.
    of: u16,
}
/// Any place will do for the file, but not for one opened past the page cache.
#[derive(Clone)]
#[repr(C, align(4096))]
struct Block([u8; PAGE_SIZE]);
fn flat(b: &[Block]) -> &[u8] {
    // SAFETY: bytes, and each block is as long as its alignment.
    unsafe { std::slice::from_raw_parts(b.as_ptr().cast(), std::mem::size_of_val(b)) }
}
fn flat_mut(b: &mut [Block]) -> &mut [u8] {
    // SAFETY: as above.
    unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast(), std::mem::size_of_val(b)) }
}
fn sum(p: &[u8; PAGE_SIZE], key: u64) -> u64 {
    // With the place, so that one page of the machine is not taken for another.
    snowglob_fs::hash(p) ^ key.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}
impl Store {
    fn new(dir: &Path, pages: usize) -> io::Result<Store> {
        let open = |more| File::options().read(true).write(true).mode(0o600).custom_flags(libc::O_TMPFILE | more).open(dir);
        // Past the page cache, which would hold twice what is to go. Some file systems cannot do that.
        let file = open(libc::O_DIRECT).or_else(|_| open(0))?;
        // All of it now, or the machine stays where it is.
        // SAFETY: a plain call on our own file.
        match unsafe { libc::posix_fallocate(file.as_raw_fd(), 0, (pages * PAGE_SIZE) as i64) } {
            0 => {
                OUT.fetch_add(pages, Relaxed);
                Ok(Store { file: Arc::new(file), sums: (0..pages).map(|_| AtomicU64::new(0)).collect(), of: snowglob_flake::counted_on() })
            }
            e => Err(io::Error::from_raw_os_error(e)),
        }
    }
    /// Page `key` and those after it. False, if one cannot be read or is not what was written.
    fn fill(&self, key: u64, b: &mut [Block]) -> bool {
        self.file.read_exact_at(flat_mut(b), key * PAGE_SIZE as u64).is_ok() && b.iter().zip(key..).all(|(p, k)| self.right(k, &p.0))
    }
    fn right(&self, key: u64, p: &[u8; PAGE_SIZE]) -> bool {
        self.sums.get(key as usize).is_some_and(|s| s.load(Relaxed) == sum(p, key))
    }
}
/// The file goes with it: when every page was read or is needed by nobody, whether its machine came back, was deleted, or left a copy that needs it.
impl Drop for Store {
    fn drop(&mut self) {
        OUT.fetch_sub(self.sums.len(), Relaxed);
    }
}
impl Source for Store {
    fn of(&self) -> Option<u16> {
        Some(self.of)
    }
    fn read(&self, key: u64, to: &mut [u8; PAGE_SIZE]) -> bool {
        let mut b = vec![Block([0; PAGE_SIZE])];
        if !self.fill(key, &mut b) {
            return false;
        }
        to.copy_from_slice(&b[0].0);
        true
    }
    fn read_many(&self, key: u64, to: &[*mut u8]) -> bool {
        let mut b = vec![Block([0; PAGE_SIZE]); to.len()];
        if !self.fill(key, &mut b) {
            return false;
        }
        // SAFETY: the caller gives us these places alone.
        to.iter().zip(&b).for_each(|(p, b)| unsafe { p.copy_from_nonoverlapping(b.0.as_ptr(), PAGE_SIZE) });
        true
    }
}
/// What went to a file.
pub struct Away {
    store: Arc<dyn Source>,
    /// By place in the file.
    frames: Vec<u32>,
}
/// Pages that such files have room for now.
pub static OUT: AtomicUsize = AtomicUsize::new(0);
impl Away {
    /// Write these frames to a file in `dir` and give up their memory. After an error some may be away and the rest are as before.
    ///
    /// # Safety
    /// The caller holds every frame, nobody else does, nobody has them mapped, and nobody reads or writes them meanwhile.
    pub(crate) unsafe fn put(dir: &Path, frames: Vec<u32>) -> (Away, io::Result<()>) {
        if frames.is_empty() {
            return (Away { store: Arc::new(Nothing), frames }, Ok(()));
        }
        let store = match Store::new(dir, frames.len()) {
            Ok(s) => Arc::new(s),
            Err(e) => return (Away { store: Arc::new(Nothing), frames: vec![] }, Err(e)),
        };
        Self::put_in(store, frames)
    }
    fn put_in(store: Arc<Store>, mut frames: Vec<u32>) -> (Away, io::Result<()>) {
        let from: Arc<dyn Source> = store.clone();
        let mut done = 0usize;
        let mut r = Ok(());
        // PK_BADDISK=1, for tests: every 500th page comes back other than it was written.
        let bad = snowglob_flake::switch("PK_BADDISK").is_ok();
        let mut b = vec![Block([0; PAGE_SIZE]); STEP.min(frames.len())];
        for c in frames.chunks(STEP) {
            for ((&i, b), k) in c.iter().zip(&mut b).zip(done..) {
                // SAFETY: a live frame that nobody writes.
                b.0 = unsafe { *snowglob_flake::frame_ptr(i).cast() };
                store.sums[k].store(sum(&b.0, k as u64) ^ (bad && k % 500 == 7) as u64, Relaxed);
            }
            r = store.file.write_all_at(flat(&b[..c.len()]), (done * PAGE_SIZE) as u64);
            if r.is_err() {
                break;
            }
            // SAFETY: `put` requires exclusive, unmapped frames and `put_in` is its only caller; the completed chunks are no longer read or written.
            unsafe { cold::send(c, &from, done as u64) };
            done += c.len();
        }
        frames.truncate(done);
        (Away { store: from, frames }, r)
    }
    /// Read them back, those of `still` that nobody has read meanwhile. What cannot be read stays away, and is lost to whoever looks at it.
    pub(crate) fn back(self, still: &[u32]) {
        let mut have: Vec<(u32, u64)> = self.frames.iter().copied().zip(0..).filter(|(i, _)| still.binary_search(i).is_ok()).collect();
        have.sort_unstable_by_key(|h| h.1);
        cold::bring(&have, &self.store, STEP);
    }
    pub fn pages(&self) -> usize {
        self.frames.len()
    }
}
struct Nothing;
impl Source for Nothing {
    fn read(&self, _: u64, _: &mut [u8; PAGE_SIZE]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::bare::Machine;
    use crate::layout::Layout;
    /// `OUT` is that of the whole process: whoever sends pages away has it to himself.
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ONE.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn page(k: u64) -> [u8; PAGE_SIZE] {
        let mut p = [0; PAGE_SIZE];
        p.chunks_mut(8).enumerate().for_each(|(i, c)| c.copy_from_slice(&(k * 7919 + i as u64).to_le_bytes()));
        p
    }
    /// A machine with a file of `n` pages.
    fn machine(n: u64) -> (Machine, snowglob_fs::Ino) {
        let mut fs = snowglob_fs::Fs::new();
        let f = fs.create(snowglob_fs::ROOT, b"f", 0o644, &snowglob_fs::Cred::root()).unwrap();
        for i in 0..n {
            fs.write_at(f, i * 4096, &page(i)).unwrap();
        }
        (Machine { fs, ..Default::default() }, f)
    }
    fn all_right(m: &Machine, f: snowglob_fs::Ino, n: u64, but: &[u64]) {
        for i in (0..n).filter(|i| !but.contains(i)) {
            assert!(unsafe { m.fs.map_of(f).unwrap().get(i).unwrap().bytes() } == &page(i), "page {i}");
        }
    }
    /// What copies share belongs to none of them, on whatever level they share it: the page, a part of the map, the whole file, the list of files.
    #[test]
    fn only_what_nobody_else_has() {
        let (first, f) = machine(300);
        assert!(first.mine(&[]).len() >= 300, "alone it has all of it");
        let mut copy = unsafe { snowglob_flake::at_rest(|| first.clone()) };
        assert_eq!((first.mine(&[]), copy.only_mine(&[])), (vec![], vec![]));
        copy.fs.write_at(f, 5 * 4096, b"new").unwrap();
        assert_eq!(copy.mine(&[]), [copy.fs.map_of(f).unwrap().get(5).unwrap().index()]);
        let again = unsafe { snowglob_flake::at_rest(|| copy.clone()) };
        assert_eq!(copy.mine(&[]), Vec::<u32>::new());
        drop(again);
        assert_eq!(copy.mine(&[]).len(), 1);
        drop(first);
        assert!(copy.mine(&[]).len() >= 300);
    }
    /// References that the caller has count as the machine's own, once each. One that it doesn't name keeps the page here.
    #[test]
    fn what_the_caller_holds_goes_too() {
        let _alone = alone();
        let (mut m, f) = machine(10);
        let all = m.mine(&[]);
        let i = m.fs.map_of(f).unwrap().get(3).unwrap().index();
        let held = m.fs.map_of(f).unwrap().get(3).unwrap().clone();
        assert!(!m.mine(&[]).contains(&i));
        assert_eq!(m.mine(&[i]), all);
        let second = held.clone();
        assert!(!m.mine(&[i]).contains(&i), "somebody has it whom the caller doesn't know");
        drop(second);
        let v = m.only_mine(&[i]);
        // SAFETY: this machine has no CPUs, and `only_mine` plus the held reference make these frames exclusive and unmapped.
        let (a, r) = unsafe { Away::put(&std::env::temp_dir(), v) };
        r.unwrap();
        // The other holder finds the same in it, away or not.
        let mut p = [0; PAGE_SIZE];
        assert!(held.peek(&mut p) && p == page(3));
        a.back(&m.mine(&[i]));
        assert!(unsafe { held.bytes() } == &page(3) && !cold::seems(i));
        all_right(&m, f, 10, &[]);
    }
    #[test]
    fn there_and_back() {
        let _alone = alone();
        let (mut m, f) = machine(3000);
        let dir = std::env::temp_dir();
        let v = m.only_mine(&[]);
        let all = v.clone();
        // SAFETY: this machine has no CPUs, and `only_mine` returns only its exclusive, unmapped frames.
        let (a, r) = unsafe { Away::put(&dir, v) };
        r.unwrap();
        assert!(a.pages() == all.len() && all.iter().all(|&i| cold::seems(i)));
        // A copy made meanwhile, one page changed, and some looked at.
        let mut copy = unsafe { snowglob_flake::at_rest(|| m.clone()) };
        copy.fs.write_at(f, 7 * 4096, &page(9999)).unwrap();
        all_right(&copy, f, 100, &[7]);
        drop(copy);
        let still = m.mine(&[]);
        a.back(&still);
        assert!(still.iter().filter(|&&i| snowglob_flake::cold::seems(i)).count() == 0, "some still away");
        all_right(&m, f, 3000, &[]);
    }
    /// A file that was damaged on the disk: whoever looks is told, whether pages come all at once or one by one.
    #[test]
    fn damage_is_noticed() {
        let _alone = alone();
        let (mut m, f) = machine(1000);
        let v = m.only_mine(&[]);
        let at = v.binary_search(&m.fs.map_of(f).unwrap().get(600).unwrap().index()).unwrap();
        let store = Arc::new(Store::new(&std::env::temp_dir(), v.len()).unwrap());
        let (a, r) = Away::put_in(store.clone(), v);
        r.unwrap();
        // One bit.
        let mut b = [Block([0; PAGE_SIZE])];
        store.file.read_exact_at(flat_mut(&mut b), at as u64 * 4096).unwrap();
        b[0].0[77] ^= 4;
        store.file.write_all_at(flat(&b), at as u64 * 4096).unwrap();
        a.back(&m.mine(&[]));
        all_right(&m, f, 1000, &[600]);
        assert!(unsafe { m.fs.map_of(f).unwrap().get(600).unwrap().read() }.is_err());
    }
    /// No room for all of it: nothing has changed.
    #[test]
    fn a_full_disk_changes_nothing() {
        let _alone = alone();
        let (mut m, f) = machine(100);
        let v = m.only_mine(&[]);
        // More than any file system of ours has.
        assert!(Store::new(&std::env::temp_dir(), 1 << 34).is_err());
        // SAFETY: this machine has no CPUs, and `only_mine` returns only its exclusive, unmapped frames.
        let (a, r) = unsafe { Away::put(Path::new("/nowhere"), v) };
        assert!(r.is_err() && a.pages() == 0);
        a.back(&m.mine(&[]));
        all_right(&m, f, 100, &[]);
    }
    /// Whatever becomes of a machine whose pages are away, the room that they took is given back when the last who needs them is gone, and not
    /// before: `--pause-mib` is for all keys together, and one that deletes its machines at the right moment could use it up for good.
    #[test]
    fn the_room_on_the_disk_comes_back() {
        let _alone = alone();
        let dir = std::env::temp_dir();
        assert_eq!(OUT.load(Relaxed), 0, "before");
        let send = |m: &mut Machine| {
            // SAFETY: these machines have no CPUs, and `only_mine` returns only their exclusive, unmapped frames.
            let (a, r) = unsafe { Away::put(&dir, m.only_mine(&[])) };
            r.unwrap();
            assert!(a.pages() >= 256 && OUT.load(Relaxed) >= a.pages());
            a
        };
        // Fetched back.
        let (mut m, _) = machine(256);
        let a = send(&mut m);
        a.back(&m.mine(&[]));
        assert_eq!(OUT.load(Relaxed), 0, "of one that came back");
        // Deleted, in either order.
        let a = send(&mut m);
        drop(a);
        drop(m);
        assert_eq!(OUT.load(Relaxed), 0, "of one that was deleted");
        let (mut m, _) = machine(256);
        let a = send(&mut m);
        drop(m);
        drop(a);
        assert_eq!(OUT.load(Relaxed), 0, "of one that was deleted before its list");
        // Deleted while a copy needs the file.
        let (mut m, f) = machine(256);
        let a = send(&mut m);
        let copy = unsafe { snowglob_flake::at_rest(|| m.clone()) };
        drop((a, m));
        assert!(OUT.load(Relaxed) >= 256, "the file is still there, for the copy");
        all_right(&copy, f, 256, &[]);
        drop(copy);
        assert_eq!(OUT.load(Relaxed), 0, "of one whose copy was the last");
        // A page can't be read back: the file stays as long as somebody may ask for it again.
        let (mut m, _) = machine(256);
        let v = m.only_mine(&[]);
        let store = Arc::new(Store::new(&dir, v.len()).unwrap());
        let (a, r) = Away::put_in(store.clone(), v);
        r.unwrap();
        store.sums[9].fetch_xor(1, Relaxed);
        drop(store);
        a.back(&m.mine(&[]));
        assert!(OUT.load(Relaxed) > 0);
        drop(m);
        assert_eq!(OUT.load(Relaxed), 0, "of one that could not come back");
        // No room, or the disk fails: nothing was taken.
        assert!(Store::new(&dir, 1 << 34).is_err());
        assert_eq!(OUT.load(Relaxed), 0, "of one that never went");
    }
}
