use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::arena::{release_raw, retain_raw};
use crate::slab::{Local, Slab};
use crate::{Frame, Unread, PAGE_SIZE};

const BITS: u32 = 6;
const FAN: usize = 1 << BITS;
const MAX_HEIGHT: u32 = 6;
/// Page indices must be below this (256 TiB of address space or file).
pub const MAX_PAGES: u64 = 1 << (BITS * MAX_HEIGHT);

// Leaf slots. Larger values are frame indices that own one reference.
const INHERIT: u32 = 0;
const HOLE: u32 = 1;

/// A tree node: 64 slots of frame indices (leaves) or node indices (inner nodes, 0 = absent).
/// Node 0 is permanently all zero, so lookups walk through absent subtrees without branching.
type Slots = [u32; FAN];

fn nodes() -> &'static Slab {
    static S: OnceLock<Slab> = OnceLock::new();
    S.get_or_init(|| Slab::new(std::mem::size_of::<Slots>(), 1 << 28, 1, false))
}
thread_local!(static LOCAL: Local = Local::new(nodes()));
/// Memory of nodes that nobody uses goes back to the host. Returns bytes.
pub fn give_back_nodes() -> usize {
    nodes().give_back()
}

#[inline]
fn slots(n: u32) -> &'static Slots {
    // SAFETY: callers hold a reference to `n` (or n is 0), and nobody mutates a node they do not
    // own uniquely. The lifetime is only used within calls that borrow the owning tree.
    unsafe { &*nodes().ptr(n).cast() }
}
#[inline]
fn digit(idx: u64, level: u32) -> usize {
    (idx >> (BITS * level)) as usize & (FAN - 1)
}
#[inline]
fn span(level: u32) -> u64 {
    1 << (BITS * level)
}

/// Drop one reference to a node whose children sit at `level` (0: they are frames).
pub(crate) fn release(n: u32, level: u32) {
    if n != 0 && nodes().decref(n) {
        for &c in slots(n) {
            if level > 0 {
                release(c, level - 1);
            } else if c > HOLE {
                release_raw(c);
            }
        }
        nodes().free(&LOCAL, n);
    }
}

/// Make the node named by `slot` exist and belong to this tree alone, then return its slots.
///
/// # Safety
/// `slot` must own its reference, and the caller must have exclusive access to it.
#[inline]
unsafe fn own(slot: &mut u32, level: u32) -> &mut Slots {
    if *slot == 0 {
        *slot = nodes().alloc(&LOCAL);
        nodes().ptr(*slot).cast::<Slots>().write([0; FAN]);
    } else if !nodes().unique(*slot) {
        let old = *slot;
        let new = nodes().alloc(&LOCAL);
        let from = slots(old);
        for &c in from {
            if level == 0 {
                if c > HOLE {
                    retain_raw(c);
                }
            } else if c != 0 {
                nodes().incref(c);
            }
        }
        nodes().ptr(new).cast::<Slots>().write(*from);
        *slot = new;
        release(old, level);
    }
    &mut *nodes().ptr(*slot).cast()
}

