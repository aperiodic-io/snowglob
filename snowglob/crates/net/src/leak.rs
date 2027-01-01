//! Finds a key in bytes that come in pieces, however its characters are written: as they are, `%2F`, `\/`, `\u002f`, `\u{2f}`, `\x2f`,
//! `\57`, `&#47;`, `&#x2F;`, `&amp;` or `&AMP;`, with zeros in front; and any part of these written again in any of these ways, as
//! often as programs passed it on: `%252F`, `\\/`, `%5Cu002f`, `%26%2347%3B`. A server that shows what it was sent writes it in one
//! of these ways, depending on what into.
//!
//! One look at a character reads at most `LONGEST` bytes, its layers included. What it can't read to its end may stand for anything,
//! so it stops the answer too (`Leak::Unread`). Where the bytes end, only what bytes to come can still change waits for them: what
//! may be the start of the key, and escapes that begin less than two looks before. What was read is kept, so that the next piece goes on
//! from there: bytes that come one by one cost no more for a long key or after a long text.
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

/// What bytes to come can change: a position this far from the end is read the same whatever follows. What is read there ends within
/// one look; whether something goes on past that look depends on what begins within it, and those end within one look more.
const SETTLED: usize = 2 * LONGEST;

/// Bytes that could be the start of a key, and how far they were read.
#[derive(Default)]
pub struct Search {
    /// What waits begins at `from`; what is before it has gone on, and is dropped when it is half of all.
    held: Vec<u8>,
    from: usize,
    table: Table,
    waits: Vec<Wait>,
}
/// From `start` on, the first `k` characters of this needle can be read as far as `p`. What is read at `p` may still change, or `p` is
/// the end of the bytes. Those of one start and needle are next to each other, by `k`.
struct Wait {
    start: usize,
    needle: usize,
    k: usize,
    p: usize,
}
impl Search {
    /// Take bytes; returns those that belong to no key.
    pub fn push(&mut self, needles: &[Zeroizing<Vec<u8>>], data: &[u8]) -> Result<Vec<u8>, Leak> {
        let r = self.take(needles, data);
        if r.is_err() {
            *self = Search::default();
        }
        r
    }
    fn take(&mut self, needles: &[Zeroizing<Vec<u8>>], data: &[u8]) -> Result<Vec<u8>, Leak> {
        let old = self.held.len();
        self.held.extend_from_slice(data);
        let (b, n) = (&self.held[..], self.held.len());
        // Almost everything ends here: a byte that is or begins neither the key's first character nor, after that, its second.
        let mut may = [[false; 256]; 2];
        for n in needles {
            LEADS.iter().chain(&n[..1]).for_each(|c| may[0][*c as usize] = true);
            LEADS.iter().chain(n.get(1)).for_each(|c| may[1][*c as usize] = true);
        }
        let short = needles.iter().any(|n| n.len() < 2);
        let first = |i: usize| {
            let (c, next) = (b[i], b.get(i + 1));
            may[0][c as usize] && (short || lead(c) || next.is_none_or(|n| may[1][*n as usize]))
        };
        self.table.fill(b, old)?;
        // What waited goes on from where it stopped, and each new byte may be a start.
        let (waited, mut waits) = (std::mem::take(&mut self.waits), vec![]);
        for w in waited.chunk_by(|a, b| (a.start, a.needle) == (b.start, b.needle)) {
            if self.table.walk(b, &needles[w[0].needle], w, &mut waits) {
                return Err(Leak::Key);
            }
        }
        for i in (old..n).filter(|i| first(*i)) {
            for (needle, text) in needles.iter().enumerate().filter(|(_, text)| self.table.may_begin(b, i, text[0])) {
                if self.table.walk(b, text, &[Wait { start: i, needle, k: 0, p: i }], &mut waits) {
                    return Err(Leak::Key);
                }
            }
        }
        // Keep back only what may still turn into the key, so that streams are not delayed.
        let keep = waits.iter().map(|w| w.start).min().unwrap_or(n);
        self.waits = waits;
        // What waits is bounded by itself: one look for each character of the key, and what is not settled. Checked all the same.
        let most = LONGEST * needles.iter().map(|n| n.len()).max().unwrap_or(0) + SETTLED;
        if n - keep > most {
            return Err(Leak::Unread);
        }
        Ok(self.pass(keep))
    }
    /// The bytes before `keep` go on. What stays is moved only when it is the smaller part, so that each byte pays for one move.
    fn pass(&mut self, keep: usize) -> Vec<u8> {
        if 2 * keep < self.held.len() {
            return self.held[std::mem::replace(&mut self.from, keep)..keep].to_vec();
        }
        let rest = self.held.split_off(keep);
        let mut out = std::mem::replace(&mut self.held, rest);
        out.drain(..std::mem::take(&mut self.from));
        self.table.forget(keep);
        for w in &mut self.waits {
            (w.start, w.p) = (w.start - keep, w.p - keep);
        }
        out
    }
    /// Nothing follows.
    pub fn end(&mut self) -> Vec<u8> {
        let mut s = std::mem::take(self);
        s.held.split_off(s.from)
    }
}

