def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/nested/src/slot.rs', [
("""    /// The tree of composed nested tables the guest's guest runs on, where
    /// the guest runs it with nested paging of its own.
    paging: Option<Paging>,
}""", """    /// The tree of composed nested tables the guest's guest runs on, where
    /// the guest runs it with nested paging of its own.
    paging: Option<Paging>,
    /// The identifier the guest last entered its guest with in this slot
    /// with nested paging of its own: a guest moving its guest to another
    /// one is flushing that guest's translations.
    asid12: Option<u32>,
}"""),
("""            msrpm12: PhysAddr::zero(),
            paging: None,
        }; SLOTS];""", """            msrpm12: PhysAddr::zero(),
            paging: None,
            asid12: None,
        }; SLOTS];"""),
("""    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        if let (Some(paging), Some(composing)) = (self.paging.take(), partition.composing()) {
            composing.release(paging.root);
        }""", """    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        self.asid12 = None;
        if let (Some(paging), Some(composing)) = (self.paging.take(), partition.composing()) {
            composing.release(paging.root);
        }"""),
("""    /// Records the tree the guest's guest runs on from here on, or that it
    /// runs on none; the tree is the caller's to have held, or let go of.
    pub const fn set_paging(&mut self, paging: Option<Paging>) {
        self.paging = paging;
    }""", """    /// Records the tree the guest's guest runs on from here on, or that it
    /// runs on none; the tree is the caller's to have held, or let go of.
    pub const fn set_paging(&mut self, paging: Option<Paging>) {
        self.paging = paging;
        if paging.is_none() {
            self.asid12 = None;
        }
    }

    /// The identifier the guest last entered its guest with in this slot with
    /// nested paging of its own, if it has.
    #[must_use]
    pub const fn asid12(&self) -> Option<u32> {
        self.asid12
    }

    /// Records the identifier the guest enters its guest with.
    pub const fn set_asid12(&mut self, asid: u32) {
        self.asid12 = Some(asid);
    }"""),
])