/// Persistent radix tree. Its height grows with the largest index, so small files need one node.
#[derive(Default)]
struct Tree {
    root: u32,
    height: u32,
}
impl Clone for Tree {
    fn clone(&self) -> Tree {
        if self.root != 0 {
            nodes().incref(self.root);
        }
        Tree { ..*self }
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        #[cfg(feature = "native")]
        if self.root != 0 && crate::arena::limbo::keep_map(self.root, self.height - 1) {
            return;
        }
        if self.root != 0 {
            release(self.root, self.height - 1);
        }
    }
}
impl Tree {
    #[inline]
    fn slot(&self, idx: u64) -> &u32 {
        if idx >= span(self.height) || self.height == 0 {
            return &slots(0)[0];
        }
        let mut n = self.root;
        for level in (1..self.height).rev() {
            n = slots(n)[digit(idx, level)];
        }
        &slots(n)[digit(idx, 0)]
    }
    #[inline]
    fn slot_mut(&mut self, idx: u64) -> &mut u32 {
        assert!(idx < MAX_PAGES, "page index out of range");
        while self.height == 0 || idx >= span(self.height) {
            if self.root != 0 {
                let mut top = 0;
                // SAFETY: `top` is a local slot; the old root's reference moves into the new node.
                unsafe { own(&mut top, self.height)[0] = self.root };
                self.root = top;
            }
            self.height += 1;
        }
        let mut s = &mut self.root;
        for level in (0..self.height).rev() {
            // SAFETY: `s` belongs to this tree, exclusively borrowed, and every node above it was
            // just made unique.
            s = unsafe { &mut own(s, level)[digit(idx, level)] };
        }
        s
    }
    /// Reset covered slots to "inherit"; returns how many frames were dropped.
    fn clear(&mut self, r: &Range<u64>) -> usize {
        match self.root {
            0 => 0,
            // SAFETY: this tree is exclusively borrowed.
            _ => unsafe { clear(&mut self.root, self.height - 1, 0, r) },
        }
    }
    fn view(&self) -> View {
        View { node: self.root, height: self.height }
    }
}
unsafe fn clear(slot: &mut u32, level: u32, at: u64, r: &Range<u64>) -> usize {
    let step = span(level);
    let lo = r.start.saturating_sub(at) / step;
    let hi = r.end.saturating_sub(at).div_ceil(step).min(FAN as u64);
    let hit = lo.min(hi) as usize..hi as usize;
    if slots(*slot)[hit.clone()].iter().all(|&c| c == 0) {
        return 0;
    }
    let mut freed = 0;
    let s = own(slot, level);
    for i in hit {
        let start = at + i as u64 * step;
        if level == 0 {
            let old = std::mem::replace(&mut s[i], INHERIT);
            if old > HOLE {
                release_raw(old);
                freed += 1;
            }
        } else if s[i] != 0 {
            freed += clear(&mut s[i], level - 1, start, r);
            // Page by page, even where all of it goes: a page that another map shares has to wait (`limbo`), which giving up
            // a shared node would skip. An empty node says the same as none. Left standing, a program that maps and unmaps at
            // ever new addresses, as V8 does, would collect tens of thousands, and every walk visits them.
            if slots(s[i]).iter().all(|&c| c == 0) {
                release(std::mem::replace(&mut s[i], 0), level - 1);
            }
        }
    }
    freed
}

/// A subtree seen as if it had any greater height, so trees of different heights can be compared.
#[derive(Clone, Copy, PartialEq)]
struct View {
    node: u32,
    height: u32,
}
impl View {
    /// Slot `i` of the virtual node at `level`; at level 0 use `leaf` instead.
    fn child(self, level: u32, i: usize) -> View {
        if self.height > level {
            View { node: slots(self.node)[i], height: level }
        } else if i == 0 {
            self
        } else {
            View { node: 0, height: 0 }
        }
    }
    fn leaf(self) -> &'static Slots {
        slots(self.node)
    }
}
/// Visit frames of `d` layered over `b` in index order.
fn walk(d: View, b: View, level: u32, at: u64, r: &Range<u64>, f: &mut impl FnMut(u64, &Frame)) {
    if d.node == 0 && b.node == 0 {
        return;
    }
    for i in 0..FAN {
        let start = at + i as u64 * span(level);
        if start >= r.end || start + span(level) <= r.start {
            continue;
        }
        if level > 0 {
            walk(d.child(level, i), b.child(level, i), level - 1, start, r, f);
        } else if let Some(fr) = pick(&d.leaf()[i], &b.leaf()[i]) {
            f(start, fr);
        }
    }
}
fn diff(a: View, b: View, level: u32, at: u64, out: &mut Vec<u64>) {
    if a.node == b.node && (a.node == 0 || a.height == b.height) {
        return;
    }
    for i in 0..FAN {
        let start = at + i as u64 * span(level);
        if level > 0 {
            diff(a.child(level, i), b.child(level, i), level - 1, start, out);
        } else if a.leaf()[i] != b.leaf()[i] {
            out.push(start);
        }
    }
}
#[inline]
fn pick<'a>(delta: &'a u32, base: &'a u32) -> Option<&'a Frame> {
    let s = if *delta == INHERIT { base } else { delta };
    // SAFETY: Frame is a transparent u32, and slots above HOLE own a reference.
    (*s > HOLE).then(|| unsafe { &*(s as *const u32).cast::<Frame>() })
}

