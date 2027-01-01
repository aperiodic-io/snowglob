//! `decompress.rs`: layer decompression chosen by magic bytes. Compressed samples from the crate's
//! tests are mutated and read back up to a cap, as the caller in `lib.rs` does with its budget: no
//! panic, no hang. One input takes no more than `input_max` bytes: the zstd window is capped at
//! `MAX_ZSTD_WINDOW`, the `BufReader` holds 256 KiB, and the output goes to a stack buffer.
//! `FUZZ_SECS` sets the running time (default 10).
use snowglob_mold::decompress::open;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[path = "../../alloc.rs"]
mod alloc;
#[path = "../../watch.rs"]
mod watch;
use watch::Watch;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// The zstd window is capped at 128 MiB in `decompress.rs`; the `BufReader` holds 256 KiB and the
/// gzip state is bounded. 136 MiB covers the window, the reader and the decoder state with room.
fn input_max(_n: usize) -> usize {
    (136 << 20) + (1 << 20)
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) % n.max(1)
    }
    fn byte(&mut self) -> u8 {
        self.below(256) as u8
    }
}

fn limit() -> Duration {
    Duration::from_secs(std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(10))
}

/// How much a single input may decompress to; the caller in `lib.rs` bounds this with a budget.
const MAX_OUT: u64 = 16 << 20;

/// Compressed and plain samples, as the crate's test makes them.
fn samples() -> Vec<Vec<u8>> {
    let plain = b"what the layer holds".repeat(50);
    let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
    gz.write_all(&plain).unwrap();
    let gz = gz.finish().unwrap();
    let zst = ruzstd::encoding::compress_to_vec(&plain[..], ruzstd::encoding::CompressionLevel::Fastest);
    // A skippable zstd frame, as zstd:chunked appends.
    let mut skip = vec![0x50, 0x2a, 0x4d, 0x18];
    skip.extend_from_slice(&4u32.to_le_bytes());
    skip.extend_from_slice(b"skip");
    let mut zst_skip = skip.clone();
    zst_skip.extend_from_slice(&zst);
    vec![gz, zst, zst_skip, plain, b"BZh91AY&SY".to_vec(), b"\xfd\x37\x7a\x58\x5a\x00".to_vec()]
}

const WORDS: &[&[u8]] = &[b"\x1f\x8b", b"\x28\xb5\x2f\xfd", b"\x50\x2a\x4d\x18", b"BZh", b"\xfd\x37\x7a\x58\x5a", &[0xff; 8], b"\x00"];

fn damage(r: &mut Rng, good: &[u8]) -> Vec<u8> {
    let mut b = good.to_vec();
    if b.is_empty() {
        b.push(0);
    }
    for _ in 0..=r.below(4) {
        if b.is_empty() {
            b.push(0);
        }
        let i = r.below(b.len() as u64) as usize;
        let n = (r.below(8) as usize).min(b.len() - i);
        match r.below(9) {
            0 => b.truncate(i.max(1)),
            1 => drop(b.drain(i..i + n)),
            2 => b.extend_from_within(i..),
            3 => b[i..i + n].fill(0),
            4 => b[i..i + n].fill(0xff),
            5 => {
                let w = WORDS[r.below(WORDS.len() as u64) as usize];
                let n = w.len().min(b.len() - i);
                b[i..i + n].copy_from_slice(&w[..n]);
            }
            6 => {
                let w = WORDS[r.below(WORDS.len() as u64) as usize];
                b.splice(i..i, w.iter().copied());
            }
            7 if i < b.len() => b[i] ^= 1 << r.below(8),
            _ if i < b.len() => b[i] = r.byte(),
            _ => {}
        }
    }
    b
}

/// Gives at most `most` bytes at a time.
struct Bits<'a>(&'a [u8], usize);
impl Read for Bits<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = b.len().min(self.1);
        self.0.read(&mut b[..n])
    }
}

/// Open `b` and read at most `MAX_OUT` bytes; no panic, no hang.
fn check(b: &[u8], most: usize) {
    let m = alloc::mark();
    let Ok(mut r) = open(Bits(b, most)) else {
        assert!(alloc::grew(m) <= input_max(b.len()), "open took {} bytes for {} input", alloc::grew(m), b.len());
        return;
    };
    let mut total = 0u64;
    let mut buf = [0u8; 65536];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total += n as u64;
                if total > MAX_OUT {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    assert!(alloc::grew(m) <= input_max(b.len()), "decompress of {} bytes took {} bytes", b.len(), alloc::grew(m));
}

#[test]
fn compressed_survive_mutation() {
    let samples = samples();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("compressed_survive_mutation");
    while Instant::now() < end {
        let sample = &samples[r.below(samples.len() as u64) as usize];
        let b = damage(&mut r, sample);
        if b.len() > 256 << 10 {
            continue;
        }
        for most in [1, 6, 4096, usize::MAX] {
            check(&b, most);
        }
        watch.done();
        n += 1;
    }
    println!("decompress: {n} mutations");
    assert!(n > 100, "too few rounds: {n}");
}

/// Random bytes: the detection must refuse or pass through, never panic.
#[test]
fn random_bytes_do_not_crash() {
    let mut r = Rng(0x1234_5678_9ABC_DEF0);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("random_bytes_do_not_crash");
    while Instant::now() < end {
        let len = r.below(2048) as usize;
        let b: Vec<u8> = (0..len).map(|_| r.byte()).collect();
        for most in [1, 6, usize::MAX] {
            check(&b, most);
        }
        watch.done();
        n += 1;
    }
    println!("decompress random: {n} inputs");
    assert!(n > 100, "too few rounds: {n}");
}
