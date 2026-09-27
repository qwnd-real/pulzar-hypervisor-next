//! Page-table reads, separated from the walk so malformed hierarchies are
//! testable.

use x86_64::PhysAddr;

use crate::{MemoryError, Physical};

/// Access to guest-owned entries without prescribing a physical mapping.
pub(super) trait Tables {
    /// Reads one legacy paging entry.
    fn read32(&self, address: PhysAddr) -> Result<u32, MemoryError>;
    /// Reads one PAE or long-mode paging entry.
    fn read64(&self, address: PhysAddr) -> Result<u64, MemoryError>;
}

impl Tables for Physical<'_> {
    /// Reads one legacy paging entry.
    fn read32(&self, address: PhysAddr) -> Result<u32, MemoryError> {
        let mut bytes = [0; 4];
        self.read(address, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// Reads one PAE or long-mode paging entry.
    fn read64(&self, address: PhysAddr) -> Result<u64, MemoryError> {
        let mut bytes = [0; 8];
        self.read(address, &mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }
}
