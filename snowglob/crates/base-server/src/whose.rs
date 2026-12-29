//! Pages that a machine takes from the disk, counted on whose machine it is.
use crate::vm::PageSource;

/// Pages read from the disk before anybody could know whose they are. What a machine takes of them is counted on `number`.
pub struct Whose<'a> {
    pub from: &'a mut dyn PageSource,
    pub number: u16,
}
impl PageSource for Whose<'_> {
    fn page(&mut self, id: u64) -> Option<snowglob_flake::Frame> {
        let f = self.from.page(id)?;
        #[cfg(feature = "native")]
        f.assign(self.number);
        Some(f)
    }
}
