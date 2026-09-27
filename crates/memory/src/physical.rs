//! A guest's physical memory.
//!
//! The lower of the two views: an address the guest believes is physical,
//! translated by the nested tables and reached through the window onto physical
//! memory. Everything above it — the guest's own page tables, and whatever
//! computed the address in the first place — ends up here.
//!
//! Each copied piece stops at a direct-map page boundary. Nested translation
//! alone does not establish that the next host page contains RAM: even a large
//! identity mapping can include a physical hole. Every piece therefore proves
//! its host mapping before forming a pointer.

use core::{
    ptr::NonNull,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};

use npt::Npt;
use paging::{DirectMap, PagingError};
use x86_64::PhysAddr;

use crate::{MemoryError, as_u64, reachable};

/// A guest's physical memory.
#[derive(Clone, Copy, Debug)]
pub struct Physical<'a> {
    npt: &'a Npt,
    window: DirectMap,
}

impl<'a> Physical<'a> {
    /// The physical memory of the guest those tables describe, reached through
    /// that window.
    #[must_use]
    pub const fn new(npt: &'a Npt, window: DirectMap) -> Self {
        Self { npt, window }
    }

    /// Where a guest physical address really is, and how far the same entry
    /// reaches past it.
    ///
    /// # Errors
    ///
    /// [`MemoryError::Undescribed`] if nothing describes the address yet, or
    /// [`MemoryError::Npt`] if the tables themselves could not be walked.
    pub fn translate(&self, gpa: PhysAddr) -> Result<npt::Translation, MemoryError> {
        self.npt
            .translate(gpa)?
            .ok_or(MemoryError::Undescribed { gpa: gpa.as_u64() })
    }

    /// The region something other than the hardware answers for that a guest
    /// physical address is in, or `None` if the hardware answers for it.
    ///
    /// Not a question about memory, and here because this is the handle onto
    /// the tables that record it: an emulated access has to know which
    /// device answers for the address it lands on, and the tables are the
    /// one place where a region's name and its extent are kept.
    #[must_use]
    pub fn region(&self, gpa: PhysAddr) -> Option<npt::Answered> {
        self.npt.region(gpa)
    }

    /// Copies `into.len()` bytes of the guest's physical memory.
    ///
    /// # Errors
    ///
    /// [`MemoryError::Undescribed`] naming the first address of the range that
    /// nothing describes, [`MemoryError::Range`] if the range leaves the
    /// physical address space, or [`MemoryError::Paging`] if the window does
    /// not reach where the range translates to.
    pub fn read(&self, gpa: PhysAddr, into: &mut [u8]) -> Result<(), MemoryError> {
        let mut rest = into;
        let mut at = gpa.as_u64();
        while !rest.is_empty() {
            let current = address(gpa, at, as_u64(rest.len()))?;
            let there = self.translate(current)?;
            let span = self.ram_span(current, there)?;
            let (piece, tail) = rest.split_at_mut(reachable(span, rest.len()));
            // SAFETY: the address came from the nested tables, which describe a
            // guest's memory and the shared page of zeroes and nothing else — so
            // it cannot name anything the hypervisor holds a reference to, and
            // `piece` is a distinct borrow of the caller's buffer. `ram_span`
            // also proved this piece has a RAM mapping, excluding MMIO holes.
            unsafe { self.window.read(there.spa, piece) }?;
            at += as_u64(piece.len());
            rest = tail;
        }
        Ok(())
    }

