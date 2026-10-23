//! Guest page walks with optional architectural permission checking.
//!
//! Introspection finds mappings without claiming an instruction access
//! occurred. Guest accesses check every entry before using its address,
//! accumulate rights, and preserve the original linear address and access in
//! page-fault reports.
//!
//! The same walkers walk a guest's nested page tables for a guest of its own
//! ([`nested`]), with the access rules of the nested level.

mod legacy;
mod long;
pub(crate) mod nested;
mod pae;
mod tables;

#[cfg(test)]
mod tests;

use x86_64::{PhysAddr, structures::idt::PageFaultErrorCode};

use self::tables::Tables;
use crate::{
    Access, Addressing, GuestPhysical, MemoryError, Mode,
    access::{PROTECTION, Permissions, RESERVED, fault},
};

/// A translated guest page and its remaining extent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mapped {
    /// The translated guest physical address.
    pub(crate) gpa: PhysAddr,
    /// Bytes remaining before the guest page mapping ends.
    pub(crate) span: u64,
}

/// Walks through tables in a guest's physical memory, however it is reached,
/// with optional guest access checks.
pub(crate) fn walk(
    physical: &impl GuestPhysical,
    addressing: &Addressing,
    linear: u64,
    access: Option<Access>,
    update: bool,
) -> Result<Mapped, MemoryError> {
    walk_tables(physical, addressing, linear, access, update)
}

fn walk_tables(
    tables: &impl Tables,
    addressing: &Addressing,
    linear: u64,
    access: Option<Access>,
    update: bool,
) -> Result<Mapped, MemoryError> {
    loop {
        match attempt(tables, addressing, linear, access, update) {
            Ok(mapped) => return Ok(mapped),
            Err(WalkError::Memory(error)) => return Err(error),
            Err(WalkError::Retry) => {}
        }
    }
}

fn attempt(
    tables: &impl Tables,
    addressing: &Addressing,
    linear: u64,
    access: Option<Access>,
    update: bool,
) -> Result<Mapped, WalkError> {
    let mut walk = Walk {
        tables,
        addressing,
        linear,
        access,
        update,
        shadow_stack: false,
        permissions: Permissions::new(),
    };
    match addressing.mode() {
        Mode::Unpaged => Ok(region(linear, linear, PAGE_SHIFT)),
        Mode::Legacy => legacy::walk(&mut walk),
        Mode::Pae => pae::walk(&mut walk),
        Mode::Long | Mode::FiveLevel => {
            let five_level = addressing.mode() == Mode::FiveLevel;
            if !addressing.canonical(linear) {
                return Err(MemoryError::NonCanonical { linear }.into());
            }
            long::walk(&mut walk, five_level)
        }
    }
}

/// A single translation keeps its access context through all paging levels.
struct Walk<'a, T> {
    tables: &'a T,
    addressing: &'a Addressing,
    linear: u64,
    access: Option<Access>,
    update: bool,
    /// Whether the access is a supervisor shadow-stack access to the second
    /// set of page tables, which only a page marked for one permits.
    shadow_stack: bool,
    permissions: Permissions,
}

