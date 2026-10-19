//! Prepares all DIMM table views before publishing any replacement byte.
//!
//! Existing carried pages retain earlier system-identity edits. New backing
//! pages initially contain exactly the current guest-visible bytes. Only the
//! final infallible copy publishes DIMM edits, after controller interception is
//! ready and while no guest or application processor has run.

use alloc::{vec, vec::Vec};
use core::ptr::{self, NonNull};

use dimm::identity::{Identities, IdentityError};
use handoff::Handoff;
use npt::Change;
use paging::{AddressSpace, DirectMap, PagingError, as_usize, chunk};
use partition::{Partition, PartitionError};
use smbios::{ENTRY_BYTES, Publication, PublicationError, SmbiosError, v2_entry, v3_entry};
use thiserror::Error;
use x86_64::PhysAddr;

use super::{Encoding, PAGE, read_span};

/// Preflighted copies into owned table backing, awaiting controller activation.
pub struct MemoryPublication {
    pages: Vec<PreparedPage>,
    change: Change,
}

impl MemoryPublication {
    /// Validates every table view and stages unchanged writable backing pages.
    ///
    /// This must run during BSP bring-up after the host's last firmware-table
    /// access and before any guest entry. Preparation failure leaves all DIMM
    /// serial bytes unchanged, including pages already carried by this attempt.
    ///
    /// # Errors
    ///
    /// Reports malformed or contradictory tables, incomplete identity binding,
    /// inaccessible memory, or failure to allocate and describe a backing page.
    pub fn prepare(
        space: &mut AddressSpace,
        partition: &Partition,
        handoff: &Handoff,
        identities: &Identities<'_>,
    ) -> Result<Self, MemoryError> {
        let publication = table_edits(space, partition, handoff, identities)?;
        let pages = plan_pages(space, partition, &publication)?;
        let mut prepared = Vec::with_capacity(pages.len());
        let mut change = Change::None;
        for page in pages {
            let (destination, owed) = stage_page(space, partition, &page)?;
            prepared.push(PreparedPage {
                destination,
                replacement: page.replacement,
            });
            change = change.and(owed);
        }
        Ok(Self {
            pages: prepared,
            change,
        })
    }

    /// The translation barrier owed before the guest can use the staged pages.
    pub const fn change(&self) -> Change {
        self.change
    }

    /// Publishes every prepared DIMM byte after all fallible setup has
    /// finished.
    ///
    /// Called only during BSP bring-up, before any guest entry or AP startup.
    /// Every destination is an owned, mapped frame whose lifetime belongs to
    /// the partition. Dropping an uncommitted publication leaves it unchanged.
    pub fn commit(self) {
        for page in self.pages {
            // SAFETY: staging validated a complete chunk frame and transferred
            // its lifetime to the partition. No guest, AP, or host table writer
            // can run between prepare and commit. The source is a distinct heap
            // allocation and no reference aliases the destination frame.
            unsafe {
                ptr::copy_nonoverlapping(
                    page.replacement.as_ptr(),
                    page.destination.as_ptr(),
                    page.replacement.len(),
                );
            }
        }
    }
}

