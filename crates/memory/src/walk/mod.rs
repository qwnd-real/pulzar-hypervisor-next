//! Guest page walks with optional architectural permission checking.
//!
//! Introspection finds mappings without claiming an instruction access
//! occurred. Guest accesses check every entry before using its address,
//! accumulate rights, and preserve the original linear address and access in
//! page-fault reports.

mod legacy;
mod long;
mod pae;
mod tables;

#[cfg(test)]
mod tests;

use x86_64::{PhysAddr, structures::idt::PageFaultErrorCode};

use self::tables::Tables;
use crate::{
    Access, Addressing, MemoryError, Mode, Physical,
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

/// Walks through nested-backed tables with optional guest access checks.
pub(crate) fn walk(
    physical: Physical<'_>,
    addressing: &Addressing,
    linear: u64,
    access: Option<Access>,
) -> Result<Mapped, MemoryError> {
    walk_tables(&physical, addressing, linear, access)
}

fn walk_tables(
    tables: &impl Tables,
    addressing: &Addressing,
    linear: u64,
    access: Option<Access>,
) -> Result<Mapped, MemoryError> {
    let mut walk = Walk {
        tables,
        addressing,
        linear,
        access,
        permissions: Permissions::new(),
    };
    match addressing.mode() {
        Mode::Unpaged => Ok(region(linear, linear, PAGE_SHIFT)),
        Mode::Legacy => legacy::walk(&mut walk),
        Mode::Pae => pae::walk(&mut walk),
        Mode::Long | Mode::FiveLevel => {
            let five_level = addressing.mode() == Mode::FiveLevel;
            if !addressing.canonical(linear) {
                return Err(MemoryError::NonCanonical { linear });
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
    permissions: Permissions,
}

impl<T: Tables> Walk<'_, T> {
    fn entry64(&self, table: u64, index: u64) -> Result<u64, MemoryError> {
        let entry = self
            .tables
            .read64(PhysAddr::new_truncate(table + index * 8))?;
        self.present(entry)?;
        Ok(entry)
    }

    fn entry32(&self, table: u64, index: u64) -> Result<u32, MemoryError> {
        let entry = self
            .tables
            .read32(PhysAddr::new_truncate(table + index * 4))?;
        self.present(u64::from(entry))?;
        Ok(entry)
    }

    fn present(&self, entry: u64) -> Result<(), MemoryError> {
        if entry & PRESENT == 0 {
            return Err(self.access.map_or(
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
            ));
        }
        Ok(())
    }

    fn reserved(&self, entry: u64, mask: u64) -> Result<(), MemoryError> {
        if let Some(access) = self.access
            && entry & mask != 0
        {
            return Err(fault(
                self.addressing,
                self.linear,
                access,
                PROTECTION | RESERVED,
            ));
        }
        Ok(())
    }

    /// Validates a regular PAE/long-mode entry. Legacy PAE pointers have their
    /// own format and deliberately do not pass through this path.
    fn check64(&self, entry: u64, shift: u32, leaf: bool) -> Result<(), MemoryError> {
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

    fn finish(&self, entry: u64, base: u64, shift: u32) -> Result<Mapped, MemoryError> {
        if let Some(access) = self.access {
            self.permissions
                .check(self.addressing, self.linear, access, entry)?;
        }
        Ok(region(base, self.linear, shift))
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
