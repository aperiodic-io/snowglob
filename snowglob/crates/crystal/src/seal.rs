//! Seals of `memfd_create`: promises that a file no longer changes, which others rely on without a copy.
use crate::kern::*;
use crate::mm::*;
use crate::state::*;
use crate::vfs::*;
use crate::Machine;
use snowglob_fs::{Errno, Ino};
use std::sync::Arc;

pub const SEAL: u8 = 1;
pub const SHRINK: u8 = 2;
pub const GROW: u8 = 4;
pub const WRITE: u8 = 8;
pub const FUTURE_WRITE: u8 = 16;
pub const EXEC: u8 = 32;
/// Neither writes nor new writable mappings.
pub const FIXED: u8 = WRITE | FUTURE_WRITE;

impl Machine {
    /// The seals of a file; `None` if it cannot have any. Numbers of files are never used twice.
    #[inline]
    pub fn seals_of(&self, ino: Ino) -> Option<u8> {
        if self.seals.is_empty() {
            return None;
        }
        self.seals.binary_search_by_key(&ino, |s| s.0).ok().map(|i| self.seals[i].1)
    }
    #[inline]
    pub fn sealed(&self, ino: Ino, what: u8) -> bool {
        self.seals_of(ino).is_some_and(|s| s & what != 0)
    }
}
impl K<'_> {
    pub fn sys_memfd(&mut self, name: u64, flags: u64) -> Res {
        let name = self.get_str(name, 249, Errno::EINVAL)?;
        // No huge pages (4), and with them no sizes. Executable (16) and not executable (8) at once is nonsense.
        if flags & !0x1b != 0 || flags & 0x18 == 0x18 {
            return Err(Errno::EINVAL);
        }
        let i = self.fsw().anon_inode(true)?;
        let c = self.cred();
        let (mode, seals) = match flags {
            f if f & 8 != 0 => (0o666, EXEC),
            f if f & 2 != 0 => (0o777, 0),
            _ => (0o777, SEAL),
        };
        let root = snowglob_fs::Cred::root();
        let _ = self.fsw().chmod(i, mode, &root).and_then(|_| self.fsw().chown(i, Some(c.uid), Some(c.gid), &root));
        self.m.keep_name(i, 0, &[b"memfd:", &name[..]].concat());
        let r = self.new_fd(FileKind::Reg, O_RDWR | crate::state::MEMFD_OWN, i, flags & 1 != 0)?;
        let m = &mut *self.m;
        if m.seals.len() >= 64 && m.seals.len().is_power_of_two() {
            let fs = &m.fs;
            Arc::make_mut(&mut m.seals).retain(|s| fs.stat(s.0).is_ok());
        }
        // Numbers only grow, so the list stays sorted.
        Arc::make_mut(&mut m.seals).push((i, seals));
        Ok(r)
    }
    pub fn add_seals(&mut self, id: u32, arg: u64) -> Res {
        let f = self.m.files.get(id).ok_or(Errno::EBADF)?;
        let ino = f.ino;
        if crate::vfs::no_write(f.flags) {
            return Err(Errno::EPERM);
        }
        if arg as u32 & !0x3f != 0 || f.kind != FileKind::Reg {
            return Err(Errno::EINVAL);
        }
        let have = self.m.seals_of(ino).ok_or(Errno::EINVAL)?;
        if have & SEAL != 0 {
            return Err(Errno::EPERM);
        }
        let mut add = arg as u8;
        if add & WRITE != 0 && have & WRITE == 0 {
            // Somebody has it mapped and may write.
            let open = |v: &Vma| v.ino == ino && v.flags & (SHARED | MAYWRITE) == SHARED | MAYWRITE;
            if self.m.mms.iter().any(|(_, m)| m.vmas().iter().any(open)) {
                return Err(Errno::EBUSY);
            }
        }
        if add & EXEC != 0 && self.m.fs.stat(ino)?.mode & 0o111 != 0 {
            add |= SHRINK | GROW | FIXED;
        }
        if let Ok(i) = self.m.seals.binary_search_by_key(&ino, |s| s.0) {
            Arc::make_mut(&mut self.m.seals)[i].1 |= add;
        }
        Ok(0)
    }
    /// How far a write from `pos` on may go, at most to `end`.
    #[inline]
    pub fn write_room(&self, ino: Ino, pos: u64, end: u64) -> Result<u64, Errno> {
        let Some(s) = self.m.seals_of(ino) else { return Ok(end) };
        if s & FIXED != 0 {
            return Err(Errno::EPERM);
        }
        if s & GROW == 0 {
            return Ok(end);
        }
        let size = self.m.fs.stat(ino)?.size;
        if end <= size {
            return Ok(end);
        }
        // As Linux, page by page: the page in which the file ends is not written at all if the write would pass the end.
        let whole = size & !4095;
        if pos >= whole {
            Err(Errno::EPERM)
        } else {
            Ok(whole)
        }
    }
}
