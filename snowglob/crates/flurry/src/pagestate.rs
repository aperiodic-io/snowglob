//! The private pages of an address space, and the only door to them. Everybody may look at the map, but what can change the frame
//! behind a page is here, and puts the page on a list: whoever remembers where it was looks again before the address space runs. Only who
//! has changed all that is remembered takes it off (`all_know`). In December 2026 `write_ahead` replaced pages without a word, and our kernel
//! went on reading the old frames.
//! Proven with Verus: verify/pagestate/README.md.
#[cfg(verus_keep_ghost)]
use crate::{prelude::*, snowglob_flake};
use snowglob_flake::{Frame, PageMap, Unread};
#[cfg(verus_keep_ghost)]
include!("../../../verify/pagestate/spec.rs");

/// `Clone` is a copy of the whole address space at this moment. From then on no page of either is writable: whoever makes one takes
/// back the right to write from everybody who had it (`TlbState::share`, `Cpu::drop_writable`).
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(not(verus_keep_ghost), derive(Clone, Default))]
pub struct Pages {
    map: PageMap,
    /// How many there are, whoever shares them.
    present: usize,
    /// Pages of which somebody may remember an old place, from the first to before the second. Whoever remembers any of them looks again
    /// before this address space runs, see `follow::catch_up`.
    told: Vec<(u64, u64)>,
    /// So it is for all pages: there were more than `TOLD_MAX` pieces.
    all: bool,
    /// Somebody may remember that he may write to a page that is shared since.
    rights: bool,
}
/// A piece takes 16 bytes of our memory in the list, and nobody is charged for them.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const TOLD_MAX: usize = 1024;
/// What to forget.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct Told {
    pub pages: Vec<(u64, u64)>,
    pub all: bool,
    pub rights: bool,
}
/// What a write to a page finds.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub enum Write {
    /// It is there and nobody else has it. Nothing changed.
    Own(*mut u8),
    /// Somebody shared it. It has a copy now: the place of before is old.
    Moved(*mut u8),
    /// There is none yet, and nothing changed.
    Missing,
    /// The address space has as many frames as it may. Nothing changed.
    Full,
}
#[cfg(not(verus_keep_ghost))]
impl std::ops::Deref for Pages {
    type Target = PageMap;
    fn deref(&self) -> &PageMap {
        &self.map
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl Pages {
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires sound(map.pages()) ensures r.wf(), r.pages() == map.pages()))]
    pub fn of(map: PageMap) -> Pages {
        let present = count(&map, 0, u64::MAX);
        #[cfg(verus_keep_ghost)]
        proof! { assert(inside(map.pages(), 0, u64::MAX) =~= map.pages().dom()); }
        Pages { map, present, told: Vec::new(), all: false, rights: false }
    }
    /// Whoever remembers where the pages from `s` to before `e` are has to look again before this address space runs.
    #[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf()
        ensures final(self).wf(), untouched(*old(self), *final(self)), final(self).rights_gone() == old(self).rights_gone(),
            forall|j: u64| s <= j < e || old(self).listed(j) ==> #[trigger] final(self).listed(j)))]
    pub(crate) fn tell(&mut self, s: u64, e: u64) {
        let last = self.told.pop();
        #[cfg(verus_keep_ghost)]
        proof! { popped(old(self).told@, self.told@, last); }
        let (a, b) = match last {
            // One after the other, as a program writes them: one piece.
            Some((a, b)) if a <= s && b == s && s <= e => (a, e),
            Some(l) => {
                self.put_down(l);
                (s, e)
            }
            None => (s, e),
        };
        self.put_down((a, b));
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).told@.len() <= TOLD_MAX
        ensures final(self).told@.len() <= TOLD_MAX, untouched(*old(self), *final(self)), final(self).same_pages(*old(self)),
            forall|j: u64| p.0 <= j < p.1 || old(self).listed(j) ==> #[trigger] final(self).listed(j)))]
    fn put_down(&mut self, p: (u64, u64)) {
        if self.told.len() < TOLD_MAX {
            self.told.push(p);
            #[cfg(verus_keep_ghost)]
            proof! { pushed(old(self).told@, p); }
        } else {
            self.all = true;
        }
    }
    /// The pages from `s` to before `e` go off the list, if they are the last ones on it. Only for who has just changed or forgotten all that
    /// this address space's process and our own translations remember of them.
    #[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf()
        ensures final(self).wf(), untouched(*old(self), *final(self)), final(self).rights_gone() == old(self).rights_gone(),
            forall|j: u64| old(self).listed(j) && !(s <= j < e) ==> #[trigger] final(self).listed(j)))]
    pub fn all_know(&mut self, s: u64, e: u64) {
        let last = self.told.pop();
        #[cfg(verus_keep_ghost)]
        proof! { popped(old(self).told@, self.told@, last); }
        if let Some((a, b)) = last {
            if b != e || s < a {
                self.put_down((a, b));
            } else if a < s {
                self.put_down((a, s));
            }
        }
    }
    /// The same for the right to write to any page.
    #[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf()
        ensures final(self).wf(), untouched(*old(self), *final(self)), forall|j: u64| old(self).listed(j) ==> #[trigger] final(self).listed(j)))]
    pub fn all_know_rights(&mut self) {
        self.rights = false;
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures !r ==> !self.rights_gone() && forall|j: u64| !#[trigger] self.listed(j)))]
    pub fn is_told(&self) -> bool {
        self.all || self.rights || !self.told.is_empty()
    }
    /// All of it, and the list is empty. Only for who then forgets it, or where nothing that was remembered is used any more.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(self).wf()
        ensures final(self).wf(), untouched(*old(self), *final(self)), forall|j: u64| !#[trigger] final(self).listed(j),
            !final(self).rights_gone(), r.rights == old(self).rights_gone(),
            forall|j: u64| #[trigger] old(self).listed(j) ==> r.all || within(r.pages@, j)))]
    pub fn take_told(&mut self) -> Told {
        let mut pages = Vec::new();
        std::mem::swap(&mut self.told, &mut pages);
        let (all, rights) = (self.all, self.rights);
        (self.all, self.rights) = (false, false);
        Told { pages, all, rights }
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires self.wf() ensures r == self.pages().dom().len()))]
    pub fn present(&self) -> usize {
        self.present
    }
    /// For a mapping that may be read. True: it may be written as well, as `may_write` allows it and nobody else has the page.
    /// `Err`: there is one, but its disk doesn't give it.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
        r matches Ok(None) <==> !self.pages().contains_key(idx),
        r matches Ok(Some((p, w))) ==> p == at(self.pages()[idx].frame) && (w ==> may_write && self.alone(idx))))]
    pub fn read(&self, idx: u64, may_write: bool) -> Result<Option<(*mut u8, bool)>, Unread> {
        match self.map.get(idx) {
            Some(f) => Ok(Some((f.ready()?, may_write && owned(&self.map, idx)))),
            None => Ok(None),
        }
    }
    /// Somebody remembers that page `idx` is in the frame number `frame`, and with `writable` that it may be written there. Is that
    /// still so? A page that is shared since then is in the same frame, but the right to write is gone.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => ensures
        r ==> self.pages().contains_key(idx) && self.pages()[idx].frame == frame && (writable ==> self.alone(idx)),
        !writable && self.pages().contains_key(idx) && self.pages()[idx].frame == frame ==> r))]
    pub fn still(&self, idx: u64, frame: u32, writable: bool) -> bool {
        match self.map.get(idx) {
            Some(f) => f.index() == frame && (!writable || owned(&self.map, idx)),
            None => false,
        }
    }
    /// For a mapping that is written. `most`: frames that the address space may have. `Err`: there is a page, but its disk doesn't give
    /// it. It stays, and nobody has to be told anything.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(self).wf() ensures final(self).wf(), match r {
        Err(_) => same(*old(self), *final(self)) && old(self).pages().contains_key(idx),
        Ok(Write::Full) => *final(self) == *old(self) && old(self).frames() >= most,
        Ok(Write::Missing) => *final(self) == *old(self) && !old(self).pages().contains_key(idx),
        Ok(Write::Own(p)) => *final(self) == *old(self) && writable(*final(self), idx, p),
        Ok(Write::Moved(p)) => only(*old(self), *final(self), idx) && final(self).listed(idx) && writable(*final(self), idx, p) && old(self).pages().contains_key(idx)
            && final(self).pages()[idx].bytes == old(self).pages()[idx].bytes && final(self).frames() <= most,
    }))]
    pub fn write(&mut self, idx: u64, most: usize) -> Result<Write, Unread> {
        if self.map.own_frames() >= most {
            return Ok(Write::Full);
        }
        let Some(f) = self.map.get(idx) else { return Ok(Write::Missing) };
        if owned(&self.map, idx) {
            return Ok(Write::Own(f.ready()?));
        }
        let p = mine(&mut self.map, idx)?;
        self.tell(idx, idx + 1);
        #[cfg(verus_keep_ghost)]
        proof! { assert(self.pages().dom() =~= old(self).pages().dom()); }
        Ok(Write::Moved(p))
    }
    /// `f` becomes the page: whatever was there is old. The rest stays. It may be written only if `f` is new.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(self).wf()
        ensures final(self).wf(), only(*old(self), *final(self), idx), final(self).listed(idx), f.new() ==> writable(*final(self), idx, r),
            final(self).pages().contains_key(idx), final(self).pages()[idx] == f.page(), final(self).frames() <= old(self).frames() + 1))]
    pub fn put(&mut self, idx: u64, f: Frame) -> *mut u8 {
        let p = f.ptr();
        self.place(idx, f);
        p
    }
    /// The same for who doesn't look at it: contents that are still on the disk stay there.
    #[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf()
        ensures final(self).wf(), only(*old(self), *final(self), idx), final(self).listed(idx), f.new() ==> final(self).alone(idx),
            final(self).pages().contains_key(idx), final(self).pages()[idx] == f.page(), final(self).frames() <= old(self).frames() + 1))]
    pub fn place(&mut self, idx: u64, f: Frame) {
        if self.map.get(idx).is_none() {
            #[cfg(verus_keep_ghost)]
            proof! { fits(self.pages()); }
            self.present += 1;
        }
        self.map.insert(idx, f);
        self.tell(idx, idx + 1);
    }
    /// The page in the frame `f`, which is new: with what it held, with what is `below` it if there was no page, or with zeros.
    /// `Err`: what it should hold can't be read. Nothing changed.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(self).wf(), f.new() ensures final(self).wf(), match r {
        Err(_) => *final(self) == *old(self),
        Ok(p) => only(*old(self), *final(self), idx) && final(self).listed(idx) && writable(*final(self), idx, p)
            && final(self).pages()[idx].bytes == seen(*old(self), idx, below) && final(self).frames() <= old(self).frames() + 1,
    }))]
    pub fn renew(&mut self, idx: u64, f: Frame, below: Option<&Frame>) -> Result<*mut u8, Unread> {
        let f = match self.map.get(idx) {
            Some(o) => filled(f, Some(o))?,
            None => filled(f, below)?,
        };
        Ok(self.put(idx, f))
    }
    /// Drop the pages from `s` to before `e`. How many there were.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(self).wf()
        ensures final(self).wf(), final(self).pages() == old(self).pages().remove_keys(inside(old(self).pages(), s, e)), r == inside(old(self).pages(), s, e).len(),
            forall|i: u64| #[trigger] final(self).alone(i) ==> old(self).alone(i), forall|i: u64| old(self).listed(i) || inside(old(self).pages(), s, e).contains(i) ==> #[trigger] final(self).listed(i),
            old(self).rights_gone() ==> final(self).rights_gone(), forall|i: u64| !(s <= i < e) && #[trigger] old(self).alone(i) ==> final(self).alone(i) || final(self).rights_gone()))]
    pub fn unmap(&mut self, s: u64, e: u64) -> usize {
        let n = count(&self.map, s, e);
        #[cfg(verus_keep_ghost)]
        proof! { without(self.pages(), inside(self.pages(), s, e)); }
        self.map.remove_range(s..e);
        self.present -= n;
        if n > 0 {
            self.tell(s, e);
        }
        n
    }
    /// The pages move into a layer that all copies share from now on. None of them is ours alone any more, and whoever could write hears of it.
    #[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf()
        ensures final(self).wf(), final(self).pages() == old(self).pages(), forall|i: u64| !#[trigger] final(self).alone(i),
            final(self).rights_gone(), forall|i: u64| #[trigger] old(self).listed(i) ==> final(self).listed(i)))]
    pub fn freeze(&mut self) {
        layer(&mut self.map);
        self.rights = true;
    }
    /// A copy for a child. No page of either is writable any more, and whoever had that right hears of it.
    #[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(self).wf()
        ensures final(self).wf(), r.wf(), final(self).pages() == old(self).pages(), r.pages() == old(self).pages(),
            forall|i: u64| !#[trigger] final(self).alone(i), forall|i: u64| !#[trigger] r.alone(i),
            final(self).rights_gone(), forall|i: u64| #[trigger] old(self).listed(i) ==> final(self).listed(i) && r.listed(i)))]
    pub fn share_all(&mut self) -> Pages {
        let map = twin(&mut self.map);
        self.rights = true;
        let told = copy_of(&self.told);
        // Nobody can write to pages of the child yet.
        Pages { map, present: self.present, told, all: self.all, rights: false }
    }
}

