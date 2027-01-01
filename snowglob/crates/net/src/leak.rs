//! Finds a key in bytes that come in pieces, however its characters are written: as they are, `%2F`, `\/`, `\u002f`, `\u{2f}`, `\x2f`,
//! `\57`, `&#47;`, `&#x2F;`, `&amp;` or `&AMP;`, with zeros in front, and any of these written again, as often as programs passed
//! it on and in any of these ways: `%252F`, `\\/`, `\u005c/`, `%5Cu002f`. A server that shows what it was sent writes it in one of these ways, depending on what into.
//!
//! One look at a character reads at most `LONGEST` bytes. What it can't read to its end (a run of layers or zeros that goes on
//! past it) may stand for anything, so it stops the answer too (`Leak::Unread`).
//!
//! No list of these is complete. Base64 of the key, for one, is not found, nor a key that is shown in two answers.
use zeroize::Zeroizing;

/// Why bytes don't go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leak {
    /// The key.
    Key,
    /// A way of writing that one look can't read to its end, so that it may stand for the key.
    Unread,
}

/// The longest way to write one character that is looked at, in bytes, its layers included. Real ones have at most a dozen.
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
            for n in needles {
                match at(&b[i..], n)? {
                    Found::All => return Err(Leak::Key),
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
fn at(b: &[u8], needle: &[u8]) -> Result<Found, Leak> {
    // A `%` may stand for itself or begin `%25`, so there can be several places to go on from.
    let (mut places, mut start) = (vec![0], false);
    for want in needle {
        let mut next = vec![];
        for p in places {
            start |= ways(&b[p..], |c, n| {
                if c == *want && !next.contains(&(p + n)) {
                    next.push(p + n);
                }
            })?;
        }
        places = next;
        if places.is_empty() {
            return Ok(if start { Found::Start } else { Found::No });
        }
    }
    Ok(Found::All)
}
/// Calls `f` with each character that `b` may begin with, and its length. True if with more bytes there could be others; `Unread`
/// if a way of writing goes on past what one look reads, so that what it stands for is not known.
///
/// A character that begins a way of writing (`\`, `%`, `&`), itself written in any of these ways, begins another, as often as
/// programs passed the text on: `%252F`, `\\\\u002f`, `&amp;#47;`, and also `\u005c/`, `%5Cu002f` or `&#92;/`. How many layers
/// there are is no reason to read the character differently: only the end of the look ends them, and what it cuts is not taken
/// for nothing.
fn ways(b: &[u8], mut f: impl FnMut(u8, usize)) -> Result<bool, Leak> {
    #[cfg(test)]
    tests::WAYS.with(|w| w.set(w.get() + 1));
    let Some(&c) = b.first() else { return Ok(true) };
    f(c, 1);
    if !b"\\%&".contains(&c) {
        return Ok(false);
    }
    let short = b.len() < LONGEST;
    let b = &b[..b.len().min(LONGEST)];
    let planted = planted();
    const LEADS: &[u8; 3] = b"\\%&";
    // What the end of the bytes cuts: more may come, or, at the end of the look, it is not known what it is.
    let cut = || match (short, planted) {
        (true, _) => Ok(true),
        (false, Some(Planted::Look)) => Ok(false),
        (false, _) => Err(Leak::Unread),
    };
    // For each of these, the positions after the bytes that wrote one: to be read on from, and all so far, position `i` as bit
    // `i - 1`. Each layer ends further on, so they are read in order, each once. Most ways of writing are one layer, and nothing
    // is left to read.
    let (mut todo, mut seen) = ([0u64; 3], [0u64; 3]);
    // Not one that the next byte already ends, as in `\\n` or `%25 `.
    let goes_on = |v: u8, end: usize| match (v, b.get(end)) {
        (_, None) => true,
        (b'\\', Some(d)) => !d.is_ascii_alphanumeric() || b"ux01234567".contains(d),
        (b'%', Some(d)) => d.is_ascii_hexdigit(),
        (_, Some(d)) => *d == b'#' || NAMES.iter().any(|(name, _)| name[0] == *d),
    };
    let mut layer = |lead: u8, v: u8, end: usize, todo: &mut [u64; 3]| {
        let same = planted != Some(Planted::Layers) || v == lead;
        if let Some(k) = LEADS.iter().position(|e| *e == v).filter(|_| same && goes_on(v, end)) {
            let bit = 1 << (end - 1);
            if seen[k] & bit == 0 {
                seen[k] |= bit;
                todo[k] |= bit;
            }
        }
    };
    let read = one(c, &b[1..], |v, n| {
        f(v, 1 + n);
        layer(c, v, 1 + n, &mut todo);
    });
    let mut more = if read.is_ok() { false } else { cut()? };
    while todo != [0; 3] {
        let bit = 1u64 << (todo[0] | todo[1] | todo[2]).trailing_zeros();
        let i = bit.trailing_zeros() as usize + 1;
        for (k, &c) in LEADS.iter().enumerate() {
            if todo[k] & bit == 0 {
                continue;
            }
            todo[k] &= !bit;
            let run = if c == b'\\' { b[i..].iter().take_while(|d| **d == b'\\').count() } else { 0 };
            if run > 0 {
                // In a run of backslashes each one, read with the one before it, is another, and only the last one begins more.
                #[cfg(test)]
                tests::READS.with(|w| w.set(w.get() + run as u64));
                (1..=run).for_each(|j| f(b'\\', i + j));
                // Bits `i` to `i + run - 1`, positions `i + 1` to `i + run`, of which only the last is to be read.
                let within = (u64::MAX >> (64 - run)) << i;
                todo[0] = (todo[0] & !within) | 1 << (i + run - 1);
                continue;
            }
            let read = one(c, &b[i..], |v, n| {
                f(v, i + n);
                layer(c, v, i + n, &mut todo);
            });
            if read.is_err() {
                more |= cut()?;
            }
        }
    }
    Ok(more)
}
/// A way of writing that goes on past the bytes there are.
struct Open;
/// Calls `emit` with each character that a way of writing that begins with `c` stands for, read once, and the bytes of `r`, what
/// follows `c`, that it takes.
fn one(c: u8, r: &[u8], mut emit: impl FnMut(u8, usize)) -> Result<(), Open> {
    #[cfg(test)]
    tests::READS.with(|w| w.set(w.get() + 1));
    match c {
        b'\\' => {
            let Some(&d) = r.first() else { return Err(Open) };
            let n = match d {
                b'u' if r.get(1) == Some(&b'{') => {
                    // The digits end before `r` does, or `number` says so.
                    if let Some((v, end)) = number(r, 2, 16, 1, usize::MAX)? {
                        if r[end] == b'}' {
                            emit(v, end + 1);
                        }
                    }
                    return Ok(());
                }
                b'u' => number(r, 1, 16, 4, 4)?,
                b'x' => number(r, 1, 16, 2, 2)?,
                b'0'..=b'7' => number(r, 0, 8, 1, 3)?,
                // Two are one.
                d if !d.is_ascii_alphanumeric() => Some((d, 1)),
                _ => None,
            };
            if let Some((v, end)) = n {
                emit(v, end);
            }
        }
        b'%' => {
            if let Some((v, end)) = number(r, 0, 16, 2, 2)? {
                emit(v, end);
            }
        }
        b'&' => {
            if r.first() == Some(&b'#') {
                let (from, base) = if matches!(r.get(1), Some(b'x' | b'X')) { (2, 16) } else { (1, 10) };
                // The end may be left out.
                if let Some((v, end)) = number(r, from, base, 1, usize::MAX)? {
                    emit(v, end + (r[end] == b';') as usize);
                }
                return Ok(());
            }
            for (name, v) in NAMES {
                if r.starts_with(name) {
                    emit(*v, name.len());
                }
            }
            if NAMES.iter().any(|(name, _)| r.len() < name.len() && name.starts_with(r)) {
                return Err(Open);
            }
        }
        _ => {}
    }
    Ok(())
}
/// The number in `base` in `r` from `i` on, of `min` to `max` digits, if it is a byte, and the position after it. `Open` if its
/// digits reach the end of `r` and it could still be one: zeros in front don't change it.
fn number(r: &[u8], i: usize, base: u32, min: usize, max: usize) -> Result<Option<(u8, usize)>, Open> {
    let (mut v, mut n) = (0u32, 0);
    for d in r[i..].iter().take(max).map_while(|c| (*c as char).to_digit(base)) {
        v = v.saturating_mul(base).saturating_add(d);
        n += 1;
    }
    if n < max && i + n == r.len() && v <= u8::MAX as u32 {
        return Err(Open);
    }
    Ok(u8::try_from(v).ok().filter(|_| n >= min).map(|v| (v, i + n)))
}
#[derive(Clone, Copy, PartialEq)]
enum Planted {
    /// What the end of the look cuts is taken for nothing.
    Look,
    /// Only a layer of the same kind is read: `%252F` and `\\/`, not `%5C/`.
    Layers,
}
/// The control of the tests (PK_ONELOOK), each half of the search taken away: with `1`, what the end of the look cuts is taken for
/// nothing, as before; with `layers`, a layer is read only below one of its own kind. Only builds with the feature hostile hear it.
fn planted() -> Option<Planted> {
    static P: std::sync::OnceLock<Option<Planted>> = std::sync::OnceLock::new();
    *P.get_or_init(|| match snowglob_flake::switch("PK_ONELOOK").as_deref() {
        Ok("layers") => Some(Planted::Layers),
        Ok(_) => Some(Planted::Look),
        Err(_) => None,
    })
}
/// Names of characters that HTML knows, and what they stand for.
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
                    Err(_) => leak = true,
                }
                rest = b;
            }
            assert_eq!(leak, whole, "in pieces");
            // What passed holds nothing of it.
            // Or what couldn't be read to its end, which may be the key, did not pass.
            if leak {
                let from = (0..text.len()).find(|i| at(&text[*i..], &key) == Ok(Found::All)).unwrap_or(text.len());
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
            &"\\".repeat(60),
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
    /// Each way of writing the start of another way is a layer, as often as programs passed the text on, and a layer of one kind
    /// may stand before another: `\u005c/` is `\/` once read, `/` twice. How many layers there are is no reason to read the
    /// character differently: there is no count from which on the key passes. What one look can't read to its end is not
    /// taken for nothing: the answer stops.
    #[test]
    fn long_runs_and_mixed_layers_hide_nothing() {
        let needles = [Zeroizing::new(b"a/z".to_vec())];
        let rep = |s: &str, n: usize| s.repeat(n);
        let mut forms = vec![];
        // Written in one way, then the same way again, as often as a run of any length takes.
        for n in (0..3 * LONGEST).chain([255, 256, 500, 4096]) {
            for end in ["/", "u002f", "x2f", "57", "057", "u{2f}"] {
                forms.push((format!("{}{end}", rep("\\", n + 1)), "a run of backslashes"));
            }
            forms.push((format!("%{}2f", rep("25", n)), "a run of %25"));
            forms.push((format!("&{}#47;", rep("amp;", n)), "a run of &amp;"));
            forms.push((format!("\\{}u002f", rep("u005c", n)), "a run of \\u005c"));
            forms.push((format!("%{}5cu002f", rep("25", n)), "a run of %25 before a backslash"));
        }
        // A layer of one kind before another.
        for f in [
            "\\u005c/",
            "\\x5c/",
            "\\134/",
            "\\u{5c}/",
            "%5c/",
            "%5Cu002f",
            "%255c/",
            "&#92;/",
            "&#x5c;/",
            "&bsol;/",
            "&amp;bsol;/",
            "\\u005cu002f",
            "\\\\u005c\\/",
            "&#38;#47;",
            "%26#47;",
            "%26amp;#x2f;",
            "\\u0026#47;",
            "\\u0026amp;sol;",
            "&#37;2f",
            "&percnt;2F",
            "\\u00252f",
            "\\x252f",
            "%5cx2f",
            "&#92;57",
        ] {
            forms.push((f.to_string(), "a layer of another kind"));
        }
        // Each kind that lets the key pass, with the shortest way of it that does.
        let mut missed = std::collections::BTreeMap::new();
        for (f, what) in &forms {
            let text = format!("x a{f}z y");
            for step in [1, 7, 64, 4096, 100_000] {
                let mut s = Search::default();
                if !text.as_bytes().chunks(step).any(|c| s.push(&needles, c).is_err()) {
                    let (n, first) = missed.entry(*what).or_insert((0, String::new()));
                    if *n == 0 || f.len() < first.len() {
                        *first = f.clone();
                    }
                    *n += 1;
                }
            }
        }
        let missed: Vec<_> =
            missed.iter().map(|(what, (n, f))| format!("{what}: {n} missed, the shortest {:.60} ({} bytes)", f, f.len())).collect();
        assert!(missed.is_empty(), "the key passed:\n{}", missed.join("\n"));
        // Long, but read to the end within one look, and none of them the key: nothing is changed.
        for t in [
            format!("a{}b/z", rep("\\", 40)),
            format!("a&#1{}z", rep("9", 200)),
            format!("a&#x1{}z", rep("f", 200)),
            format!("a\\u{{1{}}}z", rep("0", 200)),
            format!("a{}z", rep("%2525", 200)),
            format!("a{}z", rep("\\u005c ", 200)),
        ] {
            for step in [1, 3, 999] {
                let (mut s, mut out) = (Search::default(), vec![]);
                t.as_bytes().chunks(step).for_each(|c| out.extend(s.push(&needles, c).unwrap()));
                out.extend(s.end());
                assert_eq!(String::from_utf8(out).unwrap(), t);
            }
        }
        // A run longer than one look is not read to its end, whatever follows it, and stops the answer.
        for t in ["\\".repeat(LONGEST), "\\".repeat(500), format!("%{}", "25".repeat(40)), format!("&{}", "amp;".repeat(16))] {
            for step in [1, 3, 999] {
                let mut s = Search::default();
                assert!(t.as_bytes().chunks(step).any(|c| s.push(&needles, c).is_err()), "{:.20} ({} bytes)", t, t.len());
            }
        }
    }
    /// The key written in a random way, and that written again, each `\`, `%` and `&` in a random way of its own, as often as
    /// chance wants: found, or stopped because it is too long to read, never passed; in any pieces.
    #[test]
    fn any_layers_of_any_kinds_hide_nothing() {
        let mut x = 0x9e3779b97f4a7c15u64;
        let mut rnd = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        const CHARS: &[u8] = b"a/&%\\\"2f:";
        // All but `&#47` without its `;`: a digit after it would belong to it, for any reader.
        let write = |c: u8, rnd: &mut dyn FnMut(usize) -> usize| -> String {
            let named = NAMES.iter().filter(|(_, v)| *v == c).map(|(n, _)| format!("&{}", String::from_utf8_lossy(n))).collect::<Vec<_>>();
            let mut forms = vec![
                (c as char).to_string(),
                format!("%{c:02x}"),
                format!("%{c:02X}"),
                format!("\\u{c:04x}"),
                format!("\\u{{{c:x}}}"),
                format!("\\x{c:02x}"),
                format!("\\{c:03o}"),
                format!("&#{c};"),
                format!("&#x{c:x};"),
                format!("&#{}{c};", "0".repeat(rnd(5))),
            ];
            if !c.is_ascii_alphanumeric() {
                forms.push(format!("\\{}", c as char));
            }
            forms.extend(named);
            forms.swap_remove(rnd(forms.len()))
        };
        let (mut read, mut cut) = (0, 0);
        for _ in 0..3000 {
            let key: Vec<u8> = (0..3).map(|_| CHARS[rnd(CHARS.len())]).collect();
            let mut text = String::from("x ");
            for c in &key {
                let mut w = write(*c, &mut rnd);
                for _ in 0..rnd(7) {
                    if w.len() > 300 {
                        break;
                    }
                    w = w.bytes().map(|b| if b"\\%&".contains(&b) { write(b, &mut rnd) } else { (b as char).to_string() }).collect();
                }
                text += &w;
            }
            text += " y";
            let needles = [Zeroizing::new(key.clone())];
            let step = 1 + rnd(80);
            let mut s = Search::default();
            assert!(text.as_bytes().chunks(step).any(|c| s.push(&needles, c).is_err()), "{key:?} in {text:.200} in steps of {step}");
            if (0..text.len()).any(|i| at(&text.as_bytes()[i..], &key) == Ok(Found::All)) {
                read += 1;
            } else {
                cut += 1;
            }
        }
        // Most are read, the others too long for one look.
        assert!(read > 2000 && cut > 10, "{read} read, {cut} cut");
    }
    /// The control of `long_runs_and_mixed_layers_hide_nothing`, with each half of the search taken away (PK_ONELOOK): with what
    /// the end of the look cuts taken for nothing (`1`), long runs let the key pass; with a layer read only below one of its own
    /// kind (`layers`), layers of two kinds do. A run that ends in the key fails, not one that ran nothing.
    #[test]
    #[cfg_attr(not(feature = "hostile"), ignore = "a control, in builds with the feature hostile: check.sh, step controls")]
    fn a_way_of_writing_read_only_in_part_is_noticed() {
        let run = |fault: Option<&str>| {
            let mut c = std::process::Command::new(std::env::current_exe().unwrap());
            if let Some(how) = fault {
                c.env("PK_ONELOOK", how);
            }
            let out = c.args(["--exact", "leak::tests::long_runs_and_mixed_layers_hide_nothing"]).output().unwrap();
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            println!(
                "{fault:?}: {}",
                text.lines().filter(|l| l.contains("missed") || l.contains("test result")).collect::<Vec<_>>().join("; ")
            );
            (
                out.status.success() && text.contains("1 passed"),
                text.contains("a run of backslashes: "),
                text.contains("a layer of another kind: "),
            )
        };
        assert_eq!(run(None), (true, false, false), "without the fault");
        assert_eq!(run(Some("1")), (false, true, false), "with what the look cuts taken for nothing");
        assert_eq!(run(Some("layers")), (false, false, true), "with layers of one kind only");
    }
    thread_local!(pub(super) static WAYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    thread_local!(pub(super) static READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    /// A server that wants us to work: every byte could be the start.
    ///
    /// The work is counted, not timed, because time on a shared CPU says more about the other tests than about this one: with
    /// four at once on four CPUs a megabyte took 7 s that takes 2 s alone. The count is the looks at what a byte may stand for,
    /// each of at most `LONGEST` bytes, and the ways of writing read in them, one for each layer and each backslash of a run;
    /// it is the same in every build and on every machine. The bounds are what the search does today, per 100 bytes, and a
    /// little more: one that is passed means more work for the same bytes. If a change makes less, lower them. The time is
    /// checked too, only for a slowdown of many times, such as a look that reads more than `LONGEST`.
    #[test]
    fn no_text_takes_long() {
        let needle = Zeroizing::new([&b"%".repeat(60)[..], b"x"].concat());
        let long = |unit: &[&[u8]]| unit.concat();
        for (text, looks, reads) in [
            (long(&[b"%"]), 6200, 6200),
            (long(&[b"%25"]), 4100, 4100),
            (long(&[b"%25%"]), 4600, 4600),
            (long(&[b"&#37;"]), 1250, 2500),
            // Stopped at once: longer than one look.
            (long(&[b"\\"]), 110, 110),
            // Runs of layers as long as one look reads to its end, and layers of each kind below each other.
            (long(&[&b"\\".repeat(60), b"x"]), 100, 3100),
            (long(&[b"%", &b"25".repeat(30), b"x"]), 60, 60),
            (long(&[b"&", &b"amp;".repeat(14), b"x"]), 5, 30),
            (long(&[b"\\u005c "]), 20, 30),
            (long(&[b"%5c%25%26#37;\\u005c\\\\"]), 4400, 9700),
        ] {
            let (t, mut s, mut bytes) = (std::time::Instant::now(), Search::default(), 0);
            WAYS.with(|w| w.set(0));
            READS.with(|w| w.set(0));
            for _ in 0..16 {
                let piece = text.repeat((64 << 10) / text.len());
                bytes += piece.len();
                let _ = s.push(std::slice::from_ref(&needle), &piece);
            }
            let name = String::from_utf8_lossy(&text[..text.len().min(20)]);
            for (what, n, bound) in [("looks", WAYS.with(|w| w.get()), looks), ("reads", READS.with(|w| w.get()), reads)] {
                let most = bound * bytes / 100;
                assert!(n as usize <= most, "{name:?}: {n} {what} for {bytes} bytes, more than {most}");
            }
            assert!(t.elapsed() < std::time::Duration::from_secs(30), "{:?} for a megabyte", t.elapsed());
            assert!(s.held.len() <= 61 * LONGEST);
        }
    }
}
