//! Layer decompression, chosen by magic bytes rather than by the (untrusted) media type.
use crate::error::{Error, Result};
use flate2::bufread::MultiGzDecoder;
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
use std::io::{self, BufRead, BufReader, Read};

const MAX_ZSTD_WINDOW: u64 = 128 << 20;

pub fn open<'a, R: Read + Send + 'a>(raw: R) -> Result<Box<dyn Read + Send + 'a>> {
    let mut r = BufReader::with_capacity(256 << 10, raw);
    let mut head = [0u8; 6];
    let n = {
        // One fill can be short in theory; our blob readers always fill the buffer.
        let b = r.fill_buf()?;
        let n = b.len().min(6);
        head[..n].copy_from_slice(&b[..n]);
        n
    };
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