/// PK_SHAREDOWN=1, in builds for tests only: the control of `pk snap`, a page below a node that a copy of the map has too is taken for ours.
fn shared_is_ours() -> bool {
    #[cfg(feature = "hostile")]
    {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| crate::switch("PK_SHAREDOWN").is_ok())
    }
    #[cfg(not(feature = "hostile"))]
    false
}

/// Persistent sparse map from page index to frame. `Clone` is O(1).
///
/// The optional base layer is shared by every machine started from a template. Lookups in it touch
/// no reference counts, so cores booting from the same template do not contend.
#[derive(Clone, Default)]
pub struct PageMap {
    base: Option<Arc<Tree>>,
    delta: Tree,
    /// Frames held by the delta. Shared frames are counted once per map.
    own: usize,
}

impl PageMap {
    pub fn new() -> PageMap {
        PageMap::default()
    }
    #[inline]
    pub fn get(&self, idx: u64) -> Option<&Frame> {
        pick(self.delta.slot(idx), self.base.as_ref().map_or(&0, |b| b.slot(idx)))
    }

    /// `own_ptr`, only for pages in memory that no guest writes meanwhile: see `Frame::bytes`.
    pub fn get_mut(&mut self, idx: u64) -> &mut [u8; PAGE_SIZE] {
        // SAFETY: a page that belongs to this map alone.
        unsafe { &mut *self.own_ptr(idx).expect("a page in memory").cast() }
    }
    /// Where to write the page at `idx`: allocates zeroes if absent, copies if shared. If it can't be read nothing has changed.
    pub fn own_ptr(&mut self, idx: u64) -> Result<*mut u8, Unread> {
        let PageMap { base, delta, own } = self;
        let s = delta.slot_mut(idx);
        if *s <= HOLE {
            let below = base.as_ref().and_then(|b| pick(s, b.slot(idx)));
            *s = below.map_or_else(|| Ok(Frame::zeroed()), Frame::copy)?.into_raw();
            *own += 1;
        }
        // SAFETY: the slot holds a frame, Frame is a transparent u32, and writing the handle
        // through own_ptr keeps the slot's ownership of exactly one reference.
        unsafe { &mut *(s as *mut u32).cast::<Frame>() }.own_ptr()
    }

    /// Would `get_mut` return the present page without copying anything?
    #[cfg(feature = "native")]
    pub fn is_owned(&self, idx: u64) -> bool {
        let t = &self.delta;
        if t.height == 0 || idx >= span(t.height) {
            return false;
        }
        let mut n = t.root;
        for level in (0..t.height).rev() {
            if n == 0 || !nodes().unique(n) && !shared_is_ours() {
                return false;
            }
            n = slots(n)[digit(idx, level)];
        }
        n > HOLE && crate::arena::is_unique_raw(n)
    }
    pub fn insert(&mut self, idx: u64, f: Frame) {
        let old = std::mem::replace(self.delta.slot_mut(idx), f.into_raw());
        if old > HOLE {
            release_raw(old);
        } else {
            self.own += 1;
        }
    }
    pub fn remove(&mut self, idx: u64) {
        self.remove_range(idx..idx.saturating_add(1));
    }
    /// Drop every page in `r`. Cost follows the number of present pages, not the range length.
    pub fn remove_range(&mut self, r: Range<u64>) {
        if r.start >= r.end {
            return;
        }
        self.own -= self.delta.clear(&r);
        if let Some(b) = &self.base {
            let v = b.view();
            let delta = &mut self.delta;
            if v.height > 0 {
                walk(View { node: 0, height: 0 }, v, v.height - 1, 0, &r, &mut |i, _| {
                    *delta.slot_mut(i) = HOLE;
                });
            }
        }
    }

    /// Frames in this map's private delta (an upper bound on what it adds over its template).
    pub fn own_frames(&self) -> usize {
        self.own
    }

    /// Visit all present pages in index order.
    pub fn for_each(&self, r: Range<u64>, mut f: impl FnMut(u64, &Frame)) {
        let d = self.delta.view();
        let b = self.base.as_ref().map_or(View { node: 0, height: 0 }, |b| b.view());
        if let Some(top) = d.height.max(b.height).checked_sub(1) {
            walk(d, b, top, 0, &r, &mut f);
        }
    }

