//! Page-table reads, separated from the walk so malformed hierarchies are
//! testable.

use x86_64::PhysAddr;

use crate::{GuestPhysical, MemoryError};

/// Access to guest-owned entries without prescribing a physical mapping.
pub(super) trait Tables {
    /// Reads one legacy paging entry.
    fn read32(&self, address: PhysAddr) -> Result<u32, MemoryError>;
    /// Reads one PAE or long-mode paging entry.
    fn read64(&self, address: PhysAddr) -> Result<u64, MemoryError>;
    /// Replaces an unchanged legacy entry atomically.
    fn replace32(&self, address: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError>;
    /// Replaces an unchanged PAE or long-mode entry atomically.
    fn replace64(&self, address: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError>;
}

/// Any view of a guest's physical memory holds its page tables.
impl<P: GuestPhysical> Tables for P {
    /// Reads one legacy paging entry.
    fn read32(&self, address: PhysAddr) -> Result<u32, MemoryError> {
        self.entry32(address)
    }

    /// Reads one PAE or long-mode paging entry.
    fn read64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        self.entry64(address)
    }

    /// Replaces an unchanged legacy entry atomically.
    fn replace32(&self, address: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        GuestPhysical::replace32(self, address, old, new)
    }

    /// Replaces an unchanged PAE or long-mode entry atomically.
    fn replace64(&self, address: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        GuestPhysical::replace64(self, address, old, new)
    }
}