/// Why the DIMM table publication must remain inactive.
#[derive(Debug, Error)]
pub enum MemoryError {
    /// Firmware has no table view in which to bind the physical modules.
    #[error("firmware published no SMBIOS table")]
    Missing,
    /// An entry point or table cannot be read.
    #[error(transparent)]
    Read(#[from] super::Error),
    /// The complete memory-device inventory could not be validated.
    #[error(transparent)]
    Table(#[from] SmbiosError),
    /// The table's records could not be bound to all physical modules.
    #[error(transparent)]
    Identity(#[from] IdentityError),
    /// Two physical table views disagree on a serial edit.
    #[error(transparent)]
    Views(#[from] PublicationError),
    /// A backing page cannot be allocated or mapped.
    #[error(transparent)]
    Paging(#[from] PagingError),
    /// The partition refused a backing page.
    #[error(transparent)]
    Partition(#[from] PartitionError),
    /// Firmware changed a serial between validation and page staging.
    #[error("SMBIOS memory changed during DIMM preparation")]
    Changed,
    /// A pre-existing page does not refer to owned chunk memory.
    #[error("SMBIOS backing is outside the owned memory chunk")]
    ForeignBacking,
}

struct PlannedPage {
    guest: PhysAddr,
    original: Vec<u8>,
    replacement: Vec<u8>,
}

struct PreparedPage {
    destination: NonNull<u8>,
    replacement: Vec<u8>,
}

fn table_edits(
    space: &mut AddressSpace,
    partition: &Partition,
    handoff: &Handoff,
    identities: &Identities<'_>,
) -> Result<Publication, MemoryError> {
    let map = space.direct_map();
    let mut publication = Publication::default();
    let mut count = 0;
    for (encoding, address) in [
        (Encoding::Three, handoff.smbios3_entry),
        (Encoding::Legacy, handoff.smbios_entry),
    ] {
        if address == 0 {
            continue;
        }
        let entry = PhysAddr::try_new(address).map_err(|_| SmbiosError::BadEntryPoint {
            entry_point: address,
        })?;
        let mut record = [0; ENTRY_BYTES];
        guest_span(space, map, partition, entry, &mut record)?;
        let table = match encoding {
            Encoding::Three => v3_entry(&record, entry)?,
            Encoding::Legacy => v2_entry(&record, entry)?,
        };
        let mut bytes = vec![0; table.limit()];
        guest_span(space, map, partition, table.table(), &mut bytes)?;
        let devices = table.memory_devices(&bytes)?;
        let bindings = identities.bind(&devices)?;
        let edits = bindings
            .iter()
            .map(dimm::identity::MemoryBinding::edit)
            .collect::<Vec<_>>();
        let plan = table.memory_serial_edits(&bytes, &edits)?;
        publication.add(table.table(), &plan)?;
        count += 1;
    }
    if count == 0 {
        return Err(MemoryError::Missing);
    }
    Ok(publication)
}

fn plan_pages(
    space: &mut AddressSpace,
    partition: &Partition,
    publication: &Publication,
) -> Result<Vec<PlannedPage>, MemoryError> {
    let map = space.direct_map();
    let mut pages: Vec<PlannedPage> = Vec::new();
    for edit in publication.replacements() {
        let mut offset = 0;
        while offset < edit.bytes().len() {
            let address = edit.address() + offset as u64;
            let guest = address.align_down(chunk::FRAME_SIZE);
            let within = as_usize(address.as_u64() % chunk::FRAME_SIZE);
            let length = (PAGE - within).min(edit.bytes().len() - offset);
            let index = if let Some(index) = pages.iter().position(|page| page.guest == guest) {
                index
            } else {
                let mut original = vec![0; PAGE];
                guest_span(space, map, partition, guest, &mut original)?;
                pages.push(PlannedPage {
                    guest,
                    replacement: original.clone(),
                    original,
                });
                pages.len() - 1
            };
            let page = &mut pages[index];
            let target = within..within + length;
            let source = offset..offset + length;
            if page.original[target.clone()] != edit.original()[source.clone()] {
                return Err(MemoryError::Changed);
            }
            page.replacement[target].copy_from_slice(&edit.bytes()[source]);
            offset += length;
        }
    }
    Ok(pages)
}

fn stage_page(
    space: &mut AddressSpace,
    partition: &Partition,
    page: &PlannedPage,
) -> Result<(NonNull<u8>, Change), MemoryError> {
    let map = space.direct_map();
    if let Some(backing) = partition.backing(page.guest) {
        let first = space.frames().chunk_base().as_u64();
        if !(first..first + chunk::CHUNK_SIZE).contains(&backing.as_u64()) {
            return Err(MemoryError::ForeignBacking);
        }
        return Ok((map.bytes_ptr(backing, PAGE)?, Change::None));
    }
    let frame = space.frames().allocate(0)?;
    let address = frame.start_address();
    let destination = match map.bytes_ptr::<u8>(address, PAGE) {
        Ok(destination) => destination,
        Err(error) => {
            space.frames().release(frame, 0)?;
            return Err(error.into());
        }
    };
    // SAFETY: the fresh frame is exclusive chunk RAM, reached by the direct
    // map for a complete page. Its source is a distinct heap allocation; no
    // guest or host reader can reach the frame before backing publishes it.
    unsafe { ptr::copy_nonoverlapping(page.original.as_ptr(), destination.as_ptr(), PAGE) };
    match partition.back(space, page.guest, address) {
        Ok(change) => Ok((destination, change)),
        Err(error) => {
            // A failed table fill may already have recorded ownership. That
            // frame still supplies unchanged bytes on a later lazy NPT fill.
            if partition.backing(page.guest) != Some(address) {
                space.frames().release(frame, 0)?;
            }
            Err(error.into())
        }
    }
}

fn guest_span(
    space: &mut AddressSpace,
    map: DirectMap,
    partition: &Partition,
    start: PhysAddr,
    into: &mut [u8],
) -> Result<(), MemoryError> {
    let mut offset = 0;
    while offset < into.len() {
        let address = start
            .as_u64()
            .checked_add(offset as u64)
            .and_then(|at| PhysAddr::try_new(at).ok())
            .ok_or(PublicationError::Address)?;
        let within = as_usize(address.as_u64() % chunk::FRAME_SIZE);
        let length = (PAGE - within).min(into.len() - offset);
        let physical = partition.backing(address).unwrap_or(address);
        read_span(space, map, physical, &mut into[offset..offset + length])?;
        offset += length;
    }
    Ok(())
}
