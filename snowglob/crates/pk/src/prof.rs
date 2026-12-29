//! PK_PROF=1: where our own code spends its time. A signal every 0.5 ms of CPU time notes the program counter.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
static PCS: [AtomicU64; 1 << 16] = [const { AtomicU64::new(0) }; 1 << 16];
static N: AtomicUsize = AtomicUsize::new(0);
extern "C" fn tick(_: i32, _: *mut libc::siginfo_t, c: *mut libc::c_void) {
    // SAFETY: the third argument is a ucontext.
    let pc = unsafe { (*c.cast::<libc::ucontext_t>()).uc_mcontext.gregs[libc::REG_RIP as usize] };
    PCS[N.fetch_add(1, Relaxed) & 0xffff].store(pc as u64, Relaxed);
}
pub fn start() {
    // SAFETY: the handler only stores.
    unsafe {
        let mut a: libc::sigaction = std::mem::zeroed();
        (a.sa_sigaction, a.sa_flags) = (tick as *const () as usize, libc::SA_SIGINFO | libc::SA_RESTART);
        libc::sigaction(libc::SIGPROF, &a, std::ptr::null_mut());
        let t = libc::timeval { tv_sec: 0, tv_usec: 1000 };
        libc::setitimer(libc::ITIMER_PROF, &libc::itimerval { it_interval: t, it_value: t }, std::ptr::null_mut());
    }
}
/// Program counters relative to the program's start, for addr2line.
pub fn dump() {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    let base = u64::from_str_radix(maps.split('-').next().unwrap(), 16).unwrap();
    let v: Vec<String> = PCS[..N.load(Relaxed).min(1 << 16)].iter().map(|p| format!("{:#x}", p.load(Relaxed).wrapping_sub(base))).collect();
    std::fs::write("/tmp/pk-prof.txt", v.join("\n")).unwrap();
}
