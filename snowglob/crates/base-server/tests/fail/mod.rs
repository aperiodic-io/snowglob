//! Host calls that fail at random, for the tests of the server: see fail.c.
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// In the order of the list in fail.c.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(dead_code)]
pub enum Call {
    Open,
    Create,
    Write,
    Sync,
    Rename,
    Allocate,
    Mmap,
    Advise,
    Thread,
    Accept,
    Watch,
    Wait,
    RecvFd,
    Notify,
    /// A write that says it is done and was not.
    Lie,
    /// In place of a rate: after so many more flushes every write fails.
    After = 30,
    /// Milliseconds for each flush, in place of a rate.
    Slow = 31,
}
pub struct Failing {
    lib: PathBuf,
    table: PathBuf,
    f: File,
}
/// The faults come from a library that is loaded before the C library. A static program loads none.
pub const POSSIBLE: bool = !cfg!(target_feature = "crt-static");
impl Failing {
    /// `at`: path without an ending for the two files.
    pub fn new(at: &Path) -> Failing {
        let (lib, table) = (at.with_extension("so"), at.with_extension("fail"));
        let mut c = Command::new("gcc");
        c.args(["-O2", "-shared", "-fPIC", "-o"]).arg(&lib).arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fail/fail.c")).arg("-ldl");
        let o = c.output().expect("this test needs gcc");
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let f = File::options().create(true).truncate(true).read(true).write(true).open(&table).unwrap();
        f.set_len(4096).unwrap();
        Failing { lib, table, f }
    }
    pub fn command(&self, c: &mut Command) {
        c.env("LD_PRELOAD", &self.lib).env("SNOWGLOB_FAIL", &self.table);
    }
    /// From now on one in `rate` of these calls fails; 0: none.
    pub fn set(&self, c: Call, rate: u32) {
        self.f.write_all_at(&rate.to_le_bytes(), c as u64 * 4).unwrap();
    }
    /// How often it was called, and how often it failed.
    pub fn count(&self, c: Call) -> (u64, u64) {
        let at = |o| {
            let mut b = [0; 8];
            self.f.read_exact_at(&mut b, o + c as u64 * 8).unwrap();
            u64::from_le_bytes(b)
        };
        (at(128), at(384))
    }
}
impl Drop for Failing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.lib);
        let _ = std::fs::remove_file(&self.table);
    }
}
