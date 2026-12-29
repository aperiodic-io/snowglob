//! The starts and lengths that a guest gives in its calls: whole pages, ranges, ends below a top, and lists of buffers walked a page at
//! a time. Numbers in, numbers out; the memory itself is the engine's (`guest.rs` there, `Piece`).
// A sum that can overflow is an error here unless a proof says that this one can't.
#![warn(clippy::arithmetic_side_effects)]
use crate::errno::Errno;

/// The size of a page of a guest.
pub const PAGE: u64 = 4096;
/// No guest address lies at or above this.
pub const VA_LIMIT: u64 = 0x7000_0000_0000;
/// Bytes one call may move. Larger requests return short, which Linux also allows.
pub const MAX_RW: u64 = 0x7fff_f000;

/// Round a byte count up to pages; None on overflow or beyond the address space.
pub fn pages_up(len: u64) -> Option<u64> {
    let l = len.checked_add(PAGE - 1)? & !(PAGE - 1);
    (l <= VA_LIMIT).then_some(l)
}
/// Page-aligned `[s, e)` for a user range.
pub fn range(va: u64, len: u64) -> Result<(u64, u64), Errno> {
    if va & 0xfff != 0 {
        return Err(Errno::EINVAL);
    }
    let l = pages_up(len).ok_or(Errno::ENOMEM)?;
    let e = end(va, l, VA_LIMIT).ok_or(Errno::ENOMEM)?;
    Ok((va, e))
}
/// The end of `[start, start + len)`, if that lies below `top`.
pub fn end(start: u64, len: u64, top: u64) -> Option<u64> {
    start.checked_add(len).filter(|&e| e <= top)
}
/// The next chunk of `segs` that stays within one page.
#[inline]
#[allow(clippy::arithmetic_side_effects)] // proven: a_chunk_is_the_next_bytes_of_one_page
pub fn chunk(segs: &[(u64, u64)], cur: &mut (usize, u64)) -> Option<(u64, usize)> {
    while let Some(&(va, len)) = segs.get(cur.0) {
        if cur.1 < len {
            let va = va.wrapping_add(cur.1);
            let n = (len - cur.1).min(4096 - (va & 0xfff));
            cur.1 += n;
            return Some((va, n as usize));
        }
        *cur = (cur.0 + 1, 0);
    }
    None
}
#[allow(clippy::arithmetic_side_effects)] // proven: a_cursor_stands_at_that_byte
pub fn seek(segs: &[(u64, u64)], mut at: u64) -> (usize, u64) {
    for (i, s) in segs.iter().enumerate() {
        if at < s.1 {
            return (i, at);
        }
        at -= s.1;
    }
    (segs.len(), 0)
}
/// One entry of a list of buffers: how many of its bytes this call moves, if `left` are still to go. An entry has at most i64::MAX.
#[allow(clippy::arithmetic_side_effects)] // `n` is at most `left`
pub fn entry(len: u64, left: &mut u64) -> Result<u64, Errno> {
    if len > i64::MAX as u64 {
        return Err(Errno::EINVAL);
    }
    let n = len.min(*left);
    *left -= n;
    Ok(n)
}

/// Proofs with Kani, for all numbers: see verify/edges/README.md.
#[cfg(kani)]
mod proofs {
    use super::*;

    const TOP: u128 = VA_LIMIT as u128;
    /// The smallest whole number of pages with `len` bytes.
    fn up(len: u64) -> u128 {
        (len as u128).div_ceil(4096) * 4096
    }

    #[kani::proof]
    fn a_length_becomes_whole_pages() {
        let len: u64 = kani::any();
        let got = pages_up(len);
        assert!(got.map(u128::from) == Some(up(len)).filter(|&l| l <= TOP));
        kani::cover!(got == Some(0));
        kani::cover!(got == Some(VA_LIMIT));
        kani::cover!(got.is_none() && len < u64::MAX - 4095);
        kani::cover!(got.is_none() && len > u64::MAX - 4095);
    }

    #[kani::proof]
    fn a_range_is_what_was_asked_for() {
        let (va, len): (u64, u64) = (kani::any(), kani::any());
        let e = va as u128 + up(len);
        let want = if va % 4096 != 0 {
            Err(Errno::EINVAL)
        } else if e > TOP {
            Err(Errno::ENOMEM)
        } else {
            Ok((va, e as u64))
        };
        assert!(range(va, len) == want);
        kani::cover!(want == Ok((0, VA_LIMIT)));
        kani::cover!(want == Ok((va, va)) && va != 0);
        kani::cover!(want == Err(Errno::ENOMEM) && va.wrapping_add(len) < 4096 && len < VA_LIMIT);
    }

