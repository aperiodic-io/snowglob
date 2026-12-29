//! Numbers as LEB128 varints, and taking bytes in order: what stored data of ours is made of. A reader of damaged or foreign data
//! gets a number or a refusal, never a number that the bytes don't say. Each function is `#[inline]`: stored machines and files are
//! made of millions of these numbers, and before they lived in this crate the compiler could put them into their callers.

#[inline]
pub fn put(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}
#[inline]
pub fn zigzag(v: i64) -> u64 {
    (v << 1 ^ v >> 63) as u64
}
#[inline]
pub fn unzigzag(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}
#[inline]
pub fn byte(inp: &mut &[u8]) -> Option<u8> {
    let (&b, rest) = inp.split_first()?;
    *inp = rest;
    Some(b)
}
#[inline]
pub fn get(inp: &mut &[u8]) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let b = byte(inp)?;
        let part = (b & 0x7f) as u64;
        if shift == 63 && part > 1 {
            return None;
        }
        v |= part << shift;
        if b < 0x80 {
            return Some(v);
        }
    }
    None
}
#[inline]
pub fn get32(inp: &mut &[u8]) -> Option<u32> {
    get(inp)?.try_into().ok()
}
#[inline]
pub fn take<'a>(inp: &mut &'a [u8], n: u64) -> Option<&'a [u8]> {
    let n = usize::try_from(n).ok().filter(|&n| n <= inp.len())?;
    let (a, b) = inp.split_at(n);
    *inp = b;
    Some(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints() {
        for v in [0, 1, 127, 128, 300, u32::MAX as u64, i64::MAX as u64, u64::MAX] {
            let mut b = Vec::new();
            put(&mut b, v);
            assert_eq!(get(&mut &b[..]), Some(v));
            assert_eq!(zigzag(unzigzag(v)), v);
            assert_eq!(get(&mut &b[..b.len() - 1]), None);
        }
        assert_eq!(get(&mut &[0xff; 10][..]), None);
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// For all numbers, with and without a sign: what was stored is what is read.
    #[kani::proof]
    #[kani::unwind(12)]
    fn a_stored_number_comes_back() {
        let (v, s, mut out) = (kani::any::<u64>(), kani::any::<i64>(), Vec::with_capacity(16));
        put(&mut out, v);
        let mut i = &out[..];
        assert!(get(&mut i) == Some(v) && i.is_empty());
        assert!(unzigzag(zigzag(s)) == s && zigzag(unzigzag(v)) == v);
    }
    /// For all bytes: a number of up to ten bytes, each with seven bits of it, or a refusal; what comes behind it stays.
    #[kani::proof]
    #[kani::unwind(13)]
    fn any_bytes_are_a_number_or_refused() {
        let b: [u8; 12] = kani::any();
        let len: usize = kani::any_where(|&n| n <= 12);
        let end = b[..len].iter().position(|&x| x < 0x80);
        let mut r = &b[..len];
        match (get(&mut r), end) {
            (Some(v), Some(e)) => {
                assert!(e < 10 && r.len() == len - e - 1);
                let i: usize = kani::any_where(|&i| i < 10);
                let bits = v >> (7 * i) & if i == 9 { 1 } else { 0x7f };
                assert!(bits == if i <= e { (b[i] & 0x7f) as u64 } else { 0 });
            }
            (Some(_), None) => panic!("a number without an end"),
            (None, e) => assert!(e.is_none_or(|e| e > 9 || e == 9 && b[9] > 1)),
        }
        kani::cover!(end == Some(9) && b[9] == 1);
    }
    /// For all lengths: the next bytes, as many as asked for, or a refusal that takes nothing.
    #[kani::proof]
    fn bytes_are_taken_in_order() {
        let b: [u8; 16] = kani::any();
        let len: usize = kani::any_where(|&n| n <= 16);
        let n: u64 = kani::any();
        let mut r = &b[..len];
        match take(&mut r, n) {
            Some(t) => {
                assert!(t.len() as u64 == n && t.as_ptr() == b.as_ptr() && r.len() == len - t.len() && r.as_ptr() == b[t.len()..].as_ptr())
            }
            None => assert!(n > len as u64 && r.len() == len),
        }
    }
}