/// The characters that begin an escape.
const LEADS: &[u8; 3] = b"\\%&";
fn lead(c: u8) -> bool {
    matches!(c, b'\\' | b'%' | b'&')
}
/// From a position on, an escape goes on past the bytes there are: more may come.
const OPEN: u8 = 1;
/// From a position on, an escape goes on past what one look reads.
const UNREAD: u8 = 2;

/// What each position of some bytes may be read as: its byte, and each character that an escape from there stands for, with the
/// position after it.
///
/// Each part of an escape may itself be written as an escape, as often as programs passed the text on and in any of these ways:
/// its first character (`%5Cu002f`, `\\/`, `&amp;#47;`), and any other (`%26%2347%3B`, which is `&#47;` once read, `/` twice;
/// `%25%32%46`). So the parts are not read from the bytes but from what may be read there, which is known already: it ends
/// further on, and the table is filled from the end. One look from a position reads at most `LONGEST` bytes; what it can't read
/// to its end is marked, `OPEN` where the bytes end there, `UNREAD` where the look does.
///
/// When more bytes come, only the positions that were not settled are read again.
#[derive(Default)]
struct Table {
    /// For each position that holds a `LEADS`, its readings, from and to: in `reads` if it is settled, otherwise in `near`. Any
    /// other position is read as its byte. All empty if there is none.
    span: Vec<(u32, u32)>,
    /// Each character, and how many bytes it takes.
    reads: Vec<(u8, u8)>,
    near: Vec<(u8, u8)>,
    /// `OPEN` or nothing; nothing for what is settled.
    flag: Vec<u8>,
    /// The positions before this one are settled.
    settled: usize,
}
impl Table {
    /// Read `b`, of which the first `old` bytes were here before. `Unread` at the first position with an escape that one look can't
    /// read to its end: each is looked at as a start.
    fn fill(&mut self, b: &[u8], old: usize) -> Result<(), Leak> {
        let (t, n) = (self, b.len());
        let again = std::mem::replace(&mut t.settled, (n + 1).saturating_sub(SETTLED));
        if t.span.is_empty() && !b[old..].iter().any(|c| lead(*c)) {
            return Ok(());
        }
        let planted = planted();
        t.span.resize(n, (0, 0));
        t.flag.resize(n, 0);
        t.near.clear();
        let (mut mine, mut seen, mut todo) = (vec![], vec![], vec![]);
        for p in (again..n).rev().filter(|p| lead(b[*p])) {
            let limit = (p + LONGEST).min(n);
            // What the end of the bytes cuts may go on; what the end of the look cuts may stand for anything.
            let cut = match (limit == n, planted) {
                (true, _) => OPEN,
                (false, Some(Planted::Look)) => 0,
                (false, _) => UNREAD,
            };
            let mut flag = 0;
            // How far an escape is read, and where: the same from any start, so each once.
            seen.clear();
            mine.clear();
            mine.push((b[p], p as u32 + 1));
            // Each reading from here that begins an escape, those that an escape from here stands for too.
            let mut k = 0;
            while let Some(&(c, from)) = mine.get(k) {
                k += 1;
                let Some(st) = St::lead(c) else { continue };
                todo.push((st, from as usize));
                while let Some((mut st, mut q)) = todo.pop() {
                    loop {
                        if let Some(v) = st.may_end().filter(|_| q == limit || !st.digit(b[q])) {
                            add(&mut mine, (v, q as u32));
                        }
                        if q == limit {
                            flag |= cut;
                            break;
                        }
                        // Most positions are read as their byte only: on at once, without books.
                        let one = planted == Some(Planted::Layers) || !lead(b[q]);
                        if one {
                            #[cfg(test)]
                            tests::READS.with(|w| w.set(w.get() + 1));
                            let (next, v) = st.step(b[q]);
                            if let Some(v) = v {
                                add(&mut mine, (v, q as u32 + 1));
                            }
                            match next {
                                Some(next) => (st, q) = (next, q + 1),
                                None => break,
                            }
                            continue;
                        }
                        if seen.contains(&(st, q)) {
                            break;
                        }
                        seen.push((st, q));
                        #[cfg(test)]
                        tests::READS.with(|w| w.set(w.get() + 1));
                        // In a run of backslashes each one, read with the one before it, is another, and only the last one begins
                        // more: the run is read at once, and of what may be read at `q` only the rest.
                        let run = if st == St::Back { q + b[q..limit].iter().take_while(|c| **c == b'\\').count() } else { q };
                        if run > q {
                            for e in q + 1..=run {
                                add(&mut mine, (b'\\', e as u32));
                                seen.push((St::Back, e));
                            }
                            if run == limit {
                                flag |= cut;
                            } else {
                                todo.push((St::Back, run));
                                seen.pop();
                            }
                        }
                        // Where an escape from there may still go on, this one may too: it waits for the bytes that tell.
                        flag |= t.flag[q] & OPEN;
                        t.each(b, q, |c, end| {
                            if c == b'\\' && end <= run {
                                return;
                            }
                            let (next, v) = st.step(c);
                            if end > limit {
                                flag |= if next.is_some() || v.is_some() { cut } else { 0 };
                                return;
                            }
                            if let Some(v) = v {
                                add(&mut mine, (v, end as u32));
                            }
                            if let Some(next) = next {
                                todo.push((next, end));
                            }
                        });
                        break;
                    }
                }
            }
            if flag & UNREAD != 0 {
                return Err(Leak::Unread);
            }
            let settled = p < t.settled;
            let reads = if settled { &mut t.reads } else { &mut t.near };
            let from = reads.len() as u32;
            reads.extend(mine.iter().map(|(c, end)| (*c, (*end as usize - p) as u8)));
            t.span[p] = (from, reads.len() as u32);
            t.flag[p] = if settled { 0 } else { flag };
        }
        Ok(())
    }
    /// Calls `f` with each character that may be read at `q`, and the position after it.
    fn each(&self, b: &[u8], q: usize, mut f: impl FnMut(u8, usize)) {
        let reads = if q < self.settled { &self.reads } else { &self.near };
        match self.span.get(q) {
            Some(&(a, z)) if z > a => reads[a as usize..z as usize].iter().for_each(|(c, len)| f(*c, q + *len as usize)),
            _ => f(b[q], q + 1),
        }
    }
    /// Whether `c` may be read at `p`, now or once more bytes are there. Most starts end here.
    fn may_begin(&self, b: &[u8], p: usize, c: u8) -> bool {
        let mut may = self.flag.get(p).is_some_and(|f| f & OPEN != 0);
        self.each(b, p, |x, _| may |= x == c);
        #[cfg(test)]
        tests::WAYS.with(|w| w.set(w.get() + !may as u64)); // else `walk` counts it
        may
    }
    /// The first `n` positions are gone.
    fn forget(&mut self, n: usize) {
        self.settled = self.settled.saturating_sub(n);
        if n >= self.span.len() {
            *self = Table { settled: self.settled, ..Table::default() };
            return;
        }
        (self.span, self.flag) = (self.span.split_off(n), self.flag.split_off(n));
        let all = std::mem::take(&mut self.reads);
        // What is not settled is read again before anybody looks.
        for (a, z) in &mut self.span[..self.settled] {
            let from = self.reads.len() as u32;
            self.reads.extend_from_slice(&all[*a as usize..*z as usize]);
            (*a, *z) = (from, self.reads.len() as u32);
        }
    }
    /// Go on with one start of one needle from each of `from`. Whether all of the needle is there; if not, `waits` gets what bytes
    /// to come may go on from.
    fn walk(&self, b: &[u8], needle: &[u8], mut from: &[Wait], waits: &mut Vec<Wait>) -> bool {
        // A `%` may stand for itself or begin `%25`, so there can be several places to go on from. Each with whether it stays one:
        // what is read where an escape is open may be read otherwise once more bytes are there, so that is read again from there.
        let mut places: Vec<(usize, bool)> = vec![];
        while let Some(&Wait { start, needle: which, mut k, .. }) = from.first() {
            loop {
                let here = from.iter().take_while(|w| w.k == k).count();
                from[..here].iter().for_each(|w| place(&mut places, w.p, true));
                from = &from[here..];
                if places.is_empty() {
                    break;
                }
                let Some(want) = needle.get(k) else { return true };
                let mut next = vec![];
                for (p, stays) in places {
                    #[cfg(test)]
                    tests::WAYS.with(|w| w.set(w.get() + 1));
                    let open = p == b.len() || self.flag.get(p).is_some_and(|f| f & OPEN != 0);
                    if open && stays {
                        waits.push(Wait { start, needle: which, k, p });
                    }
                    if p < b.len() {
                        self.each(b, p, |c, end| {
                            if c == *want {
                                place(&mut next, end, stays && !open);
                            }
                        });
                    }
                }
                (places, k) = (next, k + 1);
            }
        }
        false
    }
}
fn place(places: &mut Vec<(usize, bool)>, p: usize, stays: bool) {
    match places.iter_mut().find(|x| x.0 == p) {
        Some(x) => x.1 |= stays,
        None => places.push((p, stays)),
    }
}
fn add(mine: &mut Vec<(u8, u32)>, r: (u8, u32)) {
    if !mine.contains(&r) {
        mine.push(r);
    }
}
/// How far an escape is read: after its first character, what is still to come. Numbers above 255 are no character whatever
/// digits follow, and end it.
#[derive(Clone, Copy, PartialEq)]
enum St {
    /// `\`.
    Back,
    /// `\u`: `{` or four digits.
    U,
    /// So many hexadecimal digits of `need`: `\u0041`, `\x41`, `%41`.
    Fixed { v: u32, n: u8, need: u8 },
    /// `\101`: one to three octal digits.
    Oct { v: u32, n: u8 },
    /// `\u{41}`: digits, then `}`.
    Brace { v: u32, n: u8 },
    /// `&`.
    Amp,
    /// `&#`.
    Hash,
    /// `&#65;`, `&#x41;`: digits, then `;` or not.
    Num { hex: bool, v: u32, n: u8 },
    /// `&lt;`: the names of `NAMES` that may still follow, by their bits, and how much of them came.
    Name { left: u32, n: u8 },
}
impl St {
    fn lead(c: u8) -> Option<St> {
        match c {
            b'\\' => Some(St::Back),
            b'%' => Some(St::Fixed { v: 0, n: 0, need: 2 }),
            b'&' => Some(St::Amp),
            _ => None,
        }
    }
    /// With `c` next: how it goes on, and the character it stands for if it ends there.
    fn step(self, c: u8) -> (Option<St>, Option<u8>) {
        let byte = |v: u32| u8::try_from(v).ok();
        let hex = (c as char).to_digit(16);
        let (oct, dec) = (hex.filter(|d| *d < 8 && c.is_ascii_digit()), hex.filter(|_| c.is_ascii_digit()));
        let grow = |v: u32, base: u32, d: u32| Some(v * base + d).filter(|v| *v <= 255);
        match self {
            St::Back => match c {
                b'u' => (Some(St::U), None),
                b'x' => (Some(St::Fixed { v: 0, n: 0, need: 2 }), None),
                _ if oct.is_some() => (Some(St::Oct { v: oct.unwrap_or(0), n: 1 }), None),
                // Two are one.
                _ if !c.is_ascii_alphanumeric() => (None, Some(c)),
                _ => (None, None),
            },
            St::U if c == b'{' => (Some(St::Brace { v: 0, n: 0 }), None),
            St::U => St::Fixed { v: 0, n: 0, need: 4 }.step(c),
            St::Fixed { v, n, need } => match hex.map(|d| v * 16 + d) {
                Some(v) if n + 1 == need => (None, byte(v)),
                Some(v) if v <= 255 => (Some(St::Fixed { v, n: n + 1, need }), None),
                _ => (None, None),
            },
            St::Oct { v, n } => match oct.map(|d| v * 8 + d) {
                Some(v) if n + 1 == 3 => (None, byte(v)),
                Some(v) => (Some(St::Oct { v, n: n + 1 }), None),
                None => (None, None),
            },
            St::Brace { v, n } if c == b'}' && n > 0 => (None, byte(v)),
            St::Brace { v, n } => (hex.and_then(|d| grow(v, 16, d)).map(|v| St::Brace { v, n: n.saturating_add(1) }), None),
            St::Amp if c == b'#' => (Some(St::Hash), None),
            St::Amp => St::Name { left: (1 << NAMES.len()) - 1, n: 0 }.step(c),
            St::Hash if c == b'x' || c == b'X' => (Some(St::Num { hex: true, v: 0, n: 0 }), None),
            St::Hash => (dec.map(|d| St::Num { hex: false, v: d, n: 1 }), None),
            St::Num { v, n, .. } if c == b';' && n > 0 => (None, byte(v)),
            St::Num { hex: x, v, n } => {
                let (d, base) = if x { (hex, 16) } else { (dec, 10) };
                (d.and_then(|d| grow(v, base, d)).map(|v| St::Num { hex: x, v, n: n.saturating_add(1) }), None)
            }
            St::Name { left, n } => {
                let (mut more, mut done) = (0, None);
                for (k, (name, v)) in
                    NAMES.iter().enumerate().filter(|(k, (name, _))| left & 1 << k != 0 && name.get(n as usize) == Some(&c))
                {
                    if name.len() == n as usize + 1 {
                        done = Some(*v);
                    } else {
                        more |= 1 << k;
                    }
                }
                ((more != 0).then_some(St::Name { left: more, n: n + 1 }), done)
            }
        }
    }
    /// The character it stands for if it ends before the next: after one or two octal digits, or the digits of `&#65` without `;`.
    fn may_end(self) -> Option<u8> {
        match self {
            St::Oct { v, .. } | St::Num { v, n: 1.., .. } => u8::try_from(v).ok(),
            _ => None,
        }
    }
    /// Whether `c` would go on with its digits, so that it doesn't end before it.
    fn digit(self, c: u8) -> bool {
        match self {
            St::Oct { .. } => (b'0'..=b'7').contains(&c),
            St::Num { hex: true, .. } => c.is_ascii_hexdigit(),
            St::Num { hex: false, .. } => c.is_ascii_digit(),
            _ => false,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Planted {
    /// What the end of the look cuts is taken for nothing.
    Look,
    /// The rest of an escape is read from its bytes, not through what they may stand for: `%5Cu002f`, not `%26%2347%3B`.
    Layers,
}
/// The control of the tests (PK_ONELOOK), each half of the search taken away: with `1`, what the end of the look cuts is taken for
/// nothing, as before; with `layers`, the rest of an escape is read from its bytes as they stand. Only builds with the feature
/// hostile hear it.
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

    /// Whether `b` begins with `needle`.
    fn at(b: &[u8], needle: &[u8]) -> Result<bool, Leak> {
        let mut t = Table::default();
        t.fill(b, 0)?;
        Ok(t.walk(b, needle, &[Wait { start: 0, needle: 0, k: 0, p: 0 }], &mut vec![]))
    }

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
                let from = (0..text.len()).find(|i| at(&text[*i..], &key) == Ok(true)).unwrap_or(text.len());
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
        // The other parts of an escape written again too, as an encoder for URLs writes `#`, `;`, `{` and `}`.
        for f in [
            "%26%2347%3B",
            "%26%23x2F%3B",
            "%26amp%3B%2347%3B",
            "%5Cu%7B2f%7D",
            "%25%32%46",
            "%26%2347;",
            "%26#47%3B",
            "&amp;%2347;",
            "\\u0026\\u002347;",
            "&#x26;&#x23;47;",
            "%5C%75%30%30%32%66",
            "\\u0025\\u0032\\u0066",
            "&#37;&#50;&#102;",
            "%2526%2523%2534%2537%253B",
        ] {
            forms.push((f.to_string(), "the rest of an escape written again"));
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
            format!("a{}z", rep("%2520", 200)),
            format!("a{}z", rep("\\u005c ", 200)),
        ] {
            for step in [1, 3, 999] {
                let (mut s, mut out) = (Search::default(), vec![]);
                t.as_bytes().chunks(step).for_each(|c| out.extend(s.push(&needles, c).unwrap_or_else(|e| panic!("{t:.30} {step} {e:?}"))));
                out.extend(s.end());
                assert_eq!(String::from_utf8(out).unwrap(), t);
            }
        }
        // A run longer than one look is not read to its end, whatever follows it, and stops the answer.
        for t in ["\\".repeat(LONGEST + 1), "\\".repeat(500), format!("%{}", "25".repeat(40)), format!("&{}", "amp;".repeat(16))] {
            for step in [1, 3, 999] {
                let mut s = Search::default();
                assert!(t.as_bytes().chunks(step).any(|c| s.push(&needles, c).is_err()), "{:.20} ({} bytes)", t, t.len());
            }
        }
    }
    /// The key written in a random way, and that written again, each `\`, `%` and `&` and by chance any other byte (the rest of an
    /// escape too) in a random way of its own, as often as chance wants: found, or stopped because it is too long to read, never
    /// passed; in any pieces.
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
        // Any byte in any way but `&#47` without its `;`: a digit after it would belong to it, for any reader.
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
                for _ in 0..rnd(5) {
                    if w.len() > 60 {
                        break;
                    }
                    // Each `\`, `%` and `&`, and any other byte by chance: the rest of an escape too.
                    w = w
                        .bytes()
                        .map(|b| if b"\\%&".contains(&b) || rnd(4) == 0 { write(b, &mut rnd) } else { (b as char).to_string() })
                        .collect();
                }
                text += &w;
            }
            text += " y";
            let needles = [Zeroizing::new(key.clone())];
            let step = 1 + rnd(80);
            let mut s = Search::default();
            assert!(text.as_bytes().chunks(step).any(|c| s.push(&needles, c).is_err()), "{key:?} in {text:.200} in steps of {step}");
            if (0..text.len()).any(|i| at(&text.as_bytes()[i..], &key) == Ok(true)) {
                read += 1;
            } else {
                cut += 1;
            }
        }
        // Many are read, the others too long for one look.
        assert!(read > 1000 && cut > 100, "{read} read, {cut} cut");
    }
    /// A server that sends its answer byte by byte has each byte read again only as long as what follows can change it: the work for
    /// one piece has a bound that neither the length of the key nor what already waits changes. Counted as in `no_text_takes_long`.
    /// Found in a review: each piece had all that waits read again from the start, up to 64 bytes for each byte of the key.
    #[test]
    fn tiny_pieces_cost_no_more_for_a_long_key() {
        let mut missed = vec![];
        for len in [40, 1000] {
            let key: Vec<u8> = b"sk-Secret/Token+0123456789".iter().copied().cycle().take(len).collect();
            let needles = [Zeroizing::new(key.clone())];
            // Runs of escapes that may go on one into the next, and the key itself but for its end, which waits as a whole: as it is,
            // and each character as long as one look reads.
            let most = key[..len - 1].iter().map(|c| format!("&#{c:060};")).collect::<String>().into_bytes();
            for (text, bound) in [
                (b"%".repeat(6000), 300),
                (b"%25".repeat(2000), 300),
                (b"&#37;".repeat(1200), 400),
                (b"%5c%25%26#37;\\u005c\\\\".repeat(300), 600),
                (key[..len - 1].to_vec(), 300),
                (most, 300),
            ] {
                let mut s = Search::default();
                WAYS.with(|w| w.set(0));
                READS.with(|w| w.set(0));
                let stopped = text.chunks(1).any(|c| s.push(&needles, c).is_err());
                let each = (WAYS.with(|w| w.get()) + READS.with(|w| w.get())) as usize / text.len();
                if stopped || each > bound {
                    let name = String::from_utf8_lossy(&text[..20]).into_owned();
                    missed.push(format!("key of {len}, {name}: {each} steps for each byte, at most {bound}; stopped: {stopped}"));
                }
            }
        }
        assert!(missed.is_empty(), "{}", missed.join("\n"));
    }
    /// What is kept from one piece for the next loses no match: the key in each way of writing, also far into a run of escapes, cut in
    /// two at every boundary and sent byte by byte.
    #[test]
    fn a_key_cut_at_any_boundary_is_found() {
        let needles = [Zeroizing::new(b"s%/k2".to_vec())];
        let ways: [fn(u8) -> String; 8] = [
            |c| (c as char).to_string(),
            |c| format!("%{c:02x}"),
            |c| format!("%2525{c:02X}"),
            |c| format!("\\\\u{c:04x}"),
            |c| format!("&#{c:060};"),
            |c| format!("&amp;#x{c:x};"),
            |c| format!("%26%23{c}%3B"),
            |c| format!("%5Cu%7B{c:x}%7D"),
        ];
        // What the end of a piece seems to be, and is not once more is there, is no match: `&#37` is `%`, `&#370` is nothing.
        let (other, mut s) = ([Zeroizing::new(b"%0z".to_vec())], Search::default());
        let out = [&b"x &#37"[..], b"0z y"].map(|c| s.push(&other, c).unwrap()).concat();
        assert_eq!([out, s.end()].concat(), b"x &#370z y");
        for before in ["", "%", "x", "&", "\\u005c "] {
            for way in ways {
                let key: String = needles[0].iter().map(|c| way(*c)).collect();
                let text = before.repeat(300) + " " + &key + " y";
                let text = text.as_bytes();
                // One piece passes up to the key: then it is the key that is found, not what is before it.
                let start = text.len() - key.len() - 2;
                let passes = |pieces: &[&[u8]]| {
                    let mut s = Search::default();
                    pieces.iter().all(|c| s.push(&needles, c).is_ok())
                };
                assert!(passes(&[&text[..start]]) && !passes(&[text]), "{before}, {key}");
                for cut in 0..=text.len() {
                    assert!(!passes(&[&text[..cut], &text[cut..]]), "{before}, {key}, cut at {cut}");
                }
                assert!(!passes(&text.chunks(1).collect::<Vec<_>>()), "{before}, {key}, byte by byte");
            }
        }
    }
    /// Any text, long enough that much of it is settled, in any pieces: stopped at the first piece at whose end the same bytes in one
    /// piece are, and otherwise not changed.
    #[test]
    fn pieces_are_read_as_the_whole() {
        let mut x = 0x6a09e667f3bcc909u64;
        let mut rnd = move |n: usize| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % n as u64) as usize
        };
        const PARTS: &[&str] = &[
            "%",
            "%",
            "%25",
            "%2",
            "2",
            "5",
            "%5c",
            "\\",
            "\\u005c",
            "u",
            "0",
            "&",
            "&amp;",
            "&#37;",
            "&#",
            "37",
            ";",
            "#",
            "%3",
            "%32",
            "%35",
            "x",
            "\\u{",
            "}",
            "a",
            "%%%%%%%%%%%%%%%%",
            "&#000000000000000000000000000000",
            "\\\\\\\\\\\\\\",
        ];
        let (mut stopped, mut passed) = (0, 0);
        for _ in 0..3000 {
            // Few different parts in one text, so that they go on one into the other.
            let some: Vec<&str> = (0..1 + rnd(4)).map(|_| PARTS[rnd(PARTS.len())]).collect();
            let text: String =
                (0..60 + rnd(200)).map(|_| if rnd(20) == 0 { PARTS[rnd(PARTS.len())] } else { some[rnd(some.len())] }).collect();
            let at = rnd(text.len());
            let key = text.as_bytes()[at..].iter().copied().take(2 + rnd(6)).chain(*b"%2").collect::<Vec<_>>();
            let needles = [Zeroizing::new(key)];
            let most = [1, 7, 70, 300][rnd(4)];
            let (mut s, mut out, mut end, mut leak) = (Search::default(), vec![], 0, false);
            while end < text.len() && !leak {
                let from = end;
                end = (end + 1 + rnd(most)).min(text.len());
                match s.push(&needles, &text.as_bytes()[from..end]) {
                    Ok(o) => out.extend(o),
                    Err(_) => leak = true,
                }
                // The whole is asked at each end where that is cheap, and always at the last.
                if leak || end == text.len() || most > 7 || rnd(20) == 0 {
                    let whole = Search::default().push(&needles, &text.as_bytes()[..end]).is_err();
                    assert_eq!(leak, whole, "{:?} in {text} up to {end}", String::from_utf8_lossy(&needles[0]));
                }
            }
            if !leak {
                out.extend(s.end());
                assert_eq!(out, text.as_bytes());
            }
            *(if leak { &mut stopped } else { &mut passed }) += 1;
        }
        assert!(stopped > 500 && passed > 500, "{stopped} stopped, {passed} passed");
    }
    /// The control of `long_runs_and_mixed_layers_hide_nothing`, with each half of the search taken away (PK_ONELOOK): with what
    /// the end of the look cuts taken for nothing (`1`), long runs let the key pass; with the rest of an escape read from its bytes
    /// as they stand (`layers`), escapes whose `#`, `;` or digits are written again do. A run that ends in the key fails, not one
    /// that ran nothing.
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
                text.contains("the rest of an escape written again: "),
            )
        };
        assert_eq!(run(None), (true, false, false), "without the fault");
        assert_eq!(run(Some("1")), (false, true, false), "with what the look cuts taken for nothing");
        assert_eq!(run(Some("layers")), (false, false, true), "with the rest of an escape read from its bytes");
    }
    thread_local!(pub(super) static WAYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    thread_local!(pub(super) static READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    /// A server that wants us to work: every byte could be the start.
    ///
    /// The work is counted, not timed, because time on a shared CPU says more about the other tests than about this one: with
    /// four at once on four CPUs a megabyte took 7 s that takes 2 s alone. The count is the looks at what a byte may stand for,
    /// each of at most `LONGEST` bytes, and the steps of escapes read while the table of readings is filled;
    /// it is the same in every build and on every machine. The bounds are what the search does today, per 100 bytes, and a
    /// little more: one that is passed means more work for the same bytes. If a change makes less, lower them. The time is
    /// checked too, only for a slowdown of many times, such as a look that reads more than `LONGEST`.
    #[test]
    fn no_text_takes_long() {
        let needle = Zeroizing::new([&b"%".repeat(60)[..], b"x"].concat());
        let long = |unit: &[&[u8]]| unit.concat();
        for (text, looks, reads) in [
            (long(&[b"%"]), 6200, 110),
            (long(&[b"%25"]), 4100, 110),
            (long(&[b"%25%"]), 4600, 110),
            (long(&[b"&#37;"]), 2500, 130),
            // Stopped at once: longer than one look.
            (long(&[b"\\"]), 110, 110),
            // Runs of layers as long as one look reads to its end, and layers of each kind below each other.
            (long(&[&b"\\".repeat(60), b"x"]), 100, 400),
            (long(&[b"%", &b"25".repeat(30), b"x"]), 60, 110),
            (long(&[b"&", &b"amp;".repeat(14), b"x"]), 5, 110),
            (long(&[b"\\u005c "]), 20, 100),
            (long(&[b"%5c%25%26#37;\\u005c\\\\"]), 5200, 230),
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
