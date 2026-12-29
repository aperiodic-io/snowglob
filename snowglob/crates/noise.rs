//! Damaged bytes for tests of what reads bytes from outside: good ones with a few places changed, cut, doubled or filled in.
//! The same ones at each run. `SNOWGLOB_NOISE=N` asks for N times as many, `SNOWGLOB_NOISE_SEED=S` for others: for a run over night.
//!
//! In a test: `#[path = "../../noise.rs"] mod noise;`
#![allow(dead_code)]

pub struct Noise(u64);

fn from_env(name: &str) -> Option<u64> {
    std::env::var(name).ok().map(|v| v.parse().unwrap_or_else(|_| panic!("{name} is no number")))
}
/// How many rounds, if `n` do for everyday use.
pub fn rounds(n: u64) -> u64 {
    n * from_env("SNOWGLOB_NOISE").unwrap_or(1)
}
impl Noise {
    pub fn new() -> Noise {
        Noise((from_env("SNOWGLOB_NOISE_SEED").unwrap_or(0) << 1 | 1).wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 8
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    /// `good` with 1 to 4 damages. `words`: what means something to the reader, put in here and there.
    pub fn damage(&mut self, good: &[u8], words: &[&[u8]]) -> Vec<u8> {
        let mut b = good.to_vec();
        for _ in 0..=self.below(4) {
            let i = self.below(b.len());
            let n = self.below(8).min(b.len() - i);
            match self.below(9) {
                0 => b.truncate(i),
                1 => drop(b.drain(i..i + n)),
                2 => b.extend_from_within(i..),
                3 => b[i..i + n].fill(0),
                4 => b[i..i + n].fill(0xff),
                5 if !words.is_empty() => {
                    let w = words[self.below(words.len())];
                    let n = w.len().min(b.len() - i);
                    b[i..i + n].copy_from_slice(&w[..n]);
                }
                6 if !words.is_empty() => drop(b.splice(i..i, words[self.below(words.len())].iter().copied())),
                7 if i < b.len() => b[i] ^= 1 << self.below(8),
                _ if i < b.len() => b[i] = self.next() as u8,
                _ => {}
            }
        }
        b
    }
}
