//! Who runs when and who waits. [`room`]: how much memory there is for guests and who may have more of it (`--tenant-mib`,
//! `--key-memory-mib`, the host's). Nothing here reads a request or runs a guest: what decides is a pure function, and the server
//! calls it with what it has seen. See [README.md](../README.md).
pub mod room;
pub mod sched;
pub mod split;

/// Lock that survives a contained panic elsewhere: the data is only reached again by code that re-validates it.
pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
