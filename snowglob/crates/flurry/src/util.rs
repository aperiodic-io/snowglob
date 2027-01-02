//! Copy-on-write tables, the machine's random stream and the serialization codec.
use std::collections::VecDeque;
use std::sync::atomic::{fence, Ordering::Acquire};
use std::sync::Arc;

use snowglob_fs::{PageSink, PageSource};

pub struct W<'a> {
    pub out: &'a mut Vec<u8>,
    pub sink: &'a mut dyn PageSink,
}
pub struct R<'a> {
    pub inp: &'a [u8],
    pub src: &'a mut dyn PageSource,
}
/// Compact binary encoding. `dec` must survive arbitrary input.
pub trait Codec: Sized {
    fn enc(&self, w: &mut W);
    fn dec(r: &mut R) -> Option<Self>;
}

impl Codec for u8 {
    fn enc(&self, w: &mut W) {
        w.out.push(*self)
    }
    fn dec(r: &mut R) -> Option<u8> {
        let (&b, rest) = r.inp.split_first()?;
        r.inp = rest;
        Some(b)
    }
}
impl Codec for bool {
    fn enc(&self, w: &mut W) {
        w.out.push(*self as u8)
    }
    fn dec(r: &mut R) -> Option<bool> {
        match u8::dec(r)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl Codec for u64 {
    fn enc(&self, w: &mut W) {
        snowglob_seal::varint::put(w.out, *self)
    }
    /// Of the tenth byte only one bit has room: any other is damage, not a number (wire's `get`).
    fn dec(r: &mut R) -> Option<u64> {
        snowglob_seal::varint::get(&mut r.inp)
    }
}
macro_rules! codec_int {
    ($($t:ty),*) => {$(
        impl Codec for $t {
            fn enc(&self, w: &mut W) { (*self as i64 as u64).enc(w) }
            fn dec(r: &mut R) -> Option<$t> {
                let v = u64::dec(r)?;
                let x = v as $t;
                (x as i64 as u64 == v).then_some(x)
            }
        }
    )*};
}
codec_int!(u16, u32, usize, i32, i64);

impl<T: Codec> Codec for Option<T> {
    fn enc(&self, w: &mut W) {
        self.is_some().enc(w);
        if let Some(v) = self {
            v.enc(w)
        }
    }
    fn dec(r: &mut R) -> Option<Self> {
        Some(if bool::dec(r)? { Some(T::dec(r)?) } else { None })
    }
}
impl<T: Codec> Codec for Vec<T> {
    fn enc(&self, w: &mut W) {
        self.len().enc(w);
        self.iter().for_each(|x| x.enc(w));
    }
    fn dec(r: &mut R) -> Option<Self> {
        let n = usize::dec(r)?;
        // Every element takes at least one byte, so this bounds the allocation.
        if n > r.inp.len() {
            return None;
        }
        let mut v = Vec::new();
        for _ in 0..n {
            v.push(T::dec(r)?);
        }
        Some(v)
    }
}
impl<T: Codec> Codec for VecDeque<T> {
    fn enc(&self, w: &mut W) {
        self.len().enc(w);
        self.iter().for_each(|x| x.enc(w));
    }
    fn dec(r: &mut R) -> Option<Self> {
        Vec::dec(r).map(Into::into)
    }
}
impl<T: Codec> Codec for Arc<T> {
    fn enc(&self, w: &mut W) {
        (**self).enc(w)
    }
    fn dec(r: &mut R) -> Option<Self> {
        T::dec(r).map(Arc::new)
    }
}
impl<T: Codec> Codec for Box<T> {
    fn enc(&self, w: &mut W) {
        (**self).enc(w)
    }
    fn dec(r: &mut R) -> Option<Self> {
        T::dec(r).map(Box::new)
    }
}
impl<T: Codec + Clone> Codec for Arc<[T]> {
    fn enc(&self, w: &mut W) {
        self.len().enc(w);
        self.iter().for_each(|x| x.enc(w));
    }
    fn dec(r: &mut R) -> Option<Self> {
        Vec::dec(r).map(Into::into)
    }
}
impl<T: Codec, const N: usize> Codec for [T; N] {
    fn enc(&self, w: &mut W) {
        self.iter().for_each(|x| x.enc(w));
    }
    fn dec(r: &mut R) -> Option<Self> {
        let mut v = Vec::with_capacity(N);
        for _ in 0..N {
            v.push(T::dec(r)?);
        }
        v.try_into().ok()
    }
}
impl<A: Codec, B: Codec> Codec for (A, B) {
    fn enc(&self, w: &mut W) {
        self.0.enc(w);
        self.1.enc(w);
    }
    fn dec(r: &mut R) -> Option<Self> {
        Some((A::dec(r)?, B::dec(r)?))
    }
}
impl<A: Codec, B: Codec, C: Codec, D: Codec> Codec for (A, B, C, D) {
    fn enc(&self, w: &mut W) {
        self.0.enc(w);
        self.1.enc(w);
        self.2.enc(w);
        self.3.enc(w);
    }
    fn dec(r: &mut R) -> Option<Self> {
        Some((A::dec(r)?, B::dec(r)?, C::dec(r)?, D::dec(r)?))
    }
}
impl<A: Codec, B: Codec, C: Codec> Codec for (A, B, C) {
    fn enc(&self, w: &mut W) {
        self.0.enc(w);
        self.1.enc(w);
        self.2.enc(w);
    }
    fn dec(r: &mut R) -> Option<Self> {
        Some((A::dec(r)?, B::dec(r)?, C::dec(r)?))
    }
}

pub use crate::codec;
/// Implement [`Codec`] field by field. Destructuring makes a forgotten field a compile error.
#[macro_export]
macro_rules! codec {
    // `if`: a value for which this doesn't hold is refused.
    (struct $n:ident { $($f:ident),* $(,)? } $(if $ok:path)?) => {
        impl $crate::util::Codec for $n {
            fn enc(&self, w: &mut $crate::util::W) { let $n { $($f),* } = self; $($f.enc(w);)* }
            fn dec(r: &mut $crate::util::R) -> Option<Self> {
                $(let $f = $crate::util::Codec::dec(r)?;)*
                let v = $n { $($f),* };
                $(if !$ok(&v) { return None; })?
                Some(v)
            }
        }
    };
    (enum $n:ident { $($t:literal => $v:ident $(($($a:ident),*))? $({$($b:ident),*})?),* $(,)? } $(if $ok:path)?) => {
        impl $crate::util::Codec for $n {
            fn enc(&self, w: &mut $crate::util::W) {
                match self { $($n::$v $(($($a),*))? $({$($b),*})? => { w.out.push($t); $($($a.enc(w);)*)? $($($b.enc(w);)*)? })* }
            }
            fn dec(r: &mut $crate::util::R) -> Option<Self> {
                let v = match <u8 as $crate::util::Codec>::dec(r)? {
                    $($t => {
                        $($(let $a = $crate::util::Codec::dec(r)?;)*)?
                        $($(let $b = $crate::util::Codec::dec(r)?;)*)?
                        $n::$v $(($($a),*))? $({$($b),*})?
                    })*
                    _ => return None,
                };
                $(if !$ok(&v) { return None; })?
                Some(v)
            }
        }
    };
}
/// Counters and points in time of a running machine stay far below this; from there on sums could wrap.
pub const FAR: u64 = 1 << 60;

/// `Arc::make_mut` without its locked instruction, which dominated system calls. That one guards
/// against `Weak` pointers; this crate never creates any (`Arc::downgrade` appears nowhere, and
/// the `Arc`s below are private to `Table` and `Map`, which show them to nobody).
/// ```compile_fail,E0308
/// fn f(t: &snowglob_flurry::util::Table<u8>) -> std::sync::Weak<u8> { std::sync::Arc::downgrade(t.raw().0.next().unwrap().unwrap()) }
/// ```
/// ```
/// fn f(t: &snowglob_flurry::util::Table<u8>) -> u8 { *t.raw().0.next().unwrap().unwrap() }
/// ```
#[inline]
fn own<T: Clone + 'static>(a: &mut Arc<T>) -> &mut T {
    if Arc::strong_count(a) != 1 {
        // Shared since a copy was made at rest. What is made here is the late half of that, for an address space and nothing else that shares
        // pages: `Copied` makes its process lose every right to write before it runs again.
        let late = std::any::TypeId::of::<T>() == std::any::TypeId::of::<crate::mm::Mm>();
        *a = Arc::new(if late {
            // SAFETY: `Copied` makes the process lose every write right before it runs again.
            unsafe { snowglob_flake::seen_to(|| T::clone(a)) }
        } else {
            T::clone(a)
        });
    }
    // Pairs with the release in the drop of the last other reference.
    fence(Acquire);
    // SAFETY: ours is the only reference, it is borrowed mutably, and no `Weak` can revive another.
    unsafe { &mut *(Arc::as_ptr(a) as *mut T) }
}

/// Objects addressed by small ids. `Clone` is one reference count; the first change after a clone
/// copies the pointer vector, and each touched object once.
///
/// POC: a delta list overrides base entries, so `get_mut` after a clone is O(1) instead of O(n).
/// `insert`/`remove`/`raw`/`enc` consolidate or apply the delta.
pub struct Table<T> {
    base: Arc<Inner<T>>,
    delta: Vec<(u32, Option<Arc<T>>)>,
}
struct Inner<T> {
    v: Vec<Option<Arc<T>>>,
    free: Vec<u32>,
}
impl<T> Clone for Inner<T> {
    fn clone(&self) -> Self {
        Inner { v: self.v.clone(), free: self.free.clone() }
    }
}
impl<T> Clone for Table<T> {
    fn clone(&self) -> Self {
        snowglob_flake::may_copy();
        Table { base: self.base.clone(), delta: self.delta.clone() }
    }
}
impl<T> Default for Table<T> {
    fn default() -> Self {
        Table { base: Arc::new(Inner { v: Vec::new(), free: Vec::new() }), delta: Vec::new() }
    }
}
impl<T: Clone + 'static> Table<T> {
    /// Apply the delta to the base, copying the base vector if shared.
    fn consolidate(&mut self) {
        if self.delta.is_empty() {
            return;
        }
        let delta = std::mem::take(&mut self.delta);
        let inner = own(&mut self.base);
        for (id, entry) in delta {
            let i = id as usize;
            if i < inner.v.len() {
                inner.v[i] = entry;
            }
        }
    }
    /// Objects that no copy of this table has too.
    #[cfg(feature = "native")]
    pub(crate) fn own(&self) -> impl Iterator<Item = &T> {
        let alone = Arc::strong_count(&self.base) == 1 && self.delta.is_empty();
        self.base.v.iter().flatten().filter(move |t| alone && Arc::strong_count(t) == 1).map(|t| &**t)
    }
    #[inline]
    pub fn get(&self, id: u32) -> Option<&T> {
        for (i, e) in self.delta.iter().rev() {
            if *i == id {
                return e.as_deref();
            }
        }
        self.base.v.get(id as usize)?.as_deref()
    }
    #[inline]
    pub fn get_mut(&mut self, id: u32) -> Option<&mut T> {
        // Fast path: the base is uniquely owned and no delta is pending; mutate in place.
        if self.delta.is_empty() && Arc::strong_count(&self.base) == 1 {
            return own(&mut self.base).v.get_mut(id as usize)?.as_mut().map(own);
        }
        if let Some(pos) = self.delta.iter().rposition(|(i, _)| *i == id) {
            return self.delta[pos].1.as_mut().map(own);
        }
        if self.base.v.get(id as usize)?.is_none() {
            return None;
        }
        let entry = self.base.v[id as usize].clone();
        self.delta.push((id, entry));
        self.delta.last_mut().unwrap().1.as_mut().map(own)
    }
    pub fn insert(&mut self, t: T) -> u32 {
        self.consolidate();
        let i = own(&mut self.base);
        match i.free.pop() {
            Some(id) => {
                i.v[id as usize] = Some(Arc::new(t));
                id
            }
            None => {
                i.v.push(Some(Arc::new(t)));
                i.v.len() as u32 - 1
            }
        }
    }
    pub fn remove(&mut self, id: u32) -> Option<T> {
        self.get(id)?;
        self.consolidate();
        let i = own(&mut self.base);
        let mut t = i.v[id as usize].take()?;
        i.free.push(id);
        own(&mut t);
        Arc::try_unwrap(t).ok()
    }
    pub fn len(&self) -> usize {
        self.base.v.len() - self.base.free.len()
    }
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        let delta = &self.delta;
        self.base.v.iter().enumerate().filter_map(move |(i, t)| {
            let id = i as u32;
            for (d_id, d_entry) in delta.iter().rev() {
                if *d_id == id {
                    return d_entry.as_deref().map(|t| (id, t));
                }
            }
            t.as_deref().map(|t| (id, t))
        })
    }
}
impl<T> Table<T> {
    /// Every place, empty ones too, and the list of those. Delta overrides are applied.
    pub fn raw(&self) -> (impl ExactSizeIterator<Item = Option<&T>> + '_, &Vec<u32>) {
        let delta = &self.delta;
        let iter = self.base.v.iter().enumerate().map(move |(i, e)| {
            let id = i as u32;
            for (d_id, d_entry) in delta.iter().rev() {
                if *d_id == id {
                    return d_entry.as_deref();
                }
            }
            e.as_deref()
        });
        (iter, &self.base.free)
    }
    fn checked(v: Vec<Option<Arc<T>>>, free: Vec<u32>) -> Option<Table<T>> {
        // The free list must name exactly the empty slots, once each.
        let mut seen = vec![false; v.len()];
        for &f in &free {
            if v.get(f as usize)?.is_some() || std::mem::replace(&mut seen[f as usize], true) {
                return None;
            }
        }
        (free.len() == v.iter().filter(|x| x.is_none()).count()).then(|| Table {
            base: Arc::new(Inner { v, free }),
            delta: Vec::new(),
        })
    }
    pub fn from_raw(v: Vec<Option<T>>, free: Vec<u32>) -> Option<Table<T>> {
        Self::checked(v.into_iter().map(|t| t.map(Arc::new)).collect(), free)
    }
}
/// What an object of a `Weighed` table costs our own process, in bytes.
pub trait Weight {
    fn weight(&self) -> usize;
    /// An empty queue holds memory that it had needed.
    fn slack(&self) -> bool;
    fn trim(&mut self);
}
/// What a list of these weighs, by how many there are.
pub trait Listed {
    fn list(n: usize) -> usize;
}
impl<T: Listed> Weight for Vec<T> {
    fn weight(&self) -> usize {
        T::list(self.len())
    }
    fn slack(&self) -> bool {
        false
    }
    fn trim(&mut self) {}
}
/// A table whose objects hold what guests put in queues. Whatever hands out an object to be changed notes its number, and `weigh` looks at those
/// again: no way to fill a queue can forget to count.
pub struct Weighed<T> {
    all: Table<T>,
    /// Bytes by number, as last weighed.
    each: Arc<Vec<usize>>,
    total: usize,
    /// Touched since then: mostly two that talk to each other. `NONE`: free.
    two: [u32; 2],
    more: Vec<u32>,
}
const NONE: u32 = u32::MAX;
impl<T> Clone for Weighed<T> {
    fn clone(&self) -> Self {
        Weighed { all: self.all.clone(), each: self.each.clone(), total: self.total, two: self.two, more: self.more.clone() }
    }
}
impl<T> Default for Weighed<T> {
    fn default() -> Self {
        Weighed { all: Default::default(), each: Default::default(), total: 0, two: [NONE; 2], more: Vec::new() }
    }
}
impl<T> std::ops::Deref for Weighed<T> {
    type Target = Table<T>;
    fn deref(&self) -> &Table<T> {
        &self.all
    }
}
impl<T: Clone + Weight + 'static> Weighed<T> {
    #[inline(always)]
    fn touch(&mut self, id: u32) {
        if id != self.two[0] && id != self.two[1] {
            self.note(id);
        }
    }
    fn note(&mut self, id: u32) {
        match self.two {
            [NONE, _] => self.two[0] = id,
            [_, NONE] => self.two[1] = id,
            _ => {
                self.more.push(id);
                // Never many more notes than objects.
                if self.more.len() >= 1024 {
                    self.weigh();
                }
            }
        }
    }
    #[inline]
    pub fn get_mut(&mut self, id: u32) -> Option<&mut T> {
        self.touch(id);
        self.all.get_mut(id)
    }
    pub fn insert(&mut self, t: T) -> u32 {
        let id = self.all.insert(t);
        self.touch(id);
        id
    }
    pub fn remove(&mut self, id: u32) -> Option<T> {
        self.touch(id);
        self.all.remove(id)
    }
    /// Counts what was touched. Says whether anything was.
    #[inline(always)]
    pub fn weigh(&mut self) -> bool {
        // Both are free again after each time, and are taken in order.
        self.two[0] != NONE && self.weigh_touched()
    }
    fn weigh_touched(&mut self) -> bool {
        for id in std::mem::replace(&mut self.two, [NONE; 2]) {
            self.weigh_one(id);
        }
        for id in std::mem::take(&mut self.more) {
            self.weigh_one(id);
        }
        true
    }
    #[inline]
    fn weigh_one(&mut self, id: u32) {
        let new = self.all.get(id).map_or(0, T::weight);
        let i = id as usize;
        let old = self.each.get(i).copied().unwrap_or(0);
        // Most calls touch what they don't make larger.
        if old != new {
            let each = own(&mut self.each);
            if i >= each.len() {
                each.resize(i + 1, 0);
            }
            each[i] = new;
            self.total = self.total - old + new;
        }
    }
    /// Gives back what empty queues hold for nothing.
    pub fn sweep(&mut self) {
        for id in self.all.iter().filter(|t| t.1.slack()).map(|t| t.0).collect::<Vec<_>>() {
            if let Some(t) = self.get_mut(id) {
                t.trim();
            }
        }
    }
    /// As of the last `weigh`.
    pub fn weighed(&self) -> usize {
        self.total
    }
}
impl<T: Codec + Clone + Weight + 'static> Codec for Weighed<T> {
    fn enc(&self, w: &mut W) {
        self.all.enc(w);
    }
    fn dec(r: &mut R) -> Option<Self> {
        let all = Table::<T>::dec(r)?;
        let each: Vec<usize> = all.base.v.iter().map(|t| t.as_ref().map_or(0, |t| t.weight())).collect();
        Some(Weighed { total: each.iter().sum(), each: Arc::new(each), all, two: [NONE; 2], more: Vec::new() })
    }
}
impl<T: Codec> Codec for Table<T> {
    fn enc(&self, w: &mut W) {
        if self.delta.is_empty() {
            self.base.v.enc(w);
        } else {
            let mut v: Vec<Option<Arc<T>>> = self.base.v.clone();
            for (id, entry) in &self.delta {
                if (*id as usize) < v.len() {
                    v[*id as usize] = entry.clone();
                }
            }
            v.enc(w);
        }
        self.base.free.enc(w);
    }
    fn dec(r: &mut R) -> Option<Self> {
        Self::checked(Codec::dec(r)?, Codec::dec(r)?)
    }
}

