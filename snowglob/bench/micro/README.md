# Microbenchmarks for snowglob's hot paths

Standalone crate (own workspace) that times the public APIs of `flake`, `fs`, `flurry` and
`crystal`. Every benchmark checks its answers: a wrong result panics, it is not timed.

```sh
cargo run --release --manifest-path bench/micro/Cargo.toml -- [filter]
```

Add a benchmark: write a `fn() -> Vec<f64>` in `src/benches.rs` (use `time_reps` from
`src/main.rs`), register it in `all()`. The returned vector holds per-iteration nanoseconds;
the harness prints p50, p99 and min.

Note: clones of `Table`, `Map`, `Fs`, and `Machine` must be wrapped in
`unsafe { snowglob_flake::at_rest(|| ...) }` because `Clone` calls `may_copy()` which asserts
the machine is at rest.

Results and the POCs they motivated: [../../docs/PERF_POCS.md](../../docs/PERF_POCS.md).
