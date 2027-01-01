//! `tar.rs`: the streaming tar reader for hostile input. Archives built like the crate's tests are
//! mutated and read: no panic, no hang, an entry's content never exceeds the size it declares, and the
//! content read stays bounded by the input. One entry takes no more than `input_max` bytes: a path is
//! at most `MAX_NAME`, the PAX headers at most `MAX_PAX`, and the content read stays within the input.
//! `FUZZ_SECS` sets the running time (default 10).
use snowglob_mold::tar::Reader;
use std::io::Read;
use std::time::{Duration, Instant};

#[path = "../../alloc.rs"]
mod alloc;
#[path = "../../watch.rs"]
mod watch;
use watch::Watch;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// What one `check` may take for an input of `n` bytes: the entry metadata (a path of at most
/// 64 KiB, PAX headers of at most 1 MiB, xattrs) and the content buffer, which is on the stack.
/// The global PAX state is kept across entries and bounded by `MAX_PAX`; twice the input plus
/// 2 MiB covers the per-entry copies and that state.
fn input_max(n: usize) -> usize {
    n.saturating_mul(2).saturating_add(2 << 20)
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

fn header(name: &[u8], flag: u8, size: usize) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name);
    for (at, t) in [
        (100, "0000644\0"),
        (108, "0001750\0"),
        (116, "0001750\0"),
        (124, &format!("{size:011o}\0")),
        (136, "00000001000\0"),
        (257, "ustar\x0000"),
    ] {
        h[at..at + t.len()].copy_from_slice(t.as_bytes());
    }
    h[156] = flag;
    h
}

fn seal(h: &mut [u8]) {
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|&b| b as u32).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
}

/// A valid archive with the kinds of entries the crate's tests use.
fn sample_archive() -> Vec<u8> {
    let pax = b"19 path=dir/longer\n12 size=700\n27 SCHILY.xattr.user.a=bcd\n20 mtime=-12.000005\n";
    let parts: Vec<([u8; 512], Vec<u8>)> = vec![
        (header(b"a", b'0', 100), vec![1; 100]),
        (header(b"x", b'x', pax.len()), pax.to_vec()),
        (header(b"b", b'0', 70), vec![2; 70]),
        (header(b"@LongLink", b'L', 20), [vec![b'n'; 19], vec![0]].concat()),
        (header(b"dev", b'3', 0), vec![]),
        (header(b"g", b'g', 13), b"13 uid=70000\n".to_vec()),
        (header(b"d/", b'5', 0), vec![]),
        (header(b"link", b'2', 0), vec![]),
    ];
    let mut out = vec![];
    for (mut h, d) in parts {
        seal(&mut h);
        out.extend_from_slice(&h);
        out.extend_from_slice(&d);
        out.resize(out.len().next_multiple_of(512), 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

const WORDS: &[&[u8]] = &[
    b"77777777777\0",
    &[0x80, 0xff, 0xff],
    &[0xff; 12],
    b"size=",
    b"18446744073709551615",
    b"-9223372036.9",
    b" ",
    b"\0",
    b"ustar",
    b"SCHILY.xattr.",
];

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
        let n = (r.below(16) as usize).min(b.len() - i);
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

/// Gives at most `most` bytes at a time, as a slow pipe may.
struct Bits<'a>(&'a [u8], usize);
impl Read for Bits<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = b.len().min(self.1);
        self.0.read(&mut b[..n])
    }
}

/// Read every entry; its content must not exceed the size it declares, and the total must stay
/// within the input size plus two blocks.
fn check(b: &[u8], most: usize) {
    let m = alloc::mark();
    let mut r = Reader::new(Bits(b, most));
    let mut total_content = 0u64;
    let mut entries = 0u64;
    loop {
        match r.next_entry() {
            Ok(None) => break,
            Err(_) => break,
            Ok(Some(e)) => {
                entries += 1;
                assert!(entries <= 1024, "too many entries from {} bytes", b.len());
                // A path is at most MAX_NAME (64 KiB); a small input must not yield a huge one.
                assert!(e.path.len() <= 64 << 10, "path too long: {}", e.path.len());
                assert!(e.xattrs.len() <= 256, "too many xattrs: {}", e.xattrs.len());
                let mut left = e.size;
                let mut buf = [0u8; 8192];
                loop {
                    match r.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            total_content += n as u64;
                            left = left.checked_sub(n as u64).expect("more content than the entry declares");
                            // Content read must not exceed the input size: the reader can only
                            // return bytes it was given.
                            assert!(total_content <= b.len() as u64 + 2 * 512, "read more than the input holds");
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    }
    assert!(alloc::grew(m) <= input_max(b.len()), "tar read of {} bytes took {} bytes", b.len(), alloc::grew(m));
}

#[test]
fn archives_survive_mutation() {
    let good = sample_archive();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("archives_survive_mutation");
    while Instant::now() < end {
        let mut b = damage(&mut r, &good);
        // Without this the checksum stops every damaged header before the decoder sees its fields.
        if r.below(2) == 0 {
            for h in b.chunks_exact_mut(512).filter(|h| h[257..262] == *b"ustar") {
                seal(h);
            }
        }
        if b.len() > 256 << 10 {
            continue;
        }
        for most in [1, 512, 4096, usize::MAX] {
            check(&b, most);
        }
        // The same bytes cut at a random point: a truncated archive must not hang or panic.
        if b.len() > 2 {
            let cut = r.below(b.len() as u64) as usize;
            check(&b[..cut], 512);
        }
        watch.done();
        n += 1;
    }
    println!("tar: {n} mutations");
    assert!(n > 100, "too few rounds: {n}");
}

/// Random bytes: the reader must refuse or answer, never panic.
#[test]
fn random_bytes_do_not_crash() {
    let mut r = Rng(0x1234_5678_9ABC_DEF0);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("random_bytes_do_not_crash");
    while Instant::now() < end {
        let len = r.below(4096) as usize;
        let b: Vec<u8> = (0..len).map(|_| r.byte()).collect();
        for most in [1, 512, usize::MAX] {
            check(&b, most);
        }
        watch.done();
        n += 1;
    }
    println!("tar random: {n} inputs");
    assert!(n > 100, "too few rounds: {n}");
}