/// Objects under caller-chosen keys, kept sorted. Used for pids, where tables are short.
///
/// POC: a delta list overrides base entries, so `get_mut` after a clone is O(1) instead of O(n).
pub struct Map<T> {
    base: Arc<Vec<(u32, Arc<T>)>>,
    delta: Vec<(u32, Arc<T>)>,
}
impl<T> Clone for Map<T> {
    fn clone(&self) -> Self {
        Map { base: self.base.clone(), delta: self.delta.clone() }
    }
}
impl<T> Default for Map<T> {
    fn default() -> Self {
        Map { base: Arc::new(Vec::new()), delta: Vec::new() }
    }
}
impl<T: Clone + 'static> Map<T> {
    #[inline]
    fn at(&self, k: u32) -> Result<usize, usize> {
        self.base.binary_search_by_key(&k, |e| e.0)
    }
    fn consolidate(&mut self) {
        if self.delta.is_empty() {
            return;
        }
        let delta = std::mem::take(&mut self.delta);
        let v = own(&mut self.base);
        for (k, t) in delta {
            match v.binary_search_by_key(&k, |e| e.0) {
                Ok(i) => v[i].1 = t,
                Err(i) => v.insert(i, (k, t)),
            }
        }
    }
    #[inline]
    pub fn get(&self, k: u32) -> Option<&T> {
        for (dk, dt) in self.delta.iter().rev() {
            if *dk == k {
                return Some(&**dt);
            }
        }
        self.at(k).ok().map(|i| &*self.base[i].1)
    }
    #[inline]
    pub fn get_mut(&mut self, k: u32) -> Option<&mut T> {
        if self.delta.is_empty() && Arc::strong_count(&self.base) == 1 {
            let i = self.at(k).ok()?;
            return Some(own(&mut own(&mut self.base)[i].1));
        }
        if let Some(pos) = self.delta.iter().rposition(|(dk, _)| *dk == k) {
            return Some(own(&mut self.delta[pos].1));
        }
        let i = self.at(k).ok()?;
        let entry = self.base[i].1.clone();
        self.delta.push((k, entry));
        Some(own(&mut self.delta.last_mut().unwrap().1))
    }
    pub fn insert(&mut self, k: u32, t: T) {
        self.consolidate();
        let i = self.at(k);
        let v = own(&mut self.base);
        match i {
            Ok(i) => v[i].1 = Arc::new(t),
            Err(i) => v.insert(i, (k, Arc::new(t))),
        }
    }
    pub fn remove(&mut self, k: u32) -> Option<T> {
        self.consolidate();
        let i = self.at(k).ok()?;
        let t = own(&mut self.base).remove(i).1;
        Some(Arc::try_unwrap(t).unwrap_or_else(|a| (*a).clone()))
    }
    pub fn len(&self) -> usize {
        self.base.len()
    }
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        let delta = &self.delta;
        self.base.iter().map(move |(k, t)| {
            for (dk, dt) in delta.iter().rev() {
                if *dk == *k {
                    return (*k, &**dt);
                }
            }
            (*k, &**t)
        })
    }
    pub fn keys(&self) -> Vec<u32> {
        self.base.iter().map(|e| e.0).collect()
    }
}
impl<T: Codec> Codec for Map<T> {
    fn enc(&self, w: &mut W) {
        if self.delta.is_empty() {
            self.base.enc(w);
        } else {
            let mut v: Vec<(u32, Arc<T>)> = self.base.as_ref().clone();
            for (k, t) in &self.delta {
                match v.binary_search_by_key(k, |e| e.0) {
                    Ok(i) => v[i].1 = t.clone(),
                    Err(i) => v.insert(i, (*k, t.clone())),
                }
            }
            v.enc(w);
        }
    }
    fn dec(r: &mut R) -> Option<Self> {
        let v: Vec<(u32, Arc<T>)> = Codec::dec(r)?;
        v.windows(2).all(|p| p[0].0 < p[1].0).then(|| Map { base: Arc::new(v), delta: Vec::new() })
    }
}

