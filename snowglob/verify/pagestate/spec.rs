// The specification of pagestate.rs, inside of its module so that it sees the private fields. Approved by the other lane: see README.md.
verus! {
global size_of usize == 8;

pub use crate::snowglob_flake::{at, zeros, Page};

/// Those from `s` to before `e` that are there.
pub open spec fn inside(m: Map<u64, Page>, s: u64, e: u64) -> Set<u64> { crate::snowglob_flake::inside(m, s, e) }

impl Pages {
    pub closed spec fn pages(self) -> Map<u64, Page> { self.map.pages() }
    /// Nobody else has this page: no other address space, no snapshot, no copy of the machine.
    pub closed spec fn alone(self, i: u64) -> bool { self.map.has_alone(i) }
    /// Frames that this address space is charged for.
    pub closed spec fn frames(self) -> nat { self.map.frames() }
    /// The count is right.
    pub closed spec fn wf(self) -> bool { sound(self.map.pages()) && self.present == self.map.pages().dom().len() && self.told@.len() <= TOLD_MAX }
    /// Whoever remembers something of this page looks again before the address space runs.
    pub closed spec fn listed(self, i: u64) -> bool { self.all || within(self.told@, i) }
    /// Whoever remembers that he may write to a page of this address space looks again before it runs.
    pub closed spec fn rights_gone(self) -> bool { self.rights }
    pub closed spec fn same_pages(self, o: Pages) -> bool { self.map == o.map && self.present == o.present && self.rights == o.rights }
}
/// The pages, and whose they are, are as before.
pub open spec fn untouched(a: Pages, b: Pages) -> bool {
    b.pages() == a.pages() && b.frames() == a.frames() && forall|j: u64| #[trigger] b.alone(j) <==> a.alone(j)
}
/// `PageMap` refuses higher numbers.
pub open spec fn sound(m: Map<u64, Page>) -> bool {
    forall|i: u64| #[trigger] m.contains_key(i) ==> i < crate::snowglob_flake::MAX_PAGES
}
/// `p` is where page `i` is now, and it may be written there: it is there and nobody else has it.
pub open spec fn writable(s: Pages, i: u64, p: *mut u8) -> bool {
    s.pages().contains_key(i) && s.alone(i) && p == at(s.pages()[i].frame)
}
/// Nothing happened to any page but `i`, and no other one is thought to be ours alone that was not. What was told stays told, and another
/// page that is no longer ours alone means that all rights to write are said to be gone.
pub open spec fn only(a: Pages, b: Pages, i: u64) -> bool {
    &&& forall|j: u64| j != i ==> (#[trigger] b.pages().contains_key(j) <==> a.pages().contains_key(j))
    &&& forall|j: u64| j != i && a.pages().contains_key(j) ==> #[trigger] b.pages()[j] == a.pages()[j]
    &&& forall|j: u64| j != i && #[trigger] b.alone(j) ==> a.alone(j)
    &&& forall|j: u64| #[trigger] a.listed(j) ==> b.listed(j)
    &&& a.rights_gone() ==> b.rights_gone()
    &&& forall|j: u64| j != i && #[trigger] a.alone(j) ==> b.alone(j) || b.rights_gone()
}
/// `untouched`, and who has to look again is as before. Nodes of the map may be others.
pub open spec fn same(a: Pages, b: Pages) -> bool {
    untouched(a, b) && a.rights_gone() == b.rights_gone() && forall|j: u64| #[trigger] b.listed(j) <==> a.listed(j)
}
/// What a program reads there: its own page, else what the mapping shows, else zeros.
pub open spec fn seen(s: Pages, i: u64, below: Option<&Frame>) -> Seq<u8> {
    if s.pages().contains_key(i) { s.pages()[i].bytes } else { match below { Some(f) => f.page().bytes, None => zeros() } }
}
/// The list has a piece with this page.
pub open spec fn within(s: Seq<(u64, u64)>, i: u64) -> bool { exists|k: int| 0 <= k < s.len() && (#[trigger] s[k]).0 <= i < s[k].1 }
proof fn pushed(s: Seq<(u64, u64)>, x: (u64, u64))
    ensures forall|j: u64| x.0 <= j < x.1 || within(s, j) ==> #[trigger] within(s.push(x), j)
{
    assert forall|j: u64| x.0 <= j < x.1 || within(s, j) implies #[trigger] within(s.push(x), j) by {
        if x.0 <= j < x.1 {
            assert(s.push(x)[s.len() as int] == x);
        } else {
            let k = choose|k: int| 0 <= k < s.len() && (#[trigger] s[k]).0 <= j < s[k].1;
            assert(s.push(x)[k] == s[k]);
        }
    }
}
pub open spec fn hits(x: Option<(u64, u64)>, j: u64) -> bool { match x { Some(p) => p.0 <= j < p.1, None => false } }
proof fn popped(s: Seq<(u64, u64)>, t: Seq<(u64, u64)>, x: Option<(u64, u64)>)
    requires s.len() == 0 ==> t == s && x is None, s.len() > 0 ==> x == Some(s.last()) && t == s.drop_last()
    ensures forall|j: u64| #[trigger] within(s, j) ==> within(t, j) || hits(x, j)
{
    assert forall|j: u64| #[trigger] within(s, j) implies within(t, j) || hits(x, j) by {
        let k = choose|k: int| 0 <= k < s.len() && (#[trigger] s[k]).0 <= j < s[k].1;
        if k < s.len() - 1 {
            assert(t[k] == s[k]);
        }
    }
}
/// Page numbers are below 2^36, so their count fits.
proof fn fits(m: Map<u64, Page>)
    requires sound(m)
    ensures m.dom().len() <= crate::snowglob_flake::MAX_PAGES
{
    let ints = vstd::set_lib::set_int_range(0, crate::snowglob_flake::MAX_PAGES as int);
    vstd::set_lib::lemma_int_range(0, crate::snowglob_flake::MAX_PAGES as int);
    let f = |i: u64| i as int;
    assert(m.dom().map(f).subset_of(ints));
    vstd::set_lib::lemma_len_subset(m.dom().map(f), ints);
    vstd::set_lib::lemma_map_size(m.dom(), m.dom().map(f), f);
}
proof fn without(m: Map<u64, Page>, r: Set<u64>)
    requires r.subset_of(m.dom())
    ensures m.dom().len() == m.remove_keys(r).dom().len() + r.len()
{
    let (a, b) = (m.dom().difference(r), r);
    assert(m.remove_keys(r).dom() =~= a);
    assert(a.union(b) =~= m.dom());
    assert(a.disjoint(b));
    vstd::set_lib::lemma_set_disjoint_lens(a, b);
}
} // verus!
