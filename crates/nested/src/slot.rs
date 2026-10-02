//! The control blocks a guest's guests are run with, one for each control
//! block of the guest's own this processor has entered lately.
//!
//! The guest builds a control block for each guest of its own, and the
//! processor cannot be handed one: what it runs is a block this hypervisor
//! builds from the guest's. Those are kept here, a few per processor, each
//! remembering which block of the guest's it was last built from — because the
//! processor caches a block by its physical address, and a block that goes on
//! being built from the same block of the guest's is one whose cache stays
//! worth keeping. A guest that runs several guests on one of its processors
//! alternates between their blocks, and one cached block would be rebuilt from
//! nothing at every switch.
//!
//! # Where the guest's block is
//!
//! The guest names its block by an address it calls physical, which is looked
//! up once in the guest's memory: only ordinary memory of the guest's, which
//! it may read and write, can hold one. What the lookup found is kept with the
//! number of times the description of the guest's memory had been made
//! stricter, so that it is believed for exactly as long as nothing could have
//! made it false.

use memory::MemoryError;
use paging::{DirectMap, Frames};
use partition::Partition;
use svm::{CleanBits, PAGE_BYTES, Vmcb};
use vcpu::{AUXILIARY_BLOCKS, AuxiliarySlot, BlockId, Vcpu, VcpuError};
use x86_64::PhysAddr;

use crate::{NestedError, svm_insn::described};

/// How many blocks of the guest's this processor keeps a block of its own for.
pub const SLOTS: usize = AUXILIARY_BLOCKS;

/// One processor's blocks for running the guest's guests, and which of them
/// was used longest ago.
#[derive(Debug)]
pub struct Slots {
    slots: [Slot; SLOTS],
    /// Every slot, the one used last first.
    recent: [AuxiliarySlot; SLOTS],
}

/// One block this processor runs a guest's guest with, and the block of the
/// guest's it was last built from.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    block: BlockId,
    vmcb12: Option<Vmcb12>,
}

/// A control block of the guest's, where it was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vmcb12 {
    /// The address the guest named it by.
    gpa: PhysAddr,
    /// Where the page really is.
    host: PhysAddr,
    /// How many times the description of the guest's memory had been made
    /// stricter when it was found.
    epoch: u64,
}

impl Slots {
    /// A slot for each block `vcpu` may enter besides its own, each holding
    /// nothing.
    ///
    /// # Errors
    ///
    /// [`VcpuError`] if `vcpu` cannot be given that many blocks.
    pub fn create(
        vcpu: &mut Vcpu,
        frames: &mut Frames,
        window: DirectMap,
    ) -> Result<Self, VcpuError> {
        let mut slots = [Slot {
            block: BlockId::Primary,
            vmcb12: None,
        }; SLOTS];
        for slot in &mut slots {
            slot.block = vcpu.create_auxiliary(frames, window)?;
        }
        Ok(Self {
            slots,
            recent: AuxiliarySlot::ALL,
        })
    }

    /// The slot that holds the guest's block at `gpa`, if one does.
    #[must_use]
    pub fn holding(&self, gpa: PhysAddr) -> Option<AuxiliarySlot> {
        self.recent
            .into_iter()
            .find(|&slot| self.slot(slot).vmcb12.is_some_and(|held| held.gpa == gpa))
    }

    /// The slot to run the guest's block at `gpa` with, which becomes the one
    /// used last: the slot already holding it, or the one used longest ago,
    /// emptied.
    ///
    /// An emptied slot's block caches nothing from here on: whatever the
    /// processor holds of it was built from another block of the guest's.
    pub fn take(&mut self, vcpu: &mut Vcpu, gpa: PhysAddr) -> AuxiliarySlot {
        let held = self
            .recent
            .iter()
            .position(|&slot| self.slot(slot).vmcb12.is_some_and(|held| held.gpa == gpa));
        let slot = promote(&mut self.recent, held.unwrap_or(SLOTS - 1));
        if held.is_none() {
            let emptied = &mut self.slots[slot as usize];
            emptied.vmcb12 = None;
            vcpu.soil_block(emptied.block, CleanBits::ALL_CACHED);
        }
        slot
    }

    /// One slot.
    #[must_use]
    pub const fn slot(&self, slot: AuxiliarySlot) -> &Slot {
        &self.slots[slot as usize]
    }

    /// The same, to change.
    pub const fn slot_mut(&mut self, slot: AuxiliarySlot) -> &mut Slot {
        &mut self.slots[slot as usize]
    }

    /// Makes every slot forget the block of the guest's it was built from.
    ///
    /// What a guest that can no longer have any guest running is owed: none of
    /// its blocks is to be believed any more.
    pub fn forget(&mut self, vcpu: &mut Vcpu) {
        for slot in &mut self.slots {
            slot.vmcb12 = None;
            vcpu.soil_block(slot.block, CleanBits::ALL_CACHED);
        }
    }
}