/// `Weighed` for a `Map`: whatever hands out an entry to be changed notes its key, and `weigh` looks at those again. Most entries
/// weigh nothing, so only the others are kept.
pub struct WeighedMap<T> {
    all: Map<T>,
    each: Arc<std::collections::BTreeMap<u32, usize>>,
    total: usize,
    touched: Vec<u32>,
}
impl<T> Clone for WeighedMap<T> {
    fn clone(&self) -> Self {
        WeighedMap { all: self.all.clone(), each: self.each.clone(), total: self.total, touched: self.touched.clone() }
    }
}
impl<T> Default for WeighedMap<T> {
    fn default() -> Self {
        WeighedMap { all: Default::default(), each: Default::default(), total: 0, touched: Vec::new() }
    }
}
impl<T> std::ops::Deref for WeighedMap<T> {
    type Target = Map<T>;
    fn deref(&self) -> &Map<T> {
        &self.all
    }
}
impl<T: Clone + Weight + 'static> WeighedMap<T> {
    #[inline]
    fn touch(&mut self, k: u32) {
        if self.touched.last() != Some(&k) {
            self.touched.push(k);
            // Never many more notes than entries.
            if self.touched.len() >= 1024 {
                self.weigh();
            }
        }
    }
    #[inline]
    pub fn get_mut(&mut self, k: u32) -> Option<&mut T> {
        self.touch(k);
        self.all.get_mut(k)
    }
    pub fn insert(&mut self, k: u32, t: T) {
        self.touch(k);
        self.all.insert(k, t)
    }
    pub fn remove(&mut self, k: u32) -> Option<T> {
        self.touch(k);
        self.all.remove(k)
    }
    /// Counts what was touched.
    #[inline]
    pub fn weigh(&mut self) {
        while let Some(k) = self.touched.pop() {
            let new = self.all.get(k).map_or(0, T::weight);
            let old = self.each.get(&k).copied().unwrap_or(0);
            if old != new {
                let each = own(&mut self.each);
                if new == 0 {
                    each.remove(&k);
                } else {
                    each.insert(k, new);
                }
                self.total = self.total.saturating_sub(old).saturating_add(new);
            }
        }
    }
    /// As of the last `weigh`.
    pub fn weighed(&self) -> usize {
        self.total
    }
}
impl<T: Codec + Clone + Weight + 'static> Codec for WeighedMap<T> {
    fn enc(&self, w: &mut W) {
        self.all.enc(w);
    }
    fn dec(r: &mut R) -> Option<Self> {
        let all = Map::<T>::dec(r)?;
        let each: std::collections::BTreeMap<u32, usize> = all.iter().map(|(k, t)| (k, t.weight())).filter(|e| e.1 > 0).collect();
        Some(WeighedMap { total: each.values().sum(), each: Arc::new(each), all, touched: Vec::new() })
    }
}

