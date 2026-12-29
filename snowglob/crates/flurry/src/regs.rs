//! Registers of an amd64 guest thread, in the places where the kernel looks for those of a system call.
use super::fp_size;

/// How a thread or a CPU holds registers: they are large, so they change places instead of being copied.
pub type RegsPlace = Box<Regs>;
/// Register with the result of a system call.
pub const RET: usize = 17;
/// Length of the instruction that makes one.
pub const INSN: u64 = 2;
pub(crate) const FP_BYTES: usize = 2816;

/// Per-thread architectural state, saved and restored by the kernel on guest context switches.
#[repr(C)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Regs {
    /// `x[0]` is always zero. See `MAP` for the others.
    pub x: [u64; 32],
    /// The host's XSAVE area.
    pub f: [u64; FP_BYTES / 8],
    pub pc: u64,
    /// Used bytes of `f`.
    pub(crate) fcsr: u64,
}
impl Regs {
    /// Used bytes of `f`.
    pub fn fp_used(&self) -> usize {
        self.fcsr as usize
    }
    /// The XSAVE area, as a signal frame has it.
    pub fn fp_bytes(&self) -> &[u8; FP_BYTES] {
        // SAFETY: plain numbers, and as many bytes.
        unsafe { &*self.f.as_ptr().cast() }
    }
    pub fn fp_bytes_mut(&mut self) -> &mut [u8; FP_BYTES] {
        // SAFETY: as above, and every byte is a right one.
        unsafe { &mut *self.f.as_mut_ptr().cast() }
    }
}
impl Default for Regs {
    fn default() -> Regs {
        let mut f = [0; FP_BYTES / 8];
        (f[0], f[3]) = (0x37f, 0x1f80);
        Regs { x: [0; 32], f, pc: 0, fcsr: fp_size() }
    }
}
