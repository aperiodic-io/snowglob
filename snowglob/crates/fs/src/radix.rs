//! Persistent radix tree from u64 keys to values. Clone is one reference count; a write copies the
//! nodes on its path that are still shared. Keys are visited in ascending order.
use std::sync::Arc;

enum Node<T, const F: usize> {
    Inner([Option<Arc<Node<T, F>>>; F]),
    Leaf([Option<T>; F]),
}
impl<T: Clone, const F: usize> Clone for Node<T, F> {
    fn clone(&self) -> Self {
        match self {
            Node::Inner(c) => Node::Inner(c.clone()),
            Node::Leaf(l) => Node::Leaf(l.clone()),
        }
    }
}
type Link<T, const F: usize> = Option<Arc<Node<T, F>>>;

pub struct Radix<T, const F: usize = 16> {
    root: Link<T, F>,
    /// Number of levels; 1 means the root is a leaf.
    height: u32,
}
impl<T, const F: usize> Clone for Radix<T, F> {
    fn clone(&self) -> Self {
        Radix { root: self.root.clone(), height: self.height }
    }
}
impl<T, const F: usize> Default for Radix<T, F> {
    fn default() -> Self {
        Radix { root: None, height: 0 }
    }
}

const fn bits(f: usize) -> u32 {
    f.trailing_zeros()
}
fn digit<const F: usize>(k: u64, level: u32) -> usize {
    k.checked_shr(bits(F) * level).unwrap_or(0) as usize & (F - 1)
}
fn fits<const F: usize>(k: u64, height: u32) -> bool {
    k.checked_shr(bits(F) * height).unwrap_or(0) == 0
}
fn new_node<T, const F: usize>(level: u32) -> Node<T, F> {
    if level == 0 {
        Node::Leaf(std::array::from_fn(|_| None))
    } else {
        Node::Inner(std::array::from_fn(|_| None))
    }
}

impl<T, const F: usize> Radix<T, F> {
    /// Values that no copy of this tree has too.
    pub fn for_each_own<'a>(&'a self, f: &mut dyn FnMut(&'a T)) {
        fn go<'a, T, const F: usize>(n: &'a Arc<Node<T, F>>, f: &mut dyn FnMut(&'a T)) {
            if Arc::strong_count(n) == 1 {
                match &**n {
                    Node::Inner(c) => c.iter().flatten().for_each(|n| go(n, f)),
                    Node::Leaf(l) => l.iter().flatten().for_each(f),
                }
            }
        }
        self.root.iter().for_each(|n| go(n, f));
    }
}
impl<T: Clone, const F: usize> Radix<T, F> {
    #[inline]
    pub fn get(&self, k: u64) -> Option<&T> {
        if !fits::<F>(k, self.height) {
            return None;
        }
        let mut n = self.root.as_deref()?;
        let mut level = self.height;
        loop {
            level = level.wrapping_sub(1);
            match n {
                Node::Inner(c) => n = c[digit::<F>(k, level)].as_deref()?,
                Node::Leaf(l) => return l[digit::<F>(k, 0)].as_ref(),
            }
        }
    }

    /// The value for `k`, if `get_mut` would copy nothing on the way there: no other tree has it.
    pub fn alone(&self, k: u64) -> Option<&T> {
        if !fits::<F>(k, self.height) {
            return None;
        }
        let (mut at, mut level) = (self.root.as_ref()?, self.height);
        loop {
            level = level.wrapping_sub(1);
            if Arc::strong_count(at) != 1 {
                return None;
            }
            match &**at {
                Node::Inner(c) => at = c[digit::<F>(k, level)].as_ref()?,
                Node::Leaf(l) => return l[digit::<F>(k, 0)].as_ref(),
            }
        }
    }
    pub fn get_mut(&mut self, k: u64) -> Option<&mut T> {
        // Checked first so that a miss copies nothing.
        self.get(k)?;
        self.path_mut(k)
    }
    /// The value for `k`, first set to `make()` if there is none.
    pub fn get_mut_or(&mut self, k: u64, make: impl FnOnce() -> Option<T>) -> Option<&mut T> {
        if self.get(k).is_none() {
            self.insert(k, make()?);
        }
        self.path_mut(k)
    }
    fn path_mut(&mut self, k: u64) -> Option<&mut T> {
        let mut n = Arc::make_mut(self.root.as_mut()?);
        let mut level = self.height;
        loop {
            level = level.wrapping_sub(1);
            match n {
                Node::Inner(c) => n = Arc::make_mut(c[digit::<F>(k, level)].as_mut()?),
                Node::Leaf(l) => return l[digit::<F>(k, 0)].as_mut(),
            }
        }
    }

    pub fn insert(&mut self, k: u64, v: T) -> Option<T> {
        if self.root.is_none() {
            self.height = 1;
        }
        while !fits::<F>(k, self.height) {
            if let Some(r) = self.root.take() {
                let mut c = std::array::from_fn(|_| None);
                c[0] = Some(r);
                self.root = Some(Arc::new(Node::Inner(c)));
            }
            self.height += 1;
        }
        let mut level = self.height - 1;
        let mut n = Arc::make_mut(self.root.get_or_insert_with(|| Arc::new(new_node(level))));
        loop {
            match n {
                Node::Inner(c) => {
                    let e = &mut c[digit::<F>(k, level)];
                    level -= 1;
                    n = Arc::make_mut(e.get_or_insert_with(|| Arc::new(new_node(level))))
                }
                Node::Leaf(l) => return l[digit::<F>(k, 0)].replace(v),
            }
        }
    }