/// ChaCha20 keystream.
#[derive(Clone)]
pub struct Rng {
    key: [u32; 8],
    block: u64,
    buf: [u8; 64],
    pos: usize,
}
impl Rng {
    pub fn new(seed: [u8; 32]) -> Rng {
        let key = std::array::from_fn(|i| u32::from_le_bytes([seed[i * 4], seed[i * 4 + 1], seed[i * 4 + 2], seed[i * 4 + 3]]));
        Rng { key, block: 0, buf: [0; 64], pos: 64 }
    }
    fn refill(&mut self) {
        let mut s = [0u32; 16];
        s[..4].copy_from_slice(&[0x61707865, 0x3320646e, 0x79622d32, 0x6b206574]);
        s[4..12].copy_from_slice(&self.key);
        s[12] = self.block as u32;
        s[13] = (self.block >> 32) as u32;
        let init = s;
        let mut q = |a: usize, b: usize, c: usize, d: usize| {
            for (r1, r2) in [(16, 12), (8, 7)] {
                s[a] = s[a].wrapping_add(s[b]);
                s[d] = (s[d] ^ s[a]).rotate_left(r1);
                s[c] = s[c].wrapping_add(s[d]);
                s[b] = (s[b] ^ s[c]).rotate_left(r2);
            }
        };
        for _ in 0..10 {
            q(0, 4, 8, 12);
            q(1, 5, 9, 13);
            q(2, 6, 10, 14);
            q(3, 7, 11, 15);
            q(0, 5, 10, 15);
            q(1, 6, 11, 12);
            q(2, 7, 8, 13);
            q(3, 4, 9, 14);
        }
        for i in 0..16 {
            self.buf[i * 4..i * 4 + 4].copy_from_slice(&s[i].wrapping_add(init[i]).to_le_bytes());
        }
        self.block = self.block.wrapping_add(1);
        self.pos = 0;
    }
    pub fn fill(&mut self, out: &mut [u8]) {
        for b in out {
            if self.pos >= 64 {
                self.refill();
            }
            *b = self.buf[self.pos];
            // Used output is erased, so a stolen snapshot does not reveal past randomness.
            self.buf[self.pos] = 0;
            self.pos += 1;
        }
    }
}
codec!(struct Rng { key, block, buf, pos });