    #[kani::proof]
    fn an_end_lies_below_the_top() {
        let (start, len, top): (u64, u64, u64) = (kani::any(), kani::any(), kani::any());
        let e = start as u128 + len as u128;
        assert!(end(start, len, top).map(u128::from) == (e <= top as u128).then_some(e));
        kani::cover!(e == top as u128 && len > 0);
        kani::cover!(e > u64::MAX as u128);
    }

    /// Of a list of buffers, as `iov` makes it from what the guest says.
    #[kani::proof]
    #[kani::unwind(5)]
    fn entries_stay_below_what_one_call_moves() {
        let said: [u64; 4] = kani::any();
        let (mut left, mut sum) = (MAX_RW, 0u128);
        for l in said {
            match entry(l, &mut left) {
                Err(e) => {
                    assert!(e == Errno::EINVAL && l > i64::MAX as u64);
                    return;
                }
                Ok(n) => {
                    // All of it, or as much as still fits.
                    assert!(l <= i64::MAX as u64 && n as u128 == (l as u128).min(MAX_RW as u128 - sum));
                    sum += n as u128;
                    assert!(left as u128 == MAX_RW as u128 - sum);
                }
            }
        }
        kani::cover!(sum == MAX_RW as u128 && said[3] > 0);
        kani::cover!(sum > 0 && sum < MAX_RW as u128);
    }

    /// Any list of three buffers that `iov` can make, one with a single buffer among them.
    fn buffers() -> [(u64, u64); 3] {
        let v: [(u64, u64); 3] = kani::any();
        kani::assume(v.iter().all(|s| s.1 <= MAX_RW) && v[0].1 + v[1].1 + v[2].1 <= MAX_RW);
        v
    }
    /// The buffer and the place in it of byte `at` of all.
    fn byte(v: &[(u64, u64); 3], at: u64) -> Option<(usize, u64)> {
        let (a, b, c) = (v[0].1, v[0].1 + v[1].1, v[0].1 + v[1].1 + v[2].1);
        if at < a {
            Some((0, at))
        } else if at < b {
            Some((1, at - a))
        } else if at < c {
            Some((2, at - b))
        } else {
            None
        }
    }

    #[kani::proof]
    #[kani::unwind(5)]
    fn a_cursor_stands_at_that_byte() {
        let (v, at) = (buffers(), kani::any());
        let got = seek(&v, at);
        assert!(got == byte(&v, at).unwrap_or((3, 0)));
        kani::cover!(got.0 == 2 && got.1 > 0);
        kani::cover!(got.0 == 1 && v[0].1 == 0);
        kani::cover!(got.0 == 3);
    }

    /// One step from any byte; with it the next step begins where this one ended, so all bytes come once and in order.
    #[kani::proof]
    #[kani::unwind(5)]
    fn a_chunk_is_the_next_bytes_of_one_page() {
        let (v, at) = (buffers(), kani::any());
        let mut cur = seek(&v, at);
        let got = chunk(&v, &mut cur);
        match byte(&v, at) {
            None => assert!(got.is_none()),
            Some((i, o)) => {
                let (va, n) = got.unwrap();
                // An address beyond the end of all goes on at 0. It was refused before: nothing is mapped at the end.
                assert!(va == v[i].0.wrapping_add(o));
                assert!(n > 0 && n as u64 <= v[i].1 - o && (va % 4096) + n as u64 <= 4096);
                // As much as there is.
                assert!(n as u64 == v[i].1 - o || (va % 4096) + n as u64 == 4096);
                assert!(cur == (i, o + n as u64));
                // The next one goes on right there.
                let next = chunk(&v, &mut cur);
                assert!(next.map(|x| x.0) == byte(&v, at + n as u64).map(|(i, o)| v[i].0.wrapping_add(o)));
                kani::cover!(next.is_some() && cur.0 > i);
                kani::cover!(next.is_some() && cur.0 == i);
                kani::cover!(next.is_none());
            }
        }
        kani::cover!(got.is_none() && at < u64::MAX);
    }
}
