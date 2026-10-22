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

use core::ops::Range;

use npt::{Npt, Outcome, nested::Composer};
use paging::{DirectMap, PagingError};
use svm::exit::NestedPageFault;
use x86_64::PhysAddr;

use crate::{
    MemoryError, as_u64,
    line::{Line, WORD},
    reachable,
};

/// A guest's physical memory.
#[derive(Clone, Copy, Debug)]
pub struct Physical<'a> {
    npt: &'a Npt,
    window: DirectMap,
    generated_writes: Option<&'a Composer>,
}

impl<'a> Physical<'a> {
    /// The physical memory of the guest those tables describe, reached through
    /// that window.
    #[must_use]
    pub const fn new(npt: &'a Npt, window: DirectMap) -> Self {
        Self {
            npt,
            window,
            generated_writes: None,
        }
    }

    /// Reports generated instruction writes to the nested-table composer.
    ///
    /// Each report follows the store and release of the NPT map guard.
    /// `Composer::written` fences against concurrent leaf installation, so a
    /// composer either sees the new bytes or has its old derived entry removed
    /// before the emulated instruction retires. Hardware cached translations
    /// retain the same guest flush obligations as ordinary watched stores.
    #[must_use]
    pub const fn observe_generated_writes(mut self, composer: Option<&'a Composer>) -> Self {
        self.generated_writes = composer;
        self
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
        self.write_piecewise(gpa, from)
    }