    /// Emptied nodes are released, so a long-lived table does not grow with keys ever used.
    pub fn remove(&mut self, k: u64) -> Option<T> {
        self.get(k)?;
        let (v, empty) = Self::rm(Arc::make_mut(self.root.as_mut()?), k, self.height - 1);
        if empty {
            *self = Radix::default();
        }
        v
    }
    fn rm(n: &mut Node<T, F>, k: u64, level: u32) -> (Option<T>, bool) {
        let d = digit::<F>(k, level);
        match n {
            Node::Leaf(l) => (l[d].take(), l.iter().all(Option::is_none)),
            Node::Inner(c) => {
                let Some(child) = &mut c[d] else { return (None, false) };
                let (v, empty) = Self::rm(Arc::make_mut(child), k, level - 1);
                if empty {
                    c[d] = None;
                }
                (v, empty && c.iter().all(Option::is_none))
            }
        }
    }

    pub fn for_each<'a>(&'a self, f: &mut dyn FnMut(u64, &'a T)) {
        if let Some(r) = &self.root {
            walk(r, self.height - 1, 0, f);
        }
    }

    /// Keys that may map to different values in `self` and `old`, ascending. Shared subtrees are
    /// skipped, so the cost follows the amount of change.
    pub fn diff(&self, old: &Self) -> Vec<u64> {
        let mut out = Vec::new();
        if self.height == old.height {
            diff(&self.root, &old.root, self.height.wrapping_sub(1), 0, &mut out);
        } else {
            let (mut tall, mut short) = (self, old);
            if tall.height < short.height {
                std::mem::swap(&mut tall, &mut short);
            }
            // Descend the taller tree along child 0; everything else in it is unmatched.
            let mut n = &tall.root;
            let mut level = tall.height - 1;
            let mut rest: Vec<(&Arc<Node<T, F>>, u32, u64)> = Vec::new();
            while level + 1 > short.height {
                let Some(Node::Inner(c)) = n.as_deref() else { break };
                for (i, k) in c.iter().enumerate().skip(1) {
                    if let Some(k) = k {
                        rest.push((k, level - 1, (i as u64) << (bits(F) * level)));
                    }
                }
                n = &c[0];
                level -= 1;
                if short.height == 0 && level == 0 {
                    break;
                }
            }
            diff(n, &short.root, level, 0, &mut out);
            for (n, l, at) in rest {
                walk(n, l, at, &mut |k, _| out.push(k));
            }
            out.sort_unstable();
        }
        out
    }
}
fn walk<'a, T, const F: usize>(n: &'a Node<T, F>, level: u32, at: u64, f: &mut dyn FnMut(u64, &'a T)) {
    match n {
        Node::Leaf(l) => {
            for (i, v) in l.iter().enumerate() {
                if let Some(v) = v {
                    f(at + i as u64, v);
                }
            }
        }
        Node::Inner(c) => {
            for (i, k) in c.iter().enumerate() {
                if let Some(k) = k {
                    walk(k, level - 1, at + ((i as u64) << (bits(F) * level)), f);
                }
            }
        }
    }
}
fn diff<T, const F: usize>(a: &Link<T, F>, b: &Link<T, F>, level: u32, at: u64, out: &mut Vec<u64>) {
    match (a, b) {
        (None, None) => {}
        (Some(n), None) | (None, Some(n)) => walk(n, level, at, &mut |k, _| out.push(k)),
        (Some(x), Some(y)) if Arc::ptr_eq(x, y) => {}
        (Some(x), Some(y)) => match (&**x, &**y) {
            (Node::Inner(x), Node::Inner(y)) => {
                for i in 0..F {
                    diff(&x[i], &y[i], level - 1, at + ((i as u64) << (bits(F) * level)), out);
                }
            }
            (Node::Leaf(x), Node::Leaf(y)) => out.extend((0..F).filter(|&i| x[i].is_some() || y[i].is_some()).map(|i| at + i as u64)),
            _ => unreachable!("trees have uniform depth"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn matches_btreemap() {
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move |n: u64| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s % n
        };
        let mut live: Vec<(Radix<u64>, BTreeMap<u64, u64>)> = vec![Default::default()];
        for step in 0..100_000 {
            let i = rnd(live.len() as u64) as usize;
            let k = match rnd(20) {
                0 => u64::MAX - rnd(40),
                1 => rnd(1 << 20),
                _ => rnd(200),
            };
            match rnd(10) {
                0..=3 => assert_eq!(live[i].0.insert(k, step), live[i].1.insert(k, step)),
                4..=6 => assert_eq!(live[i].0.remove(k), live[i].1.remove(&k)),
                7 => {
                    if let Some(v) = live[i].0.get_mut(k) {
                        *v += 1;
                    }
                    live[i].1.entry(k).and_modify(|v| *v += 1);
                }
                8 => assert_eq!(live[i].0.get(k), live[i].1.get(&k)),
                _ if rnd(20) == 0 => {
                    let c = live[i].clone();
                    if live.len() < 6 {
                        live.push(c)
                    } else {
                        live[(i + 1) % 6] = c
                    }
                }
                _ => {}
            }
            if step % 500 == 0 {
                let mut v = Vec::new();
                live[i].0.for_each(&mut |k, x| v.push((k, *x)));
                assert!(v.iter().copied().eq(live[i].1.iter().map(|(a, b)| (*a, *b))));
                let j = rnd(live.len() as u64) as usize;
                let d = live[i].0.diff(&live[j].0);
                assert!(d.windows(2).all(|w| w[0] < w[1]));
                for k in live[i].1.keys().chain(live[j].1.keys()) {
                    if live[i].1.get(k) != live[j].1.get(k) {
                        assert!(d.binary_search(k).is_ok());
                    }
                }
            }
        }
    }
}
