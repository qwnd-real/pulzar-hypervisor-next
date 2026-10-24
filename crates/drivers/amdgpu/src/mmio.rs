//! A controller's register aperture, as mapped at bring-up.

use core::ptr::NonNull;

/// Doublewords of a register aperture, reached by byte offset.
///
/// Every access is bounds-checked against what was mapped, so a register
/// table that names an offset past the mapping reads as nothing and writes
/// nowhere rather than reaching another device.
#[derive(Debug)]
pub(crate) struct Registers {
    base: NonNull<u32>,
    bytes: u32,
}

// SAFETY: the aperture is device memory every processor maps alike, and the
// only accesses are single volatile doubleword loads and stores.
unsafe impl Send for Registers {}
// SAFETY: as above; a register access has no Rust-visible state to race on.
unsafe impl Sync for Registers {}

impl Registers {
    /// The `bytes` of registers mapped at `base`.
    ///
    /// # Safety
    ///
    /// `bytes` from `base` must be an uncached mapping of the controller's
    /// register aperture, and stay mapped for as long as this exists.
    pub(crate) const unsafe fn new(base: NonNull<u32>, bytes: u32) -> Self {
        Self { base, bytes }
    }

    /// The register at byte `offset`, or `None` past the mapping.
    pub(crate) fn read(&self, offset: u32) -> Option<u32> {
        let pointer = self.at(offset)?;
        // SAFETY: `at` placed the pointer at an aligned doubleword inside the
        // mapping `new`'s caller vouched for.
        Some(unsafe { pointer.read_volatile() })
    }

    /// Writes `value` to the register at byte `offset`, if it is mapped.
    pub(crate) fn write(&self, offset: u32, value: u32) {
        if let Some(pointer) = self.at(offset) {
            // SAFETY: as in `read`.
            unsafe { pointer.write_volatile(value) };
        }
    }

    /// Where the doubleword at byte `offset` is mapped, if it is.
    fn at(&self, offset: u32) -> Option<*mut u32> {
        let end = offset.checked_add(DOUBLEWORD)?;
        if end > self.bytes || !offset.is_multiple_of(DOUBLEWORD) {
            return None;
        }
        let index = usize::try_from(offset / DOUBLEWORD).ok()?;
        // SAFETY: the index is inside the mapping, checked just above.
        Some(unsafe { self.base.as_ptr().add(index) })
    }
}

/// Bytes in a register.
const DOUBLEWORD: u32 = 4;