    /// Copies `from.len()` bytes into guest physical memory, rejecting every
    /// piece whose current nested translation is not writable.
    ///
    /// # Why writability is checked before anything is written
    ///
    /// A range the guest may not write is not an error — it is the hypervisor's
    /// own memory, which the guest sees as zeroes and cannot change. The write
    /// simply does not happen, and saying so is the whole of the answer.
    ///
    /// The whole range is checked first, and each current translation is
    /// checked again before its backing address is written. If mappings
    /// change during the copy, a refusal after an already-written prefix
    /// returns [`MemoryError::PartialWrite`]. [`Written::Discarded`] always
    /// means that this call stored no bytes.
    ///
    /// # Errors
    ///
    /// As [`Physical::read`].
    pub fn write(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
        if !self.writable(gpa, from.len())? {
            return Ok(Written::Discarded);
        }
        let mut rest = from;
        let mut at = gpa.as_u64();
        while !rest.is_empty() {
            let current = address(gpa, at, as_u64(rest.len()))?;
            let there = self.translate(current)?;
            if !there.writable {
                return crate::discarded_after(from.len() - rest.len());
            }
            let span = self.ram_span(current, there)?;
            let (piece, tail) = rest.split_at(reachable(span, rest.len()));
            // SAFETY: as in `read`, and the range was just shown to be one the
            // nested tables let the guest write — so it is the guest's memory
            // rather than the shared page of zeroes standing in for ours. Its
            // direct-map membership was checked for this entire piece.
            unsafe { self.window.write(there.spa, piece) }?;
            at += as_u64(piece.len());
            rest = tail;
        }
        Ok(Written::Committed)
    }

    /// Whether every byte of a range is the guest's to write.
    ///
    /// What [`Physical::write`] asks itself before writing anything, exposed
    /// because the view above this one has to ask the same question of each
    /// piece a range breaks into before it commits to any of them.
    ///
    /// # Errors
    ///
    /// As [`Physical::translate`], for the first address of the range that
    /// nothing describes.
    pub fn writable(&self, gpa: PhysAddr, bytes: usize) -> Result<bool, MemoryError> {
        let mut left = as_u64(bytes);
        let mut at = gpa.as_u64();
        while left != 0 {
            let current = address(gpa, at, left)?;
            let there = self.translate(current)?;
            let span = self.ram_span(current, there)?;
            if !there.writable {
                return Ok(false);
            }
            let step = span.min(left);
            at += step;
            left -= step;
        }
        Ok(true)
    }

    /// Reads a naturally aligned guest page-table entry without tearing.
    pub(crate) fn table32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        let pointer = self.table_pointer::<u32>(gpa, false)?;
        // SAFETY: the pointer covers an aligned u32 in validated guest RAM.
        // No host Rust reference aliases it; the atomic reference is confined
        // to this access while guest processors may update the same entry.
        Ok(unsafe { AtomicU32::from_ptr(pointer.as_ptr()) }.load(Ordering::Acquire))
    }

    /// Reads a naturally aligned guest page-table entry without tearing.
    pub(crate) fn table64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        let pointer = self.table_pointer::<u64>(gpa, false)?;
        // SAFETY: the pointer covers an aligned u64 in validated guest RAM,
        // with the same guest ownership and reference lifetime as table32.
        Ok(unsafe { AtomicU64::from_ptr(pointer.as_ptr()) }.load(Ordering::Acquire))
    }

    /// Changes an entry only if it still describes the translation just
    /// checked.
    pub(crate) fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        let pointer = self.table_pointer::<u32>(gpa, true)?;
        // SAFETY: validated aligned guest RAM, writable through nested paging;
        // no host reference aliases the atomic entry during this operation.
        Ok(unsafe { AtomicU32::from_ptr(pointer.as_ptr()) }
            .compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire)
            .is_ok())
    }

    /// Changes an entry only if it still describes the translation just
    /// checked.
    pub(crate) fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        let pointer = self.table_pointer::<u64>(gpa, true)?;
        // SAFETY: validated aligned guest RAM, writable through nested paging;
        // no host reference aliases the atomic entry during this operation.
        Ok(unsafe { AtomicU64::from_ptr(pointer.as_ptr()) }
            .compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire)
            .is_ok())
    }

    fn table_pointer<T>(&self, gpa: PhysAddr, write: bool) -> Result<NonNull<T>, MemoryError> {
        let there = self.translate(gpa)?;
        let span = self.ram_span(gpa, there)?;
        if write && !there.writable {
            return Err(MemoryError::ReadOnlyPageTable { gpa: gpa.as_u64() });
        }
        if span < size_of::<T>() as u64 {
            return Err(MemoryError::Range {
                gpa: gpa.as_u64(),
                bytes: size_of::<T>() as u64,
            });
        }
        Ok(self.window.ptr(there.spa)?)
    }

    /// The direct map is built only over firmware-described RAM. Checking its
    /// actual host mapping distinguishes backing memory from numeric holes and
    /// passthrough apertures, even if an identity NPT entry already exists.
    fn ram_span(&self, gpa: PhysAddr, there: npt::Translation) -> Result<u64, MemoryError> {
        checked_ram_span(self.window, gpa, there, |virt| {
            paging::with(|space| {
                if space.direct_map() != self.window {
                    return Ok(None);
                }
                match space.translate(virt) {
                    Ok(physical) => Ok(Some(physical)),
                    Err(PagingError::NotMapped { .. }) => Ok(None),
                    Err(error) => Err(error),
                }
            })?
        })
    }
}

