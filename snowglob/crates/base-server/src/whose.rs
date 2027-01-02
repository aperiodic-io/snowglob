//! Pages that a machine takes from the disk, counted on whose machine it is.
use crate::vm::PageSource;
use snowglob_flake::{Frame, PAGE_SIZE};
use std::collections::HashMap;
use std::sync::Mutex;

/// Pages read from the disk before anybody could know whose they are. What a machine takes of them is counted on `number`.
pub struct Whose<'a> {
    pub from: &'a mut dyn PageSource,
    pub number: u16,
}
impl PageSource for Whose<'_> {
    fn page(&mut self, id: u64) -> Option<snowglob_flake::Frame> {
        let f = self.from.page(id)?;
        #[cfg(feature = "native")]
        f.assign(self.number);
        Some(f)
    }
}

/// Pages read at one start, by their contents: one frame for each distinct page, however many sessions and
/// templates name it. A restart read every file into frames of its own, so copies of one machine shared no pages
/// any more and the server's memory grew with their number (issue #176). Two pages are shared only when their
/// bytes are equal, so a hash that meets another page's never gives one machine another's data (`snowglob_fs::hash`
/// asks the same of its callers). What is shared is shared as copies share while running: the usual copy-on-write
/// when one of them writes.
#[derive(Default)]
pub struct Seen(Mutex<HashMap<u64, Frame>>);

impl Seen {
    /// The frame to use for a page read now: `f` itself, or the one that first named these contents.
    pub fn share(&self, f: Frame) -> Frame {
        let mut mine = [0; PAGE_SIZE];
        if !f.peek(&mut mine) {
            // It cannot be read: as it is. Whoever needs the page hears of it, as without sharing.
            return f;
        }
        let h = snowglob_fs::hash(&mine);
        {
            let seen = crate::util::lock(&self.0);
            if let Some(g) = seen.get(&h) {
                let g = g.clone();
                drop(seen);
                let mut other = [0; PAGE_SIZE];
                return if g.peek(&mut other) && other == mine { g } else { f };
            }
        }
        let mut seen = crate::util::lock(&self.0);
        match seen.entry(h) {
            std::collections::hash_map::Entry::Occupied(e) => {
                let g = e.get().clone();
                drop(seen);
                let mut other = [0; PAGE_SIZE];
                if g.peek(&mut other) && other == mine {
                    g
                } else {
                    f
                }
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(f.clone());
                f
            }
        }
    }
}

/// The pages of one file read at a start, each replaced by the frame that first named its contents, so that copies
/// whose files name the same page share it. Done before the machine is decoded and before its pager is made of the
/// pages, so that both hold the same frames, as they do of a machine that never stopped.
pub fn share_pages(pages: &mut crate::image::Pages, seen: &Seen) {
    for f in pages.0.values_mut() {
        *f = seen.share(f.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pages with the same contents come back as one frame, and pages with other contents never as another's.
    #[test]
    fn pages_are_shared_by_their_contents() {
        let seen = Seen::default();
        let a = Frame::from_slice(&[1; 64]);
        let b = Frame::from_slice(&[1; 64]);
        let c = Frame::from_slice(&[2; 64]);
        let (sa, sb, sc) = (seen.share(a.clone()), seen.share(b.clone()), seen.share(c.clone()));
        assert_eq!(sa.index(), a.index(), "the first page keeps its frame");
        assert_eq!(sb.index(), sa.index(), "the same contents are one frame");
        assert_ne!(sc.index(), sa.index(), "other contents are another frame");
        assert_eq!(unsafe { sc.bytes() }[0], 2);
    }

    /// What is shared stays each machine's own when one writes: the copy-on-write of a frame, which the engine
    /// asks for every guest write (`PageMap::own_ptr`). That a guest write goes through it, and what happens when
    /// it is skipped, is proven where guests run (`copies_read_back_share_pages_and_keep_their_writes`).
    #[test]
    fn a_write_to_a_shared_page_changes_no_other() {
        let seen = Seen::default();
        let one = seen.share(Frame::from_slice(&[7; 64]));
        let other = seen.share(Frame::from_slice(&[7; 64]));
        assert_eq!(one.index(), other.index(), "the control: the pages are one frame");
        let mut mine = other.clone();
        unsafe { mine.make_mut()[0] = 9 };
        assert_eq!(unsafe { one.bytes() }[0], 7, "a write to a shared page changed the other");
        assert_eq!(unsafe { mine.bytes() }[0], 9);
        assert_ne!(mine.index(), one.index(), "the write did not copy the page");
    }
}
