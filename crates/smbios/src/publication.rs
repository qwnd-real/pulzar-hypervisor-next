//! Combines independently validated table views into one physical edit set.
//!
//! Duplicate views share a write. Overlapping views must agree on both the
//! original bytes and their replacements before any caller publishes edits.

use alloc::vec::Vec;

use thiserror::Error;
use x86_64::PhysAddr;

use crate::{Edit, EditPlan};

/// A validated replacement at an absolute table-memory address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    address: PhysAddr,
    edit: Edit,
}

impl Replacement {
    /// The first byte to replace in the guest's physical memory.
    #[must_use]
    pub const fn address(&self) -> PhysAddr {
        self.address
    }

    /// The bytes that must still occupy this address before publication.
    #[must_use]
    pub fn original(&self) -> &[u8] {
        self.edit.original()
    }

    /// The equal-length bytes to publish.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.edit.replacement()
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.address.as_u64() < other.address.as_u64() + other.bytes().len() as u64
            && other.address.as_u64() < self.address.as_u64() + self.bytes().len() as u64
    }

    fn agrees(&self, other: &Self) -> bool {
        self.address == other.address
            && self.original() == other.original()
            && self.bytes() == other.bytes()
    }
}

/// All writes for a set of firmware table views, prepared without mutation.
#[derive(Debug, Default)]
pub struct Publication {
    replacements: Vec<Replacement>,
}

impl Publication {
    /// Adds one complete table plan after checking it against every other view.
    ///
    /// Failure leaves the previously prepared set unchanged.
    ///
    /// # Errors
    ///
    /// Rejects address overflow and overlapping views that disagree on an edit.
    pub fn add(&mut self, table: PhysAddr, plan: &EditPlan) -> Result<(), PublicationError> {
        let additions = plan
            .edits()
            .iter()
            .map(|edit| {
                let address = table
                    .as_u64()
                    .checked_add(edit.at() as u64)
                    .and_then(|at| PhysAddr::try_new(at).ok())
                    .ok_or(PublicationError::Address)?;
                let last = address
                    .as_u64()
                    .checked_add(edit.replacement().len() as u64);
                if last.and_then(|at| PhysAddr::try_new(at).ok()).is_none() {
                    return Err(PublicationError::Address);
                }
                Ok(Replacement {
                    address,
                    edit: edit.clone(),
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        for addition in &additions {
            if self
                .replacements
                .iter()
                .any(|old| old.overlaps(addition) && !old.agrees(addition))
            {
                return Err(PublicationError::Conflict {
                    address: addition.address,
                });
            }
        }
        for addition in additions {
            if !self.replacements.iter().any(|old| old.agrees(&addition)) {
                self.replacements.push(addition);
            }
        }
        Ok(())
    }

    /// The unique physical writes, in table-discovery order.
    #[must_use]
    pub fn replacements(&self) -> &[Replacement] {
        &self.replacements
    }
}

/// Why separate table views cannot be published as one identity.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum PublicationError {
    /// A table edit extends beyond the physical address space.
    #[error("a table edit exceeds the physical address space")]
    Address,
    /// Two table views describe overlapping edits with different contents.
    #[error("table views disagree on an edit at {address:?}")]
    Conflict {
        /// The first byte of the conflicting edit.
        address: PhysAddr,
    },
}

#[cfg(test)]
mod tests {
    //! Independent table-view agreement and preparation failure atomicity.

    use x86_64::PhysAddr;

    use super::{Publication, PublicationError};
    use crate::{Edit, EditPlan};

    fn plan(offset: usize, replacement: &[u8]) -> EditPlan {
        let mut edits = heapless::Vec::new();
        edits
            .push(Edit::from_bytes(offset, b"ORIGINAL", replacement).unwrap())
            .unwrap();
        EditPlan::new(edits, offset + 8)
    }

    #[test]
    fn duplicate_views_publish_once_even_with_different_table_bases() {
        let mut publication = Publication::default();
        publication
            .add(PhysAddr::new(0x1003), &plan(5, b"REPLACED"))
            .unwrap();
        publication
            .add(PhysAddr::new(0x1000), &plan(8, b"REPLACED"))
            .unwrap();
        assert_eq!(publication.replacements().len(), 1);
        assert_eq!(
            publication.replacements()[0].address(),
            PhysAddr::new(0x1008)
        );
    }

    #[test]
    fn conflicting_views_and_partial_overlaps_leave_preparation_unchanged() {
        let mut publication = Publication::default();
        publication
            .add(PhysAddr::new(0x1000), &plan(0, b"REPLACED"))
            .unwrap();
        let before = publication.replacements().to_vec();
        for (base, bytes) in [(0x1000, b"DIFFDATA"), (0x1004, b"REPLACED")] {
            assert!(matches!(
                publication.add(PhysAddr::new(base), &plan(0, bytes)),
                Err(PublicationError::Conflict { .. })
            ));
            assert_eq!(publication.replacements(), before);
        }
    }

    #[test]
    fn overflowing_edit_does_not_publish_a_valid_prefix() {
        let mut publication = Publication::default();
        assert_eq!(
            publication.add(PhysAddr::new((1 << 52) - 4), &plan(0, b"REPLACED")),
            Err(PublicationError::Address)
        );
        assert!(publication.replacements().is_empty());
    }
}
