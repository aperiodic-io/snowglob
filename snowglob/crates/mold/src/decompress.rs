//! Layer decompression, chosen by magic bytes rather than by the (untrusted) media type.
use crate::error::{Error, Result};
use flate2::bufread::MultiGzDecoder;
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use std::io::{self, BufRead, BufReader, Read};

const MAX_ZSTD_WINDOW: u64 = 128 << 20;

pub fn open<'a, R: Read + Send + 'a>(mut raw: R) -> Result<Box<dyn Read + Send + 'a>> {
    // A read can give fewer bytes than there are, so read until there are enough to tell, or the end.
    let (mut head, mut n) = ([0u8; 6], 0);
    while n < head.len() {
        match raw.read(&mut head[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.into()),
        }
    }
    let r = BufReader::with_capacity(256 << 10, io::Cursor::new(head).take(n as u64).chain(raw));
    let head = &head[..n];
    if head.starts_with(&[0x1f, 0x8b]) {
        return Ok(Box::new(MultiGzDecoder::new(r)));
    }
    if n >= 4 && is_zstd(head) {
        return Ok(Box::new(Zstd { src: r, dec: None }));
    }
    if head.starts_with(b"BZh") || head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z']) {
        return Err(Error::Unsupported("layer compression (only gzip, zstd and plain tar)".into()));
    }
    Ok(Box::new(r)) // plain tar; anything else fails the header checksum
}

fn magic(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
fn is_zstd(b: &[u8]) -> bool {
    magic(b) == 0xFD2F_B528 || is_skippable(magic(b))
}
fn is_skippable(m: u32) -> bool {
    m & 0xFFFF_FFF0 == 0x184D_2A50
}

/// Concatenated zstd frames, including the skippable ones that zstd:chunked appends.
struct Zstd<R> {
    src: R,
    dec: Option<FrameDecoder>,
}

fn corrupt(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("zstd: {e}"))
}

impl<R: BufRead> Zstd<R> {
    /// Start the next data frame; false at end of input.
    fn next_frame(&mut self) -> io::Result<bool> {
        loop {
            if self.src.fill_buf()?.is_empty() {
                return Ok(false);
            }
            let mut m = [0u8; 4];
            self.src.read_exact(&mut m)?;
            if is_skippable(magic(&m)) {
                let mut len = [0u8; 4];
                self.src.read_exact(&mut len)?;
                let len = u32::from_le_bytes(len) as u64;
                if io::copy(&mut (&mut self.src).take(len), &mut io::sink())? != len {
                    return Err(corrupt("truncated frame"));
                }
                continue;
            }
            let dec = self.dec.get_or_insert_with(FrameDecoder::new);
            dec.set_max_window_size(MAX_ZSTD_WINDOW);
            dec.reset((&m[..]).chain(&mut self.src)).map_err(corrupt)?;
            return Ok(true);
        }
    }
}

impl<R: BufRead> Read for Zstd<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let Some(dec) = self.dec.as_mut() else {
                if !self.next_frame()? {
                    return Ok(0);
                }
                continue;
            };
            if dec.can_collect() > 0 {
                return dec.read(buf);
            }
            if dec.is_finished() {
                if !self.next_frame()? {
                    return Ok(0);
                }
                continue;
            }
            dec.decode_blocks(&mut self.src, BlockDecodingStrategy::UptoBlocks(1)).map_err(corrupt)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    /// Gives at most `most` bytes at a time, as a slow network or a pipe may.
    struct Bits<'a>(&'a [u8], usize);
    impl Read for Bits<'_> {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            let n = b.len().min(self.1);
            self.0.read(&mut b[..n])
        }
    }
    /// The kind of a layer is read from its first bytes, however few of them the first read gives.
    #[test]
    fn a_short_first_read_does_not_hide_the_kind() {
        let plain = b"what the layer holds".repeat(50);
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
        gz.write_all(&plain).unwrap();
        let gz = gz.finish().unwrap();
        let zst = ruzstd::encoding::compress_to_vec(&plain[..], ruzstd::encoding::CompressionLevel::Fastest);
        for (what, b) in [("gzip", &gz), ("zstd", &zst), ("plain", &plain)] {
            for most in [1, 2, 3, 5, 6, 1 << 20] {
                let mut out = vec![];
                open(Bits(b, most)).unwrap().read_to_end(&mut out).unwrap();
                assert!(out == plain, "{what} in pieces of {most}: {} bytes", out.len());
            }
        }
    }
}
