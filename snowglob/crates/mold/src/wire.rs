//! The bytes that the image helper and the server exchange.
//!
//! Both directions are one message of length-prefixed fields: integers little-endian, text and
//! bytes with a `u32` length. What a reader is told is paid for before memory is reserved for it:
//! every length is checked against the room that the message still has, and its own limit besides.
//! Nothing here trusts the other side, so nothing here may panic on any input.
use crate::error::{Error, Result};

/// Longest name, path or reference that may cross.
pub const MAX_TEXT: usize = 4096;
/// Longest error message that may cross.
pub const MAX_SAID: usize = 8192;

pub(crate) struct Out(Vec<u8>);

impl Out {
    pub fn new() -> Out {
        Out(Vec::new())
    }
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }
    /// A length and its bytes. A writer never cuts: what a reader may hold is the reader's business.
    pub fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    pub fn text(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    pub fn opt_text(&mut self, s: Option<&str>) {
        match s {
            Some(s) => {
                self.bool(true);
                self.text(s);
            }
            None => self.bool(false),
        }
    }
    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

pub(crate) struct In<'a>(&'a [u8]);

fn short() -> Error {
    Error::Protocol("the image helper cut its answer short".into())
}

impl<'a> In<'a> {
    pub fn new(b: &'a [u8]) -> In<'a> {
        In(b)
    }
    pub fn u8(&mut self) -> Result<u8> {
        let (&b, rest) = self.0.split_first().ok_or_else(short)?;
        self.0 = rest;
        Ok(b)
    }
    pub fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            n => Err(Error::Protocol(format!("the image helper answered {n} where yes or no was asked"))),
        }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.0.len() {
            return Err(short());
        }
        let (a, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(a)
    }
    pub fn u32(&mut self) -> Result<u32> {
        self.take(4).map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
    }
    pub fn u64(&mut self) -> Result<u64> {
        self.take(8).map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes")))
    }
    /// A length and its bytes; `most` is what the caller can hold.
    pub fn bytes(&mut self, most: usize) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        if n > most {
            return Err(Error::Protocol(format!("the image helper sent {n} bytes where at most {most} may come")));
        }
        self.take(n)
    }
    pub fn text(&mut self, most: usize) -> Result<String> {
        let b = self.bytes(most)?;
        String::from_utf8(b.to_vec()).map_err(|_| Error::Protocol("the image helper sent text that is not UTF-8".into()))
    }
    pub fn opt_text(&mut self, most: usize) -> Result<Option<String>> {
        Ok(if self.bool()? { Some(self.text(most)?) } else { None })
    }
    pub fn rest(&self) -> &'a [u8] {
        self.0
    }
    /// Refuses a message with bytes left over: both sides know what a message holds.
    pub fn done(&self) -> Result<()> {
        match self.0.is_empty() {
            true => Ok(()),
            false => Err(Error::Protocol(format!("the image helper sent {} bytes too many", self.0.len()))),
        }
    }
}

/// A cheap mark of one page of contents, for a file the disk may have damaged: strong enough for
/// the mistakes that happen, and no substitute for a digest of the archive, which is checked where
/// the archive is read.
pub fn page_hash(p: &[u8]) -> u64 {
    // Four chains, so that the multiplies of one do not wait for the one before it: a page of
    // contents is marked for every pull, and that is on the way of every image.
    let mut h = [0x9e37_79b9_7f4a_7c15u64 ^ (p.len() as u64), 0xc2b2_ae3d_27d4_eb4f, 0x1656_67b1_9e37_79f9, 0x9ddf_ea08_eb38_2d69];
    let mut i = 0;
    let word = |at: usize| u64::from_le_bytes(p[at..at + 8].try_into().expect("eight bytes"));
    while i + 32 <= p.len() {
        for (k, h) in h.iter_mut().enumerate() {
            *h = (*h ^ word(i + 8 * k)).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(31);
        }
        i += 32;
    }
    while i + 8 <= p.len() {
        h[0] = (h[0] ^ word(i)).wrapping_mul(0xbf58_476d_1ce4_e5b9).rotate_left(31);
        i += 8;
    }
    let mut r = h[0] ^ h[1].rotate_left(17) ^ h[2].rotate_left(33) ^ h[3].rotate_left(49);
    for &b in &p[i..] {
        r = (r ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    r ^ r >> 29
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A length is a promise; a reader that reserves what it is promised before checking it is how a
    /// stranger takes the server's memory.
    #[test]
    fn a_short_message_is_not_a_long_one() {
        let mut o = Out::new();
        o.text("alpine");
        let b = o.done();
        assert_eq!(In::new(&b).text(MAX_TEXT).unwrap(), "alpine");
        // A length that goes past the end, and one that goes past the caller's limit.
        let mut over = b.clone();
        over[..4].copy_from_slice(&2_000_000_000u32.to_le_bytes());
        assert!(In::new(&over).text(MAX_TEXT).is_err());
        assert!(In::new(&b).text(3).is_err());
        // Leftovers mean that the two sides disagree about the message.
        let mut o = Out::new();
        o.text("alpine");
        o.u64(7);
        let b = o.done();
        let mut i = In::new(&b);
        assert_eq!(i.text(MAX_TEXT).unwrap(), "alpine");
        assert!(i.done().is_err());
        assert_eq!(i.u64().unwrap(), 7);
        assert!(i.done().is_ok());
    }

    /// Two pages that differ, even in the last byte, are not told apart by nothing.
    #[test]
    fn a_page_is_marked_by_what_is_in_it() {
        let p = [7u8; 4096];
        assert_eq!(page_hash(&p), page_hash(&p));
        for at in [0, 1, 2048, 4095] {
            let mut q = p;
            q[at] ^= 1;
            assert_ne!(page_hash(&p), page_hash(&q), "byte {at}");
        }
    }
}
