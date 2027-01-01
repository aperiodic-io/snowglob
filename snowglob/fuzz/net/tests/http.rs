//! `http.rs`: the HTTP/1.1 request and response filters of the broker. Samples from the crate's tests are
//! mutated and pushed through `Request` and `Response`: no panic, no hang, and the output stays bounded
//! for a small input. One push takes no more than `input_max` bytes: the filter holds the head (at most
//! 32 KiB) and what it has seen of the body, and the output copy is bounded by the input plus the head.
//! `FUZZ_SECS` sets the running time (default 10).
use snowglob_net::fuzz_secret;
use snowglob_net::http::{Request, Response};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[path = "../../alloc.rs"]
mod alloc;
#[path = "../../watch.rs"]
mod watch;
use watch::Watch;
use zeroize::Zeroizing;

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

/// What one `check_request` or `check_response` may take for an input of `n` bytes: the filter's
/// own buffers (the head, at most 32 KiB, and the body seen so far) and the output copy, which the
/// size checks bound by the input plus 64 KiB. Twice the input plus 128 KiB covers both.
fn input_max(n: usize) -> usize {
    n.saturating_mul(2).saturating_add(128 << 10)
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

/// Request samples from the crate's tests.
const REQUESTS: &[&str] = &[
    "GET /v1/models?a=b HTTP/1.1\r\nHost: API.example.com\r\nX-Other: 1\r\n\r\n",
    "GET / HTTP/1.1\r\nHost: api.example.com\r\nX-API-Key: guest\r\nx_api_key: guest\r\n\r\n",
    "GET / HTTP/1.1\r\nHost: api.example.com\r\nConnection: keep-alive, Authorization\r\nX-A: gone\r\nX-B: kept\r\n\r\n",
    "POST / HTTP/1.1\r\nHost: api.example.com\r\nContent-Length: 5\r\n\r\nhelloGET /second HTTP/1.1\r\n",
    "POST / HTTP/1.1\r\nHost: api.example.com\r\nTransfer-Encoding: Chunked\r\n\r\n5\r\nhello\r\n00A\r\n0123456789\r\n0\r\n\r\nGET /second",
    "POST /v1/chat HTTP/1.1\r\nHost: api.example.com\r\nX-HTTP-Method-Override: DELETE\r\n\r\n",
    "GET / HTTP/1.1\r\nHost: api.example.com\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\nhello",
];

/// Response samples from the crate's tests.
const RESPONSES: &[&str] = &[
    "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nSet-Cookie: session=1\r\nX: y\r\nConnection: keep-alive\r\n\r\nbody sk-01234 body",
    "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcHTTP/1.1 200 OK\r\n\r\nsmuggled",
    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: X-T\r\n\r\n5;ext=1\r\nhello\r\n0\r\nX-T: 1\r\n\r\n",
    "HTTP/1.1 204 No Content\r\n\r\nsmuggled",
    "HTTP/1.1 200 OK\r\nContent-Encoding: identity\r\n\r\nabc",
    "HTTP/1.1 302 Found\r\nLocation: /?x=sk-0123456789\r\n\r\n",
];

const WORDS: &[&[u8]] = &[
    b"\r\n\r\n",
    b"\r\n",
    b"\n",
    b"Content-Length: 99999999999999\r\n",
    b"Transfer-Encoding: chunked\r\n",
    b"0\r\n\r\n",
    b"ffffffff\r\n",
    b"sk-0123456789",
    b"HTTP/1.1 200 OK\r\n",
    b"\xff\xfe",
    b"\x00",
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

/// Push `b` through a request filter in pieces of `step` bytes; the output must stay bounded.
fn check_request(secret: &Arc<snowglob_net::Secret>, b: &[u8], step: usize) {
    let m = alloc::mark();
    let (mut req, mut out) = (Request::new(secret.clone()), Zeroizing::new(Vec::new()));
    for c in b.chunks(step) {
        if req.push(c, &mut out).is_err() {
            break;
        }
        // A small input must not produce a large output: the head is at most 32 KiB and the body
        // is what was sent, plus the framing the filter adds.
        assert!(out.len() <= b.len() + (64 << 10), "request output {} bytes from {} input", out.len(), b.len());
    }
    assert!(alloc::grew(m) <= input_max(b.len()), "request filter took {} bytes for {} input", alloc::grew(m), b.len());
}

/// Push `b` through a response filter in pieces of `step` bytes; the output must stay bounded.
fn check_response(secret: &Arc<snowglob_net::Secret>, b: &[u8], step: usize) {
    let m = alloc::mark();
    let (mut resp, mut out) = (Response::new(secret.clone()), Vec::new());
    for c in b.chunks(step) {
        if resp.push(c, &mut out).is_err() {
            assert!(alloc::grew(m) <= input_max(b.len()), "response filter took {} bytes for {} input", alloc::grew(m), b.len());
            return;
        }
        assert!(out.len() <= b.len() + (64 << 10), "response output {} bytes from {} input", out.len(), b.len());
    }
    let _ = resp.finish(&mut out);
    assert!(out.len() <= b.len() + (64 << 10), "response output {} bytes from {} input", out.len(), b.len());
    assert!(alloc::grew(m) <= input_max(b.len()), "response filter took {} bytes for {} input", alloc::grew(m), b.len());
}

#[test]
fn requests_survive_mutation() {
    let secret = fuzz_secret();
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("requests_survive_mutation");
    while Instant::now() < end {
        let sample = REQUESTS[r.below(REQUESTS.len() as u64) as usize];
        let b = damage(&mut r, sample.as_bytes());
        if b.len() > 64 << 10 {
            continue;
        }
        for step in [1, 7, 4096, usize::MAX] {
            check_request(&secret, &b, step);
        }
        watch.done();
        n += 1;
    }
    println!("requests: {n} mutations");
    assert!(n > 100, "too few rounds: {n}");
}

#[test]
fn responses_survive_mutation() {
    let secret = fuzz_secret();
    let mut r = Rng(0xD1B5_4A32_D192_ED03);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("responses_survive_mutation");
    while Instant::now() < end {
        let sample = RESPONSES[r.below(RESPONSES.len() as u64) as usize];
        let b = damage(&mut r, sample.as_bytes());
        if b.len() > 64 << 10 {
            continue;
        }
        for step in [1, 7, 4096, usize::MAX] {
            check_response(&secret, &b, step);
        }
        watch.done();
        n += 1;
    }
    println!("responses: {n} mutations");
    assert!(n > 100, "too few rounds: {n}");
}

/// Random bytes: the filters must refuse or pass, never panic or hang.
#[test]
fn random_bytes_do_not_crash() {
    let secret = fuzz_secret();
    let mut r = Rng(0x1234_5678_9ABC_DEF0);
    let end = Instant::now() + limit();
    let mut n = 0u64;
    let watch = Watch::new("random_bytes_do_not_crash");
    while Instant::now() < end {
        let len = r.below(1024) as usize;
        let b: Vec<u8> = (0..len).map(|_| r.byte()).collect();
        for step in [1, 13, usize::MAX] {
            check_request(&secret, &b, step);
            check_response(&secret, &b, step);
        }
        watch.done();
        n += 1;
    }
    println!("random: {n} inputs");
    assert!(n > 100, "too few rounds: {n}");
}
