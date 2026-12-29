//! Reads the server name from the start of a TLS connection.

/// Longest ClientHello we wait for.
pub const MAX: usize = 16 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadHello {
    /// Not the start of a TLS connection, or malformed.
    NotTls,
    TooLong,
    /// No server name, or more than one.
    NoName,
}

struct Rd<'a>(&'a [u8]);
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], BadHello> {
        let (a, b) = self.0.split_at_checked(n).ok_or(BadHello::NotTls)?;
        self.0 = b;
        Ok(a)
    }
    /// A vector with a length prefix of `n` bytes.
    fn vec(&mut self, n: usize) -> Result<Rd<'a>, BadHello> {
        let len = self.take(n)?.iter().fold(0, |a, b| a << 8 | *b as usize);
        Ok(Rd(self.take(len)?))
    }
    fn done(&self) -> Result<(), BadHello> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(BadHello::NotTls)
        }
    }
}

/// The server name asked for by the ClientHello at the start of `buf`, as sent; `None` if it is not
/// complete yet. The hello may be spread over several records.
pub fn server_name(buf: &[u8]) -> Result<Option<Vec<u8>>, BadHello> {
    let mut hs = Vec::new();
    let mut rest = buf;
    loop {
        if hs.first().is_some_and(|t| *t != 1) {
            return Err(BadHello::NotTls);
        }
        if hs.len() >= 4 {
            let len = u32::from_be_bytes([0, hs[1], hs[2], hs[3]]) as usize;
            if len > MAX {
                return Err(BadHello::TooLong);
            }
            if hs.len() >= 4 + len {
                // Early data may follow in records of its own, but nothing in the same one.
                return if hs.len() == 4 + len { parse(&hs[4..]).map(Some) } else { Err(BadHello::NotTls) };
            }
        }
        // Judge as early as possible: a client that is not speaking TLS may never send more.
        if rest.first().is_some_and(|t| *t != 22) || rest.get(1).is_some_and(|v| *v != 3) {
            return Err(BadHello::NotTls);
        }
        if rest.len() < 5 {
            break;
        }
        let len = u16::from_be_bytes([rest[3], rest[4]]) as usize;
        if len == 0 || len > MAX {
            return Err(BadHello::NotTls);
        }
        if rest.len() < 5 + len {
            break;
        }
        hs.extend_from_slice(&rest[5..5 + len]);
        rest = &rest[5 + len..];
    }
    // Room for the headers of a hello cut into many records.
    if buf.len() > 2 * MAX {
        Err(BadHello::TooLong)
    } else {
        Ok(None)
    }
}