edit('crates/nested/src/tree.rs', [
("""//! The guest's guest's own page-attribute table is its own here, as it is on a
//! machine of the guest's: the processor takes the guest's guest's memory
//! types from it and the guest's tables, and the guest's own table is no part
//! of what its guest runs with.""", """//! The guest's guest's own page-attribute table is its own here, as it is on a
//! machine of the guest's: the processor takes the guest's guest's memory
//! types from it and the guest's tables, and the guest's own table is no part
//! of what its guest runs with.
//!
//! # Flush points
//!
//! A guest edits its nested tables with ordinary stores and is entitled to
//! see its edits take effect for its guest only where it flushes its guest's
//! translations: a `VMRUN` whose block asks for a flush, a `VMRUN` that moves
//! its guest to another address-space identifier — a flush by another name,
//! and the one some hypervisors use — and an `INVLPGA`, which names a linear
//! address and so cannot name the guest's tables, but is taken as one all the
//! same. At each, the guest's pages composed tables were derived from before
//! every processor writing them faulted are settled, and a tree in which
//! something could not be watched is emptied: so no edit of the guest's
//! survives one in a composed table that does not follow it."""),
("""use memory::NestedTables;
use npt::nested::{NptFormat, RootKey, RootRef};
use partition::Partition;
use svm::{ControlArea, SaveArea};""", """use memory::NestedTables;
use npt::nested::{NptFormat, RootKey, RootRef};
use partition::Partition;
use svm::{ControlArea, SaveArea, intercept::TlbControl};"""),
("""use crate::{Nested, NestedError};""", """use crate::{Nested, NestedError, compose, slot::SLOTS};"""),
("""    /// Readies the tree the guest's guest in `slot` runs on for its entry,
    /// where it runs on one.""", """    /// Answers the flush point the guest's `VMRUN` of a block with `control`
    /// in `slot` is, where it is one and the slot's guest's guest runs with
    /// nested paging of the guest's: the block asks for a flush, or names
    /// another address-space identifier than the slot's last entry did.
    ///
    /// # Errors
    ///
    /// As [`Nested::flush_point`].
    pub(crate) fn flush_at_entry(
        &mut self,
        partition: &Partition,
        slot: AuxiliarySlot,
        control: &ControlArea,
    ) -> Result<(), NestedError> {
        let held = self.slots.slot(slot);
        let Some(paging) = held.paging() else {
            return Ok(());
        };
        let flushes = control.tlb_control != TlbControl::DoNothing
            || held.asid12() != Some(control.asid);
        self.slots.slot_mut(slot).set_asid12(control.asid);
        if flushes {
            self.flush_point(partition, paging.root)?;
        }
        Ok(())
    }

    /// Answers the guest's `INVLPGA` in `asid` as a flush point for every
    /// slot of this processor whose guest's guest last entered with it under
    /// nested paging of the guest's.
    ///
    /// # Errors
    ///
    /// As [`Nested::flush_point`].
    pub(crate) fn flush_asid(&self, partition: &Partition, asid: u32) -> Result<(), NestedError> {
        for slot in &self.slots.all()[..SLOTS] {
            if let Some(paging) = slot.paging()
                && slot.asid12() == Some(asid)
            {
                self.flush_point(partition, paging.root)?;
            }
        }
        Ok(())
    }

    /// Answers a flush point of the guest's for the tree `root`: every page of
    /// the guest's composed tables were derived from before watching it was in
    /// force everywhere is settled, and the tree is emptied where something it
    /// was composed from could not be watched.
    ///
    /// # Errors
    ///
    /// [`NestedError::Uncomposed`] for a guest with no composed tables, or
    /// [`NestedError::Partition`] if a processor did not leave the guest for
    /// the barrier settling takes — which leaves edits of the guest's that a
    /// processor still holding a writable translation made unseen.
    fn flush_point(&self, partition: &Partition, root: RootRef) -> Result<(), NestedError> {
        let composing = partition.composing().ok_or(NestedError::Uncomposed)?;
        composing.settle_pending(compose::keeps)?;
        composing.flush(root);
        Ok(())
    }

    /// Readies the tree the guest's guest in `slot` runs on for its entry,
    /// where it runs on one."""),
])

edit('crates/nested/src/slot.rs', [
("""    /// One slot.
    #[must_use]
    pub const fn slot(&self, slot: AuxiliarySlot) -> &Slot {
        &self.slots[slot as usize]
    }""", """    /// One slot.
    #[must_use]
    pub const fn slot(&self, slot: AuxiliarySlot) -> &Slot {
        &self.slots[slot as usize]
    }

    /// Every slot.
    #[must_use]
    pub const fn all(&self) -> &[Slot; SLOTS] {
        &self.slots
    }"""),
])

edit('crates/nested/src/vmrun.rs', [
("""            None => (partition.nested_cr3(), vcpu.primary_save().g_pat),
        };""", """            None => (partition.nested_cr3(), vcpu.primary_save().g_pat),
        };
        self.flush_at_entry(partition, slot, &accepted.control)?;"""),
])

edit('crates/nested/src/svm_insn.rs', [
("""            // An identifier the guest was never told of tags nothing, so there
            // is nothing to invalidate.
            Instruction::Invlpga { address, asid } => {
                if let Some(asid) = self.asids.invalidated(asid) {
                    vcpu.invalidate_page(address, asid);
                }
            }""", """            // An identifier the guest was never told of tags nothing, so there
            // is nothing to invalidate. Where the guest runs a guest in it
            // with nested paging of its own, the instruction is also a point
            // at which the guest may rely on its edits to that guest's tables.
            Instruction::Invlpga { address, asid } => {
                if let Some(asid) = self.asids.invalidated(asid) {
                    vcpu.invalidate_page(address, asid);
                }
                self.flush_asid(partition, asid)?;
            }"""),
])
print('ok')
