//! An experiment in keeping register indices out of shared syscall code.
//! These arrays stand for integer slots only. Neither is a checkpoint format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    pub nr: u64,
    pub args: [u64; 6],
}

pub trait Registers: Clone {
    fn call(&self) -> Call;
    fn finish(&mut self, value: u64);
    fn result(&self) -> u64;
    fn restore(&mut self, entered: Call);
}

// Current flurry/src/native.rs slot order, not Linux's struct user_regs_struct.
#[derive(Clone, Default)]
pub struct Amd64(pub [u64; 32]);

impl Registers for Amd64 {
    fn call(&self) -> Call {
        Call { nr: self.0[17], args: self.0[10..16].try_into().unwrap() }
    }
    fn finish(&mut self, value: u64) {
        self.0[17] = value;
    }
    fn result(&self) -> u64 {
        self.0[17]
    }
    fn restore(&mut self, entered: Call) {
        self.0[17] = entered.nr;
        self.0[10..16].copy_from_slice(&entered.args);
    }
}

// Architectural x0..x30. The result shares a register with argument zero.
#[derive(Clone, Default)]
pub struct Arm64(pub [u64; 31]);

impl Registers for Arm64 {
    fn call(&self) -> Call {
        Call { nr: self.0[8], args: self.0[..6].try_into().unwrap() }
    }
    fn finish(&mut self, value: u64) {
        self.0[0] = value;
    }
    fn result(&self) -> u64 {
        self.0[0]
    }
    fn restore(&mut self, entered: Call) {
        self.0[8] = entered.nr;
        self.0[..6].copy_from_slice(&entered.args);
    }
}