#[cfg(test)]
mod tests {
    use super::*;
    /// Stored machines and files are read with the same numbers: the machine's codec and wire's varint take the same bytes for the
    /// same number and refuse the same bytes, for every tenth byte, every short string and many long ones.
    #[test]
    fn a_number_reads_the_same_here_and_in_wire() {
        struct No;
        impl PageSource for No {
            fn page(&mut self, _: u64) -> Option<snowglob_flake::Frame> {
                None
            }
        }
        impl PageSink for No {
            fn page(&mut self, _: &snowglob_flake::Frame) -> u64 {
                0
            }
        }
        let same = |b: &[u8]| {
            let mut r = R { inp: b, src: &mut No };
            let mut w = b;
            let (ours, theirs) = (u64::dec(&mut r), snowglob_seal::varint::get(&mut w));
            assert_eq!((ours, r.inp.len()), (theirs, if theirs.is_some() { w.len() } else { r.inp.len() }), "{b:02x?}");
            if let Some(v) = ours {
                let (mut a, mut out) = (Vec::new(), Vec::new());
                v.enc(&mut W { out: &mut a, sink: &mut No });
                snowglob_seal::varint::put(&mut out, v);
                assert_eq!(a, out, "{v}");
            }
        };
        for last in 0..=255u8 {
            let mut b = [0xffu8; 11];
            b[9] = last;
            (8..=11).for_each(|n| same(&b[..n]));
        }
        for a in 0..=255u8 {
            same(&[a]);
            (0..=255u8).for_each(|b| same(&[a, b]));
        }
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let b = x.to_le_bytes();
            // Mostly bytes that go on, so that long numbers come up too.
            let b: Vec<u8> = b.iter().map(|&c| if c & 7 != 0 { c | 0x80 } else { c }).chain([x as u8 & 0x7f, 1]).collect();
            (1..=b.len()).for_each(|n| same(&b[..n]));
        }
    }
    #[test]
    fn chacha_vector() {
        // RFC 8439 A.1 test vector 1: zero key, counter and nonce.
        let mut b = [0; 8];
        Rng::new([0; 32]).fill(&mut b);
        assert_eq!(b, [0x76, 0xb8, 0xe0, 0xad, 0xa0, 0xf1, 0x3d, 0x90]);
    }
    #[test]
    fn table_clones_diverge() {
        let mut a = Table::default();
        let (x, y) = (a.insert(1), a.insert(2));
        // A table of anything else is under the same rule, and `own` lifts it for address spaces only.
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(a.clone()))).is_err());
        let mut b = unsafe { snowglob_flake::at_rest(|| a.clone()) };
        *b.get_mut(x).unwrap() = 9;
        b.remove(y);
        assert_eq!((a.get(x), a.get(y), b.get(x), b.get(y)), (Some(&1), Some(&2), Some(&9), None));
        assert_eq!(b.insert(5), y);
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;
    use snowglob_flake::Frame;

    struct None_;
    impl PageSource for None_ {
        fn page(&mut self, _: u64) -> Option<Frame> {
            None
        }
    }
    impl PageSink for None_ {
        fn page(&mut self, _: &Frame) -> u64 {
            0
        }
    }
    /// For all numbers: what was stored is what is read, and nothing of it is left.
    #[kani::proof]
    #[kani::unwind(12)]
    fn a_stored_number_comes_back() {
        let (v, mut out) = (kani::any::<u64>(), Vec::with_capacity(16));
        v.enc(&mut W { out: &mut out, sink: &mut None_ });
        let mut r = R { inp: &out, src: &mut None_ };
        assert!(u64::dec(&mut r) == Some(v) && r.inp.is_empty());
    }
    /// For all bytes: a number of up to ten bytes, each with seven bits of it, or a refusal; what comes behind it stays.
    #[kani::proof]
    #[kani::unwind(13)]
    fn any_bytes_are_a_number_or_refused() {
        let b: [u8; 12] = kani::any();
        let len: usize = kani::any_where(|&n| n <= 12);
        let end = b[..len].iter().position(|&x| x < 0x80);
        let mut r = R { inp: &b[..len], src: &mut None_ };
        match (u64::dec(&mut r), end) {
            (Some(v), Some(e)) => {
                assert!(e < 10 && r.inp.len() == len - e - 1);
                let i: usize = kani::any_where(|&i| i < 10);
                let bits = v >> (7 * i) & if i == 9 { 1 } else { 0x7f };
                assert!(bits == if i <= e { (b[i] & 0x7f) as u64 } else { 0 });
            }
            (Some(_), None) => panic!("a number without an end"),
            (None, e) => assert!(e.is_none_or(|e| e > 9 || e == 9 && b[9] > 1)),
        }
        kani::cover!(end == Some(9) && b[9] == 1);
        kani::cover!(end.is_none());
    }
    /// For all bytes: a smaller kind of number is that number or refused, never cut.
    #[kani::proof]
    #[kani::unwind(13)]
    fn a_number_is_never_cut() {
        let b: [u8; 10] = kani::any();
        let whole = u64::dec(&mut R { inp: &b, src: &mut None_ });
        let half = u32::dec(&mut R { inp: &b, src: &mut None_ });
        let sign = i32::dec(&mut R { inp: &b, src: &mut None_ });
        assert!(half == whole.and_then(|v| v.try_into().ok()));
        assert!(sign == whole.and_then(|v| (v as i64).try_into().ok()));
        kani::cover!(half.is_some() && sign.is_none());
        kani::cover!(sign.is_some_and(|s| s < 0));
    }
    /// For all bytes: a list has as many entries as it says, and one that says more than there are bytes is refused.
    #[kani::proof]
    #[kani::unwind(13)]
    fn a_list_is_as_long_as_it_says() {
        let b: [u8; 6] = kani::any();
        let n = usize::dec(&mut R { inp: &b, src: &mut None_ });
        let mut r = R { inp: &b, src: &mut None_ };
        if let Some(v) = Vec::<u8>::dec(&mut r) {
            assert!(n == Some(v.len()) && v.len() + r.inp.len() < 6);
            kani::cover!(v.len() == 5);
        } else {
            assert!(n.is_none_or(|n| n > 5 - b.iter().position(|&x| x < 0x80).unwrap_or(5)));
        }
    }
}