/// `clone`, of which Verus knows nothing for pairs.
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r@ == v@))]
fn copy_of(v: &[(u64, u64)]) -> Vec<(u64, u64)> {
    let mut r = Vec::with_capacity(v.len());
    #[cfg_attr(verus_keep_ghost, verus_spec(invariant r@ =~= v@.take(r@.len() as int), r@.len() <= v@.len() decreases v@.len() - r@.len()))]
    while r.len() < v.len() {
        r.push(v[r.len()]);
    }
    r
}
/// The page to write to, copied before if somebody shares it. If it can't be read only nodes were copied, and no page below a shared node
/// was anybody's alone.
#[cfg_attr(verus_keep_ghost, verus_verify(external_body))]
#[cfg_attr(verus_keep_ghost, verus_spec(r => requires old(m).pages().contains_key(idx)
    ensures match r {
        Err(_) => final(m).pages() == old(m).pages() && final(m).frames() == old(m).frames()
            && (forall|j: u64| #[trigger] final(m).has_alone(j) <==> old(m).has_alone(j)),
        Ok(p) => final(m).has_alone(idx) && p == at(final(m).pages()[idx].frame)
            && final(m).pages()[idx].bytes == old(m).pages()[idx].bytes && final(m).pages() == old(m).pages().insert(idx, final(m).pages()[idx])
            && final(m).frames() <= old(m).frames() + 1 && (forall|j: u64| j != idx ==> (#[trigger] final(m).has_alone(j) <==> #[trigger] old(m).has_alone(j))),
    }))]