    /// Indices whose contents may differ from `old`, in order, pruning shared subtrees. `None` when
    /// the maps have different templates, so everything must be treated as changed.
    pub fn diff(&self, old: &PageMap) -> Option<Vec<u64>> {
        match (&self.base, &old.base) {
            (None, None) => {}
            (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
            _ => return None,
        }
        let mut out = Vec::new();
        if let Some(top) = self.delta.height.max(old.delta.height).checked_sub(1) {
            diff(self.delta.view(), old.delta.view(), top, 0, &mut out);
        }
        out.retain(|&i| self.get(i).map(Frame::index) != old.get(i).map(Frame::index));
        Some(out)
    }

    /// Fold everything into a new immutable base layer. Do this once when sealing a template.
    /// A map that already has a base keeps it and its delta: the delta tree is immutable already,
    /// and folding it into a new base `Arc` would break `diff` against the old base, so a fork
    /// point would be encoded whole instead of as what differs from its template (issue #174).
    pub fn freeze(&self) -> PageMap {
        match &self.base {
            None => PageMap { base: Some(Arc::new(self.delta.clone())), ..PageMap::new() },
            Some(b) => PageMap { base: Some(b.clone()), delta: self.delta.clone(), own: self.own },
        }
    }
}

/// The frames that only these maps hold, in ascending order. What anybody else has too, by a copy of a map or in any other way, is left out: a node or a
/// frame counts only if all references to it were found, coming from nodes that count themselves or from `held`: frames the caller has one more reference
/// to each, which nobody uses meanwhile.
#[cfg(feature = "native")]
pub fn only_in<'a>(maps: impl Iterator<Item = &'a PageMap>, held: &[u32]) -> Vec<u32> {
    use std::collections::HashMap;
    // PK_TAKEALL=1, the control of the server's test `copies_of_machines_on_the_disk`: what others have too counts as well.
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let all = *ALL.get_or_init(|| crate::switch("PK_TAKEALL").is_ok());
    let mut at: Vec<HashMap<u32, u32>> = vec![HashMap::new(); MAX_HEIGHT as usize];
    for m in maps.filter(|m| m.delta.root != 0) {
        *at[m.delta.height as usize - 1].entry(m.delta.root).or_default() += 1;
    }
    let mut found: HashMap<u32, u32> = HashMap::new();
    for level in (0..MAX_HEIGHT as usize).rev() {
        let (low, high) = at.split_at_mut(level);
        for (&n, _) in high[0].iter().filter(|(&n, &c)| all || nodes().count(n) == c) {
            let to = low.last_mut().unwrap_or(&mut found);
            slots(n).iter().filter(|&&c| c > if level == 0 { HOLE } else { 0 }).for_each(|&c| *to.entry(c).or_default() += 1);
        }
    }
    held.iter().for_each(|&i| *found.entry(i).or_default() += 1);
    let mut v: Vec<u32> = found.into_iter().filter(|&(i, c)| all || crate::arena::count_raw(i) == c).map(|f| f.0).collect();
    v.sort_unstable();
    v
}
/// `(live, ever touched)` map nodes, for leak checks and memory accounting.
pub fn node_stats() -> (usize, usize) {
    nodes().stats()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Everything is given back, even when maps are dropped on other threads.
    #[test]
    fn no_leaks_across_threads() {
        // Counters are process-wide, so run the check alone in a child process.
        if std::env::var_os("SNOWGLOB_LEAK_CHILD").is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "map::tests::no_leaks_across_threads"])
                .env("SNOWGLOB_LEAK_CHILD", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
            return;
        }
        let mut t = PageMap::new();
        // Miri takes minutes for as much as we do otherwise.
        let (pages, rounds) = if cfg!(miri) { (300, 6) } else { (5000, 300) };
        (0..pages).for_each(|i| t.get_mut(i * 37)[0] = i as u8);
        t = t.freeze();
        std::thread::scope(|s| {
            for k in 0..4u64 {
                let t = &t;
                s.spawn(move || {
                    for n in 0..rounds {
                        let mut a = t.clone();
                        (0..pages / 25).for_each(|i| a.get_mut((i * 41 + n) % 185_000)[1] = k as u8);
                        let mut b = a.clone();
                        a.remove_range(n * 50..n * 90);
                        b.get_mut(41 + n)[2] = 9;
                        assert!(a.diff(&b).is_some());
                        std::thread::spawn(move || drop(b)).join().unwrap();
                    }
                });
            }
        });
        drop(t);
        assert_eq!((crate::arena_stats().0, node_stats().0), (0, 0));
    }

    #[test]
    fn unmapped_places_leave_no_nodes() {
        let mut m = PageMap::new();
        m.insert(1, Frame::zeroed());
        // A second map shares the nodes: neither may lose what the other has.
        for i in 1..1000u64 {
            let at = (i * 0x9e37_79b9) % (1 << 35);
            m.insert(at, Frame::zeroed());
            let other = m.clone();
            m.remove_range(at..at + 1);
            assert!(m.get(at).is_none() && other.get(at).is_some() && other.get(1).is_some());
        }
        fn nodes(n: u32, level: u32) -> usize {
            1 + if level == 0 { 0 } else { slots(n).iter().filter(|&&c| c != 0).map(|&c| nodes(c, level - 1)).sum() }
        }
        assert_eq!((nodes(m.delta.root, m.delta.height - 1), m.own), (m.delta.height as usize, 1));
    }
    #[test]
    fn clone_isolates_writes() {
        let mut a = PageMap::new();
        a.get_mut(5)[0] = 1;
        let mut b = a.clone();
        b.get_mut(5)[0] = 2;
        assert_eq!((a.get(5).unwrap().bytes()[0], b.get(5).unwrap().bytes()[0]), (1, 2));
        assert_eq!(b.diff(&a), Some(vec![5]));
    }

    /// A fork point freezes the memory of a session that descends from a template. The freeze must
    /// not fold the delta into a new base layer: the copy is encoded as what differs from the
    /// template, and a new base `Arc` would make `diff` return `None`, so every page of a large
    /// image would be written instead of only the changed ones (issue #174: a fork after a command
    /// took about 510 ms with a 1.6 GB Debian image, 19 ms with Alpine).
    #[test]
    fn a_frozen_copy_still_diffs_against_its_template() {
        // The template: a map with a base layer, as after `seal_template`.
        let mut template = PageMap::new();
        (0..1000u64).for_each(|i| template.get_mut(i * 4096)[0] = i as u8);
        let template = template.freeze();
        // A session cloned from it writes a few pages; they land in the delta.
        let mut session = template.clone();
        session.get_mut(5 * 4096)[0] = 99;
        session.get_mut(7 * 4096)[0] = 98;
        // The fork point freezes the session's memory, as `branch_point` does.
        let fork_point = session.freeze();
        // Delta encoding against the template must still work: only the two written pages differ.
        let d = fork_point.diff(&template);
        assert_eq!(d, Some(vec![5 * 4096, 7 * 4096]), "a frozen copy must diff against its template, not return None");
        // The control: a map with a genuinely different base still returns None.
        let other = PageMap::new().freeze();
        assert_eq!(fork_point.diff(&other), None);
        // And the frozen copy reads back what was written.
        assert_eq!(fork_point.get(5 * 4096).unwrap().bytes()[0], 99);
        assert_eq!(fork_point.get(7 * 4096).unwrap().bytes()[0], 98);
        assert_eq!(fork_point.get(0).unwrap().bytes()[0], 0);
    }

    /// Random operations against a plain-map model, across clones and freezes.
    #[test]
    fn matches_model() {
        type Model = BTreeMap<u64, u8>;
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let mut live: Vec<(PageMap, Model)> = vec![Default::default()];
        for step in 0..60_000u64 {
            let k = rnd(live.len() as u64) as usize;
            let idx = if rnd(4) == 0 { MAX_PAGES - 1 - rnd(300) } else { rnd(700) };
            match rnd(100) {
                0..=59 => {
                    live[k].0.get_mut(idx)[7] = step as u8;
                    live[k].1.insert(idx, step as u8);
                }
                60..=79 => {
                    let end = (idx + rnd(100)).min(MAX_PAGES);
                    live[k].0.remove_range(idx..end);
                    live[k].1.retain(|i, _| !(idx..end).contains(i));
                }
                80..=89 => {
                    let c = live[k].clone();
                    if live.len() < 12 {
                        live.push(c)
                    } else {
                        live[(k + 1) % 12] = c
                    }
                }
                90 => live[k].0 = live[k].0.freeze(),
                _ => {
                    let got = live[k].0.get(idx).map(|f| f.bytes()[7]);
                    assert_eq!(got, live[k].1.get(&idx).copied(), "step {step} idx {idx}");
                }
            }
            if step % 997 == 0 {
                let mut seen = Model::new();
                live[k].0.for_each(0..MAX_PAGES, |i, f| {
                    seen.insert(i, f.bytes()[7]);
                });
                assert_eq!(seen, live[k].1);
                let j = rnd(live.len() as u64) as usize;
                if let Some(d) = live[k].0.diff(&live[j].0) {
                    for i in (0..700).chain(MAX_PAGES - 300..MAX_PAGES) {
                        if live[k].1.get(&i) != live[j].1.get(&i) {
                            assert!(d.contains(&i));
                        }
                    }
                }
            }
        }
    }
}
#[cfg(all(test, feature = "native"))]
mod waits {
    use super::*;
    /// What the proof of the kernel's pagestate.rs takes for granted: a change of one page, or of a range, leaves every other page ours alone
    /// if it was, and makes none so. Otherwise a process could write into what somebody else has, and nobody would have told it.
    #[test]
    fn a_change_leaves_whose_the_other_pages_are() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        // Two parts far from each other, so that nodes of every level are shared, copied and made.
        const FAR: u64 = MAX_PAGES - 300;
        let all = || (0..700).chain(FAR..MAX_PAGES);
        let (mut m, mut copies, mut seen) = (PageMap::new(), Vec::new(), [0; 2]);
        for step in 0..6000 {
            let i = if rnd(4) == 0 { FAR + rnd(300) } else { rnd(700) };
            let end = (i + 1 + rnd(40)).min(MAX_PAGES);
            let was: Vec<bool> = all().map(|j| m.is_owned(j)).collect();
            let what = rnd(100);
            let changed = match what {
                0..=39 => m.own_ptr(i).map(|_| i..i + 1).unwrap(),
                40..=79 => {
                    m.insert(i, Frame::zeroed());
                    i..i + 1
                }
                80..=94 => {
                    m.remove_range(i..end);
                    i..end
                }
                95..=97 => {
                    copies.push(m.clone());
                    continue;
                }
                98 => {
                    copies.pop();
                    continue;
                }
                _ => {
                    copies.push(m.freeze());
                    m = copies.last().unwrap().clone();
                    continue;
                }
            };
            for (j, was) in all().zip(was).filter(|(j, _)| !changed.contains(j)) {
                seen[was as usize] += 1;
                assert_eq!(m.is_owned(j), was, "step {step}: page {j}, by a change ({what}) of {changed:?}");
            }
        }
        assert!(seen.iter().all(|&n| n > 100_000), "too few of one kind to say anything: {seen:?}");
    }
    /// A CPU may still have the page mapped for the process that unmapped it: until then the other one must not write in place.
    #[test]
    fn a_shared_page_waits_when_its_whole_node_goes() {
        for n in [1u64, 64, 4096] {
            let mut a = PageMap::new();
            (0..n + 1).for_each(|i| a.insert(i, Frame::zeroed()));
            let mut b = a.clone();
            crate::limbo();
            a.remove_range(0..n);
            // What only `a` had above no longer matters; `b` touches its page.
            assert!(!b.is_owned(0), "{n} pages: still mapped by a CPU, and already writable in place");
            let at = b.get(0).unwrap().ptr();
            assert_ne!(b.get_mut(0).as_ptr(), at.cast_const().cast(), "{n} pages: written in place");
            crate::end_limbo();
        }
    }
    #[test]
    fn a_shared_page_waits_when_its_whole_map_goes() {
        let mut a = PageMap::new();
        (0..64).for_each(|i| a.insert(i, Frame::zeroed()));
        let b = a.clone();
        crate::limbo();
        drop(a);
        assert!(!b.is_owned(0), "still mapped by a CPU, and already writable in place");
        crate::end_limbo();
        assert!(b.is_owned(0));
    }
}