    /// Copies `from.len()` bytes into guest physical memory piece by piece,
    /// without first checking that all of them can be written.
    ///
    /// What [`Physical::write`] does after its check, for a caller that has
    /// made the check itself or has no use for it: each piece's current
    /// translation is still checked before it is written, so a refusal after
    /// an already-written prefix is [`MemoryError::PartialWrite`], and
    /// [`Written::Discarded`] still means that no byte was stored.
    ///
    /// # Errors
    ///
    /// As [`Physical::read`].
    pub fn write_piecewise(&self, gpa: PhysAddr, from: &[u8]) -> Result<Written, MemoryError> {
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

    /// Holds an operand's RAM backing before consuming its generated value.
    /// The generator must not acquire or modify these nested mappings.
    pub(crate) fn write_generated<const N: usize>(
        &self,
        addresses: [PhysAddr; N],
        generate: impl FnOnce() -> [u8; N],
    ) -> Result<Written, MemoryError> {
        if N == 0 {
            return Ok(Written::Committed);
        }
        let written = self.npt.with_translations(
            addresses,
            |translations| -> Result<Written, MemoryError> {
                let mut backing = addresses;
                for ((address, there), target) in
                    addresses.iter().zip(translations).zip(&mut backing)
                {
                    let there = there.ok_or(MemoryError::Undescribed {
                        gpa: address.as_u64(),
                    })?;
                    if !there.writable {
                        return Ok(Written::Discarded);
                    }
                    self.ram_span(*address, there)?;
                    self.window.reach(there.spa, 1)?;
                    *target = there.spa;
                }
                let value = generate();
                let mut start = 0;
                while start < N {
                    let mut end = start + 1;
                    while end < N && backing[end].as_u64() == backing[end - 1].as_u64() + 1 {
                        end += 1;
                    }
                    // SAFETY: every byte was verified as writable guest RAM, the
                    // NPT read guard prevents revoking or reusing its backing, and
                    // the adopted direct map is permanent. The source is a private
                    // stack buffer; foreign guest memory has no Rust references.
                    unsafe { self.window.write(backing[start], &value[start..end]) }?;
                    start = end;
                }
                Ok(Written::Committed)
            },
        )??;
        if written == Written::Committed
            && let Some(composer) = self.generated_writes
        {
            // Composer notification can change tracking and acquire the map
            // exclusively, so it must follow release of the read guard above.
            generated_spans(&addresses, |page, bytes| {
                let _ = composer.written(self.npt, page, bytes);
            });
        }
        Ok(written)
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

    /// Whether the guest's page at `page` is ordinary memory of its own at
    /// that very address — and if so, whether the guest may write it — or
    /// `None` for a page that is anything else: the hypervisor's memory the
    /// guest sees as zeroes, a device, a page given to the guest over a frame
    /// of its own, or nothing at all.
    ///
    /// A page nothing describes yet is described first, the way the guest
    /// reading it would describe it.
    ///
    /// # Errors
    ///
    /// [`MemoryError::Npt`] if the nested tables could not be walked or
    /// described, or [`MemoryError::Paging`] if the hypervisor's own could
    /// not be asked.
    pub fn own(&self, page: PhysAddr) -> Result<Option<bool>, MemoryError> {
        let there = match self.translate(page) {
            Err(MemoryError::Undescribed { .. }) => match self.npt.fault(page, read())? {
                Outcome::Filled => self.translate(page),
                _ => return Ok(None),
            },
            translated => translated,
        };
        let there = match there {
            Ok(there) if there.spa == page => there,
            Ok(_) | Err(MemoryError::Undescribed { .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        match self.ram_span(page, there) {
            Ok(_) => Ok(Some(there.writable)),
            Err(MemoryError::NonRam { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The line of the machine's memory a store to `gpa` lands in, `bytes`
    /// wide and aligned to its width, for a monitor to watch — or `None` where
    /// that is not RAM a store from anywhere would reach: something other than
    /// the hardware answers for the address, the direct map reaches no RAM
    /// there, or `bytes` is not a power of two between a word and a page.
    ///
    /// A page nothing describes yet is described first, the way the guest
    /// reading it would describe it. The hypervisor's own memory, which the
    /// guest sees as one shared page of zeroes, is a line like any other: the
    /// guest watching it waits for a store nothing makes, as it would wait on
    /// a page of zeroes nothing writes.
    ///
    /// # Errors
    ///
    /// [`MemoryError::Npt`] if the nested tables could not be walked or
    /// described, or [`MemoryError::Paging`] if the hypervisor's own could
    /// not be asked.
    pub fn line(&self, gpa: PhysAddr, bytes: u64) -> Result<Option<Line>, MemoryError> {
        if !bytes.is_power_of_two() || !(WORD..=u64::from(PAGE_MASK) + 1).contains(&bytes) {
            return Ok(None);
        }
        let start = gpa.align_down(bytes);
        if self.region(start).is_some() {
            return Ok(None);
        }
        let there = match self.translate(start) {
            Err(MemoryError::Undescribed { .. }) => match self.npt.fault(start, read())? {
                Outcome::Filled => self.translate(start),
                _ => return Ok(None),
            },
            translated => translated,
        };
        let there = match there {
            Ok(there) => there,
            Err(MemoryError::Undescribed { .. }) => return Ok(None),
            Err(error) => return Err(error),
        };
        // A line never crosses a page, being aligned to its own width and no
        // wider than one, so the span the proof gives covers all of it or
        // none of it.
        match self.ram_span(start, there) {
            Ok(span) if span >= bytes => {}
            Ok(_) | Err(MemoryError::NonRam { .. }) => return Ok(None),
            Err(error) => return Err(error),
        }
        Ok(Some(Line::proven(
            self.window.reach(there.spa, bytes)?,
            bytes,
        )))
    }

    /// The window the guest's memory is reached through.
    pub(crate) const fn window(&self) -> DirectMap {
        self.window
    }

    /// How many times the description of the guest's memory has been made
    /// stricter, which is how long something found about it can be believed.
    pub(crate) fn epoch(&self) -> u64 {
        self.npt.epoch()
    }

    /// Reads a naturally aligned guest page-table entry without tearing.
    pub(crate) fn table32(&self, gpa: PhysAddr) -> Result<u32, MemoryError> {
        let spa = self.table_address::<u32>(gpa, false)?;
        let mut bytes = [0; size_of::<u32>()];
        // SAFETY: the validated entry is aligned, readable guest RAM, with no
        // incompatible Rust reference. The direct-map load forms no writable
        // reference and accepts foreign updates with overlapping access widths.
        unsafe { self.window.read(spa, &mut bytes) }?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// Reads a naturally aligned guest page-table entry without tearing.
    pub(crate) fn table64(&self, gpa: PhysAddr) -> Result<u64, MemoryError> {
        let spa = self.table_address::<u64>(gpa, false)?;
        let mut bytes = [0; size_of::<u64>()];
        // SAFETY: the complete aligned entry is readable foreign guest RAM,
        // with no incompatible Rust reference, as for `table32`.
        unsafe { self.window.read(spa, &mut bytes) }?;
        Ok(u64::from_le_bytes(bytes))
    }

    /// Changes an entry only if it still describes the translation just
    /// checked.
    pub(crate) fn replace32(&self, gpa: PhysAddr, old: u32, new: u32) -> Result<bool, MemoryError> {
        let spa = self.table_address::<u32>(gpa, true)?;
        // SAFETY: the aligned guest RAM is writable through nested paging and
        // its direct-map alias. Read-only host image pages remain protected by
        // the NPT; guest-owned pages and writable sinks keep writable aliases.
        // No ordinary Rust access aliases these foreign bytes.
        Ok(unsafe { self.window.replace32(spa, old, new) }?)
    }

    /// Changes an entry only if it still describes the translation just
    /// checked.
    pub(crate) fn replace64(&self, gpa: PhysAddr, old: u64, new: u64) -> Result<bool, MemoryError> {
        let spa = self.table_address::<u64>(gpa, true)?;
        // SAFETY: this is aligned foreign guest RAM with writable NPT and host
        // mappings, under the same protection invariant as `replace32`.
        Ok(unsafe { self.window.replace64(spa, old, new) }?)
    }

    fn table_address<T>(&self, gpa: PhysAddr, write: bool) -> Result<PhysAddr, MemoryError> {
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
        self.window.ptr::<T>(there.spa)?;
        Ok(there.spa)
    }

    /// The direct map is built only over firmware-described RAM. Checking its
    /// actual host mapping distinguishes backing memory from numeric holes and
    /// passthrough apertures, even if an identity NPT entry already exists.
    ///
    /// The mapping is read without the address space's lock, which the direct
    /// map does not need: no entry of it comes or goes once it is adopted. So a
    /// guest's memory is reached without waiting for any processor's mapping
    /// work, from an interrupt handler too.
    fn ram_span(&self, gpa: PhysAddr, there: npt::Translation) -> Result<u64, MemoryError> {
        proven_span(self.window, gpa, there)
    }
}

/// How many bytes from `there`, at most to the end of its page, are RAM the
/// direct map reaches.
///
/// The mapping is read without the address space's lock, which the direct
/// map does not need: no entry of it comes or goes once it is adopted.
///
/// # Errors
///
/// [`MemoryError::NonRam`] where the page has no RAM mapping in `window`.
pub(crate) fn proven_span(
    window: DirectMap,
    gpa: PhysAddr,
    there: npt::Translation,
) -> Result<u64, MemoryError> {
    checked_ram_span(window, gpa, there, |virt| {
        let walk = paging::direct_walk().ok_or(PagingError::NotAdopted)?;
        if walk.direct_map() != window {
            return Ok(None);
        }
        walk.translate(virt)
    })
}

/// Coalesces consecutive operand bytes without crossing a watched page.
fn generated_spans(addresses: &[PhysAddr], mut report: impl FnMut(PhysAddr, Range<u16>)) {
    let mut rest = addresses;
    while let Some((&first, tail)) = rest.split_first() {
        let page = first.align_down(u64::from(PAGE_MASK) + 1);
        let start = page_offset(first);
        let mut end = start + 1;
        let mut count = 0;
        for &next in tail {
            if end > PAGE_MASK || next != page + u64::from(end) {
                break;
            }
            end += 1;
            count += 1;
        }
        report(page, start..end);
        rest = &tail[count..];
    }
}

/// The architectural offset within a four-kibibyte watched page.
fn page_offset(address: PhysAddr) -> u16 {
    let [low, high, ..] = address.as_u64().to_le_bytes();
    u16::from_le_bytes([low, high]) & PAGE_MASK
}

/// Low address bits within one four-kibibyte page.
const PAGE_MASK: u16 = 0x0fff;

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

/// A read of a guest's memory, as the nested tables are told of one when it
/// has to be described.
fn read() -> NestedPageFault {
    NestedPageFault::new().with_final_address(true)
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
    fn generated_writes_report_exact_ranges_of_scattered_pages() {
        let addresses = [0x1ffe, 0x1fff, 0x5000, 0x5001].map(PhysAddr::new);
        let expected = [
            (PhysAddr::new(0x1000), 0xffe..0x1000),
            (PhysAddr::new(0x5000), 0..2),
        ];
        let mut count = 0;
        generated_spans(&addresses, |page, bytes| {
            assert_eq!((page, bytes), expected[count]);
            count += 1;
        });
        assert_eq!(count, expected.len());
    }

    #[test]
    fn generated_write_reports_never_merge_reordered_or_repeated_bytes() {
        let addresses = [0x2002, 0x2001, 0x2001, 0x2000].map(PhysAddr::new);
        let expected = [2..3, 1..2, 1..2, 0..1];
        let mut count = 0;
        generated_spans(&addresses, |page, bytes| {
            assert_eq!(page, PhysAddr::new(0x2000));
            assert_eq!(bytes, expected[count]);
            count += 1;
        });
        assert_eq!(count, expected.len());
        generated_spans(&[], |_, _| panic!("an empty operand reports no write"));
    }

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
