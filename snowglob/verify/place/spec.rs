// The specification of place.rs, inside of its module so that it sees the private fields. Approved by the other lane: see README.md.
verus! {

// The product with this file exists for 64 bits only.
global size_of usize == 8;

/// Bytes of a part of one place. Written with the numbers of stub/abi.h.
pub open spec fn size(part: int) -> int {
    if part == 0 { LANES * CTL_SIZE } else { CMD_SIZE as int }
}
pub open spec fn lane_at(i: int) -> int { i * CTL_SIZE }

/// The host gave back the memory of this piece, and nobody has had it since. True only because `erase` says so, and only for
/// the value it made: an `Empty` cannot be copied, and `begin` uses it up.
uninterp spec fn erased(e: Empty) -> bool;

/// The right to use the place with one number, for the proof only. Verus' library shows that no second one for the same number can
/// exist, and it can't be copied. Each `Place` and each `Clean` holds one.
type Right = vstd::resource::imap::GhostIPointsTo<int, ()>;
/// What rights were given out.
type Rights = vstd::resource::imap::GhostIMapAuth<int, ()>;
fn no_rights() -> (r: Tracked<Rights>)
    ensures r@@ == IMap::<int, ()>::empty()
{
    Tracked(Rights::new(IMap::empty()).0)
}
fn new_right(rights: &mut Tracked<Rights>, n: usize) -> (r: Tracked<Right>)
    requires !old(rights)@@.contains_key(n as int)
    ensures final(rights)@@ == old(rights)@@.insert(n as int, ()), final(rights)@.id() == old(rights)@.id(),
        r@.id() == old(rights)@.id(), r@.key() == n
{
    Tracked(rights.borrow_mut().insert(n as int, ()))
}

impl Pages {
    pub closed spec fn begin(self) -> int { self.at@.addr as int }
    pub closed spec fn size(self) -> int { self.len as int }
}
impl Place {
    pub closed spec fn nr(self) -> int { self.n as int }
    /// Where a part of it begins.
    pub closed spec fn base(self, part: int) -> int { self.at@[part]@.addr as int }
    /// Both parts end within the address space.
    pub closed spec fn wf(self) -> bool {
        self.at@[CTL as int]@.addr + size(0) <= usize::MAX && self.at@[CMD as int]@.addr + size(1) <= usize::MAX
    }
}
impl Clean {
    /// Every byte of both parts, and not less, was wiped since the last one had it.
    pub closed spec fn whole(self) -> bool {
        erased(self.ctl) && self.ctl.len == size(0) && erased(self.cmd) && self.cmd.len == size(1)
    }
    /// The same place, no longer said to be empty.
    pub closed spec fn is(self, p: Place) -> bool {
        self.n == p.n && self.right == p.right && self.ctl.at == p.at@[CTL as int] && self.cmd.at == p.at@[CMD as int]
    }
}
impl Stuck {
    /// Those in it.
    uninterp spec fn all(self) -> ISet<Place>;
}
impl Places {
    /// The mappings lie in the address space, and no number is out of range.
    pub closed spec fn wf(self) -> bool {
        &&& forall|i: int| 0 <= i < PARTS ==> (#[trigger] self.at@[i])@.addr + MOST * size(i) <= usize::MAX
        &&& self.next <= MOST
        // Rights exist for the numbers that were given out, and no others.
        &&& forall|n: int| #[trigger] self.rights@@.contains_key(n) <==> 0 <= n < self.next
        &&& forall|i: int| 0 <= i < self.free@.len() ==> self.has(#[trigger] self.free@[i])
        &&& forall|p: Place| #[trigger] self.stuck.all().contains(p) ==> self.has(p)
    }
    /// The same mappings and rights as before. What was given out stays given out.
    pub closed spec fn same(self, old: Places) -> bool {
        self.at == old.at && self.rights@.id() == old.rights@.id() && self.next >= old.next
    }
    /// `p` lies where its number says, and holds the only right to this number.
    pub closed spec fn has(self, p: Place) -> bool {
        &&& p.n < MOST && p.right@.id() == self.rights@.id() && p.right@.key() == p.n
        &&& forall|i: int| 0 <= i < PARTS ==> (#[trigger] p.at@[i])@.addr == self.at@[i]@.addr + p.n * size(i)
    }
    /// The same for one that is empty.
    pub closed spec fn owns(self, c: Clean) -> bool {
        &&& c.n < MOST && c.right@.id() == self.rights@.id() && c.right@.key() == c.n
        &&& c.ctl.at@.addr == self.at@[0]@.addr + c.n * size(0) && c.cmd.at@.addr == self.at@[1]@.addr + c.n * size(1)
    }
}

/// No offset wraps.
proof fn small(i: int)
    requires 0 <= i <= LANES
    ensures 0 <= i * CTL_SIZE <= size(0) < 0x1000_0000
{
    assert(0 <= i * CTL_SIZE <= LANES * CTL_SIZE) by (nonlinear_arith)
        requires 0 <= i <= LANES, CTL_SIZE > 0;
}
/// The place `n` ends before the mapping does.
proof fn place_fits(n: int)
    requires 0 <= n < MOST
    ensures forall|i: int| 0 <= i < PARTS ==> 0 <= #[trigger] (n * size(i)) && n * size(i) + size(i) <= MOST * size(i)
{
    assert forall|i: int| 0 <= i < PARTS implies 0 <= #[trigger] (n * size(i)) && n * size(i) + size(i) <= MOST * size(i) by {
        assert(0 <= n * size(i) && (n + 1) * size(i) <= MOST * size(i)) by (nonlinear_arith) requires 0 <= n < MOST, size(i) > 0;
        assert((n + 1) * size(i) == n * size(i) + size(i)) by (nonlinear_arith);
    }
}
/// Whoever holds a place holds the only one with this number: in the lists, with a process, or in his hand.
proof fn nobody_else(all: Places, tracked p: &mut Place, tracked q: &Place)
    requires all.has(*old(p)), all.has(*q)
    ensures old(p).n != q.n
{
    p.right.borrow_mut().disjoint(q.right.borrow());
}
/// The same for one that was just wiped.
proof fn nobody_else_has_it(all: Places, tracked c: &mut Clean, tracked q: &Place)
    requires all.owns(*old(c)), all.has(*q)
    ensures old(c).n != q.n
{
    c.right.borrow_mut().disjoint(q.right.borrow());
}
/// Two places share no byte.
proof fn places_are_apart(all: Places, p: Place, q: Place, part: int)
    requires all.has(p), all.has(q), p.n < q.n, 0 <= part < PARTS
    ensures p.at@[part]@.addr + size(part) <= q.at@[part]@.addr
{
    assert((p.n + 1) * size(part) <= q.n * size(part)) by (nonlinear_arith) requires p.n < q.n, size(part) > 0;
    assert((p.n + 1) * size(part) == p.n * size(part) + size(part)) by (nonlinear_arith);
}
/// What is handed out of a part is the whole part, and no byte of it twice: so nothing that anybody gets escapes the wiping.
proof fn all_is_wiped(b: int, i: int, j: int)
    ensures
        0 <= b < size(0) ==> exists|k: int| 0 <= k < LANES && #[trigger] lane_at(k) <= b < lane_at(k) + CTL_SIZE,
        0 <= b < size(1) ==> b < CMD_SIZE,
        0 <= i < j < LANES ==> 0 <= lane_at(i) && lane_at(i) + CTL_SIZE <= lane_at(j) && lane_at(j) + CTL_SIZE <= size(0),
{
    if 0 <= b < size(0) {
        let k = b / (CTL_SIZE as int);
        assert(lane_at(k) <= b < lane_at(k) + CTL_SIZE);
    }
}

} // verus!
