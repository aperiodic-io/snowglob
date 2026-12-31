//! Who runs which machine, and on what: the scheduler of crates/base-sched, for the server's sessions.
use std::sync::Arc;

pub use snowglob_base_sched::sched::{Armed, Job, Kind, Pick};

use crate::session::Cell;
use crate::vm::Slot;

pub type Sched = snowglob_base_sched::sched::Sched<Cell>;
pub type SlotGuard<'a> = snowglob_base_sched::sched::SlotGuard<'a, Cell>;
pub type MakeSlot = snowglob_base_sched::sched::MakeSlot<Slot>;

impl snowglob_base_sched::sched::Machine for Cell {
    type Slot = Slot;
    fn armed(&self) -> &Arc<Armed> {
        &self.armed
    }
    fn wake(self: &Arc<Cell>, s: &Sched) {
        self.tick(s)
    }
    fn key(&self) -> u16 {
        self.number
    }
}
