//! `seal`: the pure decoders (varint, guest ranges, page places, addresses, call counts).
//! Random numbers and bytes are fed to each: no panic, and what has an encoder round-trips.
//! One round takes no more than `ROUND_MAX` bytes; the decoders are pure and take what they are
//! given. `FUZZ_SECS` sets the running time (default 10).
use snowglob_seal::addr::{carried, never, plain, public, Cidr, Guard};
use snowglob_seal::calls::failed;
use snowglob_seal::guest::{chunk, end, entry, pages_up, range, seek, MAX_RW, PAGE, VA_LIMIT};
use snowglob_seal::place::{has_word, inside};
use snowglob_seal::varint::{get, get32, put, take, unzigzag, zigzag};
use std::net::IpAddr;
use std::time::{Duration, Instant};

#[path = "../../alloc.rs"]
mod alloc;
#[path = "../../watch.rs"]
mod watch;
use watch::Watch;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// One round of a seal decoder: a varint of ten bytes, a CIDR string, a handful of segments.
/// The decoders take what they are given and keep nothing; 64 KiB is far above that.
const ROUND_MAX: usize = 64 << 10;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) % n.max(1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        // Any width, so that small numbers, the top bits and the edges all come.
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> (self.0 >> 58)
    }
    fn byte(&mut self) -> u8 {
        self.below(256) as u8
    }
}

