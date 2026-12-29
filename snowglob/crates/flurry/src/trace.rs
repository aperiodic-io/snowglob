//! PK_PAGES=FILE: one line for each thing that our kernel does to pages and to those who remember them, in the order of the kernel
//! lock. verify/pages/trace.py has the model go the same way. Only in builds for tests.
use std::io::Write;
use std::sync::{Mutex, OnceLock};

pub(crate) fn say(a: std::fmt::Arguments) {
    static OUT: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    thread_local!(static ME: u32 = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let out = OUT.get_or_init(|| snowglob_flake::switch("PK_PAGES").ok().map(|p| Mutex::new(std::fs::File::create(p).expect("the trace"))));
    if let Some(f) = out {
        // Whole or not at all: a line that is missing must not look like a step that was not taken.
        f.lock().unwrap().write_all(format!("{} {a}\n", ME.with(|m| *m)).as_bytes()).expect("the trace");
    }
}
