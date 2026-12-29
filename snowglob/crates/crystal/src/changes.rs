//! Which pages differ between two states of one machine. The cost follows the change, not the size.
use crate::Machine;
use snowglob_flurry::mem::{Frame, PageMap, MAX_PAGES};
use snowglob_fs::Ino;

/// A process's private memory, or a file (shared memory is a file too).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// An address space, and the one of the old state it is described against; `None`: from nothing.
    Mem(u32, Option<u32>),
    File(Ino),
}
#[derive(Default)]
pub struct Changes {
    /// Page numbers in order; the content is what the new state has there, possibly nothing.
    pub list: Vec<(Place, Vec<u64>)>,
}
impl Changes {
    pub fn pages(&self) -> usize {
        self.list.iter().map(|p| p.1.len()).sum()
    }
}

impl Machine {
    /// Everything besides these pages is in `encode`. `None`: `old` is not of this lineage.
    pub fn changed_since(&self, old: &Machine) -> Option<Changes> {
        self.tlb.share();
        old.tlb.share();
        let mut c = Changes::default();
        for (id, mm) in self.mms.iter() {
            // A new process looks most like the address space its parent had then.
            let parent = || {
                let p = self.procs.iter().find(|p| p.1.mm == id && p.1.exit.is_none())?.1.ppid;
                old.procs.get(p).map(|p| p.mm)
            };
            let same = old.mms.get(id).and_then(|o| Some((mm.pages().diff(o.pages())?, id)));
            let best = if same.as_ref().is_some_and(|s| s.0.is_empty()) {
                same
            } else {
                let other = parent().filter(|&p| p != id).and_then(|p| Some((mm.pages().diff(old.mms.get(p)?.pages())?, p)));
                [same, other].into_iter().flatten().min_by_key(|x| x.0.len())
            };
            let (v, from) = match best {
                Some((v, o)) => (v, Some(o)),
                None => (snowglob_fs::all_of(mm.pages(), &PageMap::new()), None),
            };
            if !v.is_empty() || from != Some(id) {
                c.list.push((Place::Mem(id, from), v));
            }
        }
        c.list.extend(self.fs.changed_since(&old.fs)?.into_iter().map(|(i, v)| (Place::File(i), v)));
        Some(c)
    }
    /// The content of a changed page now.
    pub fn page_at(&self, p: Place, idx: u64) -> Option<&Frame> {
        self.pages_of(p)?.get(idx)
    }
    fn pages_of(&self, p: Place) -> Option<&PageMap> {
        match p {
            Place::Mem(id, _) => self.mms.get(id).map(|m| m.pages()),
            Place::File(i) => self.fs.pages(i),
        }
    }
    /// Test: `old` with the changes applied is this machine, page for page. Looks at every page; returns how many.
    pub fn check_changes(&self, old: &Machine, c: &Changes) -> Result<usize, String> {
        let mut seen = 0;
        let mut same = |p: Place, was: Option<&PageMap>| {
            let empty = PageMap::new();
            let mut m = was.unwrap_or(&empty).clone();
            for l in c.list.iter().filter(|l| l.0 == p) {
                for &i in &l.1 {
                    match self.page_at(p, i) {
                        Some(f) => m.insert(i, f.clone()),
                        None => m.remove(i),
                    }
                }
            }
            let all = |m: &PageMap| {
                let mut v = vec![];
                m.for_each(0..MAX_PAGES, |i, f| v.push((i, f.index())));
                v
            };
            let (got, want) = (all(&m), all(self.pages_of(p).unwrap_or(&empty)));
            seen += want.len();
            if got == want {
                Ok(())
            } else {
                Err(format!("{p:?}: {} pages rebuilt, {} wanted", got.len(), want.len()))
            }
        };
        for (id, _) in self.mms.iter() {
            let p = c.list.iter().map(|l| l.0).find(|p| matches!(p, Place::Mem(i, _) if *i == id)).unwrap_or(Place::Mem(id, Some(id)));
            let Place::Mem(_, from) = p else { unreachable!() };
            same(p, from.and_then(|f| old.mms.get(f)).map(|m| m.pages()))?;
        }
        for i in self.fs.all_inodes() {
            same(Place::File(i), old.fs.pages(i))?;
        }
        Ok(seen)
    }
}
