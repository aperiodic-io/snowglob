# Linux arm64 experiments

These are reference programs and a register interface experiment. No guest runs here. They are outside the Cargo workspace so they work before the native worker builds. See [the port plan](../../docs/ARM64.md) for what they measure.

From snowglob/ on little-endian Linux arm64 or amd64 with 4 KiB pages, Bash, GCC, coreutils, procfs and Rust installed, run as an ordinary user.

```sh
ulimit -c 0
tests/port/abi.sh
work=$(mktemp -d)
rustc --edition=2021 --test tests/port/calls.rs -o "$work/calls"
"$work/calls"
```

- [abi.c](abi.c) reads the running ELF, checks a real file and sends a 64-bit value through epoll. The script compares the reported ABI with fixed expectations. The flags and mmap number come from the build headers. It does not open files with those flags. The stat size describes the libc interface.
- [context.c](context.c) keeps two threads alive with different rounding modes and thread-local values. Each handles a signal on its own alternate stack and checks its state on return. A deadline turns hangs into failures. Run these same binaries inside future guests and compare to their own Linux baseline.
- [calls.rs](calls.rs) exercises both layouts from [arch.rs](arch.rs) on either processor. It captures the incoming call before overwriting its result slot. Dropping the argument restore in Arm64::restore must fail the interrupted-call test. This covers register values only. It cannot establish how the host delivers a stopped call or how to restart execution.

To repeat the portable crate measurements on arm64 Linux, use the toolchain pinned in packaging/toolchain. Inspect output for ignored cases and NOT RUN even on a zero exit.

```sh
ulimit -c 0
export RUSTUP_TOOLCHAIN=$(cat packaging/toolchain)
for p in seal flake fs base-sched storage; do
    cargo test --locked --release --lib -p "snowglob-$p" -- --show-output || exit 1
done
cargo test --locked --release -p snowglob-fs --test props --test unread -- --show-output
cargo test --locked --release -p snowglob-flake --lib --features hostile -- --show-output
cargo test --locked --release -p snowglob-storage --lib --features hostile -- --show-output
```

Two separate diagnostics are expected to hit prerequisites in ordinary arm64 Docker. The filesystem differential test needs a suitable tmpfs and privileges inside an isolated test machine. The dome build needs the worker port. Neither belongs in a green portability baseline.

```sh
cargo test --locked --release -p snowglob-fs --test host -- --show-output
cargo test --locked --release -p snowglob-dome --lib
```
