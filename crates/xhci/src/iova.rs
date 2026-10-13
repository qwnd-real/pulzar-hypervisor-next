//! Addresses as a host controller sees them.
//!
//! A controller reaches memory by putting addresses on the bus, and nothing
//! guarantees those are the addresses the processor or the guest would use for
//! the same bytes: an IOMMU in front of the controller translates them. So an
//! address a controller is given or hands back is a type of its own, and
//! converting between it and any other kind of address is this module's
//! business alone.

/// An address as a host controller puts it on the bus.
///
/// It is the only kind of address written into a controller's registers or
/// into a structure a controller reads, and the only kind read out of a
/// structure a guest built for one. The machine has no IOMMU in front of its
/// controllers today, so an `Iova` names the same byte as the system physical
/// address of the same value, which is in turn the guest's physical address;
/// keeping it a type of its own is what leaves one place to change when that
/// stops being true.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Iova(u64);

impl Iova {
    /// The address `address` on a controller's bus.
    #[must_use]
    pub const fn new(address: u64) -> Self {
        Self(address)
    }

    /// The address as the integer a controller is given.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// The address `bytes` further on, unless that is past the end of the
    /// address space.
    #[must_use]
    pub const fn checked_add(self, bytes: u64) -> Option<Self> {
        match self.0.checked_add(bytes) {
            Some(address) => Some(Self(address)),
            None => None,
        }
    }
}
