#!/usr/bin/env bash
# Model-check the memory ordering of the page reference counts, cold pages, CPU table and clock page, the machine lock and
# Bell, the scheduler's slot hand-off, and the watchdog's turns (see scripts/ordering/src/main.rs).
set -euo pipefail
. "$(dirname "$0")/lib.sh"
has() {
    local src=$SNOWGLOB/crates/$1; shift
    for want in "$@"; do
        grep -qF "$want" "$src" || { echo "ordering: $src no longer has '$want': update the model"; exit 1; }
    done
}
has flake/src/slab.rs 'self.rc(i).store(1, Relaxed)' 'self.rc(i).fetch_add(1, Relaxed)' 'self.rc(i).load(Acquire) == 1' \
    'self.rc(i).fetch_sub(1, AcqRel) == 1'
has flake/src/cold.rs 'COLD.load(Acquire) != 0 && bits()[i as usize / 64].load(Acquire)' \
    'bits()[i as usize / 64].fetch_and(!(1 << (i % 64)), Release);' 'COLD.fetch_sub(1, Release);'
has flurry/src/watchdog.rs 'KNOWN[c / 64].fetch_or(1 << (c % 64), Release);' 'KNOWN[c / 64].load(Acquire) & 1 << (c % 64)' \
    'std::array::from_fn(|i| KNOWN[i].load(Acquire))' 'let end = r.end.load(SeqCst);' \
    'if now > end && r.bell.load(Acquire) >= 0 {' 'r.act(end, now + 1_000_000, || {' \
    'let bell = seen.unwrap_or_else(|| r.bell.load(Acquire));' 'self.end.compare_exchange(end, ACTING, SeqCst, Relaxed)' \
    'self.end.store(next, SeqCst);' 'self.end.compare_exchange_weak(end, u64::MAX, AcqRel, Relaxed)' \
    'ASLEEP.store(1, SeqCst);' 'ASLEEP.store(0, SeqCst);'
has flurry/src/native.rs 'w.end.store(end, SeqCst);' 'if ASLEEP.load(SeqCst) == 1 {' 'ASLEEP.store(0, SeqCst);' 'w.over();'
has flurry/src/smp.rs 'self.0.load(Acquire)' 'self.0.fetch_add(1, Release)' 'futex(&self.0, 0, seen, ns);' \
    'futex(&self.0, 1, 64, None);' 'self.lock.compare_exchange(0, 1, Acquire, Relaxed)' 'self.lock.swap(2, Acquire)' \
    'self.lock.swap(0, Release)' 'futex(&self.lock, 0, 2, Some(100_000_000));' 'futex(&self.lock, 1, 1, None);' \
    'st.parked |= 1 << i;' 'let n = unsafe { (*self.st.get()).parked | (*self.st.get()).away | (*self.st.get()).queued };' \
    'if n.count_ones() as usize == self.n {' 'self.host.wait(seen, None);'
has base-sched/src/sched.rs 'self.waiting.fetch_add(1, Relaxed);' 'self.queued.fetch_add(1, Relaxed);' \
    'self.waiting.fetch_sub(1, Relaxed);' 'self.queued.fetch_sub(1, Relaxed);' \
    'if self.of.waiting.load(Relaxed) > 0 {' 'self.of.freed.notify_one();'
# These lines in this order, each after the one before.
in_order() {
    local src=$SNOWGLOB/crates/$1; shift
    python3 -I - "$src" "$@" <<'PY' || { echo "ordering: $src no longer has these lines in this order: $*: update the model"; exit 1; }
import sys
lines, at = [l.strip() for l in open(sys.argv[1])], 0
for want in sys.argv[2:]:
    at = next((i + 1 for i in range(at, len(lines)) if want in lines[i]), None)
    if at is None:
        sys.exit(1)
PY
}
in_order flurry/src/watchdog.rs 'OFF[c].store(off, Relaxed);' 'SKEWED.store(true, Relaxed);' 'KNOWN[c / 64].fetch_or(1 << (c % 64), Release);'
in_order crystal/src/vdso/amd64.c '*m=CTL[3];' 'bit=*m&&c<CPUS?CTL[32+c/64]>>(c%64)&1:0;o=bit?CTL[96+c]:0;' \
    '}while(z!=CTL[1]||b!=CTL[0]||r!=CTL[2]||*m!=CTL[3]);'
in_order flurry/src/native.rs 'let (n, known, off) = table();' 'page.atomic(280).fetch_max(mode(), Relaxed);' 'if page.word(288) < n {' \
    '.filter(|(c, _)| known[c / 64] >> (c % 64) & 1 != 0)' 'page.atomic(512 + 8 * i).fetch_or(*k, Release);' \
    'page.atomic(288).fetch_max(n, Relaxed);'
in_order flurry/src/smp.rs 'let seen = self.bells[i].now();' 'st.parked |= 1 << i;' 'self.host.ring();' \
    'self.bells[i].wait(seen, Some(tune().linger.max(50_000)));'
in_order flurry/src/smp.rs 'st.park = true;' 'self.bells.iter().for_each(Bell::ring);' 'let seen = self.host.now();' \
    'let n = unsafe { (*self.st.get()).parked | (*self.st.get()).away | (*self.st.get()).queued };' \
    'if n.count_ones() as usize == self.n {' 'self.host.wait(seen, None);'
in_order base-sched/src/sched.rs 'fence(SeqCst);' 'if self.of.waiting.load(Relaxed) > 0 {' \
    'self.waiting.fetch_add(1, Relaxed);' 'self.queued.fetch_add(1, Relaxed);' 'fence(SeqCst);' 'let s = loop {'
in_order flurry/src/watchdog.rs 'let end = r.end.load(SeqCst);' 'if now > end && r.bell.load(Acquire) >= 0 {' \
    'r.act(end, now + 1_000_000, || {' 'let bell = seen.unwrap_or_else(|| r.bell.load(Acquire));'
in_order flurry/src/watchdog.rs 'self.end.compare_exchange(end, ACTING, SeqCst, Relaxed)' 'f();' 'self.end.store(next, SeqCst);'
in_order flurry/src/watchdog.rs 'let end = self.end.load(Relaxed);' \
    'if end != ACTING && self.end.compare_exchange_weak(end, u64::MAX, AcqRel, Relaxed).is_ok() {'
in_order flurry/src/watchdog.rs 'ASLEEP.store(1, SeqCst);' 'if !look() {' 'let r = unsafe { libc::syscall(libc::SYS_futex, ASLEEP.as_ptr(), 128, 1, t) };' \
    'ASLEEP.store(0, SeqCst);'
in_order flurry/src/native.rs 'w.end.store(end, SeqCst);' 'if ASLEEP.load(SeqCst) == 1 {' 'ASLEEP.store(0, SeqCst);' \
    'libc::syscall(libc::SYS_futex, ASLEEP.as_ptr(), 129, 1)' 'w.over();'
cd "$SNOWGLOB/scripts/ordering"
cargo run -q --release --target-dir "$SNOWGLOB/target/ordering"
