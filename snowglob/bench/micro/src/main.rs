//! Microbenchmarks for snowglob's hot paths. Every benchmark checks its answers:
//! a timed run whose result is wrong panics, it is not timed.
//!
//! Wall-clock around many iterations; p50 and p99 of per-iteration times, nearest-rank.
//! One machine, nothing else running. Identical runs differ by up to about 10%.

mod benches;

use std::time::Instant;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    let rank = ((p / 100.0) * n as f64).ceil() as usize;
    sorted[rank.min(n) - 1]
}

fn stats(name: &str, mut samples: Vec<f64>) {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p50 = percentile(&samples, 50.0);
    let p99 = percentile(&samples, 99.0);
    let min = samples[0];
    println!("{name:<45} {p50:>10.1} {p99:>10.1} {min:>10.1} {:>8}", samples.len());
}

/// Time one call, in nanoseconds. The caller checks the answer.
fn time_iters(iters: u32, mut f: impl FnMut(u32)) -> Vec<f64> {
    let mut out = Vec::with_capacity(iters as usize);
    for i in 0..iters {
        let t = Instant::now();
        f(i);
        out.push(t.elapsed().as_nanos() as f64);
    }
    out
}

/// Time `reps` calls inside one timed section, then divide: for operations too fast to time alone.
fn time_reps(iters: u32, reps: u32, mut f: impl FnMut(u32)) -> Vec<f64> {
    let mut out = Vec::with_capacity(iters as usize);
    for i in 0..iters {
        let t = Instant::now();
        for j in 0..reps {
            f(i * reps + j);
        }
        out.push(t.elapsed().as_nanos() as f64 / reps as f64);
    }
    out
}

fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let all = benches::all();
    let names: Vec<&str> = all.iter().map(|(n, _)| *n).filter(|n| n.contains(&filter)).collect();
    if names.is_empty() {
        eprintln!("no benchmark matches {filter:?}; available:");
        for (n, _) in &all {
            eprintln!("  {n}");
        }
        std::process::exit(1);
    }
    println!("{}", names.iter().map(|n| format!("{n:<45}")).collect::<Vec<_>>().join(" "));
    println!("{:<45} {:>10} {:>10} {:>10} {:>8}", "benchmark", "p50 ns", "p99 ns", "min ns", "iters");
    for (name, f) in all {
        if name.contains(&filter) {
            stats(name, f());
        }
    }
}
