//! Machine images on disk are `snowglob_storage::image`. Here only what images of containers need of it: room for the files of one while it is
//! unpacked, behind the trait of `snowglob_mold`.
pub use snowglob_storage::image::*;

#[cfg(feature = "native")]
pub mod disk {
    use std::io;
    use std::path::Path;

    use snowglob_flake::Frame;

    /// `snowglob_storage::image::disk::Unpacked`, as the unpacker of images asks for it.
    pub struct Unpacked(snowglob_storage::image::disk::Unpacked);
    impl Unpacked {
        pub fn new(dir: &Path) -> io::Result<Unpacked> {
            snowglob_storage::image::disk::Unpacked::new(dir).map(Unpacked)
        }
    }
    impl snowglob_mold::Spill for Unpacked {
        fn begin(&self, fetch: u64, compressed: u64) -> Result<(), String> {
            self.0.begin(fetch, compressed)
        }
        fn put(&self, b: &[u8]) -> Result<Vec<Frame>, String> {
            self.0.put(b)
        }
    }
}
