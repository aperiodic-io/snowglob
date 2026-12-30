//! Finds a key in bytes that come in pieces, however its characters are written: as they are, `%2F`, `\/`, `\u002f`, `\u{2f}`, `\x2f`,
//! `\57`, `&#47;`, `&#x2F;`, `&amp;` or `&AMP;`, with zeros in front, and any of these written once more, as `%252F`. A server that shows what it was sent writes it in one of these ways, depending on what into.
//!
//! No list of these is complete. Base64 of the key, for one, is not found, nor a key that is shown in two answers.
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leak;

/// The longest way to write one character that is looked at, in bytes. Real ones have at most a dozen.
const LONGEST: usize = 64;

/// Bytes that could be the start of a key.
#[derive(Default)]
pub struct Search {
    held: Vec<u8>,
}
impl Search {
    /// Take bytes; returns those that belong to no key.
    pub fn push(&mut self, needles: &[Zeroizing<Vec<u8>>], data: &[u8]) -> Result<Vec<u8>, Leak> {
        let mut b = std::mem::take(&mut self.held);
        b.extend_from_slice(data);
        // Almost everything ends here: a byte that is or begins neither the key's first character nor, after that, its second.
        let mut may = [[false; 256]; 2];
        for n in needles {
            b"%\\&".iter().chain(&n[..1]).for_each(|c| may[0][*c as usize] = true);
            b"%\\&".iter().chain(n.get(1)).for_each(|c| may[1][*c as usize] = true);
        }
        let short = needles.iter().any(|n| n.len() < 2);
        let first = |i: usize| {
            let (c, next) = (b[i], b.get(i + 1));
            may[0][c as usize] && (short || b"%\\&".contains(&c) || next.is_none_or(|n| may[1][*n as usize]))
        };
        // Keep back only what may still turn into the key, so that streams are not delayed.
        let mut keep = b.len();
        for i in (0..b.len()).filter(|i| first(*i)) {
            if endless(&b[i..]) {
                return Err(Leak);
            }
            for n in needles {
                match at(&b[i..], n) {
                    Found::All => return Err(Leak),
                    Found::Start => keep = keep.min(i),
                    Found::No => {}
                }
            }
        }
        self.held = b.split_off(keep);
        Ok(b)
    }
    /// Nothing follows.
    pub fn end(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

#[derive(PartialEq)]
enum Found {
    All,
    /// As far as `b` goes.
    Start,
    No,
}
/// Whether `b` begins with `needle`.
fn at(b: &[u8], needle: &[u8]) -> Found {
    // A `%` may stand for itself or begin `%25`, so there can be several places to go on from.
    let (mut places, mut start) = (vec![0], false);
    for want in needle {
        let mut next = vec![];
        for p in places {
            start |= ways(&b[p..], |c, n| {
                if c == *want && !next.contains(&(p + n)) {
                    next.push(p + n);
                }
            });
        }
        places = next;
        if places.is_empty() {
            return if start { Found::Start } else { Found::No };
        }
    }
    Found::All
}
/// Calls `f` with each character that `b` may begin with, and its length. True if with more bytes there could be others.
///
/// What comes before the character's number may itself be written in the same way, as often as programs passed it on: `%252F`,
/// `\\\\u002f`, `&amp;#47;`.
fn ways(b: &[u8], mut f: impl FnMut(u8, usize)) -> bool {
    #[cfg(test)]
    tests::WAYS.with(|w| w.set(w.get() + 1));
    let Some(&c) = b.first() else { return true };
    f(c, 1);
    let short = b.len() < LONGEST;
    let b = &b[..b.len().min(LONGEST)];
    // How often `what` comes from `i` on; the position after that.
    let past = |mut i: usize, what: &[u8]| {
        while b[i..].starts_with(what) {
            i += what.len();
        }
        i
    };
    // Whether the bytes from `i` on are all we have of `what`.
    let cut = |i: usize, what: &[u8]| short && what.starts_with(&b[i..]);
    // The number in `base` from `i` on, of `min` to `max` digits, and the position after it. `Err` if it may go on.
    let number = |i: usize, base: u32, min: usize, max: usize| -> Result<Option<(u8, usize)>, ()> {
        let n = b[i..].iter().take(max).take_while(|c| (**c as char).is_digit(base)).count();
        if n < max && i + n == b.len() && short {
            return Err(());
        }
        let v = b[i..i + n].iter().fold(0u32, |v, c| v.saturating_mul(base).saturating_add((*c as char).to_digit(base).unwrap_or(0)));
        Ok(u8::try_from(v).ok().filter(|_| n >= min).map(|v| (v, i + n)))
    };
    match c {
        b'%' => {
            // `%2525` is a `%` and more only if what follows belongs to it, so each of the `25` may be the last.
            let mut i = 1;
            loop {
                match number(i, 16, 2, 2) {
                    Err(()) => return true,
                    Ok(None) => return false,
                    Ok(Some((v, end))) => f(v, end),
                }
                if !b[i..].starts_with(b"25") {
                    return false;
                }
                i += 2;
            }
        }
        b'\\' => {
            let i = past(1, b"\\");
            // Two are one, if nothing else follows.
            if i > 1 {
                f(b'\\', 2);
            }
            let Some(&c) = b.get(i) else { return short };
            let (n, tail) = match c {
                b'u' if b.get(i + 1) == Some(&b'{') => (number(i + 2, 16, 1, LONGEST), true),
                b'u' if b.len() == i + 1 && short => return true,
                b'u' => (number(i + 1, 16, 4, 4), false),
                b'x' => (number(i + 1, 16, 2, 2), false),
                b'0'..=b'7' => (number(i, 8, 1, 3), false),
                c => {
                    if !c.is_ascii_alphanumeric() {
                        f(c, i + 1);
                    }
                    return false;
                }
            };
            match n {
                Err(()) => return true,
                Ok(Some((_, end))) if tail && end == b.len() => return short,
                Ok(Some((v, end))) if !tail => f(v, end),
                Ok(Some((v, end))) if b[end] == b'}' => f(v, end + 1),
                _ => {}
            }
            false
        }
        b'&' => {
            // `&amp;` alone is an `&`, and each may be the last.
            let mut i = 1;
            loop {
                if b[i..].starts_with(b"#") {
                    let (from, base) = if matches!(b.get(i + 1), Some(b'x' | b'X')) { (i + 2, 16) } else { (i + 1, 10) };
                    return match number(from, base, 1, LONGEST) {
                        Err(()) => true,
                        // The end may be left out.
                        Ok(Some((v, end))) => {
                            f(v, end + (b.get(end) == Some(&b';')) as usize);
                            end == b.len() && short
                        }
                        Ok(None) => false,
                    };
                }
                if i == b.len() {
                    return short;
                }
                for (name, c) in NAMES {
                    if b[i..].starts_with(name) {
                        f(*c, i + name.len());
                    }
                }
                if !amp(&b[i..]) {
                    return NAMES.iter().any(|(name, _)| cut(i, name));
                }
                i += 4;
            }
        }
        _ => false,
    }
}
/// Whether `b` begins with the name of `&`, in either case that HTML knows.
fn amp(b: &[u8]) -> bool {
    b.starts_with(b"amp;") || b.starts_with(b"AMP;")
}
const NAMES: &[(&[u8], u8)] = &[
    (b"amp;", b'&'),
    (b"AMP;", b'&'),
    (b"LT;", b'<'),
    (b"GT;", b'>'),
    (b"QUOT;", b'"'),
    (b"lt;", b'<'),
    (b"gt;", b'>'),
    (b"quot;", b'"'),
    (b"apos;", b'\''),
    (b"sol;", b'/'),
    (b"plus;", b'+'),
    (b"equals;", b'='),
    (b"lowbar;", b'_'),
    (b"period;", b'.'),
    (b"colon;", b':'),
    (b"percnt;", b'%'),
    (b"bsol;", b'\\'),
];
/// A number that begins with so many zeros that we don't see its end, or so many `&amp;` that we don't see the number. It has
/// no other purpose than to hide what it is.
fn endless(b: &[u8]) -> bool {
    let Some(b) = b.get(..LONGEST) else { return false };
    let mut i = 1;
    let base = match b[0] {
        b'&' => {
            while amp(&b[i..]) {
                i += 4;
            }
            if i > 1 && (b"amp;".starts_with(&b[i..]) || b"AMP;".starts_with(&b[i..])) {
                return true;
            }
            if !b[i..].starts_with(b"#") {
                return false;
            }
            let x = matches!(b.get(i + 1), Some(b'x' | b'X'));
            i += 1 + x as usize;
            if x {
                16
            } else {
                10
            }
        }
        b'\\' => {
            i += b[i..].iter().take_while(|c| **c == b'\\').count();
            if !b[i..].starts_with(b"u{") {
                return false;
            }
            i += 2;
            16
        }
        _ => return false,
    };
    // Zeros, and maybe the start of the number after them, up to the end of what we read. So few of them can also be the rest of
    // what is long for another reason. But where layers left only so few to see, or none, the number may be any.
    let rest = &b[i..];
    (rest.len() <= 8 || rest[0] == b'0') && rest.iter().all(|c| (*c as char).is_digit(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any text around any writing of any key, in any pieces: found if it is there, and otherwise nothing is changed.
    #[test]
    fn against_a_simple_search() {
        let mut x = 0x2545f4914f6cdd1du64;
        let mut rnd = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        // Few different characters, or two texts would never meet.
        const CHARS: &[u8] = b"a/&%\\\"2f";
        let mut found = 0;
        for _ in 0..30_000 {
            let key: Vec<u8> = (0..3 + rnd(3)).map(|_| CHARS[rnd(CHARS.len())]).collect();
            let write = |c: u8, how: usize| match how {
                0 => format!("%{c:02x}"),
                1 => format!("%{c:02X}"),
                2 => format!("\\u{c:04x}"),
                3 => format!("&#{c};"),
                4 => format!("&#x{c:X};"),
                9 => format!("%25{c:02x}"),
                10 => format!("\\\\u{c:04X}"),
                11 => format!("&amp;#{c:08};"),
                12 => format!("\\u{{{c:x}}}"),
                5 if !c.is_ascii_alphanumeric() => format!("\\{}", c as char),
                _ => (c as char).to_string(),
            };
            let mut text: Vec<u8> = (0..rnd(8)).map(|_| CHARS[rnd(CHARS.len())]).collect();
            let there = rnd(2) == 0;
            if there {
                key.iter().for_each(|c| text.extend(write(*c, rnd(16)).bytes()));
            }
            text.extend((0..rnd(8)).map(|_| CHARS[rnd(CHARS.len())]));
            let needles = [Zeroizing::new(key.clone())];
            let whole = Search::default().push(&needles, &text).is_err();
            assert!(whole || !there, "{key:?} in {}", String::from_utf8_lossy(&text));
            let (mut s, mut out, mut rest, mut leak) = (Search::default(), vec![], &text[..], false);
            while !rest.is_empty() && !leak {
                let (a, b) = rest.split_at(1 + rnd(rest.len()));
                match s.push(&needles, a) {
                    Ok(o) => out.extend(o),
                    Err(Leak) => leak = true,
                }
                rest = b;
            }
            assert_eq!(leak, whole, "in pieces");
            // What passed holds nothing of it.
            if leak {
                let from = (0..text.len()).find(|i| at(&text[*i..], &key) == Found::All).unwrap();
                assert!(out.len() <= from && text.starts_with(&out), "a part of the key passed");
            }
            if !leak {
                out.extend(s.end());
                assert_eq!(out, text);
            }
            found += leak as usize;
        }
        assert!((10_000..25_000).contains(&found), "{found}");
    }
    /// Found by an attack: only `&#47;` was known, and a client takes any number of zeros. What passes through two programs is
    /// also written twice.
    #[test]
    fn zeros_and_layers_hide_nothing() {
        let needles = [Zeroizing::new(b"a/z".to_vec())];
        let z = |n: usize| "0".repeat(n);
        let mut forms = vec![
            "/",
            "%2f",
            "%252F",
            "%2525252f",
            "\\/",
            "\\\\/",
            "\\\\\\\\u002F",
            "\\u{2f}",
            "\\u{00002F}",
            "\\57",
            "\\057",
            "\\x2f",
            "\\\\x2f",
            "&#47",
            "&#x2f",
            "&sol;",
            "&amp;#47;",
            "&amp;amp;#x2F;",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>();
        for n in [1, 5, 8, 9, 30, 100, 10_000] {
            forms.extend([
                format!("&#{}47;", z(n)),
                format!("&#x{}2F;", z(n)),
                format!("&#{}47", z(n)),
                format!("&amp;#X{}2f;", z(n)),
                format!("\\u{{{}2f}}", z(n)),
            ]);
        }
        // Wherever the zeros end, also where the digits after them are cut by the end of what one look reads.
        for n in 0..3 * LONGEST {
            forms.extend([format!("&#{}47;", z(n)), format!("&#x{}2f;", z(n)), format!("&amp;#{}47;", z(n)), format!("\\u{{{}2f}}", z(n))]);
        }
        // Many layers of `&amp;` that leave too little of one look for the number, wherever its zeros end.
        for k in [14, 15] {
            for n in 0..2 * LONGEST {
                forms.extend([format!("&{}#{}47;", "amp;".repeat(k), z(n)), format!("&{}#x{}2f;", "AMP;".repeat(k), z(n))]);
            }
        }
        // Names that HTML also knows in capitals.
        forms.extend(["&AMP;#47;", "&amp;AMP;#x2f;"].map(String::from));
        for f in &forms {
            let text = format!("x a{f}z y");
            for step in [1, 7, 4096, 100_000] {
                let mut s = Search::default();
                let found = text.as_bytes().chunks(step).any(|c| s.push(&needles, c).is_err());
                assert!(found, "{:.40} in steps of {step}", f);
            }
        }
        // None of these is one, and nothing is lost of them.
        for t in [
            "a&#48;z",
            "a&#x;z",
            "a&#;z",
            "a%2525z",
            "a\\u{}z",
            "a\\u{2f z",
            "a&#470;z",
            "a&amp;z",
            "a&&#z",
            &"\\".repeat(500),
            &format!("&#{}", z(20)),
            &format!("0{}", z(500)),
            &format!("\\{}", z(500)),
            &format!("?a=1&{}", z(500)),
        ] {
            for step in [1, 3, 999] {
                let (mut s, mut out) = (Search::default(), vec![]);
                t.as_bytes().chunks(step).for_each(|c| out.extend(s.push(&needles, c).unwrap()));
                out.extend(s.end());
                assert_eq!(String::from_utf8(out).unwrap(), t);
            }
        }
    }
    thread_local!(pub(super) static WAYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    /// A server that wants us to work: every byte could be the start.
    ///
    /// The work is counted, not timed, because time on a shared CPU says more about the other tests than about this one: with
    /// four at once on four CPUs a megabyte took 7 s that takes 2 s alone. The count is the looks at what a byte may stand for,
    /// each of at most `LONGEST` bytes; it is the same in every build and on every machine. The bounds are what the search does
    /// today, per 100 bytes, and a little more: one that is passed means more work for the same bytes. If a change makes less,
    /// lower them. The time is checked too, only for a slowdown of many times, such as a look that reads more than `LONGEST`.
    #[test]
    fn no_text_takes_long() {
        let needle = Zeroizing::new([&b"%".repeat(60)[..], b"x"].concat());
        for (text, bound) in [(&b"%"[..], 6200), (b"%25", 4100), (b"%25%", 4600), (b"&#37;", 1250), (b"\\", 110)] {
            let (t, mut s, mut bytes) = (std::time::Instant::now(), Search::default(), 0);
            WAYS.with(|w| w.set(0));
            for _ in 0..16 {
                let piece = text.repeat((64 << 10) / text.len());
                bytes += piece.len();
                let _ = s.push(std::slice::from_ref(&needle), &piece);
            }
            let ways = WAYS.with(|w| w.get());
            let most = bound * bytes / 100;
            assert!(ways as usize <= most, "{:?}: {ways} looks for {bytes} bytes, more than {most}", String::from_utf8_lossy(text));
            assert!(t.elapsed() < std::time::Duration::from_secs(30), "{:?} for a megabyte", t.elapsed());
            assert!(s.held.len() <= 61 * LONGEST);
        }
    }
}