fn mine(m: &mut PageMap, idx: u64) -> Result<*mut u8, Unread> {
    m.own_ptr(idx)
}
/// Is the page there, and does nobody else have it? The engine that translates code never asks.
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r ==> m.has_alone(idx)))]
fn owned(m: &PageMap, idx: u64) -> bool {
    #[cfg(feature = "native")]
    return m.is_owned(idx);
    #[cfg(not(feature = "native"))]
    {
        _ = (m, idx);
        false
    }
}
#[cfg_attr(verus_keep_ghost, verus_verify(external_body))]
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r == inside(m.pages(), s, e).len()))]
fn count(m: &PageMap, s: u64, e: u64) -> usize {
    let mut n = 0;
    m.for_each(s..e, |_, _| n += 1);
    n
}
#[cfg_attr(verus_keep_ghost, verus_verify(external_body))]
#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures final(m).pages() == old(m).pages(), r.pages() == old(m).pages(),
    final(m).frames() == old(m).frames(), forall|i: u64| !#[trigger] final(m).has_alone(i), forall|i: u64| !#[trigger] r.has_alone(i)))]
fn twin(m: &mut PageMap) -> PageMap {
    m.clone()
}
#[cfg_attr(verus_keep_ghost, verus_verify(external_body))]
#[cfg_attr(verus_keep_ghost, verus_spec(ensures final(m).pages() == old(m).pages(), forall|i: u64| !#[trigger] final(m).has_alone(i)))]
fn layer(m: &mut PageMap) {
    *m = m.freeze();
}
#[cfg_attr(verus_keep_ghost, verus_verify(external_body))]
#[cfg_attr(verus_keep_ghost, verus_spec(r => requires f.new() ensures r matches Ok(n) ==> n.new() && n.page().frame == f.page().frame
    && n.page().bytes == (match from { Some(o) => o.page().bytes, None => zeros() })))]
fn filled(f: Frame, from: Option<&Frame>) -> Result<Frame, Unread> {
    // SAFETY: `f` is new and nobody else has it.
    unsafe {
        match from {
            Some(o) => snowglob_flake::raw::copy(o.ready()?, f.ptr(), snowglob_flake::PAGE_SIZE),
            None => std::ptr::write_bytes(f.ptr(), 0, snowglob_flake::PAGE_SIZE),
        }
    }
    Ok(f)
}