impl Slot {
    /// The block this processor runs the guest's guest with.
    #[must_use]
    pub const fn block(&self) -> BlockId {
        self.block
    }

    /// The block of the guest's this slot was last built from.
    #[must_use]
    pub const fn vmcb12(&self) -> Option<Vmcb12> {
        self.vmcb12
    }

    /// Records that the slot is built from `vmcb12`.
    pub const fn hold(&mut self, vmcb12: Vmcb12) {
        self.vmcb12 = Some(vmcb12);
    }
}

impl Vmcb12 {
    /// Where the guest's control block at `gpa` is, or `None` where `gpa` is
    /// not ordinary memory of the guest's: this hypervisor's own, which the
    /// guest sees as zeroes, a region a device is answered for, or nothing at
    /// all.
    ///
    /// # Errors
    ///
    /// [`NestedError`] if the guest's memory could not be described or walked.
    pub fn find(partition: &Partition, gpa: PhysAddr) -> Result<Option<Self>, NestedError> {
        // Before the lookup, so that a change made while it runs leaves this
        // looking stale rather than current.
        let epoch = partition.epoch();
        described(partition, gpa, true)?;
        if partition.region(gpa).is_some() {
            return Ok(None);
        }
        let there = partition.with_physical(|memory| {
            memory
                .writable(gpa, PAGE_BYTES)
                .and_then(|writable| writable.then(|| memory.translate(gpa)).transpose())
        });
        match there {
            Ok(there) => Ok(there.map(|there| Self {
                gpa,
                host: there.spa,
                epoch,
            })),
            Err(MemoryError::NonRam { .. } | MemoryError::Undescribed { .. }) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    /// The address the guest named the block by.
    #[must_use]
    pub const fn gpa(&self) -> PhysAddr {
        self.gpa
    }

    /// Whether where the block was found can still be believed: nothing has
    /// been made stricter in the guest's memory since.
    #[must_use]
    pub fn current(&self, partition: &Partition) -> bool {
        self.epoch == partition.epoch()
    }

    /// Copies the block's bytes from `offset` on, through `window`.
    ///
    /// # Errors
    ///
    /// [`NestedError::Paging`] if `window` does not reach them.
    pub fn read(
        &self,
        window: DirectMap,
        offset: usize,
        into: &mut [u8],
    ) -> Result<(), NestedError> {
        // SAFETY: `find` proved the page ordinary memory of the guest's, which
        // the guest owns and no reference of this hypervisor's reaches, and the
        // range stays inside the page. A page the guest is given as memory is
        // never given to anything else, so it is still the guest's even where a
        // later change to the description stopped showing it to the guest.
        unsafe { window.read(self.at(offset, into.len())?, into) }?;
        Ok(())
    }

    /// Copies `from` into the block from `offset` on, through `window`.
    ///
    /// # Errors
    ///
    /// [`NestedError::Paging`] if `window` does not reach them.
    pub fn write(&self, window: DirectMap, offset: usize, from: &[u8]) -> Result<(), NestedError> {
        // SAFETY: as in `read`, and `find` proved the page one the guest may
        // write.
        unsafe { window.write(self.at(offset, from.len())?, from) }?;
        Ok(())
    }

    /// Where `bytes` bytes from `offset` into the block are, or why they are
    /// not inside it.
    fn at(&self, offset: usize, bytes: usize) -> Result<PhysAddr, NestedError> {
        if offset
            .checked_add(bytes)
            .is_none_or(|end| end > size_of::<Vmcb>())
        {
            return Err(NestedError::OutsideBlock { offset, bytes });
        }
        Ok(self.host + offset as u64)
    }
}

/// Moves the slot `at` places into `recent` to the front, and answers which
/// slot that is.
fn promote(recent: &mut [AuxiliarySlot; SLOTS], at: usize) -> AuxiliarySlot {
    let slot = recent[at];
    recent.copy_within(..at, 1);
    recent[0] = slot;
    slot
}

#[cfg(test)]
mod tests {
    //! The order slots are reused in, which is all of this that needs no
    //! processor.

    use vcpu::AuxiliarySlot;

    use super::{SLOTS, promote};

    #[test]
    fn the_slot_used_longest_ago_goes_first() {
        let mut recent = AuxiliarySlot::ALL;
        assert_eq!(promote(&mut recent, SLOTS - 1), AuxiliarySlot::Fourth);
        assert_eq!(
            recent,
            [
                AuxiliarySlot::Fourth,
                AuxiliarySlot::First,
                AuxiliarySlot::Second,
                AuxiliarySlot::Third
            ]
        );
        assert_eq!(promote(&mut recent, 2), AuxiliarySlot::Second);
        assert_eq!(
            recent,
            [
                AuxiliarySlot::Second,
                AuxiliarySlot::Fourth,
                AuxiliarySlot::First,
                AuxiliarySlot::Third
            ]
        );
        assert_eq!(promote(&mut recent, 0), AuxiliarySlot::Second);
        assert_eq!(recent[0], AuxiliarySlot::Second);
    }
}