fn limit() -> Duration {
    Duration::from_secs(std::env::var("FUZZ_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(10))
}

/// Varints: `put` then `get` round-trips; random bytes are a number or a refusal.
#[test]
fn varints_round_trip_and_refuse() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let end_time = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("varints_round_trip_and_refuse");
    while Instant::now() < end_time {
        let m = alloc::mark();
        // Round-trip: a stored number comes back.
        let v = r.next();
        let mut buf = Vec::new();
        put(&mut buf, v);
        assert!(buf.len() <= 10, "varint too long: {}", buf.len());
        let mut inp = &buf[..];
        assert_eq!(get(&mut inp), Some(v), "round-trip of {v}");
        assert!(inp.is_empty(), "bytes left after {v}");
        // Zigzag round-trips.
        let s = v as i64;
        assert_eq!(unzigzag(zigzag(s)), s, "zigzag round-trip of {s}");
        assert_eq!(zigzag(unzigzag(v)), v, "unzigzag round-trip of {v}");
        // Random bytes: a number or None, never a panic; `take` stays in bounds.
        let len = r.below(32) as usize;
        let b: Vec<u8> = (0..len).map(|_| r.byte()).collect();
        let mut inp = &b[..];
        let _ = get(&mut inp);
        let _ = get32(&mut inp);
        let want = r.next();
        let mut inp2 = &b[..];
        if let Some(t) = take(&mut inp2, want) {
            assert!(t.len() as u64 == want && t.len() <= b.len(), "take returned too much");
        }
        assert!(alloc::grew(m) <= ROUND_MAX, "varint round took {} bytes", alloc::grew(m));
        watch.done();
        n += 1;
    }
    println!("varint: {n} rounds");
    assert!(n > 1000, "too few rounds: {n}");
}

/// Guest ranges: random numbers in, a result or an error out, never a panic.
#[test]
fn guest_ranges_do_not_crash() {
    let mut r = Rng(0xD1B5_4A32_D192_ED03);
    let end_time = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("guest_ranges_do_not_crash");
    while Instant::now() < end_time {
        let m = alloc::mark();
        let va = r.next();
        let len = r.next();
        let _ = pages_up(len);
        let _ = range(va, len);
        let _ = end(va, len, VA_LIMIT);
        // `entry` with a random length and left.
        let mut left = r.next() % (MAX_RW + 1);
        let _ = entry(len, &mut left);
        assert!(left <= MAX_RW, "left grew: {left}");
        // `seek` and `chunk` over a random list of buffers.
        let segs: Vec<(u64, u64)> = (0..r.below(8))
            .map(|_| {
                let l = r.next() % (MAX_RW + 1);
                (r.next() % VA_LIMIT, l)
            })
            .collect();
        let at = r.next();
        let mut cur = seek(&segs, at);
        for _ in 0..16 {
            if chunk(&segs, &mut cur).is_none() {
                break;
            }
        }
        // Aligned addresses and page-sized lengths, the common case.
        let aligned = va & !(PAGE - 1);
        let _ = range(aligned, len & 0xffff);
        assert!(alloc::grew(m) <= ROUND_MAX, "guest round took {} bytes", alloc::grew(m));
        watch.done();
        n += 1;
    }
    println!("guest: {n} rounds");
    assert!(n > 1000, "too few rounds: {n}");
}

/// Page places: `has_word` and `inside` with random and edge values.
#[test]
fn places_do_not_crash() {
    let mut r = Rng(0x1234_5678_9ABC_DEF0);
    let end_time = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("places_do_not_crash");
    while Instant::now() < end_time {
        let m = alloc::mark();
        let shift = r.below(64) as u32;
        // `has_word` needs len a power of two of at least 8; smaller stops at the overflow check.
        if (3..usize::BITS).contains(&shift) {
            let len = 1usize << shift;
            let at = r.next() as usize;
            let _ = has_word(at, len);
            // Edge values.
            let _ = has_word(usize::MAX, len);
            let _ = has_word(len.wrapping_neg(), len);
        }
        let (at, sz, len) = (r.next() as usize, r.next() as usize, r.next() as usize);
        let _ = inside(at, sz, len);
        let _ = inside(usize::MAX, usize::MAX, usize::MAX);
        assert!(alloc::grew(m) <= ROUND_MAX, "place round took {} bytes", alloc::grew(m));
        watch.done();
        n += 1;
    }
    println!("place: {n} rounds");
    assert!(n > 1000, "too few rounds: {n}");
}

/// Addresses: random strings as CIDRs, random addresses through the classifiers.
#[test]
fn addresses_do_not_crash() {
    let mut r = Rng(0xABCD_EF01_2345_6789);
    let end_time = Instant::now() + limit();
    let mut n = 0u64;
    let samples = [
        "10.0.0.0/8",
        "::/0",
        "192.168.0.0/16",
        "2001:db8::/32",
        "0.0.0.0/0",
        "::ffff:10.0.0.0/104",
        "169.254.169.254/32",
        "fd00:ec2::254/128",
    ];
    let watch = Watch::new("addresses_do_not_crash");
    while Instant::now() < end_time {
        let m = alloc::mark();
        // CIDR parse: samples mutated and random strings.
        let s = if r.below(2) == 0 {
            let sample = samples[r.below(samples.len() as u64) as usize];
            let mut b = sample.as_bytes().to_vec();
            for _ in 0..=r.below(3) {
                if b.is_empty() {
                    b.push(0);
                }
                let i = r.below(b.len() as u64) as usize;
                match r.below(4) {
                    0 => b.truncate(i.max(1)),
                    1 => b[i] = r.byte(),
                    2 => b.insert(i, r.byte()),
                    _ => b[i] ^= 1 << r.below(8),
                }
            }
            String::from_utf8_lossy(&b).into_owned()
        } else {
            let len = r.below(48) as usize;
            (0..len).map(|_| (r.byte() % 128) as char).collect()
        };
        let _ = Cidr::parse(&s);
        // Random IPv4 and IPv6 addresses through the classifiers.
        let ip: IpAddr = if r.below(2) == 0 {
            [r.byte(), r.byte(), r.byte(), r.byte()].into()
        } else {
            let segs: [u16; 8] = std::array::from_fn(|_| r.next() as u16);
            segs.into()
        };
        let _ = plain(ip);
        let _ = carried(ip);
        let _ = public(ip);
        let _ = never(ip);
        let g = Guard::default();
        let _ = g.allows(ip, r.next() as u16, &[]);
        assert!(alloc::grew(m) <= ROUND_MAX, "addr round took {} bytes", alloc::grew(m));
        watch.done();
        n += 1;
    }
    println!("addr: {n} rounds");
    assert!(n > 1000, "too few rounds: {n}");
}

/// Call counts: `failed` with random values.
#[test]
fn calls_do_not_crash() {
    let mut r = Rng(0x5EED_5EED_5EED_5EED);
    let end_time = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("calls_do_not_crash");
    while Instant::now() < end_time {
        let m = alloc::mark();
        let left = r.next();
        let all = r.next() as usize;
        let done = failed(left, all);
        assert!(done <= all, "failed returned {done} > {all}");
        assert!(alloc::grew(m) <= ROUND_MAX, "calls round took {} bytes", alloc::grew(m));
        watch.done();
        n += 1;
    }
    println!("calls: {n} rounds");
    assert!(n > 1000, "too few rounds: {n}");
}