impl<T: Tables> Walk<'_, T> {
    fn entry64(&self, table: u64, index: u64) -> Result<u64, WalkError> {
        let entry = self
            .tables
            .read64(PhysAddr::new_truncate(table + index * 8))?;
        self.present(entry)?;
        Ok(entry)
    }

    fn entry32(&self, table: u64, index: u64) -> Result<u32, WalkError> {
        let entry = self
            .tables
            .read32(PhysAddr::new_truncate(table + index * 4))?;
        self.present(u64::from(entry))?;
        Ok(entry)
    }

    fn present(&self, entry: u64) -> Result<(), WalkError> {
        if entry & PRESENT == 0 {
            return Err(self
                .access
                .map_or(
                    MemoryError::Untranslated {
                        linear: self.linear,
                    },
                    |access| {
                        fault(
                            self.addressing,
                            self.linear,
                            access,
                            PageFaultErrorCode::empty(),
                        )
                    },
                )
                .into());
        }
        Ok(())
    }

    fn reserved(&self, entry: u64, mask: u64) -> Result<(), WalkError> {
        if let Some(access) = self.access
            && entry & mask != 0
        {
            return Err(fault(self.addressing, self.linear, access, PROTECTION | RESERVED).into());
        }
        Ok(())
    }

    /// Validates a regular PAE/long-mode entry. Legacy PAE pointers have their
    /// own format and deliberately do not pass through this path.
    fn check64(&self, entry: u64, shift: u32, leaf: bool) -> Result<(), WalkError> {
        const NX: u64 = 1 << 63;
        const GLOBAL: u64 = 1 << 8;
        const HIGH: u64 = 0x7FF0_0000_0000_0000;
        let mut reserved = ADDRESS & !self.physical_mask();
        if !self.addressing.no_execute_enabled() {
            reserved |= NX;
        }
        if self.addressing.mode() == Mode::Pae {
            reserved |= HIGH;
        }
        if shift > 30 {
            // AMD reserves both bits 7 and 8 in PML4 and PML5 entries.
            reserved |= LARGE | GLOBAL;
        } else if shift == 30 && !self.addressing.gib_pages {
            reserved |= LARGE;
        }
        if leaf && shift != PAGE_SHIFT {
            // Bit 12 is PAT in a large-page leaf; bits 13 through shift-1
            // are reserved rather than silently rounded out of its address.
            reserved |= ((1 << shift) - 1) & !((1 << 13) - 1);
        }
        self.reserved(entry, reserved)
    }

    fn physical_mask(&self) -> u64 {
        (1 << self.addressing.physical_bits) - 1
    }

    fn mark64(&self, table: u64, index: u64, entry: u64, leaf: bool) -> Result<(), WalkError> {
        let updated = entry | u64::from(self.update_bits(leaf));
        if updated != entry
            && !self
                .tables
                .replace64(PhysAddr::new_truncate(table + index * 8), entry, updated)?
        {
            return Err(WalkError::Retry);
        }
        Ok(())
    }

    fn mark32(&self, table: u64, index: u64, entry: u32, leaf: bool) -> Result<(), WalkError> {
        let updated = entry | self.update_bits(leaf);
        if updated != entry
            && !self
                .tables
                .replace32(PhysAddr::new_truncate(table + index * 4), entry, updated)?
        {
            return Err(WalkError::Retry);
        }
        Ok(())
    }

    fn update_bits(&self, leaf: bool) -> u32 {
        const ACCESSED: u32 = 1 << 5;
        const DIRTY: u32 = 1 << 6;
        if !self.update || self.access.is_none() {
            return 0;
        }
        ACCESSED
            | if leaf && self.access == Some(Access::Write) {
                DIRTY
            } else {
                0
            }
    }

    fn finish(&self, entry: u64, base: u64, shift: u32) -> Result<Mapped, WalkError> {
        if let Some(access) = self.access {
            if self.shadow_stack && !self.permissions.shadow_stack_page(entry) {
                return Err(fault(self.addressing, self.linear, access, PROTECTION).into());
            }
            self.permissions
                .check(self.addressing, self.linear, access, entry)?;
        }
        Ok(region(base, self.linear, shift))
    }
}

/// Entry replacement restarts the complete walk; it is never a guest fault.
#[derive(Debug)]
enum WalkError {
    Memory(MemoryError),
    Retry,
}

impl From<MemoryError> for WalkError {
    fn from(error: MemoryError) -> Self {
        Self::Memory(error)
    }
}

const PRESENT: u64 = 1;
const LARGE: u64 = 1 << 7;
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;
const PAGE_SHIFT: u32 = 12;

fn region(base: u64, linear: u64, shift: u32) -> Mapped {
    let size = 1 << shift;
    let offset = linear & (size - 1);
    Mapped {
        gpa: PhysAddr::new_truncate((base & !(size - 1)) | offset),
        span: size - offset,
    }
}

const fn index9(linear: u64, shift: u32) -> u64 {
    (linear >> shift) & 0x1FF
}

const fn index10(linear: u64, shift: u32) -> u64 {
    (linear >> shift) & 0x3FF
}