fn parse(hello: &[u8]) -> Result<Vec<u8>, BadHello> {
    let mut r = Rd(hello);
    r.take(2 + 32)?;
    r.vec(1)?;
    r.vec(2)?;
    r.vec(1)?;
    if r.0.is_empty() {
        return Err(BadHello::NoName);
    }
    let mut exts = r.vec(2)?;
    r.done()?;
    let mut name = None;
    while !exts.0.is_empty() {
        let kind = exts.take(2)?;
        let mut body = exts.vec(2)?;
        if kind == [0, 0] {
            let mut list = body.vec(2)?;
            body.done()?;
            if list.take(1)? != [0] {
                return Err(BadHello::NoName);
            }
            let n = list.vec(2)?;
            if !list.0.is_empty() || name.replace(n.0.to_vec()).is_some() {
                return Err(BadHello::NoName);
            }
        }
    }
    name.ok_or(BadHello::NoName)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(n: usize, b: &[u8]) -> Vec<u8> {
        let mut o = (b.len() as u32).to_be_bytes()[4 - n..].to_vec();
        o.extend(b);
        o
    }
    fn sni(name: &[u8]) -> Vec<u8> {
        let entry = [vec![0], v(2, name)].concat();
        [vec![0, 0], v(2, &v(2, &entry))].concat()
    }
    fn hello(exts: &[u8]) -> Vec<u8> {
        let body = [vec![3, 3], vec![7; 32], v(1, &[1; 32]), v(2, &[0x13, 1]), v(1, &[0]), v(2, exts)].concat();
        [vec![1], v(3, &body)].concat()
    }
    fn records(hs: &[u8], size: usize) -> Vec<u8> {
        hs.chunks(size).flat_map(|c| [vec![22, 3, 1], v(2, c)].concat()).collect()
    }

    #[test]
    fn finds_the_name_however_it_is_cut() {
        let hs = hello(&[vec![0x0a, 0x0a, 0, 0], sni(b"PyPI.org")].concat());
        for size in [1, 7, 100, 16384] {
            let b = records(&hs, size);
            for cut in 0..b.len() {
                assert_eq!(server_name(&b[..cut]), Ok(None), "size {size}, cut {cut}");
            }
            assert_eq!(server_name(&b), Ok(Some(b"PyPI.org".to_vec())));
            let early = [&b[..], &[20, 3, 3, 0, 1, 1, 23, 3, 3]].concat();
            assert_eq!(server_name(&early), Ok(Some(b"PyPI.org".to_vec())));
        }
    }
    #[test]
    fn refuses_other_protocols_at_the_first_byte() {
        for b in [&b"GET / HTTP/1.1\r\n"[..], b"SSH-2.0-x", b"\x80\x2e\x01\x03\x01", b"\x17\x03\x03", b"\x16\x02"] {
            assert_eq!(server_name(b), Err(BadHello::NotTls));
        }
        assert_eq!(server_name(&records(&[2, 0, 0, 1, 0], 99)), Err(BadHello::NotTls));
    }
    #[test]
    fn refuses_missing_and_ambiguous_names() {
        let two = [sni(b"pypi.org"), sni(b"evil.example")].concat();
        let list = [vec![0], v(2, b"pypi.org"), vec![0], v(2, b"evil.example")].concat();
        let list = [vec![0, 0], v(2, &v(2, &list))].concat();
        for e in [vec![], two, list, [vec![0, 0], v(2, &v(2, &[1, 0, 0]))].concat()] {
            assert_eq!(server_name(&records(&hello(&e), 999)), Err(BadHello::NoName), "{e:?}");
        }
    }
    #[test]
    fn refuses_trailing_and_oversized() {
        let mut hs = hello(&sni(b"pypi.org"));
        hs.push(0);
        assert_eq!(server_name(&records(&hs, 9999)), Err(BadHello::NotTls));
        assert_eq!(server_name(&records(&[1, 1, 0, 0], 99)), Err(BadHello::TooLong));
        assert_eq!(server_name(&[22, 3, 1, 0, 0]), Err(BadHello::NotTls));
    }
    #[test]
    fn never_panics() {
        let good = records(&hello(&sni(b"pypi.org")), 50);
        for i in 0..good.len() {
            for x in [0, 1, 0x7f, 0xff] {
                let mut b = good.clone();
                b[i] = x;
                let _ = server_name(&b);
            }
        }
    }
    /// Whatever comes: what was answered stays the answer when more arrives, and how the hello is cut into records changes nothing.
    /// Otherwise a client could show us one name and the server another.
    #[test]
    fn damage_never_gives_two_answers() {
        let mut r = crate::noise::Noise::new();
        let good = hello(&[vec![0x0a, 0x0a, 0, 0], sni(b"PyPI.org")].concat());
        let mut named = 0;
        for _ in 0..crate::noise::rounds(20_000) {
            let hs = r.damage(&good, &[&sni(b"evil.example"), &[0, 0], &[0, 1], &[22, 3, 1]]);
            let whole = hs.len() >= 4 && hs.len() == 4 + u32::from_be_bytes([0, hs[1], hs[2], hs[3]]) as usize;
            let (a, b) = (records(&hs, 1 + r.below(300)), records(&hs, 1 + r.below(300)));
            if whole {
                assert_eq!(server_name(&a), server_name(&b), "{hs:?}");
                named += matches!(server_name(&a), Ok(Some(_))) as u32;
            }
            let b = r.damage(&a, &[&[22, 3, 1, 0, 1], &[22, 3, 3, 0, 0]]);
            let mut last = Ok(None);
            for n in 0..=b.len() {
                let now = server_name(&b[..n]);
                assert!(last == Ok(None) || now == last, "{last:?}, then {now:?} with {n} bytes of {b:?}");
                last = now;
            }
        }
        assert!(named > 100, "only {named} had a name: this looks at nothing");
    }
}
