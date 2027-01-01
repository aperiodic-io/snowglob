//! A long description of a machine, cut into parts that are stored as pages, so that a small change doesn't write all of it again.
//!
//! What describes a machine is mostly its files: a hundred thousand of them are megabytes, and one appended line changes a few bytes in
//! the middle. The cuts depend on what is written there and not on where, so behind a change the old parts are found again, also if
//! something got longer. What stays with the machine itself is the list of parts.
use std::collections::HashMap;

use snowglob_flake::{Frame, PAGE_SIZE};

use crate::util::{crc32c, sha256};
use crate::wal::{Dec, Enc};

/// Marks a list of parts, where another description has its kind.
pub const LONG: u8 = b'L';
/// Below this a description stays whole: one more page is then not worth it.
pub const SHORT: usize = 64 << 10;
/// No part is shorter but the last, and none is longer than a page.
const LEAST: usize = 2048;
/// As many bytes decide about a cut.
const WINDOW: usize = 64;

/// The number of the page by the SHA-256 of the part.
pub type Parts = HashMap<[u8; 32], u64>;

/// One cut in 1024 places where one is allowed.
fn cut(d: &[u8]) -> usize {
    const G: [u64; 256] = {
        let (mut g, mut i, mut n) = ([0; 256], 0, 0u64);
        while i < 256 {
            n = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let a = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let b = (a ^ (a >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            g[i] = b ^ (b >> 31);
            i += 1;
        }
        g
    };
    let most = d.len().min(PAGE_SIZE);
    let mut h = 0u64;
    for i in LEAST - WINDOW..most {
        h = (h << 1).wrapping_add(G[d[i] as usize]);
        if i >= LEAST && h >> 54 == 0 {
            return i;
        }
    }
    most
}

/// `d` as a list of parts. Those that `old` has under a number that `has` knows are referred to, others are added to `fresh` under a new one.
pub fn split(
    name: &str,
    d: &[u8],
    old: &Parts,
    has: impl Fn(u64) -> bool,
    last: &mut u64,
    fresh: &mut HashMap<u64, Frame>,
) -> (Vec<u8>, Parts) {
    let mut e = Enc(vec![LONG]);
    let (mut parts, mut rest, mut before) = (Parts::new(), d, 0u64);
    e.s(name).u(d.len() as u64).u(crc32c(0, d) as u64);
    while !rest.is_empty() {
        let (p, r) = rest.split_at(cut(rest));
        rest = r;
        let h = sha256(p);
        let known = parts.get(&h).or_else(|| old.get(&h).filter(|id| has(**id))).copied();
        let id = known.unwrap_or_else(|| {
            *last += 1;
            fresh.insert(*last, Frame::from_slice(p));
            *last
        });
        parts.insert(h, id);
        // Mostly one more than the one before.
        let step = id.wrapping_sub(before) as i64;
        e.u((step << 1 ^ step >> 63) as u64).u(p.len() as u64);
        before = id;
    }
    (e.0, parts)
}

/// The description that `split` was given, and its parts. They are taken out of `pages`, which then has those of the machine.
/// `None`: something is missing or isn't what `split` writes.
pub fn join(meta: &[u8], pages: &mut HashMap<u64, Frame>) -> Option<(Vec<u8>, Parts)> {
    if meta.first() != Some(&LONG) {
        return Some((meta.to_vec(), Parts::new()));
    }
    let mut d = Dec(&meta[1..]);
    d.b()?;
    let (len, crc): (usize, u32) = (d.n()?, d.n()?);
    let (mut out, mut parts, mut id) = (vec![], Parts::new(), 0u64);
    while !d.0.is_empty() {
        let step = d.u()?;
        id = id.wrapping_add((step >> 1) ^ (step & 1).wrapping_neg());
        let mut page = [0; PAGE_SIZE];
        if !pages.get(&id)?.peek(&mut page) {
            return None;
        }
        let p = page.get(..d.n()?).filter(|p| !p.is_empty())?;
        // Of a page that is named again and again, no more than there is to be.
        if out.len() + p.len() > len {
            return None;
        }
        out.extend_from_slice(p);
        parts.insert(sha256(p), id);
    }
    for id in parts.values() {
        pages.remove(id);
    }
    (out.len() == len && crc32c(0, &out) == crc).then_some((out, parts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(n: &mut u64) -> u64 {
        *n = n.wrapping_mul(0xd134_2543_de82_ef95).wrapping_add(1);
        *n >> 33
    }
    fn some(n: &mut u64, len: usize) -> Vec<u8> {
        (0..len).map(|_| random(n) as u8).collect()
    }

    /// A list of a few bytes for each part may name one part again and again. It ends where the length says that it ends.
    #[test]
    fn a_list_that_is_longer_than_it_says_is_refused_early() {
        let mut e = Enc(vec![LONG]);
        e.s("a").u(5000).u(0);
        // Page 7, and then the same a million times: 4 GiB.
        e.u(14).u(4096);
        (0..1_000_000).for_each(|_| _ = e.u(0).u(4096));
        let mut pages = HashMap::from([(7, Frame::from_slice(&[1; 4096]))]);
        let before = std::time::Instant::now();
        assert!(join(&e.0, &mut pages).is_none());
        assert!(before.elapsed() < std::time::Duration::from_millis(100), "it was put together: {:?}", before.elapsed());
    }
    /// Whatever is changed, what is read is what was given; and a small change costs a few pages, not all of them.
    #[test]
    fn a_small_change_writes_little_and_nothing_is_mixed_up() {
        let n = &mut 1;
        let (mut d, mut pages, mut old, mut last) = (some(n, 3_000_000), HashMap::new(), Parts::new(), 0);
        let mut most = 0;
        for round in 0..200 {
            let mut fresh = HashMap::new();
            let (meta, parts) = split("a", &d, &old, |_| true, &mut last, &mut fresh);
            if round > 0 {
                most = most.max(fresh.len());
                assert!(fresh.len() < 20, "round {round}: {} new pages for one change", fresh.len());
            }
            assert!(meta.len() < d.len() / 200, "a list of {} bytes", meta.len());
            pages.extend(fresh);
            pages.retain(|id, _| parts.values().any(|p| p == id));
            let mut all = pages.clone();
            all.insert(u64::MAX, Frame::from_slice(b"of the machine"));
            let (back, again) = join(&meta, &mut all).unwrap();
            assert!(back == d && again == parts, "round {round}");
            assert_eq!(all.keys().collect::<Vec<_>>(), [&u64::MAX], "only its own pages are taken out");
            old = parts;
            // Longer, shorter or other bytes, anywhere.
            let at = random(n) as usize % d.len();
            let to = (at + random(n) as usize % 100).min(d.len());
            let len = random(n) as usize % 100;
            d.splice(at..to, some(n, len));
        }
        println!("at most {most} new pages");
    }
    /// The same part twice, parts without a place to cut, and lengths at the borders.
    #[test]
    fn what_repeats_and_what_is_short() {
        for len in [0, 1, 63, 64, LEAST - 1, LEAST, LEAST + 1, PAGE_SIZE, PAGE_SIZE + 1, 100_000] {
            let (d, mut pages, mut last) = (vec![7; len], HashMap::new(), 9);
            let (meta, parts) = split("", &d, &Parts::new(), |_| true, &mut last, &mut pages);
            assert!(pages.len() <= 2, "{len}");
            assert_eq!(join(&meta, &mut pages), Some((d, parts)), "{len}");
            assert!(pages.is_empty());
        }
    }
    /// A copy may only refer to what its origin has stored.
    #[test]
    fn a_part_that_is_not_there_is_written_again() {
        let (d, mut last, mut one) = (some(&mut 5, 50_000), 0, HashMap::new());
        let (_, old) = split("", &d, &Parts::new(), |_| true, &mut last, &mut one);
        let gone = last / 2;
        let mut two = HashMap::new();
        let (_, parts) = split("", &d, &old, |id| id != gone, &mut last, &mut two);
        assert_eq!(two.keys().collect::<Vec<_>>(), [&last]);
        assert!(parts.values().all(|id| *id != gone));
    }
    /// Refused and no panic, whatever is there instead.
    #[test]
    fn damage_is_refused() {
        let n = &mut 3;
        let (d, mut pages) = (some(n, 30_000), HashMap::new());
        let (meta, _) = split("x", &d, &Parts::new(), |_| true, &mut 0, &mut pages);
        for at in 0..meta.len() {
            assert!(join(&meta[..at], &mut pages.clone()).is_none_or(|r| at == 0 && r.0.is_empty()), "cut at {at}");
            let mut bad = meta.clone();
            bad[at] ^= 1 << (random(n) % 8);
            // The name isn't used here. Otherwise it is refused, or was no list any more.
            let r = join(&bad, &mut pages.clone());
            assert!(r.is_none_or(|r| at == 0 && r.0 == bad || at <= 2 && r.0 == d), "changed at {at}");
        }
        let first = *pages.keys().min().unwrap();
        pages.remove(&first);
        assert_eq!(join(&meta, &mut pages), None);
    }
}