/// Validates a host mapping before a direct-map pointer is formed. The result
/// stops at a 4 KiB boundary because the adjacent page may be an unmapped hole.
fn checked_ram_span(
    window: DirectMap,
    gpa: PhysAddr,
    there: npt::Translation,
    lookup: impl FnOnce(x86_64::VirtAddr) -> Result<Option<PhysAddr>, PagingError>,
) -> Result<u64, MemoryError> {
    const PAGE: u64 = 4096;
    let non_ram = MemoryError::NonRam { gpa: gpa.as_u64() };
    let virt = window.virt(there.spa).ok_or(non_ram)?;
    if lookup(virt)? != Some(there.spa) {
        return Err(non_ram);
    }
    Ok(there.span.min(PAGE - (there.spa.as_u64() & (PAGE - 1))))
}

/// What became of a write to a guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// The bytes are in the guest's memory.
    Committed,
    /// Some of the range was not the guest's to write, so none of it was
    /// written. The guest's own view of that memory is unchanged, which for the
    /// pages that stand in for the hypervisor's own means it goes on reading
    /// zeroes.
    Discarded,
}

/// One address of a range, as a [`PhysAddr`].
///
/// `start` and `bytes` are carried only so that a range running off the end of
/// the physical address space is reported as the range it was rather than as
/// whichever byte of it first failed to exist.
fn address(start: PhysAddr, at: u64, bytes: u64) -> Result<PhysAddr, MemoryError> {
    PhysAddr::try_new(at).map_err(|_| MemoryError::Range {
        gpa: start.as_u64(),
        bytes,
    })
}

#[cfg(test)]
mod tests {
    //! The direct-map proof is checked before any host pointer is dereferenced.

    use x86_64::VirtAddr;

    use super::*;

    #[test]
    fn mapped_ram_is_clipped_before_a_possible_adjacent_hole() {
        let window = DirectMap::new(VirtAddr::new(0x1000_0000), 0x10_0000).expect("window");
        let gpa = PhysAddr::new(0x3FFC);
        let there = npt::Translation {
            spa: PhysAddr::new(0x5FFC),
            writable: true,
            span: 0x20_0000,
        };
        assert_eq!(
            checked_ram_span(window, gpa, there, |virt| {
                assert_eq!(virt.as_u64(), 0x1000_5FFC);
                Ok(Some(there.spa))
            }),
            Ok(4)
        );
    }

    #[test]
    fn an_identity_nested_mapping_does_not_prove_ram_membership() {
        let window = DirectMap::new(VirtAddr::new(0x1000_0000), 0x10_0000).expect("window");
        let gpa = PhysAddr::new(0x8000);
        let there = npt::Translation {
            spa: gpa,
            writable: true,
            span: 4096,
        };
        for host_mapping in [None, Some(PhysAddr::new(0x9000))] {
            assert_eq!(
                checked_ram_span(window, gpa, there, |_| Ok(host_mapping)),
                Err(MemoryError::NonRam { gpa: 0x8000 })
            );
        }
    }

    #[test]
    fn an_aperture_above_ram_is_rejected_before_a_host_lookup() {
        let window = DirectMap::new(VirtAddr::new(0x1000_0000), 0x10_0000).expect("window");
        let gpa = PhysAddr::new(0x1_0000_0000);
        let there = npt::Translation {
            spa: gpa,
            writable: true,
            span: 4096,
        };
        assert_eq!(
            checked_ram_span(window, gpa, there, |_| panic!("outside the numeric window")),
            Err(MemoryError::NonRam { gpa: gpa.as_u64() })
        );
    }
}
