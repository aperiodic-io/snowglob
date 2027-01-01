//! `proto.rs`: the frames between the worker and the broker. Valid messages from the crate's tests are
//! encoded, mutated, and parsed again: no panic, no hang, and what parses encodes to bytes that parse
//! to the same message. One input takes no more than `input_max` bytes: a frame's body is bounded by
//! what the input holds, whatever its length says, and the round-trip copy doubles that.
//! `FUZZ_SECS` sets the running time (default 10).
use snowglob_net::proto::{Frames, Message, ToBroker, ToWorker, BODY_MAX};
use std::time::{Duration, Instant};

#[path = "../../alloc.rs"]
mod alloc;
#[path = "../../watch.rs"]
mod watch;
use watch::Watch;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// What one `check` may take for an input of `n` bytes: the `Frames` buffer, the parsed messages
/// (a body no larger than the input), the re-encoded copy and its re-parse. Four times the input
/// and 64 KiB cover all of them. `BODY_MAX` is not added: a reader that reserved a body from a
/// frame's length before the bytes came would take it for a frame of a few bytes, the fault to catch.
fn input_max(n: usize) -> usize {
    n.saturating_mul(4).saturating_add(64 << 10)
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

/// The messages of the crate's `round_trip` test, which every mutation starts from.
fn broker_samples() -> Vec<ToBroker> {
    vec![
        ToBroker::Session { id: 1, label: "a\"b".into(), policies: vec!["{}".into(), "[".into()] },
        ToBroker::End { id: 2 },
        ToBroker::Open { conn: 3, session: 1, host: "pypi.org".into(), port: 443 },
        ToBroker::Data { conn: 3, data: vec![1, 2, 3] },
        ToBroker::Fin { conn: 3 },
        ToBroker::Cut { conn: 3 },
        ToBroker::Close { conn: 3 },
        ToBroker::Taken { conn: 3, n: 9 },
        ToBroker::Denied { session: 1, name: "x".into() },
        ToBroker::Rewind { session: 1, what: "undo".into() },
    ]
}
fn worker_samples() -> Vec<ToWorker> {
    vec![
        ToWorker::Hello { certificate: "-\n-".into(), operator: "{}".into() },
        ToWorker::Ready { id: 1, error: String::new() },
        ToWorker::Opened { conn: 3, errno: 13 },
        ToWorker::Data { conn: 3, data: vec![0; 100] },
        ToWorker::Fin { conn: 3 },
        ToWorker::Reset { conn: 3, why: "limit".into() },
        ToWorker::Sent { conn: u64::MAX, n: u32::MAX },
    ]
}

/// Words that mean something to the parser, put into the mutated bytes.
const WORDS: &[&[u8]] = &[
    b"\xff\xff\xff\xff",
    b"\x09\x00\x00\x00",
    b"{}",
    b"[]",
    b"\"\"",
    b"\x00",
    b"\r\n\r\n",
    &BODY_MAX.to_le_bytes(),
    &u64::MAX.to_le_bytes(),
];

/// `good` with 1 to 4 damages: a byte changed, a piece cut, doubled, or a word put in.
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

/// Parse every frame in `b`; each that parses must encode to bounded bytes that parse to the same message.
/// (An empty `Data` body encodes to no frame at all, so nothing is compared for it.)
fn check<M: Message + PartialEq + std::fmt::Debug>(b: &[u8], step: usize) {
    let m = alloc::mark();
    let (mut f, mut at) = (Frames::default(), 0);
    while at < b.len() {
        let end = (at + step).min(b.len());
        f.push(&b[at..end]);
        at = end;
        loop {
            match f.take::<M>() {
                Ok(Some(m)) => {
                    let mut out = Vec::new();
                    m.encode(&mut out);
                    // A frame is at most BODY_MAX + 13 bytes; the copy is bounded by that.
                    assert!(out.len() <= BODY_MAX + 13 + 8, "encoded frame too large: {}", out.len());
                    // What was encoded parses to the same message.
                    let (mut f2, mut count) = (Frames::default(), 0);
                    f2.push(&out);
                    while let Ok(Some(back)) = f2.take::<M>() {
                        assert_eq!(back, m, "encode and parse changed it");
                        count += 1;
                        assert!(count <= 64, "encoding one message gave too many frames");
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
    }
    assert!(alloc::grew(m) <= input_max(b.len()), "parse of {} bytes took {} bytes", b.len(), alloc::grew(m));
}

#[test]
fn broker_frames_survive_mutation() {
    let samples = broker_samples();
    let mut encoded = Vec::new();
    for m in &samples {
        m.encode(&mut encoded);
    }
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("broker_frames_survive_mutation");
    while Instant::now() < end {
        let b = damage(&mut r, &encoded);
        // Keep inputs small, so that many of them run.
        if b.len() > 64 << 10 {
            continue;
        }
        for step in [1, 7, usize::MAX] {
            check::<ToBroker>(&b, step);
        }
        watch.done();
        n += 1;
    }
    println!("broker: {n} mutations");
    assert!(n > 100, "too few rounds: {n}");
}

#[test]
fn worker_frames_survive_mutation() {
    let samples = worker_samples();
    let mut encoded = Vec::new();
    for m in &samples {
        m.encode(&mut encoded);
    }
    let mut r = Rng(0xD1B5_4A32_D192_ED03);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("worker_frames_survive_mutation");
    while Instant::now() < end {
        let b = damage(&mut r, &encoded);
        if b.len() > 64 << 10 {
            continue;
        }
        for step in [1, 7, usize::MAX] {
            check::<ToWorker>(&b, step);
        }
        watch.done();
        n += 1;
    }
    println!("worker: {n} mutations");
    assert!(n > 100, "too few rounds: {n}");
}

/// Random bytes, not built from valid messages: the parser must refuse or answer, never panic.
#[test]
fn random_bytes_are_refused_or_parsed() {
    let mut r = Rng(0x1234_5678_9ABC_DEF0);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("random_bytes_are_refused_or_parsed");
    while Instant::now() < end {
        let len = r.below(512) as usize;
        let b: Vec<u8> = (0..len).map(|_| r.byte()).collect();
        for step in [1, 13, usize::MAX] {
            check::<ToBroker>(&b, step);
            check::<ToWorker>(&b, step);
        }
        watch.done();
        n += 1;
    }
    println!("random: {n} inputs");
    assert!(n > 100, "too few rounds: {n}");
}
