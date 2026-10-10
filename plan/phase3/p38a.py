def edit(p, pairs):
    s = open(p, encoding='utf-8').read()
    for old, new in pairs:
        assert s.count(old) == 1, (p, old[:200], s.count(old))
        s = s.replace(old, new)
    open(p, 'w', encoding='utf-8', newline='').write(s)


edit('crates/nested/src/paging.rs', [
("""        assert_eq!(named.root, 0x00_5678_9000, "a page inside the width");""",
 """        assert_eq!(named.root, 0x34_5678_9000, "a page inside the width");"""),
])

edit('crates/nested/src/slot.rs', [
("""use crate::{
    NestedError,
    events::Interrupted,
    permissions::{MsrMap, compose},
    route::{self, Inputs, Route},
    svm_insn::{described, read},
};""", """use crate::{
    NestedError,
    events::Interrupted,
    paging::Paging,
    permissions::{MsrMap, compose},
    route::{self, Inputs, Route},
    svm_insn::{described, read},
};"""),
("""    /// Where the guest's register permission map was at the entry, which an
    /// access its guest made is judged against.
    msrpm12: PhysAddr,
}""", """    /// Where the guest's register permission map was at the entry, which an
    /// access its guest made is judged against.
    msrpm12: PhysAddr,
    /// The tree of composed nested tables the guest's guest runs on, where
    /// the guest runs it with nested paging of its own.
    paging: Option<Paging>,
}"""),
("""            parked: false,
            msrpm12: PhysAddr::zero(),
        }; SLOTS];""", """            parked: false,
            msrpm12: PhysAddr::zero(),
            paging: None,
        }; SLOTS];"""),
("""    /// An emptied slot's block caches nothing from here on: whatever the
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
    }""", """    /// An emptied slot's block caches nothing from here on: whatever the
    /// processor holds of it was built from another block of the guest's. It
    /// lets go of the tree of composed tables it held, which was composed for
    /// that block's guest.
    pub fn take(
        &mut self,
        vcpu: &mut Vcpu,
        partition: &Partition,
        gpa: PhysAddr,
    ) -> AuxiliarySlot {
        let held = self
            .recent
            .iter()
            .position(|&slot| self.slot(slot).vmcb12.is_some_and(|held| held.gpa == gpa));
        let slot = promote(&mut self.recent, held.unwrap_or(SLOTS - 1));
        if held.is_none() {
            self.slots[slot as usize].empty(vcpu, partition);
        }
        slot
    }"""),
("""    /// Makes every slot forget the block of the guest's it was built from.
    ///
    /// What a guest that can no longer have any guest running is owed: none of
    /// its blocks is to be believed any more.
    pub fn forget(&mut self, vcpu: &mut Vcpu) {
        for slot in &mut self.slots {
            slot.vmcb12 = None;
            vcpu.soil_block(slot.block, CleanBits::ALL_CACHED);
        }
    }
}""", """    /// Makes every slot forget the block of the guest's it was built from,
    /// and let go of the tree of composed tables it held.
    ///
    /// What a guest that can no longer have any guest running is owed: none of
    /// its blocks is to be believed any more.
    pub fn forget(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        for slot in &mut self.slots {
            slot.empty(vcpu, partition);
        }
    }
}"""),
("""impl Slot {
    /// The block this processor runs the guest's guest with.""", """impl Slot {
    /// Forgets the block of the guest's the slot was built from, and lets go
    /// of the tree it held.
    fn empty(&mut self, vcpu: &mut Vcpu, partition: &Partition) {
        self.vmcb12 = None;
        if let (Some(paging), Some(composing)) = (self.paging.take(), partition.composing()) {
            composing.release(paging.root);
        }
        vcpu.soil_block(self.block, CleanBits::ALL_CACHED);
    }

    /// The tree of composed nested tables the guest's guest runs on, where
    /// the guest runs it with nested paging of its own.
    #[must_use]
    pub const fn paging(&self) -> Option<Paging> {
        self.paging
    }

    /// Records the tree the guest's guest runs on from here on, or that it
    /// runs on none; the tree is the caller's to have held, or let go of.
    pub const fn set_paging(&mut self, paging: Option<Paging>) {
        self.paging = paging;
    }

    /// The block this processor runs the guest's guest with."""),
])

edit('crates/nested/src/lib.rs', [
("""pub mod merge;
pub mod permissions;""", """pub mod merge;
pub mod paging;
pub mod permissions;"""),
("""//! - [`merge`] builds one of those blocks out of the guest's.""", """//! - [`merge`] builds one of those blocks out of the guest's.
//! - [`paging`] is the tree of nested tables composed for a guest's guest the
//!   guest runs with nested paging of its own."""),
("""    pub fn reset(&mut self, vcpu: &mut Vcpu) -> Result<(), VcpuError> {
        vcpu.select(BlockId::Primary)?;
        self.level = Level::Guest;
        self.slots.forget(vcpu);""", """    pub fn reset(&mut self, vcpu: &mut Vcpu, partition: &Partition) -> Result<(), VcpuError> {
        vcpu.select(BlockId::Primary)?;
        self.level = Level::Guest;
        self.slots.forget(vcpu, partition);"""),
("""    /// A control block of the guest's was to be reached past its end.""", """    /// The guest asked for nested paging of its own for its guest, and there
    /// are no composed tables to run that guest on.
    #[error("the guest's guest asks for nested paging, and nothing composes tables for it")]
    Uncomposed,
    /// A control block of the guest's was to be reached past its end."""),
])

edit('crates/nested/src/vmrun.rs', [
("""        let slot = self.slots.take(vcpu, gpa);""", """        let slot = self.slots.take(vcpu, partition, gpa);"""),
("""        let slot = accepted.slot;
        let maps = self.maps(partition, slot, &accepted.control)?;
        let guest = vcpu.primary_save();
        let context = Context {
            tsc_offset: vcpu.primary_control().tsc_offset,
            pat: guest.g_pat,
            spec_ctrl: guest.spec_ctrl,
            nested_cr3: partition.nested_cr3(),""", """        let slot = accepted.slot;
        let maps = self.maps(partition, slot, &accepted.control)?;
        // With nested paging of the guest's, its guest runs on the tree
        // composed from the guest's tables, with a page-attribute table of its
        // own; without, on the guest's memory, with the guest's.
        let (nested_cr3, pat) = match self.paging(vcpu, partition, slot, &accepted.control)? {
            Some(paging) => (
                partition
                    .composing()
                    .and_then(|composing| composing.root_address(paging.root))
                    .ok_or(NestedError::Uncomposed)?,
                accepted.save.g_pat,
            ),
            None => (partition.nested_cr3(), vcpu.primary_save().g_pat),
        };
        let guest = vcpu.primary_save();
        let context = Context {
            tsc_offset: vcpu.primary_control().tsc_offset,
            pat,
            spec_ctrl: guest.spec_ctrl,
            nested_cr3,"""),
])
print('ok')
