//! Small anonymous mappings that a confined process makes without a call to us, see snowglob-flurry `stub/pool.h`.
//! Native engine only.
use crate::guest::Reach;
use snowglob_flurry::hands::POOL_PAGES;
use snowglob_fs::Errno;

use crate::kern::{regs, K};
use crate::mm::*;

const POOL: u64 = POOL_PAGES << 12;

impl K<'_> {
    /// The guest changes these addresses itself: they stop being the pool's. Every call that changes what is at an address comes
    /// here first. One that doesn't, over a wide range, hits the books, and later mappings lie over memory in use (tests/native
    /// `guest/own/pool.c`).
    pub fn claim(&mut self, s: u64, e: u64) -> Result<(), Errno> {
        if s < e && self.in_pool(s, e) {
            self.leave_pool()?;
            self.mm().claimed += 1;
        }
        Ok(())
    }
    /// So many small mappings, and there is a pool. Each one that the program claims leaves its closed first page behind for good, so
    /// after each 256 of them it waits twice as long: some 3,300 pages, then at most one in 131,072 calls. Waiting longer from the
    /// first one on cost a program that maps and protects small areas a fifth of its speed.
    fn enough(&mut self) -> bool {
        let mm = self.mm();
        mm.small >= 32 << (mm.claimed / 256).min(12)
    }
    /// An unmap that the confined process can do itself from now on.
    pub fn small_munmap(&mut self, s: u64, e: u64) -> bool {
        let p = self.mm().pool;
        p != 0 && s > p && e <= p + POOL && self.try_pool()
    }
    pub fn in_pool(&mut self, s: u64, e: u64) -> bool {
        let p = self.mm().pool;
        p != 0 && s < p + POOL && e > p
    }
    /// What it gave out becomes ordinary memory, the rest goes.
    pub fn leave_pool(&mut self) -> Result<(), Errno> {
        let p = self.mm().pool;
        // After a fork this needs a page. Without one nothing has happened: the pool stays, and is offered again.
        self.words(p)?;
        self.mm().pool = 0;
        self.mm().small = 0;
        // Control for the tests: look, but say nothing and claim nothing.
        static TORN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let torn = *TORN.get_or_init(|| snowglob_flurry::mem::switch("PK_POOLTORN").is_ok());
        self.cpu.close_pool(!torn);
        // Other lanes may be claiming pages this moment. Closing claims all that is left in one step per word, so each page
        // is theirs or ours. The books stay, so that a lane that is still at work there finds them full.
        use std::sync::atomic::Ordering;
        const WORDS: usize = (POOL_PAGES / 64) as usize;
        let mut used = [0u64; WORDS];
        let b = self.words(p)?;
        for (w, u) in b.iter().zip(&mut used) {
            *u = if torn { w.load(Ordering::SeqCst) } else { w.swap(!0, Ordering::SeqCst) };
        }
        b[WORDS..][..POOL_PAGES as usize / 8].iter().for_each(|w| w.store(0, Ordering::SeqCst));
        let free = |i: &u64| used[*i as usize / 64] >> (i % 64) & 1 == 0;
        let v: Vec<u64> = (0..POOL_PAGES).filter(|i| *i != 0 && free(i)).collect();
        for r in v.chunk_by(|a, b| a + 1 == *b) {
            self.unmap(p + r[0] * 4096, p + (r[0] + r.len() as u64) * 4096)?;
        }
        Ok(())
    }
    /// Make the pool usable, all pages at once, and let the confined process answer this call itself.
    pub fn try_pool(&mut self) -> bool {
        let (id, p) = (self.proc().mm, self.mm().pool);
        let again = self.mm().pool_try + 1 >= self.m.syscalls;
        if p == 0 || self.cpu.pool() != 0 || again {
            return false;
        }
        self.mm().pool_try = self.m.syscalls;
        if !self.cpu.open_pool(self.m, id, p) {
            return false;
        }
        regs!(self).pc -= snowglob_flurry::INSN;
        true
    }
    pub fn small_mmap(&mut self) -> Result<bool, Errno> {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *OFF.get_or_init(|| {
            snowglob_flurry::mem::switch("NK_POOL").is_ok_and(|v| v == "0") || snowglob_flurry::mem::switch("NK_REPLAY").is_ok()
        }) {
            return Ok(false);
        }
        if self.mm().filtered {
            return Ok(false);
        }
        self.mm().small += 1;
        // The worker had no room for this. A program that keeps many small blocks fills the pool for good; those become ordinary
        // memory and it gets another one. Each pool leaves a closed page behind, so wait twice as long every time.
        if self.mm().pool != 0 && self.cpu.pool() != 0 {
            let mm = self.mm();
            mm.full.0 += 1;
            if mm.full.0 >= 64 << mm.full.1.min(24) {
                mm.full = (0, mm.full.1 + 1);
                self.leave_pool()?;
                self.mm().small = 32 << 12;
            }
        }
        if self.mm().pool == 0 && self.enough() && self.limited().is_none() {
            let Some(start) = self.mm().find_gap(POOL) else { return Ok(false) };
            self.map(Vma { start, end: start + POOL, ino: 0, off: 0, shm: 0, mnt: 0, prot: R | WR, flags: 0 })?;
            self.mm().pool = start;
        }
        Ok(self.try_pool())
    }
}
