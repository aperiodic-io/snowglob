//! For the program that starts everything (the server, `pk`, tests), before and beside the machines: what is set up, prepared and limited for the
//! whole process. Linux has no business here, and `scripts/surface.py` refuses it: a switch here can take a wall away from every machine.
pub use crate::away::{Away, OUT};
pub use crate::layout::Layout;
pub use crate::native::*;
pub use crate::slots_native::sweep;
