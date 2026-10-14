//! The registers as a driver reaches them: by offset and width.

pub(crate) use crate::mmio::Width;

/// A controller's registers, reached as a driver reaches them.
///
/// An implementation is shared by everything that touches the controller, so
/// it takes `&self`.
pub(crate) trait Mmio {
    /// Reads `width` bytes at `offset` into the BAR.
    fn read(&self, offset: u64, width: Width) -> u64;

    /// Writes the low `width` bytes of `value` at `offset` into the BAR.
    fn write(&self, offset: u64, width: Width, value: u64);
}
